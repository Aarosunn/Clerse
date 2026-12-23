//! The two tools the daemon gives the CLI of a chat (ADR 0031): `spawn_agent` starts an agent on any
//! account, `agent_result` waits for its answer. They are an MCP server: JSON-RPC, one message per
//! line. This file is what is said on that line; who may say it is `communication/agent_socket.rs`.

use crate::App;
use crate::communication::agent_socket::{KEY_ENV, Key, RELAY_ARG, SOCKET_ENV, Server};
use crate::drivers::{self, Purpose, Setup};
use crate::execution::start::{AGENT_MODE, MAX_AGENTS, max_agents};
use crate::features::accounts;
use crate::features::spawned::{self, Calls};
use clerse_protocol::{Account, AccountId, Driver, Model, RpcError, ToolKind};
use serde_json::{Value, json};
use std::sync::Arc;

/// The name of our server in a CLI's settings.
pub(crate) const SERVER: &str = "clerse";
pub(crate) const SPAWN: &str = "spawn_agent";
pub(crate) const RESULT: &str = "agent_result";
/// What the rows of their calls are named, whatever a CLI calls them: no tool of a CLI is named so.
pub(crate) const SPAWN_ROW: &str = "Start an agent";
pub(crate) const RESULT_ROW: &str = "Wait for agents";

/// The tool of ours that Claude calls `name`.
pub(crate) fn ours(name: &str) -> Option<&str> {
    name.strip_prefix("mcp__")?
        .strip_prefix(SERVER)?
        .strip_prefix("__")
}

/// [`ours`] the other way. A card names our tool so, whatever CLI asks.
pub(crate) fn full_name(tool: &str) -> String {
    format!("mcp__{SERVER}__{tool}")
}

/// A reply's call of our tool `tool` as its row has it, the same for every CLI: name, kind and input.
/// [`SPAWN_ROW`] has beside its input what its kind promises. `None`: it is no tool of ours.
pub(crate) fn row(tool: &str, input: &Value) -> Option<(&'static str, ToolKind, Value)> {
    let mut input = input.clone();
    match tool {
        SPAWN => {
            if let Some(input) = input.as_object_mut() {
                for (from, to) in [("name", "description"), ("task", "prompt")] {
                    let value = input.get(from).cloned().unwrap_or_default();
                    input.insert(to.into(), value);
                }
            }
            Some((SPAWN_ROW, ToolKind::Agent, input))
        }
        RESULT => Some((RESULT_ROW, ToolKind::Other, input)),
        _ => None,
    }
}

/// The longest wait of [`RESULT`]. Claude moves a call that takes over 2 minutes to the background.
pub(crate) const MAX_WAIT_SECS: u64 = 100;
/// The longest name of an agent, in characters.
pub(crate) const MAX_NAME: usize = 40;

/// The versions of MCP whose messages are the ones below. The last is for a CLI that asks for another.
const VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-11-25", "2025-06-18"];

const NO_SUCH_METHOD: i64 = -32601;
const BAD_PARAMS: i64 = -32602;

/// Who does what the tools say.
pub(crate) trait Tools {
    /// The tools, as `tools/list` has them.
    fn list(&self) -> Value;
    /// Err: why not, in one sentence for the model.
    fn call(&self, tool: &str, input: &Value)
    -> impl Future<Output = Result<Value, String>> + Send;
}

/// The answer to one line of the CLI, with its newline. `None`: it takes none (a notification), or
/// cannot be read.
pub(crate) async fn answer(line: &str, tools: &impl Tools) -> Option<String> {
    let message: Value = serde_json::from_str(line).ok()?;
    let method = message["method"].as_str()?;
    let id = message
        .get("id")
        .filter(|id| id.is_string() || id.is_number())?;
    let params = &message["params"];
    let said = match method {
        "initialize" => Ok(hello(params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools.list()})),
        "tools/call" => call(params, tools).await,
        _ => Err((NO_SUCH_METHOD, format!("no method {method}"))),
    };
    let answer = match said {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
    };
    Some(format!("{answer}\n"))
}

fn hello(params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    let version = (VERSIONS.iter())
        .find(|v| **v == asked)
        .unwrap_or(&VERSIONS[VERSIONS.len() - 1]);
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "clerse", "version": env!("CARGO_PKG_VERSION")},
    })
}

