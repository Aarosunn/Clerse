use crate::App;
use crate::errors::internal;
use crate::features::agent_tools::{RESULT, SPAWN};
use clerse_protocol::RpcError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Start,
}

const TOOLS: [(&str, Action); 2] = [(SPAWN, Action::Start), (RESULT, Action::Start)];

impl Action {
    pub(crate) fn of(tool: &str) -> Option<Action> {
        let of = |(name, action): &(&str, Action)| (*name == tool).then_some(*action);
        TOOLS.iter().find_map(of)
    }

    fn switch(self) -> &'static str {
        match self {
            Action::Start => "agents_may_start",
        }
    }

    pub(crate) fn all_allowed(app: &App) -> Result<Vec<Action>, RpcError> {
        let mut allowed = vec![];
        for (_, action) in TOOLS {
            if !allowed.contains(&action) && action.is_allowed(app)? {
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
    TOOLS.iter().any(|(_, action)| action.switch() == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use crate::features::agent_tools::{Caller, Offer, Tools, answer};
    use crate::features::spawned::{Calls, tests::setup};
    use serde_json::{Value, json};
    use std::sync::Arc;

    fn chat() -> (tempfile::TempDir, Offer, Arc<Calls>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let app = App::for_test(store);
        let calls = Arc::<Calls>::default();
        let caller = Arc::new(Caller::Chat(calls.clone()));
        (dir, Offer { app, caller }, calls)
    }

    #[tokio::test]
    async fn an_agent_finds_no_approval_mode_or_setting_to_ask_for() {
        let (_dir, offer, _) = chat();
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
        let (_dir, offer, calls) = chat();
        calls.begin(7, &setup());
        let names = |tools: Value| -> Vec<Value> {
            let tools = tools.as_array().unwrap().iter();
            tools.map(|tool| tool["name"].clone()).collect()
        };
        let call = async || {
            let input = json!({"name": "n", "task": "t"});
            calls.made("t1", &input);
            offer.call(SPAWN, &input).await.unwrap_err()
        };
        assert_eq!(names(offer.list()), [SPAWN, RESULT]);
        let set = |on: Value| {
            let store = &offer.app.store;
            store
                .set_setting("global", "agents_may_start", &on)
                .unwrap();
        };
        set(json!(false));
        assert_eq!(names(offer.list()), [RESULT]);
        assert!(call().await.contains("switched this off"));
        set(json!("broken"));
        assert_eq!(
            names(offer.list()),
            [RESULT],
            "not to be read is not allowed"
        );
        assert!(call().await.contains("agents_may_start cannot be read"));
    }

    #[test]
    fn every_tool_has_a_switch() {
        for (tool, key) in [(SPAWN, "agents_may_start"), (RESULT, "agents_may_start")] {
            assert_eq!(Action::of(tool).unwrap().switch(), key);
            assert!(is_switch(key));
        }
        assert!(!is_switch("agents_may"));
    }
}
