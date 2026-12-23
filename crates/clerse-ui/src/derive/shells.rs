//! What a background shell says of itself, the same wherever it shows: on the line of the command
//! that started it, in the list and window of its chat (`derive::sides`), in the Hub, and on the
//! quiet line its chat gets when it ended by itself, or runs with rights that the chat gave up.

use clerse_protocol::{AgentStatus, PermissionMode, Shell, ShellStatus};
use clerse_theme::components::SideMark;

use super::*;
use crate::canvas::scene::{ToolRow, ToolState};
use crate::state::side_windows::SideKind;

/// Its command as one line.
pub fn command_line(s: &Shell) -> String {
    let first = |t: &str| {
        plain_line(
            t.lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim(),
        )
    };
    match first(&s.command) {
        c if c.is_empty() => "Command".into(),
        c => c,
    }
}

/// The command as a tab says it: "npm run dev" is "dev".
pub(super) fn tab_name(command: &str) -> String {
    let short = (command.strip_prefix("npm run ")).or(command.strip_prefix("npx "));
    short.filter(|s| !s.is_empty()).unwrap_or(command).into()
}

/// "running", "finished, exit 0", "failed, exit 1", "stopped".
pub(crate) fn shell_word(s: &Shell) -> String {
    let word = match s.status {
        ShellStatus::Running => "running",
        ShellStatus::Done => "finished",
        ShellStatus::Failed => "failed",
        ShellStatus::Stopped => "stopped",
        ShellStatus::Unknown => "ended",
    };
    match s.exit_code {
        Some(code) => format!("{word}, exit {code}"),
        None => word.into(),
    }
}