async fn call(params: &Value, tools: &impl Tools) -> Result<Value, (i64, String)> {
    let name = params["name"].as_str().unwrap_or_default();
    if ![SPAWN, RESULT].contains(&name) {
        return Err((BAD_PARAMS, format!("no tool {name:?}")));
    }
    let text = |text: String| json!([{"type": "text", "text": text}]);
    Ok(match tools.call(name, &params["arguments"]).await {
        Ok(result) => json!({"content": text(result.to_string())}),
        Err(why) => json!({"content": text(why), "isError": true}),
    })
}

/// Whom a key was made for.
pub(crate) enum Caller {
    /// A chat: the calls of its running reply.
    Chat(Arc<Calls>),
    /// It has the tools only so that its CLI sees the same list as its chat's (another list loses
    /// the prompt cache, ADR 0007). Whatever it calls is refused with these words.
    Refused(&'static str),
}

/// Do the CLIs of chats get the tools now?
pub(crate) fn offered(app: &App) -> Result<bool, RpcError> {
    Ok(app.agent_server.is_some() && max_agents(app)? > 0)
}

/// The tools as one CLI session has them. It keeps this as long as it lives: with it goes the key.
pub(crate) struct Given {
    server: Server,
    key: Key,
    /// `None`: for show only.
    pub calls: Option<Arc<Calls>>,
}

/// The tools for a new session that is to have them.
pub(crate) fn give(app: &App, setup: &Setup) -> Option<Given> {
    let server = app.agent_server.clone().filter(|_| setup.agent_tools)?;
    let (caller, calls) = match setup.purpose {
        Purpose::Chat { .. } => {
            let calls = Arc::<Calls>::default();
            (Caller::Chat(calls.clone()), Some(calls))
        }
        Purpose::Aside | Purpose::Describe | Purpose::Question => {
            (Caller::Refused("a side question cannot start agents"), None)
        }
    };
    let key = (app.agent_keys.make(caller))
        .inspect_err(|e| eprintln!("clerse-daemon: no key for the agent tools: {e}"))
        .ok()?;
    Some(Given { server, key, calls })
}

impl Given {
    /// The MCP server as a CLI's settings name one: the program to start. Its two variables stand
    /// here and not in the CLI's own environment, which every command of the agent would inherit.
    pub(crate) fn server(&self) -> Value {
        json!({
            "command": self.server.program,
            "args": [RELAY_ARG],
            "env": { SOCKET_ENV: self.server.socket, KEY_ENV: self.key.secret() },
        })
    }
}

/// The tools as one [`Caller`] has them.
pub(crate) struct Offer {
    pub app: Arc<App>,
    pub caller: Arc<Caller>,
}

impl Tools for Offer {
    fn list(&self) -> Value {
        let accounts = accounts::list(&self.app).unwrap_or_else(|e| {
            eprintln!(
                "clerse-daemon: no accounts for the agent tools: {}",
                e.message
            );
            vec![]
        });
        list_for(&accounts)
    }

    async fn call(&self, tool: &str, input: &Value) -> Result<Value, String> {
        let calls = match &*self.caller {
            Caller::Refused(why) => return Err((*why).to_owned()),
            Caller::Chat(calls) => calls,
        };
        match tool {
            SPAWN => spawned::start(&self.app, calls, input).await,
            _ => spawned::wait(&self.app, calls, input).await,
        }
    }
}

fn list_for(accounts: &[Account]) -> Value {
    let spawn = format!(
        "Starts an agent: a second chat that does one task in this folder and gives one answer. \
         Returns at once; collect the answer with {RESULT}. At most {MAX_AGENTS} run at once, over \
         all chats. All of them end when your turn ends, so collect what you need before that. An \
         agent knows nothing of this conversation: the task must say all it needs. It cannot ask \
         you anything and cannot start agents. It can run on another account or model than you; it \
         then uses that account's quota.\n\nAccounts:\n{}",
        accounts
            .iter()
            .filter(|a| can_run_agents(a))
            .map(account_line)
            .collect::<Vec<_>>()
            .join("\n")
    );
    let result = format!(
        "Waits until one of the agents you started with {SPAWN} has ended, or until wait_secs are \
         over, and says how each stands: its answer if it is done, what it does if it still runs. \
         Call it again for those that still run."
    );
    json!([
        {
            "name": SPAWN,
            "description": spawn,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string", "minLength": 1, "maxLength": MAX_NAME,
                        "description": "The task in a few words, for the user's list of agents.",
                    },
                    "task": {
                        "type": "string", "minLength": 1,
                        "description": "What it has to do, and what its answer has to say.",
                    },
                    "account": {
                        "type": "integer",
                        "description": "The number of an account above. Left out: yours.",
                    },
                    "model": {
                        "type": "string",
                        "description": "A model of that account. Left out: yours, or on another \
                                        account its default.",
                    },
                    "effort": {
                        "type": "string",
                        "description": "An effort level of that model. Left out: the CLI's default.",
                    },
                },
                "required": ["name", "task"],
                "additionalProperties": false,
            },
        },
        {
            "name": RESULT,
            "description": result,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agents": {
                        "type": "array", "items": {"type": "integer"},
                        "description": format!("The numbers {SPAWN} gave. Left out: all whose \
                                                answer you do not have yet."),
                    },
                    "wait_secs": {
                        "type": "integer", "minimum": 0, "maximum": MAX_WAIT_SECS,
                        "description": format!("Left out: {MAX_WAIT_SECS}. 0: only look."),
                    },
                },
                "additionalProperties": false,
            },
        },
    ])
}

