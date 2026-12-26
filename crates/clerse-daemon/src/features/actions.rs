use crate::App;
use crate::errors::internal;
use crate::features::agent_tools::{BRANCH, OPEN, RESULT, SEND, SPAWN};
use clerse_protocol::RpcError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Start,
    Write,
    Open,
    Branch,
}

const SWITCHES: [(&str, Action); 4] = [
    ("agents_may_start", Action::Start),
    ("agents_may_write", Action::Write),
    ("agents_may_open", Action::Open),
    ("agents_may_branch", Action::Branch),
];
const TOOLS: [(&str, Action); 5] = [
    (SPAWN, Action::Start),
    (RESULT, Action::Start),
    (SEND, Action::Write),
    (OPEN, Action::Open),
    (BRANCH, Action::Branch),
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
        }
    }

    fn switch(self) -> &'static str {
        let of = |(key, action): &(&'static str, Action)| (*action == self).then_some(*key);
        SWITCHES.iter().find_map(of).expect("a switch per action")
    }

    pub(crate) fn all_allowed(app: &App) -> Result<Vec<Action>, RpcError> {
        let mut allowed = vec![];
        for (_, action) in SWITCHES {
            if action.is_allowed(app)? {
                allowed.push(action);
            }
        }
        Ok(allowed)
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
    SWITCHES.iter().any(|(switch, _)| *switch == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use crate::features::agent_tools::{Caller, Offer, Tools, answer};
    use crate::features::spawned::Calls;
    use serde_json::{Value, json};
    use std::sync::Arc;

    fn chat() -> (tempfile::TempDir, Offer) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let app = App::for_test(store);
        let caller = Arc::new(Caller::Chat(Arc::<Calls>::default()));
        (dir, Offer { app, caller })
    }

    #[tokio::test]
    async fn an_agent_finds_no_approval_mode_or_setting_to_ask_for() {
        let (_dir, offer) = chat();
        let mut methods = vec![
            "permission.respond",
            "permission_respond",
            "chat.set_mode",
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
    async fn with_starting_switched_off_only_the_results_are_left() {
        let (_dir, offer) = chat();
        let names = |tools: Value| -> Vec<Value> {
            let tools = tools.as_array().unwrap().iter();
            tools.map(|tool| tool["name"].clone()).collect()
        };
        let call = async || offer.call(SPAWN, &json!({"name": "n", "task": "t"})).await;
        assert_eq!(names(offer.list()), [SPAWN, RESULT, SEND, OPEN, BRANCH]);
        let set = |on: Value| {
            let store = &offer.app.store;
            store
                .set_setting("global", "agents_may_start", &on)
                .unwrap();
        };
        set(json!(false));
        assert_eq!(names(offer.list()), [RESULT, SEND, OPEN, BRANCH]);
        assert!(call().await.unwrap_err().contains("switched this off"));
        set(json!("broken"));
        assert_eq!(
            names(offer.list()),
            [RESULT, SEND, OPEN, BRANCH],
            "not to be read is not allowed"
        );
        assert!(call().await.is_err());
    }

    #[tokio::test]
    async fn a_switch_takes_its_own_tool_away_and_refuses_the_call() {
        for (key, tool) in [
            ("agents_may_write", SEND),
            ("agents_may_open", OPEN),
            ("agents_may_branch", BRANCH),
        ] {
            let (_dir, offer) = chat();
            let all = offer.list().as_array().unwrap().len();
            (offer.app.store.set_setting("global", key, &json!(false))).unwrap();
            let tools = offer.list();
            assert!(
                !tools.to_string().contains(&format!("\"{tool}\"")),
                "{tools}"
            );
            assert_eq!(tools.as_array().unwrap().len(), all - 1);
            let sent = offer.call(tool, &json!({"to": 1, "text": "t"})).await;
            assert!(sent.unwrap_err().contains("switched this off"), "{tool}");
        }
    }

    #[test]
    fn every_tool_has_a_switch() {
        for (tool, action) in TOOLS {
            assert_eq!(Action::of(tool), Some(action));
            assert!(is_switch(action.switch()));
        }
    }
}
