//! The part of the Agent Client Protocol we use, as types. Pure: bytes in, values out.
//!
//! Defensive by design: a method, update or field we do not know is ignored, and a field with an
//! unexpected shape becomes its default, so that a new agent can never make us lose the end of a
//! turn. Only the ids that say where a message belongs are required.
//!
//! Asks are the exception: what the user must see before allowing is [`Shown`], which remembers
//! that it could not be read, and then the ask can only be denied.

use crate::drivers::rpc::command::version_in;
use crate::drivers::rpc::link::Error;
use crate::drivers::rpc::message::{self, Line, lenient, text_at};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub use crate::drivers::rpc::event::{Answer, PlanStep, SlashCommand, Status, Tokens};
pub use crate::drivers::rpc::message::{RequestId, RpcError, Shown};

/// The protocol version we speak.
pub(super) const VERSION: i64 = 1;
/// "Resource not found": the session does not exist any more.
const SESSION_GONE: i64 = -32002;
/// "Authentication required".
pub(super) const SIGNED_OUT: i64 = -32000;

/// One line from the agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// The answer to one of our requests.
    Reply {
        id: RequestId,
        result: Result<Value, RpcError>,
    },
    /// The agent waits until this is answered.
    Request {
        id: RequestId,
        request: AgentRequest,
    },
    Update {
        session_id: String,
        update: Update,
    },
    /// The agent waits for an answer to something we could not read.
    Unreadable(RequestId),
    /// Known not to matter, unknown, or broken.
    Ignored,
}

pub fn parse_line(line: &[u8]) -> Incoming {
    match message::read(line) {
        Line::Request { id, method, params } => Incoming::Request {
            id,
            request: AgentRequest::parse(method, params),
        },
        Line::Reply { id, result } => Incoming::Reply { id, result },
        // It can be the end of a turn, which must not get lost.
        Line::Notification { method, params } if method == "session/update" => {
            update(params).unwrap_or(Incoming::Ignored)
        }
        Line::Notification { .. } => Incoming::Ignored,
        unread => unread_line(unread, line),
    }
}

/// What a line was of which only the `start` and the `end` were kept.
pub(super) fn parse_unread(start: &[u8], end: &[u8]) -> Incoming {
    unread_line(message::unread(start, end), start)
}

/// What still counts of a message that cannot be read: the agent waits for an answer, a prompt has
/// its reply (the turn would never end without it), or something changed in a session.
fn unread_line(line: Line, start: &[u8]) -> Incoming {
    match line {
        Line::UnreadRequest(id) => Incoming::Unreadable(id),
        Line::UnreadReply(id) => Incoming::Reply {
            id,
            result: Ok(Value::Null),
        },
        _ if text_at(start, &["method"]).as_deref() == Some("session/update") => {
            text_at(start, &["params", "sessionId"]).map_or(Incoming::Ignored, |session_id| {
                Incoming::Update {
                    session_id,
                    update: Update::Unreadable,
                }
            })
        }
        _ => Incoming::Ignored,
    }
}

/// Is this the agent's word for a session it does not have (any more)?
pub fn is_session_gone(error: &Error) -> bool {
    matches!(error, Error::Refused { error, .. } if error.code == SESSION_GONE)
}

/// Must the user sign in first, in a terminal?
pub fn is_signed_out(error: &Error) -> bool {
    matches!(error, Error::Refused { error, .. } if error.code == SIGNED_OUT)
}

/// What happened in a session.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Text(Chunk),
    Thought(Chunk),
    /// A new tool call.
    ToolCall(ToolChange),
    ToolChanged(ToolChange),
    Plan(Vec<PlanStep>),
    Commands(Vec<SlashCommand>),
    Mode(String),
    /// All settings of the session again.
    Settings(Settings),
    Usage {
        used: u64,
        size: Option<u64>,
        /// What the turn has used so far (agy's own addition). `None`: this only says how full the
        /// session is, which also comes when it is opened.
        turn: Option<Tokens>,
    },
    /// It can have changed what a tool call is about to do.
    Unreadable,
}