/// An agent runs in Auto and in nothing else (ADR 0031).
fn can_run_agents(a: &Account) -> bool {
    let can = drivers::capabilities(a.driver);
    can.agents && can.modes.contains(&AGENT_MODE)
}

/// Err: why no agent can run as that. A model wrote it, so it is only taken if the list it read
/// ([`account_line`]) has it. `model`: `None`, the CLI's own default.
pub(crate) fn check_choice(
    accounts: &[Account],
    account: AccountId,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), String> {
    let can = |a: &&Account| can_run_agents(a);
    let Some(a) = accounts.iter().filter(can).find(|a| a.id == account) else {
        let ids: Vec<_> = accounts
            .iter()
            .filter(can)
            .map(|a| a.id.to_string())
            .collect();
        let ids = ids.join(", ");
        return Err(format!(
            "no agent can run on account {account}: there is {ids}"
        ));
    };
    if a.models.is_empty() && (model.is_some() || effort.is_some()) {
        return Err(format!(
            "the models of account {account} are not known yet: leave model and effort out"
        ));
    }
    let known = |id: &str| a.models.iter().find(|m| m.id == id);
    if let Some(model) = model
        && known(model).is_none()
    {
        let ids: Vec<_> = a.models.iter().map(|m| m.id.as_str()).collect();
        let ids = ids.join(", ");
        return Err(format!(
            "account {account} has no model {model:?}: it has {ids}"
        ));
    }
    if let Some(effort) = effort {
        let has = |m: &Model| m.efforts.iter().any(|e| e == effort);
        let fits = match model.and_then(known) {
            Some(model) => has(model),
            None => a.models.iter().any(has),
        };
        if !fits {
            return Err(format!("that model has no effort level {effort:?}"));
        }
    }
    Ok(())
}

