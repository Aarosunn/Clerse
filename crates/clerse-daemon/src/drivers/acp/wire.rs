//! The part of the Agent Client Protocol we use. A field with an unexpected shape becomes its
//! default, so that a new agent can never make us lose the end of a turn. What the user must see
//! before allowing is [`Shown`]: an ask that could not be read can only be denied.

use crate::drivers::rpc::link::Error;
use crate::drivers::rpc::message::{self, Line, lenient, text_at};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub(super) use crate::drivers::rpc::event::{Answer, PlanStep, SlashCommand, Status, Tokens};
pub(super) use crate::drivers::rpc::message::{RequestId, RpcError, Shown};

pub(super) const VERSION: i64 = 1;
const SESSION_GONE: i64 = -32002;
pub(super) const SIGNED_OUT: i64 = -32000;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Incoming {
    Reply {
        id: RequestId,
        result: Result<Value, RpcError>,
    },
    Request {
        id: RequestId,
        request: AgentRequest,
    },
    Update {
        session_id: String,
        update: Update,
    },
    Unreadable(RequestId),
    Ignored,
}

pub(super) fn parse_line(line: &[u8]) -> Incoming {
    match message::read(line) {
        Line::Request { id, method, params } => Incoming::Request {
            id,
            request: AgentRequest::parse(method, params),
        },
        Line::Reply { id, result } => Incoming::Reply { id, result },
        Line::Notification { method, params } if method == "session/update" => {
            update(params).unwrap_or(Incoming::Ignored)
        }
        Line::Notification { .. } => Incoming::Ignored,
        unread => unread_line(unread, line),
    }
}

pub(super) fn parse_unread(start: &[u8], end: &[u8]) -> Incoming {
    unread_line(message::unread(start, end), start)
}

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

pub(super) fn is_session_gone(error: &Error) -> bool {
    matches!(error, Error::Refused { error, .. } if error.code == SESSION_GONE)
}

