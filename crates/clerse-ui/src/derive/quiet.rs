//! The quiet line of a running reply from which nothing has come for a while: a line that the CLI
//! lost leaves it running for ever, and only the user can stop it.

use clerse_protocol::{Agent, Shell, ShellStatus, Writer};
use clerse_theme::components::SideMark;

use super::*;
use crate::canvas::scene::Told;
use crate::state::Stoppable;

const QUIET_MINUTES: i64 = 5;

const COMMAND_MAX: usize = 40;

pub(super) fn line(model: &Model, n: &Node, clock: &Clock) -> Option<String> {
    if n.status != NodeStatus::Streaming {
        return None;
    }
    let minutes = clock.minutes_since(model.heard_at(n.id)?);
    if minutes < QUIET_MINUTES || (model.permissions.iter()).any(|r| model.stops(r, n)) {
        return None;
    }
    let mut running: Vec<&ToolCall> = vec![];
    for t in n.content.tools.iter().filter(|t| t.result.is_none()) {
        let asked = t.permission.as_ref().map(|p| p.outcome);
        if asked == Some(PermissionOutcome::Pending) {
            return None;
        }
        running.push(t);
    }
    let (what, have) = match running[..] {
        [] => {
            let agent = model.agent_of(n.id);
            return Some(format!("Nothing from {agent} for {minutes} min"));
        }
        [t] => (called(model, n, t), "has"),
        _ => (format!("{} tools", running.len()), "have"),
    };
    Some(format!(
        "{what} {have} run for {minutes} min without output"
    ))
}

const HELPER: &str = "Helper";
const NO_SIGN: &str = "\u{b7} no sign for 20 minutes";

pub(super) fn is_silent(model: &Model, a: &Agent) -> bool {
    is_helper(a) && a.quiet_since.is_some() && sides::agent_mark(model, a) == SideMark::Running
}

/// The helpers and commands a chat started that have given no sign for 20 minutes (ADR 0042).
pub(super) fn silent(
    model: &Model,
    first: Option<&Node>,
    helper_here: impl Fn(NodeId) -> bool,
) -> Vec<Item> {
    let Some(root) = first.and_then(|n| model.root_of(n.id)) else {
        return vec![];
    };
    let line = |what, lead, name| {
        let says = NO_SIGN;
        let told = Told { lead, name, says };
        Item::Silent { what, told }
    };
    let helpers = (model.agents_of(root).iter())
        .filter(|a| is_silent(model, a) && helper_here(a.parent_node_id))
        .map(|a| line(Stoppable::Agent(a.id), Some(HELPER), sides::name_of(a)));
    let is_silent = |s: &&Shell| s.status == ShellStatus::Running && s.quiet_since.is_some();
    let commands = (model.shells_of(root).iter())
        .filter(|s| is_silent(s) && helper_here(s.parent_node_id))
        .map(|s| line(Stoppable::Shell(s.id), None, command_line(s)));
    helpers.chain(commands).collect()
}

/// What the note says that started a reply. A command that ended has a line of its own.
pub(super) fn note(model: &Model, n: &Node) -> Option<Told> {
    let by = n.content.written_by?;
    if by.writer != Writer::Clerse || n.content.shell_id.is_some() {
        return None;
    }
    Some(
        about_helper(model, &n.content.text).unwrap_or_else(|| Told {
            lead: None,
            name: "A note from Clerse".into(),
            says: "",
        }),
    )
}

/// The daemon writes `Agent 7 ("Docs") is done. ...`; a long name is cut there.
fn about_helper(model: &Model, text: &str) -> Option<Told> {
    let (id, rest) = text.strip_prefix("Agent ")?.split_once(' ')?;
    let quoted = rest.strip_prefix("(\"").and_then(|r| r.split_once("\") "));
    let (name, how) = quoted.map_or((None, rest), |(name, how)| (Some(plain_line(name)), how));
    let says = match how {
        _ if how.starts_with("still runs") => "has given no sign",
        _ => ["is done", "has failed", "was stopped"]
            .into_iter()
            .find(|says| how.starts_with(says))?,
    };
    let known = model.agent(id.parse().ok()?).map(sides::name_of);
    Some(Told {
        lead: Some(HELPER),
        name: known.or(name).unwrap_or_else(|| format!("number {id}")),
        says,
    })
}