fn account_line(a: &Account) -> String {
    let cli = match a.driver {
        Driver::Claude => "Claude Code",
        Driver::Codex => "Codex",
        Driver::Antigravity => "Antigravity",
        Driver::Unknown => "unknown",
    };
    let model = |m: &Model| match m.efforts.join(", ") {
        efforts if efforts.is_empty() => m.id.clone(),
        efforts => format!("{} (effort: {efforts})", m.id),
    };
    let models = match &a.models[..] {
        [] => "not known yet, so leave model and effort out".to_owned(),
        models => models.iter().map(model).collect::<Vec<_>>().join("; "),
    };
    format!("{}: {}, {cli}. Models: {models}", a.id, a.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    impl Tools for Fake {
        fn list(&self) -> Value {
            json!([{"name": SPAWN}])
        }

        async fn call(&self, tool: &str, input: &Value) -> Result<Value, String> {
            match input["task"].as_str() {
                Some(task) => Ok(json!({"tool": tool, "task": task})),
                None => Err("what is its task?".into()),
            }
        }
    }

    async fn said(line: &str) -> Option<Value> {
        let answer = answer(line, &Fake).await?;
        assert_eq!(answer.matches('\n').count(), 1, "one line: {answer}");
        Some(serde_json::from_str(&answer).unwrap())
    }

    #[tokio::test]
    async fn a_line_gets_its_answer_or_none() {
        let result =
            |id: Value, result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
        let text = |t: &str| json!([{"type": "text", "text": t}]);
        let version = |asked: &str, got: &str| {
            let hello = json!({
                "protocolVersion": got,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "clerse", "version": env!("CARGO_PKG_VERSION")},
            });
            let ask =
                json!({"id": 0, "method": "initialize", "params": {"protocolVersion": asked}});
            (ask, result(json!(0), hello))
        };
        for (ask, want) in [
            version("2025-03-26", "2025-03-26"),
            version("2099-01-01", "2025-06-18"),
            (
                json!({"id": "a", "method": "ping"}),
                result(json!("a"), json!({})),
            ),
            (
                json!({"id": 1, "method": "tools/list", "params": {}}),
                result(json!(1), json!({"tools": [{"name": SPAWN}]})),
            ),
            (
                json!({"id": 2, "method": "tools/call",
                    "params": {"name": SPAWN, "arguments": {"task": "a\nb"}}}),
                result(
                    json!(2),
                    json!({"content": text(&json!({"tool": SPAWN, "task": "a\nb"}).to_string())}),
                ),
            ),
            (
                json!({"id": 3, "method": "tools/call", "params": {"name": RESULT}}),
                result(
                    json!(3),
                    json!({"content": text("what is its task?"), "isError": true}),
                ),
            ),
            (
                json!({"id": 4, "method": "tools/call", "params": {"name": "Bash"}}),
                json!({"jsonrpc": "2.0", "id": 4,
                    "error": {"code": BAD_PARAMS, "message": "no tool \"Bash\""}}),
            ),
            (
                json!({"id": 5, "method": "resources/list"}),
                json!({"jsonrpc": "2.0", "id": 5,
                    "error": {"code": NO_SUCH_METHOD, "message": "no method resources/list"}}),
            ),
        ] {
            assert_eq!(said(&ask.to_string()).await, Some(want), "{ask}");
        }
        for silent in [
            r#"{"method": "notifications/initialized"}"#,
            r#"{"id": null, "method": "ping"}"#,
            r#"{"id": 1, "result": {}}"#,
            r#"[{"id": 1, "method": "ping"}]"#,
            r#"{"id": 1, "method": "ping""#,
            "",
        ] {
            assert_eq!(said(silent).await, None, "{silent}");
        }
    }

    /// One with two models, one whose models are not known yet, one that cannot run agents.
    fn accounts() -> [Account; 3] {
        let account = |id, driver, name: &str, models| Account {
            id,
            driver,
            name: name.into(),
            bin: Some("/secret/bin".into()),
            config_dir: Some("/secret/folder".into()),
            cli_version: None,
            capabilities: drivers::capabilities(driver),
            auto_asks: false,
            models,
            older_models: vec![],
        };
        let model = |id: &str, efforts: &[&str]| Model {
            id: id.into(),
            name: id.to_uppercase(),
            efforts: efforts.iter().map(|e| (*e).into()).collect(),
        };
        let two = vec![model("opus", &["low", "high"]), model("haiku", &[])];
        [
            account(1, Driver::Claude, "Claude", two),
            account(2, Driver::Codex, "Codex", vec![]),
            account(3, Driver::Unknown, "New", vec![]),
        ]
    }

    /// A model wrote them: nothing but what the list has is taken, least of all a flag or a path.
    #[test]
    fn an_account_model_or_level_that_is_not_listed_is_refused() {
        let accounts = accounts();
        let why = |account, model, effort| check_choice(&accounts, account, model, effort).err();
        for (account, model, effort) in [
            (1, None, None),
            (1, Some("opus"), Some("high")),
            (1, Some("haiku"), None),
            (1, None, Some("low")),
            (2, None, None),
        ] {
            assert_eq!(why(account, model, effort), None, "{account} {model:?}");
        }
        for (account, model, effort, says) in [
            (
                3,
                None,
                None,
                "no agent can run on account 3: there is 1, 2",
            ),
            (9, None, None, "account 9"),
            (1, Some("--help"), None, "it has opus, haiku"),
            (1, Some("OPUS"), None, "it has opus, haiku"),
            (1, Some("haiku"), Some("high"), "no effort level \"high\""),
            (1, None, Some("--x"), "no effort level"),
            (2, Some("gpt"), None, "not known yet"),
            (2, None, Some("low"), "not known yet"),
        ] {
            let why = why(account, model, effort).unwrap();
            assert!(why.contains(says), "{why}");
        }
    }

    /// The model chooses from what stands there, so it must be what the accounts have.
    #[test]
    fn the_description_lists_accounts_models_and_levels() {
        let tools = list_for(&accounts());
        let said = tools[0]["description"].as_str().unwrap();
        let (_, list) = said.split_once("Accounts:\n").unwrap();
        assert_eq!(
            list,
            "1: Claude, Claude Code. Models: opus (effort: low, high); haiku\n\
             2: Codex, Codex. Models: not known yet, so leave model and effort out"
        );
        assert!(!tools.to_string().contains("secret"));
    }
}