pub(super) fn is_signed_out(error: &Error) -> bool {
    matches!(error, Error::Refused { error, .. } if error.code == SIGNED_OUT)
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Update {
    Text(Chunk),
    Thought(Chunk),
    ToolCall(Box<ToolChange>),
    ToolChanged(Box<ToolChange>),
    Plan(Vec<PlanStep>),
    Commands(Vec<SlashCommand>),
    Mode(String),
    Settings(Settings),
    Usage {
        used: u64,
        size: Option<u64>,
        turn: Option<Tokens>,
    },
    Unreadable,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Chunk {
    pub message_id: Option<String>,
    pub text: String,
}

fn update(mut params: Value) -> Option<Incoming> {
    // Not `params["update"].take()`, which panics if `params` is no object:
    // https://docs.rs/serde_json/1/serde_json/enum.Value.html#impl-IndexMut%3CI%3E-for-Value
    let session_id = params["sessionId"].as_str()?.to_owned();
    let mut u = params.get_mut("update")?.take();
    let kind = u.get_mut("sessionUpdate")?.take();
    let read_tool = |u: Value| serde_json::from_value::<Box<ToolChange>>(u).ok();
    let update = match kind.as_str()? {
        "agent_message_chunk" => Update::Text(chunk(u)),
        "agent_thought_chunk" => Update::Thought(chunk(u)),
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
            turn: Usage::deserialize(&u["_meta"]["antigravity"]["turnUsage"])
                .ok()
                .and_then(Usage::tokens),
        },
        _ => return None,
    };
    Some(Incoming::Update { session_id, update })
}

fn entries<T: DeserializeOwned>(list: Value) -> impl Iterator<Item = T> {
    let list = match list {
        Value::Array(list) => list,
        _ => Vec::new(),
    };
    (list.into_iter()).filter_map(|entry| serde_json::from_value(entry).ok())
}

fn chunk(mut update: Value) -> Chunk {
    Chunk {
        message_id: update["messageId"].as_str().map(str::to_owned),
        text: read_block(update["content"].take()).0,
    }
}

fn read_block(block: Value) -> (String, Map<String, Value>) {
    fn take_text(from: &mut Map<String, Value>, name: &str) -> Option<String> {
        let text = from.get(name)?.as_str()?.to_owned();
        from.remove(name);
        Some(text)
    }
    let mut rest = match block {
        Value::Object(fields) => fields,
        Value::Null => Map::new(),
        other => Map::from_iter([("content".to_owned(), other)]),
    };
    let text = take_text(&mut rest, "text")
        .or_else(|| take_text(rest.get_mut("resource")?.as_object_mut()?, "text"))
        .or_else(|| take_text(&mut rest, "uri"));
    if rest.get("type").is_some_and(|kind| kind == "text") {
        rest.remove("type");
    }
    let text = text.unwrap_or_else(|| match rest.get("type").and_then(Value::as_str) {
        None => String::new(),
        Some(kind) => format!("[{kind}]"),
    });
    (text, rest)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToolChange {
    #[serde(rename = "toolCallId")]
    pub id: String,
    #[serde(default)]
    pub title: Shown<String>,
    #[serde(default)]
    pub kind: Shown<Kind>,
    #[serde(default)]
    status: Value,
    #[serde(default)]
    pub content: Shown<Vec<ToolContent>>,
    #[serde(default)]
    pub locations: Shown<Vec<Location>>,
    #[serde(default)]
    pub raw_input: Value,
    #[serde(default)]
    pub raw_output: Value,
    #[serde(default, rename = "_meta")]
    pub meta: Value,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl ToolChange {
    pub(super) fn status(&self) -> Option<Result<Status, &Value>> {
        let status = Some(&self.status).filter(|status| !status.is_null())?;
        Some(Status::deserialize(status).map_err(|_| status))
    }

    pub(super) fn readable(&self) -> bool {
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

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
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
    Other,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct Location {
    pub path: String,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ToolContent {
    Text {
        text: String,
        rest: Map<String, Value>,
    },
    Diff(Diff),
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Diff {
    pub path: String,
    #[serde(default)]
    pub old_text: Option<String>,
    pub new_text: String,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl<'de> Deserialize<'de> for ToolContent {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Value::Object(mut content) = Value::deserialize(d)? else {
            return Ok(Self::Unknown);
        };
        let kind = content.remove("type");
        Ok(match kind.as_ref().and_then(Value::as_str) {
            Some("content") => {
                let block = content.remove("content").unwrap_or_default();
                let (text, mut rest) = read_block(block);
                rest.extend(content);
                Self::Text { text, rest }
            }
            Some("diff") => {
                serde_json::from_value(content.into()).map_or(Self::Unknown, Self::Diff)
            }
            _ => Self::Unknown,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum AgentRequest {
    Permission(Box<PermissionAsk>),
    Form(Box<FormAsk>),
    Unsupported { method: String },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PermissionAsk {
    pub session_id: String,
    pub tool_call: ToolChange,
    #[serde(default, deserialize_with = "lenient")]
    options: Vec<PermissionOption>,
    #[serde(default, rename = "_meta")]
    pub meta: Value,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PermissionOption {
    option_id: String,
    #[serde(default, deserialize_with = "lenient")]
    name: String,
    #[serde(default, deserialize_with = "lenient")]
    kind: String,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

pub(super) fn with_place<'a>(
    place: &'a str,
    rest: &'a Map<String, Value>,
) -> impl Iterator<Item = (String, Value)> + 'a {
    let known = rest.iter().filter(|(_, value)| !value.is_null());
    known.map(move |(key, value)| (format!("{place}{key}"), value.clone()))
}

impl PermissionAsk {
    pub(super) fn unknown(&self) -> Map<String, Value> {
        let mut unknown: Map<_, _> = with_place("", &self.rest).collect();
        for option in &self.options {
            unknown.extend(with_place(
                &format!("option {}: ", option.option_id),
                &option.rest,
            ));
        }
        unknown
    }

    fn only(&self, kind: &str) -> Option<&PermissionOption> {
        let mut of_kind = self.options.iter().filter(|o| o.kind == kind);
        of_kind.next().filter(|_| of_kind.next().is_none())
    }

    pub(super) fn allow_name(&self) -> Option<&str> {
        self.only("allow_once").map(|o| o.name.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FormAsk {
    pub session_id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub tool_call_id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub message: String,
    #[serde(default, rename = "requestedSchema", deserialize_with = "read_schema")]
    pub schema: Schema,
    #[serde(default, rename = "_meta")]
    pub meta: Value,
    #[serde(default, rename = "mode")]
    _mode: IgnoredAny,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Field {
    pub key: String,
    pub title: String,
    pub description: String,
    pub required: bool,
    pub kind: FieldKind,
    rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FieldKind {
    Text,
    Number,
    Integer,
    Bool,
    Choice {
        options: Vec<FieldOption>,
        multiple: bool,
    },
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FieldOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Schema {
    pub fields: Shown<Vec<Field>>,
    rest: Map<String, Value>,
}

fn read_schema<'de, D: Deserializer<'de>>(d: D) -> Result<Schema, D::Error> {
    let mut rest = match Value::deserialize(d)? {
        Value::Null => return Ok(Schema::default()),
        Value::Object(schema) => schema,
        other => Map::from_iter([("schema".to_owned(), other)]),
    };
    let is_bare = rest.keys().all(|k| k == "type" || k == "$schema");
    let fields = match rest.get("properties") {
        Some(Value::Object(properties)) => {
            let fields = read_fields(properties, rest.get("required"));
            rest.remove("properties");
            Shown::Is(fields)
        }
        None if is_bare => Shown::Absent,
        _ => Shown::Unreadable,
    };
    let is_field = |key: &Value| match &fields {
        Shown::Is(fields) => fields.iter().any(|f| *key == f.key),
        _ => false,
    };
    rest.retain(|name, value| match name.as_str() {
        "$schema" => false,
        "type" => *value != "object",
        "required" => !value.as_array().is_some_and(|all| all.iter().all(is_field)),
        _ => true,
    });
    Ok(Schema { fields, rest })
}

fn read_fields(properties: &Map<String, Value>, required: Option<&Value>) -> Vec<Field> {
    let required: Vec<&str> = (required.and_then(Value::as_array).into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    let mut fields: Vec<Field> = (properties.iter())
        .map(|(key, field)| {
            let kind = FieldKind::read(field);
            Field {
                key: key.clone(),
                title: field["title"].as_str().unwrap_or(key).to_owned(),
                description: field["description"].as_str().unwrap_or_default().to_owned(),
                required: required.contains(&key.as_str()),
                rest: rest_of_field(field, &kind),
                kind,
            }
        })
        .collect();
    let place = |f: &Field| {
        (required.iter())
            .position(|k| *k == f.key)
            .unwrap_or(usize::MAX)
    };
    fields.sort_by_key(place);
    fields
}

fn rest_of_field(field: &Value, kind: &FieldKind) -> Map<String, Value> {
    let mut rest = match field {
        Value::Object(field) => field.clone(),
        other => Map::from_iter([("field".to_owned(), other.clone())]),
    };
    remove_texts(&mut rest, &["title", "description"]);
    if *kind != FieldKind::Unknown {
        rest.remove("type");
    }
    match (kind, rest.remove("items")) {
        (FieldKind::Choice { multiple: true, .. }, Some(Value::Object(mut items))) => {
            if items.get("type").is_some_and(|t| t == "string") {
                items.remove("type");
            }
            remove_options(&mut items);
            rest.extend(with_place("items: ", &items));
        }
        (kind, items) => {
            rest.extend(items.map(|items| ("items".to_owned(), items)));
            if matches!(kind, FieldKind::Choice { .. }) {
                remove_options(&mut rest);
            }
        }
    }
    rest
}

fn remove_texts(from: &mut Map<String, Value>, names: &[&str]) {
    from.retain(|name, value| !(value.is_string() && names.contains(&name.as_str())));
}

fn remove_options(from: &mut Map<String, Value>) {
    if from.get("enum").is_some_and(Value::is_array) {
        from.remove("enum");
        from.remove("enumNames");
        return;
    }
    let lists = ["oneOf", "anyOf"];
    let read = (lists.into_iter()).find(|k| from.get(*k).is_some_and(Value::is_array));
    let options = read.and_then(|list| from.remove(list)).unwrap_or_default();
    for option in options.as_array().into_iter().flatten() {
        let label = option["title"].as_str().or(option["const"].as_str());
        let place = format!("option {}: ", label.unwrap_or_default());
        let mut rest = option.as_object().cloned().unwrap_or_default();
        remove_texts(&mut rest, &["title", "const"]);
        from.extend(with_place(&place, &rest));
    }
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

pub(super) const YES: &str = "Yes";
pub(super) const NO: &str = "No";

impl FormAsk {
    pub(super) fn beside(&self) -> Value {
        let mut unknown: Map<_, _> = with_place("", &self.rest).collect();
        unknown.extend(with_place("form: ", &self.schema.rest));
        if let Shown::Is(fields) = &self.schema.fields {
            for field in fields {
                unknown.extend(with_place(&format!("{}: ", field.key), &field.rest));
            }
        }
        if unknown.is_empty() {
            return self.meta.clone();
        }
        if !self.meta.is_null() {
            unknown.insert("_meta".into(), self.meta.clone());
        }
        Value::Object(unknown)
    }

    fn no_fields(&self) -> bool {
        match &self.schema.fields {
            Shown::Absent => true,
            Shown::Is(fields) => fields.is_empty(),
            Shown::Unreadable => false,
        }
    }

    fn content(&self, choices: &BTreeMap<String, Vec<String>>) -> Option<Value> {
        let Shown::Is(fields) = &self.schema.fields else {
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
            "elicitation/create" if params["mode"].as_str().unwrap_or("form") == "form" => {
                serde_json::from_value(params).ok().map(Self::Form)
            }
            _ => None,
        };
        known.unwrap_or(Self::Unsupported { method })
    }

    pub(super) fn session_id(&self) -> Option<&str> {
        match self {
            Self::Permission(a) => Some(&a.session_id),
            Self::Form(a) => Some(&a.session_id),
            Self::Unsupported { .. } => None,
        }
    }

    pub(super) fn can_allow(&self) -> bool {
        match self {
            Self::Permission(a) => a.only("allow_once").is_some() && a.tool_call.readable(),
            Self::Form(a) => a.no_fields() && !a.message.trim().is_empty(),
            Self::Unsupported { .. } => false,
        }
    }

    pub(super) fn result(&self, answer: &Answer) -> Option<Value> {
        let selected = |option: &PermissionOption| json!({ "outcome": { "outcome": "selected", "optionId": option.option_id } });
        match (self, answer) {
            (_, Answer::Allow) if !self.can_allow() => None,
            (Self::Permission(a), Answer::Allow) => a.only("allow_once").map(selected),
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

    pub(super) fn cancelled(&self) -> Value {
        match self {
            Self::Form(_) => json!({ "action": "cancel" }),
            _ => json!({ "outcome": { "outcome": "cancelled" } }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Auto,
    Ask,
}

impl Access {
    pub(super) fn mode(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Ask => ASK_MODE,
        }
    }

    pub(super) fn covers(self, mode: &str) -> bool {
        mode == self.mode() || mode == ASK_MODE || mode == "plan"
    }
}

pub(super) const ASK_MODE: &str = "default";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Settings {
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub models: Vec<Model>,
    pub efforts: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Model {
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct Choice {
    #[serde(rename = "value")]
    pub id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    Model,
    Effort,
    Mode,
}

impl Setting {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Effort => "thought_level",
            Self::Mode => "mode",
        }
    }
}

impl Settings {
    pub(super) fn parse(from: &Value) -> Self {
        let option = |setting: Setting| {
            let options = from["configOptions"].as_array().into_iter().flatten();
            let named = |o: &&Value| {
                let category = o["category"].as_str().or(o["id"].as_str());
                category == Some(setting.name())
            };
            let found = options.into_iter().find(named);
            let current = found.and_then(|o| o["currentValue"].as_str());
            let choices = found.map_or_default(|o| choices(&o["options"]));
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

fn choices(options: &Value) -> Vec<Choice> {
    (options.as_array().into_iter().flatten())
        .flat_map(|option| match option["options"].as_array() {
            Some(group) => group.iter().collect(),
            None => vec![option],
        })
        .filter_map(|option| Choice::deserialize(option).ok())
        .collect()
}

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

#[derive(Clone)]
pub(super) struct SessionOptions {
    pub cwd: PathBuf,
    pub also_in: Vec<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: Access,
    pub mcp_servers: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Open {
    New,
    Resume { session_id: String },
    Fork { session_id: String },
}

pub(super) fn mcp_server(name: &str, server: &Value) -> Value {
    let env = server["env"].as_object().into_iter().flatten();
    let env: Vec<_> = env
        .map(|(name, value)| json!({ "name": name, "value": value }))
        .collect();
    json!({ "name": name, "command": server["command"], "args": server["args"], "env": env })
}

impl Open {
    pub(super) fn request(&self, options: &SessionOptions) -> (&'static str, Value) {
        let mut params = json!({
            "cwd": options.cwd.to_string_lossy(),
            "mcpServers": options.mcp_servers,
        });
        if !options.also_in.is_empty() {
            params["additionalDirectories"] = json!(options.also_in);
        }
        let (method, from) = match self {
            Self::New => ("session/new", None),
            Self::Resume { session_id } => ("session/resume", Some(session_id)),
            Self::Fork { session_id } => ("session/fork", Some(session_id)),
        };
        if let Some(session_id) = from {
            params["sessionId"] = json!(session_id);
        }
        (method, params)
    }

    pub(super) fn opened(&self, reply: &Value) -> Option<String> {
        match (self, reply["sessionId"].as_str()) {
            (Self::Fork { session_id }, Some(id)) if id == session_id => None,
            (_, Some(id)) => Some(id.to_owned()),
            (Self::Resume { session_id }, None) => Some(session_id.clone()),
            (_, None) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Opened {
    pub session_id: String,
    pub settings: Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Agent {
    pub name: String,
    pub version: String,
    pub resume: bool,
    pub fork: bool,
    pub additional_directories: bool,
    pub close: bool,
    pub counts_turns: bool,
}

impl Agent {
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
            resume: has("resume"),
            fork: has("fork"),
            additional_directories: has("additionalDirectories"),
            close: has("close"),
            counts_turns: is(&can["_meta"]["antigravity"]["turnUsage"]),
        })
    }
}

pub(super) fn prompt(session_id: &str, texts: &[&str]) -> Value {
    let block = |text: &&str| json!({ "type": "text", "text": text });
    let blocks: Vec<_> = texts.iter().map(block).collect();
    json!({ "sessionId": session_id, "prompt": blocks })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct PromptReply {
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
    pub(super) fn parse(reply: Value) -> Self {
        serde_json::from_value(reply).unwrap_or_default()
    }

    pub(super) fn tokens(&self) -> Option<Tokens> {
        self.usage?.tokens()
    }
}

impl Usage {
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