fn called(model: &Model, n: &Node, t: &ToolCall) -> String {
    if t.kind == ToolKind::Agent {
        let task = tool_rows::agent_task(t, model.agent_of_call(n.id, &t.id));
        return format!("Agent {task}").trim_end().into();
    }
    let (verb, target) = tool_rows::said(t);
    let target = tool_rows::in_folder(t, target, &RanIn::of(model, n));
    let words = match (verb.as_str(), target.trim()) {
        ("$", "") => "A command".to_string(),
        ("$", command) => command.to_string(),
        (verb, target) => format!("{verb} {target}").trim_end().to_string(),
    };
    let words = plain_line(&words);
    match words.char_indices().nth(COMMAND_MAX) {
        Some((i, _)) => format!("{}\u{2026}", words[..i].trim_end()),
        None => words,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::client::Incoming;
    use crate::state::tests::{node, project};
    use clerse_protocol::{AgentStatus, Call, Event, EventMsg};
    use serde_json::json;

    const MIN: i64 = 60_000;

    fn running() -> Model {
        let mut m = Model::new("/w");
        m.on_connected();
        m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
        let mut reply = node(2, Some(1), Role::Assistant);
        reply.status = NodeStatus::Streaming;
        let nodes = json!([node(1, None, Role::User), reply]);
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(nodes));
        m.hear_running(0);
        m
    }

    fn at(m: &Model, now_ms: i64) -> Option<String> {
        let n = m.nodes.iter().find(|n| n.id == 2).unwrap();
        line(m, n, &Clock::at(now_ms))
    }

    fn comes(m: &mut Model, now_ms: i64, msg: impl Into<EventMsg>) {
        let msg = msg.into();
        m.hear(&msg, now_ms);
        m.apply(msg.event);
    }

    fn agent_says(agent: i64, own: i64) -> EventMsg {
        EventMsg {
            from_agent: Some(agent),
            event: Event::AssistantDelta {
                node_id: own,
                text: "a".into(),
                offset: None,
            },
        }
    }

    fn tool(id: &str, name: &str, input: Value) -> Event {
        Event::ToolUse {
            node_id: 2,
            id: id.into(),
            name: name.into(),
            kind: crate::fixtures::kind_of(name),
            input,
            started_at: None,
            text_offset: None,
        }
    }

    #[test]
    fn a_silent_reply_says_so_after_five_minutes_until_the_next_event() {
        let mut m = running();
        assert_eq!(at(&m, 5 * MIN - 1), None);
        let said = |n: i64| Some(format!("Nothing from Claude for {n} min"));
        assert_eq!(at(&m, 5 * MIN), said(5));
        assert_eq!(at(&m, 7 * MIN + 1), said(7));
        let text = "a".to_string();
        comes(
            &mut m,
            8 * MIN,
            Event::AssistantDelta {
                node_id: 2,
                text,
                offset: None,
            },
        );
        assert_eq!(at(&m, 9 * MIN), None, "it goes with the next event");
        assert_eq!(at(&m, 13 * MIN), said(5));
        m.on_disconnected("gone");
        assert_eq!(at(&m, 60 * MIN), None);
        m.on_connected();
        m.hear_running(60 * MIN);
        assert_eq!(at(&m, 64 * MIN), None);
        let mut done = m.nodes[1].clone();
        done.status = NodeStatus::Done;
        comes(&mut m, 65 * MIN, Event::NodeUpdated { node: done });
        assert_eq!(at(&m, 90 * MIN), None, "through");
        assert_eq!(m.heard_at(2), None);
    }

    #[test]
    fn a_running_tool_is_named_and_an_agents_work_is_heard() {
        let mut m = running();
        let long = "x".repeat(60);
        for (name, input, said) in [
            ("Bash", json!({"command": "npm test\nls"}), "npm test"),
            (
                "Bash",
                json!({ "command": long }),
                &*format!("{}\u{2026}", &long[..40]),
            ),
            ("Read", json!({"file_path": "a.rs"}), "Read a.rs"),
            (
                "Agent",
                json!({"description": "Look around"}),
                "Agent Look around",
            ),
        ] {
            m.nodes[1].content.tools.clear();
            comes(&mut m, 0, tool("t", name, input));
            let text = format!("{said} has run for 6 min without output");
            assert_eq!(at(&m, 6 * MIN), Some(text));
        }
        let agent = clerse_protocol::Agent {
            chat_id: 1,
            parent_node_id: 2,
            tool_call_id: "t".into(),
            ..crate::chat::agents::tests::agent("a", AgentStatus::Running, 0)
        };
        let works = agent.id;
        comes(&mut m, 6 * MIN, Event::AgentUpdated { agent });
        assert_eq!(at(&m, 7 * MIN), None);
        comes(&mut m, 9 * MIN, agent_says(works, 90));
        assert_eq!(at(&m, 13 * MIN), None);
        comes(
            &mut m,
            14 * MIN,
            tool("u", "Read", json!({"file_path": "a.rs"})),
        );
        let two = "2 tools have run for 5 min without output";
        assert_eq!(at(&m, 19 * MIN).as_deref(), Some(two));
    }

    #[test]
    fn a_silent_tool_names_its_file_by_the_messages_repos() {
        let mut m = running();
        m.nodes[0].content.repos = Some(vec!["/w/app".into(), "/w/api".into()]);
        let read = json!({"file_path": "/w/api/a.rs"});
        comes(&mut m, 0, tool("t", "Read", read));
        let says = "Read api/a.rs has run for 5 min without output";
        assert_eq!(at(&m, 5 * MIN).as_deref(), Some(says));
    }

    fn two_chats() -> Model {
        let mut m = Model::new("/w");
        m.on_connected();
        m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
        let streaming = |id, parent| {
            let mut n = node(id, Some(parent), Role::Assistant);
            n.status = NodeStatus::Streaming;
            n
        };
        let (first, second) = (node(1, None, Role::User), node(5, None, Role::User));
        let nodes = json!([first, streaming(2, 1), second, streaming(6, 5)]);
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(nodes));
        m.hear_running(0);
        m
    }

    fn agent_of(id: &str, chat_id: i64, reply: i64, own: i64) -> clerse_protocol::Agent {
        clerse_protocol::Agent {
            chat_id,
            parent_node_id: reply,
            reply_node_id: Some(own),
            ..crate::chat::agents::tests::agent(id, AgentStatus::Running, 0)
        }
    }

    #[test]
    fn of_two_chats_that_wait_for_agents_only_the_silent_one_says_so() {
        let (works, silent) = (agent_of("a", 1, 2, 60), agent_of("b", 5, 6, 70));
        let inner = clerse_protocol::Agent {
            parent_agent_id: Some(works.id),
            ..agent_of("c", 1, 60, 80)
        };
        let words = json!({"event": "assistant_delta", "node_id": 60, "text": "a",
            "from_agent": works.id});
        let command = json!({"event": "shell_updated", "from_agent": works.id, "shell": {
            "id": 1, "project_id": 1, "chat_id": 1, "parent_node_id": 60, "tool_call_id": "t",
            "command": "ls", "status": "done", "started_at": 0}});
        let of_its_agent = json!({"event": "agent_updated", "agent": inner});
        for event in [words, command, of_its_agent] {
            let mut l = crate::chat::live::Live::new("/w");
            l.model = two_chats();
            let agent = silent.clone();
            comes(&mut l.model, 0, Event::AgentUpdated { agent });
            let msg = Incoming::msg(serde_json::from_value(event.clone()).unwrap());
            l.on_incoming_at(msg, 4 * MIN);
            let list = Call::AgentList { node_id: 1 };
            l.model.on_response(&list, Ok(json!([works, inner])));
            let says = |id| {
                let n = l.model.nodes.iter().find(|n| n.id == id).unwrap();
                line(&l.model, n, &Clock::at(5 * MIN))
            };
            let silence = Some("Nothing from Claude for 5 min".to_string());
            assert_eq!([says(2), says(6)], [None, silence], "{event}");
        }
    }

    #[test]
    fn an_agents_own_words_are_heard_by_its_chat_only() {
        let mut m = two_chats();
        let (works, silent) = (agent_of("a", 1, 2, 60), agent_of("b", 5, 6, 70));
        let words = agent_says(works.id, 60);
        for agent in [works, silent] {
            comes(&mut m, 0, Event::AgentUpdated { agent });
        }
        assert_eq!(m.touches(&words), Some(vec![1, 2]));
        comes(&mut m, 4 * MIN, words);
        assert_eq!((m.heard_at(2), m.heard_at(6)), (Some(4 * MIN), Some(0)));
    }

    #[test]
    fn an_agent_that_moves_to_another_reply_is_heard_there_only() {
        let mut m = two_chats();
        let before = agent_of("a", 5, 6, 60);
        let after = clerse_protocol::Agent {
            chat_id: 1,
            parent_node_id: 2,
            ..before.clone()
        };
        comes(&mut m, MIN, Event::AgentUpdated { agent: before });
        assert_eq!((m.heard_at(2), m.heard_at(6)), (Some(0), Some(MIN)));
        comes(&mut m, 4 * MIN, Event::AgentUpdated { agent: after });
        assert_eq!((m.heard_at(2), m.heard_at(6)), (Some(4 * MIN), Some(MIN)));
    }

    #[test]
    fn an_agents_own_reply_is_silent_on_its_own() {
        let mut m = running();
        let agent = |id: &str, node, above: Option<i64>| clerse_protocol::Agent {
            chat_id: 1,
            parent_node_id: node,
            parent_agent_id: above,
            ..crate::chat::agents::tests::agent(id, AgentStatus::Running, 0)
        };
        let outer = agent("a", 2, None);
        let (a, under) = (outer.id, agent("b", 51, Some(outer.id)));
        let other = agent("c", 2, None);
        for agent in [&outer, &under, &other] {
            let agent = agent.clone();
            comes(&mut m, 0, Event::AgentUpdated { agent });
        }
        let mut own = node(51, None, Role::Assistant);
        own.content.agent_id = Some(a);
        own.status = NodeStatus::Streaming;
        let ask = m.agent_chat_open(a).unwrap();
        m.on_response(&ask, Ok(json!([own])));
        m.hear_running(0);
        let at = |m: &Model, now_ms| line(m, &m.agent_chat(a)[0], &Clock::at(now_ms));
        let said = Some("Nothing from Claude for 5 min".to_string());
        assert_eq!(at(&m, 5 * MIN), said);
        let text = "a".to_string();
        comes(
            &mut m,
            4 * MIN,
            Event::AssistantDelta {
                node_id: 2,
                text,
                offset: None,
            },
        );
        comes(&mut m, 4 * MIN, Event::AgentUpdated { agent: other });
        assert_eq!(at(&m, 5 * MIN), said);
        comes(&mut m, 5 * MIN, agent_says(a, 51));
        assert_eq!(at(&m, 9 * MIN), None);
        for (from, agent) in [(9, outer), (14, under.clone())] {
            comes(&mut m, from * MIN, Event::AgentUpdated { agent });
            assert_eq!(at(&m, (from + 4) * MIN), None);
            assert_eq!(at(&m, (from + 5) * MIN), said);
        }
        let mut req = crate::state::tests::permission("r1", "Bash", json!({}));
        req.agent_id = Some(under.id);
        comes(&mut m, 19 * MIN, Event::ControlRequest(req));
        assert_eq!(at(&m, 60 * MIN), None);
        assert_eq!(line(&m, &m.nodes[1].clone(), &Clock::at(60 * MIN)), None);
        m.agent_chats_keep(&[]);
        assert_eq!(m.heard_at(51), None);
    }

    #[test]
    fn a_reply_that_waits_for_the_user_is_not_silent() {
        let mut m = running();
        comes(&mut m, 0, tool("t", "Bash", json!({"command": "ls"})));
        let mut req = crate::state::tests::permission("r1", "Bash", json!({}));
        req.node_id = 2;
        comes(&mut m, 0, Event::ControlRequest(req));
        assert_eq!(at(&m, 30 * MIN), None);
        let answered = Event::PermissionResolved {
            request_id: "r1".into(),
            node_id: None,
            agent_id: None,
            allowed: true,
            reason: String::new(),
            outcome: Some(PermissionOutcome::Allowed),
            resolved_at: Some(30 * MIN),
            message: None,
            tool_use_id: Some("t".into()),
        };
        comes(&mut m, 30 * MIN, answered);
        assert_eq!(at(&m, 34 * MIN), None, "it runs since the answer");
        let said = "ls has run for 5 min without output";
        assert_eq!(at(&m, 35 * MIN).as_deref(), Some(said));
    }
}