/// A piece of a message.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    /// The same for all pieces of a message. A fork can start after it.
    pub message_id: Option<String>,
    pub text: String,
}

fn update(mut params: Value) -> Option<Incoming> {
    // Not `params["update"].take()`, which panics if `params` is no object.
    let session_id = params["sessionId"].as_str()?.to_owned();
    let mut u = params.get_mut("update")?.take();
    let kind = u["sessionUpdate"].as_str()?;
    let read_tool = |u: Value| serde_json::from_value::<ToolChange>(u).ok();
    let update = match kind {
        "agent_message_chunk" => Update::Text(chunk(&u)),
        "agent_thought_chunk" => Update::Thought(chunk(&u)),
        "tool_call" => Update::ToolCall(read_tool(u)?),
        "tool_call_update" => Update::ToolChanged(read_tool(u)?),
        "plan" => {
            #[derive(Deserialize)]
            struct Entry {
                #[serde(default, deserialize_with = "lenient")]
                content: String,
                #[serde(default, deserialize_with = "lenient")]
                status: Status,
            }
            let steps = entries(u["entries"].take()).map(|e: Entry| PlanStep {
                text: e.content,
                status: e.status,
            });
            Update::Plan(steps.collect())
        }
        "available_commands_update" => {
            Update::Commands(entries(u["availableCommands"].take()).collect())
        }
        "current_mode_update" => Update::Mode(u["currentModeId"].as_str()?.to_owned()),
        "config_option_update" => Update::Settings(Settings::parse(&u)),
        "usage_update" => Update::Usage {
            used: u["used"].as_u64()?,
            size: u["size"].as_u64(),
            // By reference: `take` needs the index that panics when `_meta` is no object.
            turn: Usage::deserialize(&u["_meta"]["antigravity"]["turnUsage"])
                .ok()
                .and_then(Usage::tokens),
        },
        _ => return None,
    };
    Some(Incoming::Update { session_id, update })
}

/// The entries of a list that can be read.
fn entries<T: DeserializeOwned>(list: Value) -> impl Iterator<Item = T> {
    let list = match list {
        Value::Array(list) => list,
        _ => Vec::new(),
    };
    (list.into_iter()).filter_map(|entry| serde_json::from_value(entry).ok())
}

fn chunk(update: &Value) -> Chunk {
    Chunk {
        message_id: update["messageId"].as_str().map(str::to_owned),
        text: block_text(&update["content"]),
    }
}

/// A content block as text; what is not text is named.
fn block_text(block: &Value) -> String {
    let text = |v: &Value| v.as_str().map(str::to_owned);
    text(&block["text"])
        .or_else(|| text(&block["resource"]["text"]))
        .or_else(|| text(&block["uri"]))
        .unwrap_or_else(|| match block["type"].as_str() {
            None | Some("text") => String::new(),
            Some(kind) => format!("[{kind}]"),
        })
}

/// What a message says about a tool call: only what is new. A list replaces the earlier one.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolChange {
    #[serde(rename = "toolCallId")]
    pub id: String,
    #[serde(default)]
    pub title: Shown<String>,
    #[serde(default)]
    pub kind: Shown<Kind>,
    #[serde(default, deserialize_with = "lenient")]
    pub status: Option<Status>,
    #[serde(default)]
    pub content: Shown<Vec<ToolContent>>,
    #[serde(default)]
    pub locations: Shown<Vec<Location>>,
    /// Any JSON; `null` is "not said".
    #[serde(default)]
    pub raw_input: Value,
    #[serde(default)]
    pub raw_output: Value,
    /// Free-form, e.g. why agy's own check did not allow it.
    #[serde(default, rename = "_meta")]
    pub meta: Value,
}

