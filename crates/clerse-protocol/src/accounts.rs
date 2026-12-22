//! Accounts: one login of one CLI, what that CLI can do, its models and its usage limits (ADR 0025).

use crate::{AccountId, PermissionMode};
use serde::{Deserialize, Serialize};

/// The user's own `claude`: always there, and what anything without an account means.
pub const FIRST_ACCOUNT: AccountId = 1;

/// The account of a record or request that names none ([`FIRST_ACCOUNT`]).
pub fn first_account() -> AccountId {
    FIRST_ACCOUNT
}

/// The CLI an account runs. A driver a newer side knows reads as `Unknown`: shown by the
/// account's name, never sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Driver {
    #[default]
    Claude,
    Codex,
    /// `agy`, over the Agent Client Protocol.
    Antigravity,
    #[serde(other)]
    Unknown,
}

impl Driver {
    /// For fields that are left out when it is Claude, as before there were others.
    pub(crate) fn is_claude(&self) -> bool {
        *self == Driver::Claude
    }
}

/// One login of one CLI. Holds no secret: the CLI signs itself in, `config_dir` is only handed to
/// it and never opened by Clerse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: AccountId,
    pub driver: Driver,
    pub name: String,
    /// The CLI to start; absent = the one the daemon finds itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin: Option<String>,
    /// The CLI's own settings folder for this login; absent = the CLI's default folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_dir: Option<String>,
    /// What the CLI calls its version, when it matters: not for Claude, once it has been started, with
    /// ", not tested with this Clerse" behind it if so. Only for showing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_version: Option<String>,
    pub capabilities: Capabilities,
    /// With this login the CLI has no Auto of its own: told to work in it, it stayed in the mode that
    /// asks before each edit and command. False until it was asked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_asks: bool,
    /// In the order a picker shows them. Empty = not known: the CLI picks its default.
    #[serde(default)]
    pub models: Vec<Model>,
    /// Those the CLI still takes but does not offer any more: a picker leaves them out, a chat that
    /// runs on one shows its name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub older_models: Vec<Model>,
}

impl Account {
    /// The offered ones, then the older ones.
    pub fn every_model(&self) -> impl Iterator<Item = &Model> {
        self.models.iter().chain(&self.older_models)
    }
}

/// What a CLI can do, so a client hides what it cannot. A field a side does not know reads as
/// "cannot".
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    /// Permission modes a window of it may be in.
    #[serde(deserialize_with = "crate::records::known_modes")]
    pub modes: Vec<PermissionMode>,
    /// Sends its thinking (`thinking_delta`).
    pub thinking: bool,
    /// Keeps a task list (`plan_updated`).
    pub plan: bool,
    /// Asks the user questions.
    pub questions: bool,
    /// Takes images.
    pub images: bool,
    /// Reports what a turn cost.
    pub cost: bool,
    /// Says what fills the context window, not only how full it is.
    pub context_categories: bool,
    /// Sends a command's output while it runs (`tool_output`).
    pub live_output: bool,
    /// Starts agents of its own (`agent_updated`).
    pub agents: bool,
    /// Leaves commands running in the background, and we keep track of them (`shell_updated`).
    pub shells: bool,
    /// Answers side questions (`aside.ask`) and describes chats (`chat.describe`).
    pub asides: bool,
}

/// One model of an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    /// What `turn.send`'s `model` takes.
    pub id: String,
    /// What a picker shows.
    pub name: String,
    /// What `effort` may be with this model, lowest first; empty = it has no levels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
}

/// One limit of an account, as its CLI last reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageWindow {
    /// Stable name within the account, e.g. `five_hour`.
    pub id: String,
    /// What a client shows, e.g. `5 hours`.
    pub label: String,
    /// The models it counts, when it is not all of them (e.g. `Gemini Models`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Fraction used, 0 to 1 (can pass 1).
    pub used: f64,
    /// Unix milliseconds, UTC; absent when the CLI does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
}

/// The limits of one account. An account that never reported any has no `AccountUsage`: "no data",
/// never 0 %.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountUsage {
    pub account_id: AccountId,
    /// In the order the CLI first named them.
    pub windows: Vec<UsageWindow>,
    /// When the newest report came in. Unix milliseconds, UTC.
    pub received_at: i64,
    /// Its CLI was asked again since, and did not say: the windows are the last known ones.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refresh_failed: bool,
}

