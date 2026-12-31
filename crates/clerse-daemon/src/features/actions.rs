use crate::App;
use crate::errors::internal;
use crate::features::agent_tools::{BRANCH, LIST, OPEN, READ, SEND, SPAWN};
use clerse_protocol::RpcError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Start,
    Write,
    Open,
    Branch,
    List,
    Read,
}

const TOOLS: [(&str, Action); 6] = [
    (SPAWN, Action::Start),
    (SEND, Action::Write),
    (OPEN, Action::Open),
    (BRANCH, Action::Branch),
    (LIST, Action::List),
    (READ, Action::Read),
];

impl Action {
    pub(crate) fn of(tool: &str) -> Option<Action> {
        let of = |(name, action): &(&str, Action)| (*name == tool).then_some(*action);
        TOOLS.iter().find_map(of)
    }

    pub(crate) fn words(self) -> &'static str {
        match self {
            Action::Start => "start agents",
            Action::Write => "write to other chats",
            Action::Open => "open chats",
            Action::Branch => "branch a chat",
            Action::List => "list the chats",
            Action::Read => "read chats",
        }
    }

    fn switch(self) -> &'static str {
        match self {
            Action::Start => "agents_may_start",
            Action::Write => "agents_may_write",
            Action::Open => "agents_may_open",
            Action::Branch => "agents_may_branch",
            Action::List => "agents_may_list",
            Action::Read => "agents_may_read",
        }
    }

    pub(crate) fn all_allowed(app: &App) -> Vec<Action> {
        let allowed = |action: &Action| match action.is_allowed(app) {
            Ok(allowed) => allowed,
            Err(e) => {
                eprintln!("clerse-daemon: agents may not do it: {}", e.message);
                false
            }
        };
        TOOLS
            .map(|(_, action)| action)
            .into_iter()
            .filter(allowed)
            .collect()
    }

    fn is_allowed(self, app: &App) -> Result<bool, RpcError> {
        let set: Option<bool> = app.store.global(self.switch()).map_err(internal)?;
        Ok(set.unwrap_or(true))
    }

    pub(crate) fn check(self, app: &App) -> Result<(), String> {
        match self.is_allowed(app) {
            Ok(true) => Ok(()),
            Ok(false) => Err("The user has switched this off for agents.".into()),
            Err(e) => Err(e.message),
        }
    }
}

pub(crate) fn is_switch(key: &str) -> bool {
    TOOLS.iter().any(|(_, action)| action.switch() == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use crate::features::agent_tools::{Caller, Offer, RESULT, Tools, answer};
    use crate::features::spawned::{Calls, tests::setup};
    use clerse_protocol::Driver;
    use serde_json::{Value, json};
    use std::sync::Arc;

    fn chat() -> (tempfile::TempDir, Offer, Arc<Calls>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let app = App::for_test(store);
        let calls = Arc::<Calls>::default();
        let caller = Arc::new(Caller::Chat(Driver::Claude, calls.clone()));
        (dir, Offer { app, caller }, calls)
    }

    #[tokio::test]
    async fn an_agent_finds_no_approval_mode_or_setting_to_ask_for() {
        let (_dir, offer, _) = chat();
        let mut methods = vec![
            "permission.respond",
            "permission_respond",
            "chat.set_mode",
            "chat.remote_control",
            "settings.set",
            "account.add",
            "daemon.version",
            "daemon.stop",
            "node.delete",
            "turn.send",
            "project.list",
            "",
        ];
        for method in methods.clone() {
            let ask = json!({"id": 1, "method": method, "params": {"decision": "allow"}});
            let said = answer(&ask.to_string(), &offer).await.unwrap();
            assert!(said.contains("no method"), "{said}");
        }
        methods.extend(["Bash", "spawn_agent ", "mcp__clerse__spawn_agent"]);
        for tool in methods {
            let ask = json!({"id": 1, "method": "tools/call", "params": {"name": tool}});
            let said = answer(&ask.to_string(), &offer).await.unwrap();
            assert!(said.contains("no tool"), "{said}");
        }
    }

    #[tokio::test]
    async fn only_antigravity_is_told_to_load_the_tools_at_once() {
        let (_dir, offer, calls) = chat();
        for (driver, mark) in [
            (Driver::Claude, Value::Null),
            (Driver::Codex, Value::Null),
            (
                Driver::Antigravity,
                json!({ "antigravity/alwaysLoad": true }),
            ),
        ] {
            let caller = Arc::new(Caller::Chat(driver, calls.clone()));
            let app = offer.app.clone();
            let tools = Offer { app, caller }.list();
            for tool in tools.as_array().unwrap() {
                assert_eq!(tool["_meta"], mark, "{driver:?}");
            }
        }
    }

    #[tokio::test]
    async fn with_starting_switched_off_only_the_results_are_left() {
        let (_dir, offer, calls) = chat();
        calls.begin(7, &setup());
        let names = |tools: Value| -> Vec<Value> {
            let tools = tools.as_array().unwrap().iter();
            tools.map(|tool| tool["name"].clone()).collect()
        };
        let call = async || {
            let input = json!({"name": "n", "task": "t"});
            calls.made("t1", SPAWN, &input);
            offer.call(SPAWN, &input).await.unwrap_err()
        };
        assert_eq!(
            names(offer.list()),
            [SPAWN, SEND, OPEN, BRANCH, LIST, READ, RESULT]
        );
        assert_eq!(
            Action::all_allowed(&offer.app),
            [
                Action::Start,
                Action::Write,
                Action::Open,
                Action::Branch,
                Action::List,
                Action::Read
            ]
        );
        let set = |on: Value| {
            let store = &offer.app.store;
            store
                .set_setting("global", "agents_may_start", &on)
                .unwrap();
        };
        set(json!(false));
        assert_eq!(
            names(offer.list()),
            [SEND, OPEN, BRANCH, LIST, READ, RESULT]
        );
        assert!(call().await.contains("switched this off"));
        set(json!("broken"));
        assert_eq!(
            names(offer.list()),
            [SEND, OPEN, BRANCH, LIST, READ, RESULT],
            "not to be read is not allowed"
        );
        assert!(call().await.contains("agents_may_start cannot be read"));
        assert_eq!(
            Action::all_allowed(&offer.app),
            [
                Action::Write,
                Action::Open,
                Action::Branch,
                Action::List,
                Action::Read
            ]
        );
    }

    #[tokio::test]
    async fn a_switch_takes_its_own_tool_away_and_refuses_the_call() {
        for (key, tool) in [
            ("agents_may_write", SEND),
            ("agents_may_open", OPEN),
            ("agents_may_branch", BRANCH),
            ("agents_may_list", LIST),
            ("agents_may_read", READ),
        ] {
            let (_dir, offer, calls) = chat();
            calls.begin(7, &setup());
            let all = offer.list().as_array().unwrap().len();
            (offer.app.store.set_setting("global", key, &json!(false))).unwrap();
            let tools = offer.list();
            assert!(
                !tools.to_string().contains(&format!("\"{tool}\"")),
                "{tools}"
            );
            assert_eq!(tools.as_array().unwrap().len(), all - 1);
            let input = json!({"to": 1, "text": "t", "chat": 1});
            calls.made("t1", tool, &input);
            let sent = offer.call(tool, &input).await;
            assert!(sent.unwrap_err().contains("switched this off"), "{tool}");
        }
    }

    #[test]
    fn every_tool_has_a_switch() {
        assert_eq!(Action::of(SPAWN).unwrap().switch(), "agents_may_start");
        assert!(is_switch("agents_may_start"));
        assert!(!is_switch("agents_may"));
    }
}