impl ToolChange {
    /// Could all that says what it does be read?
    pub fn readable(&self) -> bool {
        self.title.readable()
            && self.kind.readable()
            && self.locations.readable()
            && match &self.content {
                Shown::Is(content) => !content.contains(&ToolContent::Unknown),
                Shown::Absent => true,
                Shown::Unreadable => false,
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    SwitchMode,
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Location {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolContent {
    Text(String),
    Diff(Diff),
    /// Also a terminal of ours, which we never offered.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub path: String,
    /// `None`: a new file.
    #[serde(default)]
    pub old_text: Option<String>,
    pub new_text: String,
}

impl<'de> Deserialize<'de> for ToolContent {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let content = Value::deserialize(d)?;
        Ok(match content["type"].as_str() {
            Some("content") => Self::Text(block_text(&content["content"])),
            Some("diff") => serde_json::from_value(content).map_or(Self::Unknown, Self::Diff),
            _ => Self::Unknown,
        })
    }
}

/// Something the agent waits for. Nothing in this module answers one by itself.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentRequest {
    Permission(Box<PermissionAsk>),
    Form(FormAsk),
    /// A request we do not serve: a file, a terminal, or a page to open.
    Unsupported {
        method: String,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionAsk {
    pub session_id: String,
    pub tool_call: ToolChange,
    #[serde(default, deserialize_with = "lenient")]
    options: Vec<PermissionOption>,
    #[serde(default, rename = "_meta")]
    pub meta: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PermissionOption {
    option_id: String,
    #[serde(default, deserialize_with = "lenient")]
    name: String,
    #[serde(default, deserialize_with = "lenient")]
    kind: String,
}

impl PermissionAsk {
    /// The only option of this kind; `None` also if there are several, because then they differ in
    /// something we do not show.
    fn only(&self, kind: &str) -> Option<&PermissionOption> {
        let mut of_kind = self.options.iter().filter(|o| o.kind == kind);
        of_kind.next().filter(|_| of_kind.next().is_none())
    }

    /// The agent's own words for what "Allow" does.
    pub fn allow_name(&self) -> Option<&str> {
        self.only("allow_once").map(|o| o.name.as_str())
    }
}

/// The agent asks the user to fill in a form: its questions, or those of an MCP server.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormAsk {
    pub session_id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub tool_call_id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub message: String,
    #[serde(default, rename = "requestedSchema", deserialize_with = "read_fields")]
    pub fields: Shown<Vec<Field>>,
    #[serde(default, rename = "_meta")]
    pub meta: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub key: String,
    pub title: String,
    pub description: String,
    pub required: bool,
    pub kind: FieldKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Integer,
    Bool,
    Choice {
        options: Vec<FieldOption>,
        multiple: bool,
    },
    /// We cannot ask for it.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
}

/// The fields of a form's JSON schema, the required ones first and in their order (a JSON object
/// has none).
fn read_fields<'de, D: Deserializer<'de>>(d: D) -> Result<Shown<Vec<Field>>, D::Error> {
    let schema = Value::deserialize(d)?;
    let properties = match &schema {
        Value::Null => return Ok(Shown::Absent),
        Value::Object(schema) => match schema.get("properties") {
            Some(Value::Object(properties)) => properties,
            None if schema.keys().all(|k| k == "type" || k == "$schema") => {
                return Ok(Shown::Absent);
            }
            _ => return Ok(Shown::Unreadable),
        },
        _ => return Ok(Shown::Unreadable),
    };
    let required: Vec<&str> = (schema["required"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    let mut fields: Vec<Field> = (properties.iter())
        .map(|(key, field)| Field {
            key: key.clone(),
            title: field["title"].as_str().unwrap_or(key).to_owned(),
            description: field["description"].as_str().unwrap_or_default().to_owned(),
            required: required.contains(&key.as_str()),
            kind: FieldKind::read(field),
        })
        .collect();
    let place = |f: &Field| {
        (required.iter())
            .position(|k| *k == f.key)
            .unwrap_or(usize::MAX)
    };
    fields.sort_by_key(place);
    Ok(Shown::Is(fields))
}

impl FieldKind {
    fn read(field: &Value) -> Self {
        let choice = |of: &Value, multiple| match field_options(of) {
            Some(options) => Self::Choice { options, multiple },
            None => Self::Unknown,
        };
        let has_options = |of: &Value| {
            (["enum", "oneOf", "anyOf"].iter()).any(|k| of.get(k).is_some_and(|v| !v.is_null()))
        };
        match field["type"].as_str() {
            Some("string") if has_options(field) => choice(field, false),
            Some("string") => Self::Text,
            Some("number") => Self::Number,
            Some("integer") => Self::Integer,
            Some("boolean") => Self::Bool,
            Some("array") => choice(&field["items"], true),
            _ => Self::Unknown,
        }
    }
}

/// `enum: [value]` (names in `enumNames`), or `oneOf` / `anyOf: [{ const, title }]`.
fn field_options(of: &Value) -> Option<Vec<FieldOption>> {
    let options: Option<Vec<FieldOption>> = if let Some(values) = of["enum"].as_array() {
        let names = &of["enumNames"];
        (values.iter().enumerate())
            .map(|(n, value)| {
                let value = value.as_str()?;
                Some(FieldOption {
                    label: names[n].as_str().unwrap_or(value).to_owned(),
                    value: value.to_owned(),
                })
            })
            .collect()
    } else {
        let list = of["oneOf"].as_array().or(of["anyOf"].as_array())?;
        (list.iter())
            .map(|option| {
                let value = option["const"].as_str()?;
                Some(FieldOption {
                    label: option["title"].as_str().unwrap_or(value).to_owned(),
                    value: value.to_owned(),
                })
            })
            .collect()
    };
    options.filter(|o| !o.is_empty())
}

impl Field {
    /// The JSON value for what the user picked or typed; `None`: it does not fit.
    fn value(&self, given: &[String]) -> Option<Value> {
        let one = || match given {
            [one] => Some(one.as_str()),
            _ => None,
        };
        match &self.kind {
            FieldKind::Text => one().map(|text| json!(text)),
            FieldKind::Integer => one()?.trim().parse::<i64>().ok().map(|n| json!(n)),
            FieldKind::Number => {
                let number = one()?.trim().parse::<f64>().ok()?;
                number.is_finite().then(|| json!(number))
            }
            FieldKind::Bool => match one()? {
                YES => Some(json!(true)),
                NO => Some(json!(false)),
                _ => None,
            },
            FieldKind::Choice { options, multiple } => {
                let value = |label: &String| {
                    let option = options.iter().find(|o| o.label == *label)?;
                    Some(json!(option.value))
                };
                let mut values = given.iter().map(value).collect::<Option<Vec<_>>>()?;
                match multiple {
                    true => Some(Value::Array(values)),
                    false if values.len() == 1 => values.pop(),
                    false => None,
                }
            }
            FieldKind::Unknown => None,
        }
    }
}

/// The options shown for a yes-or-no field.
pub(super) const YES: &str = "Yes";
pub(super) const NO: &str = "No";

impl FormAsk {
    /// Does it want nothing but a yes?
    fn no_fields(&self) -> bool {
        match &self.fields {
            Shown::Absent => true,
            Shown::Is(fields) => fields.is_empty(),
            Shown::Unreadable => false,
        }
    }

    /// The form filled in; `None` if an answer does not fit or a required one is missing.
    fn content(&self, choices: &BTreeMap<String, Vec<String>>) -> Option<Value> {
        let Shown::Is(fields) = &self.fields else {
            return None;
        };
        if choices
            .keys()
            .any(|key| fields.iter().all(|f| f.key != *key))
        {
            return None;
        }
        let mut content = Map::new();
        for field in fields {
            match choices.get(&field.key).filter(|given| !given.is_empty()) {
                Some(given) => {
                    content.insert(field.key.clone(), field.value(given)?);
                }
                None if field.required => return None,
                None => {}
            }
        }
        Some(Value::Object(content))
    }
}

impl AgentRequest {
    fn parse(method: String, params: Value) -> Self {
        let known = match method.as_str() {
            "session/request_permission" => {
                serde_json::from_value(params).ok().map(Self::Permission)
            }
            // The other mode, `url`, is only for clients that announce it.
            "elicitation/create" if params["mode"].as_str().unwrap_or("form") == "form" => {
                serde_json::from_value(params).ok().map(Self::Form)
            }
            _ => None,
        };
        known.unwrap_or(Self::Unsupported { method })
    }

    pub fn session_id(&self) -> Option<&str> {
        match self {
            Self::Permission(a) => Some(&a.session_id),
            Self::Form(a) => Some(&a.session_id),
            Self::Unsupported { .. } => None,
        }
    }

    /// Can [`Answer::Allow`] be sent? The translator also knows what the tool call said before.
    pub fn can_allow(&self) -> bool {
        match self {
            Self::Permission(a) => a.only("allow_once").is_some() && a.tool_call.readable(),
            Self::Form(a) => a.no_fields() && !a.message.trim().is_empty(),
            Self::Unsupported { .. } => false,
        }
    }

    /// The `result` to send for `answer`; `None` if this request cannot take it.
    pub fn result(&self, answer: &Answer) -> Option<Value> {
        let selected = |option: &PermissionOption| json!({ "outcome": { "outcome": "selected", "optionId": option.option_id } });
        match (self, answer) {
            (_, Answer::Allow) if !self.can_allow() => None,
            (Self::Permission(a), Answer::Allow) => a.only("allow_once").map(selected),
            // Any option of the kind says no; "always" is a rule in the agent, which we never make.
            (Self::Permission(a), Answer::Deny) => Some(
                (a.options.iter().find(|o| o.kind == "reject_once"))
                    .map_or_else(|| self.cancelled(), selected),
            ),
            (Self::Form(_), Answer::Allow) => Some(json!({ "action": "accept", "content": {} })),
            (Self::Form(_), Answer::Deny) => Some(json!({ "action": "decline" })),
            (Self::Form(a), Answer::Choices(choices)) => (a.content(choices))
                .map(|content| json!({ "action": "accept", "content": content })),
            (Self::Permission(_), Answer::Choices(_)) | (Self::Unsupported { .. }, _) => None,
        }
    }

    /// The `result` that says nobody decided, because the turn was stopped.
    pub fn cancelled(&self) -> Value {
        match self {
            Self::Form(_) => json!({ "action": "cancel" }),
            _ => json!({ "outcome": { "outcome": "cancelled" } }),
        }
    }
}

/// What a session may do without asking. There is no Bypass: agy has it only as a flag of the
/// process, which we never pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Edits in the project, and commands in agy's sandbox; it asks for the rest.
    Auto,
    /// agy's `default`: asks before edits and commands. Its own settings can still allow some.
    Ask,
}

impl Access {
    pub(super) fn mode(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Ask => ASK_MODE,
        }
    }

    /// May a session that was opened for this run in `mode`? A stricter one is fine: agy has no
    /// Auto without its sandbox, for example. A mode we do not know is not.
    pub fn covers(self, mode: &str) -> bool {
        mode == self.mode() || mode == ASK_MODE || mode == "plan"
    }
}

pub(super) const ASK_MODE: &str = "default";

/// The settings of a session, as the agent reports them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    /// `None`: the agent has no modes, or did not say.
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub models: Vec<Model>,
    /// The efforts of the current model.
    pub efforts: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// What [`SessionOptions::model`] takes.
    pub id: String,
    pub name: String,
    /// Empty: it has no choice of effort, or the agent did not say.
    pub efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Choice {
    #[serde(rename = "value")]
    pub id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub name: String,
}

/// A setting that can be changed, by its category in the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    Model,
    Effort,
    Mode,
}

impl Setting {
    /// Its id too, in agy.
    pub fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Effort => "thought_level",
            Self::Mode => "mode",
        }
    }
}

impl Settings {
    /// Reads them from the reply that opened a session, or that changed one, or from an update.
    pub(super) fn parse(from: &Value) -> Self {
        let option = |setting: Setting| {
            let options = from["configOptions"].as_array().into_iter().flatten();
            let named = |o: &&Value| {
                let category = o["category"].as_str().or(o["id"].as_str());
                category == Some(setting.name())
            };
            let found = options.into_iter().find(named);
            let current = found.and_then(|o| o["currentValue"].as_str());
            let choices = found.map(|o| choices(&o["options"])).unwrap_or_default();
            (current.map(str::to_owned), choices)
        };
        let (mode, _) = option(Setting::Mode);
        let (model, models) = option(Setting::Model);
        let (effort, efforts) = option(Setting::Effort);
        let mode = mode.or_else(|| from["modes"]["currentModeId"].as_str().map(str::to_owned));
        Self {
            mode,
            model,
            effort,
            models: with_efforts(models, &from["models"]["availableModels"]),
            efforts,
        }
    }
}

/// The options of a setting, which can come in groups.
fn choices(options: &Value) -> Vec<Choice> {
    (options.as_array().into_iter().flatten())
        .flat_map(|option| match option["options"].as_array() {
            Some(group) => group.iter().collect(),
            None => vec![option],
        })
        .filter_map(|option| Choice::deserialize(option).ok())
        .collect()
}

/// agy also lists every model with every effort, as `<model>-<effort>`: the only place that says
/// which efforts a model has before it is chosen.
fn with_efforts(models: Vec<Choice>, listed: &Value) -> Vec<Model> {
    let listed: Vec<&str> = (listed.as_array().into_iter().flatten())
        .filter_map(|m| m["modelId"].as_str())
        .filter(|id| models.iter().all(|m| m.id != *id))
        .collect();
    let efforts = |model: &str| {
        (listed.iter())
            .filter_map(|id| id.strip_prefix(model)?.strip_prefix('-'))
            .filter(|effort| !effort.contains('-'))
            .map(str::to_owned)
            .collect()
    };
    (models.iter())
        .map(|m| Model {
            id: m.id.clone(),
            name: m.name.clone(),
            efforts: efforts(&m.id),
        })
        .collect()
}

/// Settings of a session, sent whenever one is opened so that nothing comes from the user's own
/// agy settings by accident.
#[derive(Debug, Clone)]
pub struct SessionOptions {
    pub cwd: PathBuf,
    /// `None`: the agent's default.
    pub model: Option<String>,
    /// Left out if the model does not have it.
    pub effort: Option<String>,
    pub access: Access,
    /// MCP servers of ours, beside those the agent has itself.
    pub mcp_servers: Vec<Value>,
}

/// Which conversation to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    New,
    Resume {
        session_id: String,
    },
    #[allow(dead_code)] // Not used until a real run has shown that agy cuts where we say.
    /// A copy that ends after the turn with `message_id` (`None`: the whole session).
    Fork {
        session_id: String,
        message_id: Option<String>,
    },
}

