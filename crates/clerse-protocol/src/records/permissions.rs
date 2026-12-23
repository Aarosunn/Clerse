use super::*;

/// A closed list (ADR 0023): no client string reaches a CLI's flag. One that a client does not know (a
/// newer daemon's) reads as `auto`, never as `bypass`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// The CLI approves safe actions itself; risky ones ask through the bridge.
    #[default]
    Auto,
    /// The CLI skips its prompts; a request it still sends goes through the bridge like any other. Only
    /// from the user's pick.
    Bypass,
}

/// One this build does not know is `auto`.
pub(crate) fn mode_or_auto<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<PermissionMode, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

pub(super) fn some_mode<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<PermissionMode>, D::Error> {
    let v = Option::<Value>::deserialize(d)?;
    Ok(v.map(|v| serde_json::from_value(v).unwrap_or_default()))
}

/// Leaves out those this build does not know.
pub(crate) fn known_modes<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<PermissionMode>, D::Error> {
    let all = Vec::<Value>::deserialize(d)?;
    Ok((all.into_iter())
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionOutcome {
    Pending,
    /// By the user or by an [`AllowRule`].
    Allowed,
    Denied,
    /// `defer`: for the CLI a deny, for the user "not now".
    Deferred,
    /// The deadline denied it.
    TimedOut,
    /// The turn ended or was stopped first.
    Cancelled,
    /// What a client reads for a value added after it was built.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ToolPermission {
    pub outcome: PermissionOutcome,
    pub requested_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<i64>,
    /// What the user wrote with a deny (`permission.respond`'s `message`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// What a client may offer for a request beside Deny.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Allow {
    Once,
    /// This one time, or this tool from now on.
    Always,
    /// The CLI did not say clearly what it wants. A value this build does not know and a missing one read
    /// like this too: never as more.
    #[default]
    #[serde(other)]
    No,
}

impl Allow {
    pub fn takes(self, d: Decision) -> bool {
        match d {
            Decision::Allow => self != Self::No,
            Decision::AllowAlways => self == Self::Always,
            Decision::Deny | Decision::Defer => true,
        }
    }
}

/// A pending tool approval. A question arrives here too (`kind` `question`): `input.questions`
/// holds the questions; answer with `allow` + `updated_input` carrying `answers`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PermissionRequest {
    /// The daemon's own id, `"<node_id>:<n>"`: opaque, and no CLI's.
    pub request_id: String,
    /// The agent that asks; absent when the reply itself does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<AgentId>,
    pub project_id: ProjectId,
    pub node_id: NodeId,
    /// The CLI that asks: `tool_name` is its name for the tool.
    #[serde(default)]
    pub driver: Driver,
    /// The CLI's own name for the tool: to show, not to branch on.
    pub tool_name: String,
    #[serde(default, skip_serializing_if = "ToolKind::is_other")]
    pub kind: ToolKind,
    /// What a client may offer; `permission.respond` refuses an allow on `No`.
    #[serde(default)]
    pub allow: Allow,
    pub input: Value,
    /// What an edit would change, when the input does not say it (one Codex patch can change
    /// several files). A client names every file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FilePatch>,
    /// What else an allow covers (another folder, a host, more rights), one line each. A client
    /// shows every line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
    /// The `ToolCall.id` this request is for, when the CLI said (links the card to the tool row).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_at: Option<i64>,
    /// The daemon denies by itself after this.
    pub deadline_ms: i64,
    #[serde(default, deserialize_with = "mode_or_auto")]
    pub mode: PermissionMode,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Inbox {
    /// Soonest deadline first.
    pub pending: Vec<PermissionRequest>,
    /// Newest first.
    pub decided: Vec<DecidedPermission>,
}

/// Never an auto-allow, or a request dropped because its turn ended.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DecidedPermission {
    pub request: PermissionRequest,
    pub outcome: PermissionOutcome,
    /// To show.
    pub reason: String,
    pub resolved_at: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Deny,
    /// An [`AllowRule`] from now on, kept until it is removed (ADR 0012).
    AllowAlways,
    /// Not now: the CLI is told to go on without it.
    Defer,
}

pub type AllowRuleId = i64;

/// Made by `allow_always`: every later request for `tool` in the project is allowed without asking, but
/// not one whose [`Allow`] is less than `Always` (ADR 0012).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AllowRule {
    pub id: AllowRuleId,
    pub project_id: ProjectId,
    /// The CLI the tool belongs to: the same name in another CLI is another tool.
    #[serde(default)]
    pub driver: Driver,
    /// As the CLI names it.
    pub tool: String,
    #[serde(default, skip_serializing_if = "ToolKind::is_other")]
    pub kind: ToolKind,
    /// When the answer was given.
    pub created_at: i64,
}