impl AccountUsage {
    /// The window with stable name `id`.
    pub fn window(&self, id: &str) -> Option<&UsageWindow> {
        self.windows.iter().find(|w| w.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Call, Event, Request, TurnOptions, encode};
    use serde_json::{Value, json};

    fn wire<T: serde::Serialize>(v: &T) -> Value {
        serde_json::to_value(v).unwrap()
    }

    #[test]
    fn an_account_round_trips_and_reads_from_a_newer_side() {
        let account = Account {
            id: 2,
            driver: Driver::Claude,
            name: "Claude 2".into(),
            bin: None,
            config_dir: Some("/home/u/.claude-2".into()),
            cli_version: None,
            capabilities: Capabilities {
                modes: vec![PermissionMode::Auto, PermissionMode::Bypass],
                thinking: true,
                ..Default::default()
            },
            auto_asks: false,
            models: vec![Model {
                id: "opus".into(),
                name: "Opus 5.5".into(),
                efforts: vec!["low".into(), "max".into()],
            }],
            older_models: vec![],
        };
        let v = wire(&account);
        assert_eq!(v["driver"], "claude");
        assert!(v.get("bin").is_none(), "{v}");
        assert!(v.get("cli_version").is_none(), "{v}");
        assert!(v.get("auto_asks").is_none(), "{v}");
        assert!(v.get("older_models").is_none(), "{v}");
        assert_eq!(wire(&Driver::Antigravity), "antigravity");
        assert_eq!(serde_json::from_value::<Account>(v).unwrap(), account);

        let codex: Account = serde_json::from_value(json!({
            "id": 3, "driver": "codex", "name": "Codex", "cli_version": "0.179.0",
            "capabilities": {}
        }))
        .unwrap();
        assert_eq!(codex.driver, Driver::Codex);
        assert_eq!(wire(&codex)["driver"], "codex");
        assert_eq!(wire(&codex)["cli_version"], "0.179.0");

        let older = json!({"id": 1, "driver": "claude", "name": "Claude", "capabilities": {},
            "models": [{"id": "haiku", "name": "Haiku 5.5"}],
            "older_models": [{"id": "claude-haiku-4-5", "name": "Haiku 4.5"}]});
        let older: Account = serde_json::from_value(older).unwrap();
        let names: Vec<_> = older.every_model().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Haiku 5.5", "Haiku 4.5"]);
        assert_eq!(wire(&older)["older_models"][0]["id"], "claude-haiku-4-5");

        // A driver, a mode and a capability this build does not know.
        let newer: Account = serde_json::from_value(json!({
            "id": 3, "driver": "some_cli", "name": "X",
            "capabilities": {"modes": ["auto", "careful"], "telepathy": true, "cost": true}
        }))
        .unwrap();
        assert_eq!(newer.driver, Driver::Unknown);
        assert_eq!(newer.capabilities.modes, [PermissionMode::Auto]);
        assert!(newer.capabilities.cost && !newer.capabilities.thinking);
        assert!(newer.models.is_empty());
    }

    #[test]
    fn the_account_calls_and_events_round_trip() {
        for (call, v) in [
            (
                Call::AccountList {},
                json!({"id": 1, "method": "account.list", "params": {}}),
            ),
            (
                Call::AccountAdd {
                    driver: Driver::Claude,
                    name: "Claude 2".into(),
                    bin: None,
                    config_dir: Some("/c".into()),
                },
                json!({"id": 1, "method": "account.add",
                       "params": {"driver": "claude", "name": "Claude 2", "config_dir": "/c"}}),
            ),
            (
                Call::AccountUpdate {
                    account_id: 2,
                    name: Some("Work".into()),
                    bin: None,
                    config_dir: None,
                },
                json!({"id": 1, "method": "account.update",
                       "params": {"account_id": 2, "name": "Work"}}),
            ),
            (
                Call::AccountModels { account_id: 2 },
                json!({"id": 1, "method": "account.models", "params": {"account_id": 2}}),
            ),
            (
                Call::UsageLimits {},
                json!({"id": 1, "method": "usage.limits", "params": {}}),
            ),
            (
                Call::UsageRefresh { account_id: None },
                json!({"id": 1, "method": "usage.refresh", "params": {}}),
            ),
            (
                Call::UsageRefresh {
                    account_id: Some(2),
                },
                json!({"id": 1, "method": "usage.refresh", "params": {"account_id": 2}}),
            ),
            (
                Call::ContextRefresh { node_id: 5 },
                json!({"id": 1, "method": "context.refresh", "params": {"node_id": 5}}),
            ),
        ] {
            let req = Request { id: 1, call };
            assert_eq!(wire(&req), v);
            assert_eq!(serde_json::from_value::<Request>(v).unwrap(), req);
        }
        let ev = Event::AccountsUpdated { accounts: vec![] };
        assert_eq!(
            wire(&ev),
            json!({"event": "accounts_updated", "accounts": []})
        );
        assert_eq!(serde_json::from_value::<Event>(wire(&ev)).unwrap(), ev);
    }

    #[test]
    fn usage_is_a_list_of_named_windows_per_account() {
        let usage = AccountUsage {
            account_id: 1,
            windows: vec![
                UsageWindow {
                    id: "five_hour".into(),
                    label: "Current session".into(),
                    group: None,
                    used: 0.34,
                    resets_at: Some(1_800_000_000_000),
                },
                UsageWindow {
                    id: "gemini-weekly".into(),
                    label: "This week".into(),
                    group: Some("Gemini Models".into()),
                    used: 0.21,
                    resets_at: None,
                },
            ],
            received_at: 1_764_000_000_000,
            refresh_failed: false,
        };
        let ev = Event::UsageUpdated {
            usage: usage.clone(),
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(
            v,
            json!({"event": "usage_updated", "usage": {"account_id": 1, "windows": [
                {"id": "five_hour", "label": "Current session", "used": 0.34,
                 "resets_at": 1_800_000_000_000_i64},
                {"id": "gemini-weekly", "label": "This week", "group": "Gemini Models",
                 "used": 0.21}],
                "received_at": 1_764_000_000_000_i64}})
        );
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        let failed = AccountUsage {
            refresh_failed: true,
            ..usage.clone()
        };
        assert_eq!(wire(&failed)["refresh_failed"], true);
        assert_eq!(usage.window("five_hour").map(|w| w.used), Some(0.34));
        assert!(usage.window("nope").is_none());
    }

    #[test]
    fn a_turn_names_its_account_and_effort_as_plain_strings() {
        let options = TurnOptions {
            account_id: Some(2),
            effort: Some("ultra".into()),
            ..Default::default()
        };
        assert_eq!(
            wire(&options),
            json!({"account_id": 2, "effort": "ultra"}),
            "absent choices are omitted"
        );
        assert_eq!(wire(&TurnOptions::default()), json!({}));
    }
}