impl Open {
    pub(super) fn request(&self, options: &SessionOptions) -> (&'static str, Value) {
        let mut params = json!({
            "cwd": options.cwd.to_string_lossy(),
            "mcpServers": options.mcp_servers,
        });
        let method = match self {
            Self::New => "session/new",
            // Not `session/load`, which would send the whole history again: our database has it.
            Self::Resume { session_id } => {
                params["sessionId"] = json!(session_id);
                "session/resume"
            }
            Self::Fork {
                session_id,
                message_id,
            } => {
                params["sessionId"] = json!(session_id);
                if let Some(message) = message_id {
                    params["_meta"] =
                        json!({ "jetbrains": { "air": { "fork": { "messageId": message } } } });
                }
                "session/fork"
            }
        };
        (method, params)
    }

    /// The id of the opened session. Only the reply to a resume does not repeat it.
    pub(super) fn opened(&self, reply: &Value) -> Option<String> {
        match (self, reply["sessionId"].as_str()) {
            (_, Some(id)) => Some(id.to_owned()),
            (Self::Resume { session_id }, None) => Some(session_id.clone()),
            (_, None) => None,
        }
    }
}

/// A session as the agent opened it, after our settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub session_id: String,
    /// `settings.mode` is the mode to show: it can be stricter than asked.
    pub settings: Settings,
}