/// `secs` as "5s", "2m 3s", "1h 2m".
pub(crate) fn run_time(secs: i64) -> String {
    let secs = secs.max(0);
    match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

/// How long it ran; `None` while it runs.
pub(crate) fn shell_ran(s: &Shell) -> Option<String> {
    let end = match (s.ended_at, s.status) {
        (Some(end), _) => end,
        (None, ShellStatus::Running) => return None,
        (None, _) => s.started_at,
    };
    Some(run_time((end - s.started_at) / 1000))
}

pub(super) fn shell_mark(s: &Shell) -> SideMark {
    match s.status {
        ShellStatus::Running => SideMark::Running,
        ShellStatus::Done => SideMark::Done,
        ShellStatus::Failed => SideMark::Failed,
        ShellStatus::Stopped | ShellStatus::Unknown => SideMark::Stopped,
    }
}

/// What the line of a call says whose command or agent goes on without it.
pub(super) const IN_BACKGROUND: &str = "running in background";

/// The line of the command that started `s`. The CLI has its answer at once ("runs in the
/// background"), so by itself the line would say it is done.
pub(super) fn show_on(row: &mut ToolRow, s: &Shell) {
    row.background = Some(SideKind::Shells);
    row.time = None;
    row.state = match s.status {
        ShellStatus::Running => ToolState::Running,
        ShellStatus::Done => ToolState::Done,
        ShellStatus::Failed => ToolState::Failed,
        ShellStatus::Stopped | ShellStatus::Unknown => ToolState::Stopped,
    };
    row.stat = Some(match (s.status, s.exit_code) {
        (ShellStatus::Running, _) => IN_BACKGROUND.into(),
        (_, Some(code)) => {
            row.time = shell_ran(s);
            format!("exit {code} \u{b7}")
        }
        _ => shell_word(s),
    });
}

/// The quiet lines of the shells that `nodes` started: each with the index of the reply it stands
/// under, the last one there was when the shell ended. Only of one that ended by itself, and that
/// nobody told the CLI of but the user from here. None under a reply that is still being written.
pub(super) fn news(model: &Model, nodes: &[&Node]) -> Vec<(usize, Item)> {
    let Some(root) = nodes.first().and_then(|n| model.root_of(n.id)) else {
        return vec![];
    };
    let of = model.shells_of(root).iter();
    let ended = of.filter(|s| matches!(s.status, ShellStatus::Done | ShellStatus::Failed));
    ended
        .filter_map(|s| {
            let told = model.shell_told_by_user(s);
            let from = nodes.iter().position(|n| n.id == s.parent_node_id)?;
            if s.told && !told {
                return None;
            }
            let end = s.ended_at.unwrap_or(s.started_at);
            let later = |n: &&Node| n.role == Role::Assistant && n.created_at <= end;
            let at = (nodes[from..].iter().rposition(later)).map_or(from, |k| from + k);
            // It is told to whoever answers next, or was to who answered then.
            let teller = nodes.iter().rfind(|n| n.content.shell_id == Some(s.id));
            let last = || nodes.iter().rfind(|n| n.role == Role::Assistant);
            let hears = teller.or_else(last).map_or(s.parent_node_id, |n| n.id);
            (nodes[at].status != NodeStatus::Streaming).then(|| {
                let it = Item::ShellEnded {
                    shell: s.id,
                    text: format!("{} {}", command_line(s), shell_word(s)),
                    told,
                    agent: model.agent_of(hears).to_owned(),
                };
                (at, it)
            })
        })
        .collect()
}

/// The quiet lines of the commands of Codex that a turn in Bypass left running in a chat that is in
/// Bypass no more: each keeps the rights it was started with (ADR 0029). `chain`: all nodes of the
/// chat, those before a `/clear` too; `shown`: what is on screen. They stand under the newest reply
/// that is written, all at its index. A command of Claude's needs no line, only its agents do
/// ([`agents_old_rights`]).
pub(super) fn old_rights(
    model: &Model,
    head: NodeId,
    chain: &[&Node],
    shown: &[&Node],
) -> Vec<(usize, Item)> {
    let Some((root, at)) = gave_bypass_up(model, head, shown) else {
        return vec![];
    };
    (model.shells_of(root).iter())
        .filter(|s| s.status == ShellStatus::Running)
        .filter(|s| began_in_bypass(model, Driver::Codex, s.parent_node_id, chain))
        .map(|s| {
            let text = format!("{} still runs with the rights of Bypass", command_line(s));
            (at, Item::ShellRights { shell: s.id, text })
        })
        .collect()
}

/// The chat of the window `head` if that is in Bypass no more, and the index of the newest reply shown
/// that is written.
fn gave_bypass_up(model: &Model, head: NodeId, shown: &[&Node]) -> Option<(NodeId, usize)> {
    let given_up = (model.known_mode(head)).is_some_and(|m| m != PermissionMode::Bypass);
    let root = model.root_of(head).filter(|_| given_up)?;
    let written = |n: &&Node| n.role == Role::Assistant && n.status != NodeStatus::Streaming;
    Some((root, shown.iter().rposition(written)?))
}

/// `reply` is one of `cli` in this window, to a message that was sent in Bypass.
fn began_in_bypass(model: &Model, cli: Driver, reply: NodeId, chain: &[&Node]) -> bool {
    let find = |id: NodeId| chain.iter().find(|n| n.id == id);
    let asked = find(reply).and_then(|reply| find(reply.parent_id?));
    asked.is_some_and(|n| n.content.permission_mode == Some(PermissionMode::Bypass))
        && model.driver_of(reply) == cli
}

/// The same for the agents of Claude that work on in a process which was started in Bypass (ADR 0023). A
/// Stop ends all agents of the chat, so there is one, under the last line; none while a reply runs, which
/// it would end instead. Those that the daemon runs have a mode of their own.
pub(super) fn agents_old_rights(
    model: &Model,
    head: NodeId,
    chain: &[&Node],
    shown: &[&Node],
) -> Vec<(usize, Item)> {
    let Some((root, at)) = gave_bypass_up(model, head, shown) else {
        return vec![];
    };
    let mut lines: Vec<_> = (model.agents_of(root).iter())
        .filter(|a| a.status == AgentStatus::Running && a.account_id.is_none())
        .filter(|a| began_in_bypass(model, Driver::Claude, a.parent_node_id, chain))
        .map(|a| {
            let name = match plain_line(&a.description) {
                n if n.is_empty() => "An agent".to_owned(),
                n => format!("Agent \u{201c}{n}\u{201d}"),
            };
            let text = format!("{name} still works with the rights of Bypass");
            (at, Item::AgentRights { text, stop: None })
        })
        .collect();
    let tip = chain.last().filter(|n| n.status != NodeStatus::Streaming);
    if let (Some((_, Item::AgentRights { stop, .. })), Some(tip)) = (lines.last_mut(), tip) {
        *stop = Some((tip.id, windows::agents_a_stop_ends(model, chain)));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::shells::tests::shell;
    use clerse_protocol::Call;
    use serde_json::json;

    #[test]
    fn words_and_times() {
        let word = |st| shell_word(&shell(1, st));
        assert_eq!(word(ShellStatus::Running), "running");
        assert_eq!(word(ShellStatus::Done), "finished, exit 0");
        assert_eq!(word(ShellStatus::Failed), "failed, exit 1");
        assert_eq!(word(ShellStatus::Stopped), "stopped");
        assert_eq!(run_time(5), "5s");
        assert_eq!(run_time(123), "2m 3s");
        assert_eq!(run_time(3_725), "1h 2m");
        assert_eq!(shell_ran(&shell(1, ShellStatus::Running)), None);
        assert_eq!(shell_ran(&shell(1, ShellStatus::Done)), Some("5s".into()));
        assert_eq!(tab_name("npm run dev"), "dev");
        assert_eq!(tab_name("npx vitest --watch"), "vitest --watch");
        assert_eq!(tab_name("cargo test"), "cargo test");
    }

    fn node(id: NodeId, role: Role, created_at: i64) -> Node {
        Node {
            created_at,
            ..crate::state::tests::node(id, (id > 1).then(|| id - 1), role)
        }
    }

    /// A chat of two turns: reply 2 started what runs, reply 4 came at 5 s.
    fn chat(shells: Vec<Shell>) -> Model {
        let mut m = crate::state::tests::model();
        m.nodes = vec![
            node(1, Role::User, 0),
            node(2, Role::Assistant, 0),
            node(3, Role::User, 5_000),
            node(4, Role::Assistant, 5_000),
        ];
        for shell in shells {
            m.apply(clerse_protocol::Event::ShellUpdated { shell });
        }
        m
    }

    fn lines(m: &Model) -> Vec<(usize, String, bool)> {
        let nodes: Vec<&Node> = m.nodes.iter().collect();
        (news(m, &nodes).into_iter())
            .map(|(i, it)| match it {
                Item::ShellEnded { text, told, .. } => (i, text, told),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn what_bypass_left_running_is_named_once_the_chat_is_in_auto() {
        let mut m = chat(vec![
            shell(5, ShellStatus::Running),
            shell(6, ShellStatus::Stopped),
        ]);
        let accounts = json!(crate::fixtures::accounts());
        m.on_response(&Call::AccountList {}, Ok(accounts));
        for n in &mut m.nodes {
            n.account_id = 4;
        }
        m.nodes[0].content.permission_mode = Some(PermissionMode::Bypass);
        let lines = |m: &Model, cleared: usize| {
            let nodes: Vec<&Node> = m.nodes.iter().collect();
            old_rights(m, 1, &nodes, &nodes[cleared..])
        };
        let set = |m: &mut Model, mode| {
            m.apply(clerse_protocol::Event::ChatModeUpdated {
                node_id: 1,
                mode,
                bypass_cli: None,
            })
        };
        assert_eq!(lines(&m, 0), [], "nobody knows the mode yet");
        set(&mut m, PermissionMode::Bypass);
        assert_eq!(lines(&m, 0), []);
        set(&mut m, PermissionMode::Auto);
        let line = |at: usize| {
            let text = "npm run s5 still runs with the rights of Bypass".to_owned();
            (at, Item::ShellRights { shell: 5, text })
        };
        assert_eq!(lines(&m, 0), [line(3)]);
        assert_eq!(lines(&m, 2), [line(1)], "started before a /clear");
        m.nodes[3].status = NodeStatus::Streaming;
        assert_eq!(lines(&m, 0), [line(1)]);
        // One that a turn in Auto started, and one of Claude's.
        m.nodes[0].content.permission_mode = Some(PermissionMode::Auto);
        assert_eq!(lines(&m, 0), []);
        m.nodes[0].content.permission_mode = Some(PermissionMode::Bypass);
        m.nodes[1].account_id = 1;
        assert_eq!(lines(&m, 0), []);
    }

    #[test]
    fn a_shells_end_is_told_to_the_agent_that_answers_next() {
        let mut m = chat(vec![shell(3, ShellStatus::Done)]);
        let accounts = json!(crate::fixtures::accounts());
        m.on_response(&Call::AccountList {}, Ok(accounts));
        let hears = |m: &Model| {
            let nodes: Vec<&Node> = m.nodes.iter().collect();
            match news(m, &nodes).remove(0).1 {
                Item::ShellEnded { agent, .. } => agent,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(hears(&m), "Claude");
        for n in &mut m.nodes[2..] {
            n.account_id = 4;
        }
        assert_eq!(hears(&m), "Codex");
        // Told to Claude, and Codex went on after that.
        m.nodes[2].account_id = 1;
        m.nodes[2].content.shell_id = Some(3);
        assert_eq!(hears(&m), "Claude");
    }

    #[test]
    fn the_quiet_row_needs_a_shell_that_ended_itself_untold() {
        use ShellStatus::*;
        let all = [Running, Stopped, Done, Failed];
        let list = (all.into_iter().zip(1..)).map(|(st, id)| shell(id, st));
        let mut m = chat(list.collect());
        assert_eq!(
            lines(&m),
            [
                (3, "npm run s3 finished, exit 0".into(), false),
                (3, "npm run s4 failed, exit 1".into(), false),
            ],
            "under the reply that was the last one then"
        );
        // Claude heard of one by itself; the user had the other told.
        let told = |id, st| Shell {
            told: true,
            ..shell(id, st)
        };
        m.tell_shell(4);
        for shell in [told(3, Done), told(4, Failed)] {
            m.apply(clerse_protocol::Event::ShellUpdated { shell });
        }
        assert_eq!(lines(&m), [(3, "npm run s4 failed, exit 1".into(), true)]);
        // It waits for the end of the reply; one that ended before that reply stays where it was.
        let early = Shell {
            ended_at: Some(4_000),
            ..shell(6, Done)
        };
        let mut m = chat(vec![shell(5, Done), early]);
        m.nodes[3].status = NodeStatus::Streaming;
        assert_eq!(
            lines(&m),
            [(1, "npm run s6 finished, exit 0".into(), false)]
        );
    }
}