/// Who answers, and what it can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub name: String,
    pub version: String,
    pub images: bool,
    /// Files with their content in the message, PDFs too.
    pub embedded: bool,
    pub resume: bool,
    pub fork: bool,
    pub close: bool,
    /// It counts the tokens of each turn that a model has answered (agy's own addition).
    pub counts_turns: bool,
}

impl Agent {
    /// `None`: it speaks another version of the protocol.
    pub(super) fn parse(reply: &Value) -> Option<Self> {
        if reply["protocolVersion"].as_i64() != Some(VERSION) {
            return None;
        }
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let can = &reply["agentCapabilities"];
        let is = |v: &Value| v.as_bool() == Some(true);
        let has = |name: &str| can["sessionCapabilities"][name].is_object();
        Some(Self {
            name: text(&reply["agentInfo"]["name"]),
            version: text(&reply["agentInfo"]["version"]),
            images: is(&can["promptCapabilities"]["image"]),
            embedded: is(&can["promptCapabilities"]["embeddedContext"]),
            resume: has("resume"),
            fork: has("fork"),
            close: has("close"),
            counts_turns: is(&can["_meta"]["antigravity"]["turnUsage"]),
        })
    }

    /// Can a fork start after an older turn? That is agy's own addition. An agent that does not
    /// know it would ignore the field and copy the whole conversation, without a word.
    pub fn forks_at_message(&self) -> bool {
        self.fork
            && self.name.starts_with("Antigravity")
            && version_in(&self.version).is_some_and(|(numbers, _)| numbers >= (1, 5, 28))
    }
}

/// One part of a user message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Text(String),
    #[allow(dead_code)] // Pictures are not offered yet (ADR 0035).
    /// Base64.
    Image {
        mime: String,
        data: String,
    },
    #[allow(dead_code)] // As the pictures.
    /// A file with its content in base64, e.g. a PDF.
    File {
        uri: String,
        mime: String,
        data: String,
    },
}

impl Input {
    fn block(&self) -> Value {
        match self {
            Self::Text(text) => json!({ "type": "text", "text": text }),
            Self::Image { mime, data } => {
                json!({ "type": "image", "mimeType": mime, "data": data })
            }
            Self::File { uri, mime, data } => json!({
                "type": "resource",
                "resource": { "uri": uri, "mimeType": mime, "blob": data },
            }),
        }
    }
}

pub(super) fn prompt(session_id: &str, input: &[Input]) -> Value {
    let blocks: Vec<Value> = input.iter().map(Input::block).collect();
    json!({ "sessionId": session_id, "prompt": blocks })
}

/// Why a prompt ended, from its reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
    #[default]
    #[serde(other)]
    Unknown,
}

/// The reply to a prompt.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptReply {
    #[serde(deserialize_with = "lenient")]
    pub stop_reason: StopReason,
    #[serde(deserialize_with = "lenient")]
    usage: Option<Usage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Usage {
    #[serde(deserialize_with = "lenient")]
    total_tokens: u64,
    #[serde(deserialize_with = "lenient")]
    input_tokens: u64,
    #[serde(deserialize_with = "lenient")]
    output_tokens: u64,
    #[serde(deserialize_with = "lenient")]
    thought_tokens: u64,
    #[serde(deserialize_with = "lenient")]
    cached_read_tokens: u64,
    #[serde(deserialize_with = "lenient")]
    cached_write_tokens: u64,
}

impl PromptReply {
    pub fn parse(reply: Value) -> Self {
        serde_json::from_value(reply).unwrap_or_default()
    }

    pub fn tokens(&self) -> Option<Tokens> {
        self.usage?.tokens()
    }
}

impl Usage {
    /// The protocol does not say whether the input includes the cached tokens and the output the
    /// thoughts; the total does. Ours include both.
    fn tokens(self) -> Option<Tokens> {
        let u = self;
        let cached = u.cached_read_tokens.saturating_add(u.cached_write_tokens);
        let parts = u.input_tokens.saturating_add(u.output_tokens);
        let total = match u.total_tokens {
            0 => parts
                .saturating_add(u.thought_tokens)
                .saturating_add(cached),
            total => total,
        };
        let thoughts_inside = total == parts || total == parts.saturating_add(cached);
        let output = match thoughts_inside {
            true => u.output_tokens,
            false => u.output_tokens.saturating_add(u.thought_tokens),
        };
        (total > 0).then_some(Tokens {
            total,
            input: total.saturating_sub(output),
            cached_input: u.cached_read_tokens,
            output,
            thinking: u.thought_tokens,
        })
    }
}
