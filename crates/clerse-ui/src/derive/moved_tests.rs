//! A chat that goes on with another account: the line that says so, and who its texts name.

use clerse_protocol::{Call, Replayed};
use serde_json::json;

use super::*;
use crate::state::tests::{heads_branch, model, node};

/// Chat 1 to 6, one account for each of its three turns, with the accounts of the fixtures (1:
/// Claude, 2: Claude 2, 4: Codex).
fn chat(accounts: [i64; 3]) -> Model {
    let mut m = model();
    m.on_response(
        &Call::AccountList {},
        Ok(json!(crate::fixtures::accounts())),
    );
    m.nodes = (1..=6)
        .map(|id| {
            let role = [Role::User, Role::Assistant][(id as usize + 1) % 2];
            let mut n = node(id, (id > 1).then(|| id - 1), role);
            n.account_id = accounts[(id as usize - 1) / 2];
            n.content.text = format!("text {id}");
            n.claude_session_id = (role == Role::Assistant).then(|| format!("s{id}"));
            n
        })
        .collect();
    m
}

fn window(m: &Model, id: WinId) -> Win {
    let d = derive(m, &UiState::default(), 0);
    d.scene.validate().unwrap();
    let mut windows = d.scene.windows.iter();
    windows.find(|w| w.id == id).unwrap().clone()
}

/// Of window `id`: each line, with how many messages and replies stand above it.
fn lines(m: &Model, id: WinId) -> Vec<(usize, String)> {
    let Body::Thread { items, .. } = &window(m, id).body else {
        panic!("a chat");
    };
    let mut above = 0;
    let mut out = vec![];
    for it in items {
        match it {
            Item::NowOn(words) => out.push((above, words.clone())),
            _ => above += 1,
        }
    }
    out
}

#[test]
fn a_change_of_account_draws_one_line() {
    let on = |above, name: &str| (above, format!("now on {name}"));
    assert_eq!(lines(&chat([1, 1, 1]), 1), []);
    assert_eq!(lines(&chat([2, 2, 2]), 1), [], "it began there");
    assert_eq!(lines(&chat([1, 2, 2]), 1), [on(2, "Claude 2")]);
    let back = [on(2, "Codex"), on(4, "Claude")];
    assert_eq!(lines(&chat([1, 4, 1]), 1), back);
    let mut m = chat([1, 1, 9]);
    assert_eq!(lines(&m, 1), [on(4, "another agent")]);
    // Another model of the same account is not another agent, and a draft runs on none yet.
    m.nodes[4].status = NodeStatus::Draft;
    m.nodes[2].content.model = Some("haiku".into());
    assert_eq!(lines(&m, 1), []);
}

#[test]
fn the_line_says_how_much_was_left_out() {
    let mut m = chat([1, 4, 4]);
    for (left_out, says) in [
        (0, "now on Codex"),
        (1, "now on Codex \u{b7} 1 older message left out"),
        (12, "now on Codex \u{b7} 12 older messages left out"),
    ] {
        m.nodes[3].content.replayed = Some(Replayed { left_out });
        assert_eq!(lines(&m, 1), [(2, says.to_string())]);
    }
}

/// The session was lost, and the same account goes on without the oldest messages.
#[test]
fn what_a_new_session_of_the_same_account_was_not_told_is_said_too() {
    let mut m = chat([1, 1, 1]);
    m.nodes[5].content.replayed = Some(Replayed { left_out: 0 });
    assert_eq!(lines(&m, 1), []);
    m.nodes[5].content.replayed = Some(Replayed { left_out: 12 });
    let says = "12 older messages left out".to_string();
    assert_eq!(lines(&m, 1), [(4, says)]);
}

/// The text box of a window that is not selected has its words from here (R10).
#[test]
fn a_box_names_what_its_thread_was_sent_with() {
    let boxed = |m: &Model, id| match window(m, id).body {
        Body::Thread {
            composer: Composer::Full { model, effort, .. },
            ..
        } => (model, effort),
        _ => panic!("a chat has its text box"),
    };
    let says = |model: &str, effort: &str| (model.to_string(), effort.to_string());
    let mut m = chat([1, 1, 1]);
    m.model_name = Some("haiku".into());
    assert_eq!(boxed(&m, 1), says("Haiku 5.5", ""), "nobody picked");
    m.nodes[2].content.model = Some("sonnet".into());
    m.nodes[2].content.effort = Some("low".into());
    assert_eq!(boxed(&m, 1), says("Sonnet 5.5", "Low"));
    // A branch goes on with what it was made from, until its own messages say otherwise.
    let mut head = heads_branch(node(7, Some(4), Role::User));
    head.content.text = "another way".into();
    m.nodes.push(head);
    assert_eq!(boxed(&m, 7), says("Sonnet 5.5", "Low"));
    m.nodes[6].content.model = Some("opus".into());
    assert_eq!(boxed(&m, 7), says("Opus 5.5", "Low"));
    assert_eq!(boxed(&m, 1), says("Sonnet 5.5", "Low"));
    // Another account knows nothing of that model.
    m.nodes[4].account_id = 4;
    m.nodes[5].account_id = 4;
    assert_eq!(boxed(&m, 1).1, "");
}

/// Its first message, sent late or asked again, went with what it was made from. That is no message
/// above it any more.
#[test]
fn a_branch_cut_loose_by_clear_says_what_was_left_out_at_its_first_message() {
    let mut m = chat([1, 1, 1]);
    m.nodes[0].content.detached_from = Some(99);
    assert_eq!(lines(&m, 1), []);
    m.nodes[1].content.replayed = Some(Replayed { left_out: 12 });
    let says = "12 older messages left out".to_string();
    assert_eq!(lines(&m, 1), [(0, says)]);
}

#[test]
fn no_line_after_a_clear() {
    let mut m = chat([1, 4, 4]);
    m.nodes[0].content.window_session_epoch = Some(1);
    for n in &mut m.nodes[2..] {
        n.content.session_epoch = 1;
    }
    assert_eq!(lines(&m, 1), []);
}

#[test]
fn a_branch_on_another_account_starts_with_it() {
    let mut m = chat([1, 1, 1]);
    let mut head = heads_branch(node(7, Some(2), Role::User));
    head.account_id = 4;
    head.content.text = "another way".into();
    m.nodes.push(head);
    assert_eq!(lines(&m, 7), [(0, "now on Codex".to_string())]);
    assert_eq!(lines(&m, 1), []);
}

#[test]
fn a_moved_chats_texts_name_the_agent_that_answers_next() {
    let texts = |m: &Model| {
        let w = window(m, 1);
        (w.mode.unwrap().1, w.about.unwrap().agent.to_string())
    };
    let mut m = chat([1, 1, 4]);
    assert_eq!(texts(&m), (Driver::Codex, "Codex".to_string()));
    // A description is asked of the last finished reply's session.
    m.nodes[5].status = NodeStatus::Error;
    assert_eq!(texts(&m), (Driver::Codex, "Claude".to_string()));
}

/// The line of a failed reply shows what its CLI said first; the tip has its last lines, where the
/// cause often is.
#[test]
fn the_last_words_of_a_cli_are_in_the_tip_of_the_failed_line() {
    let mut m = chat([1; 3]);
    let warnings: String = (0..40).map(|i| format!("warning {i}\n")).collect();
    m.nodes[5].status = NodeStatus::Error;
    m.nodes[5].content.end = Some(clerse_protocol::EndReason::Crashed);
    m.nodes[5].content.error = Some(format!(
        "ended. stderr: {warnings}\nError:\tno space left\n"
    ));
    let Body::Thread { items, .. } = &window(&m, 1).body else {
        panic!("a chat");
    };
    let (why, more) = (items.iter())
        .find_map(|it| match it {
            Item::Failed { why, more } => Some((why, more.as_deref().unwrap())),
            _ => None,
        })
        .unwrap();
    assert_eq!(why, "Claude exited early \u{b7} ended. stderr: warning 0");
    assert!(more.starts_with("warning 29\n") && more.ends_with("Error:    no space left"));
}

/// A reply that failed names the agent of its chat, and why, also when that starts with an empty line.
#[test]
fn a_failed_reply_says_whose_cli_failed() {
    use clerse_protocol::EndReason::{CliError, Crashed, SpawnFailed};
    let quota = "Individual quota reached. Resets in 80h";
    for (account, end, says) in [
        (
            1,
            SpawnFailed,
            format!("Could not start Claude \u{b7} {quota}"),
        ),
        (
            3,
            SpawnFailed,
            format!("Could not start Antigravity \u{b7} {quota}"),
        ),
        (4, Crashed, format!("Codex exited early \u{b7} {quota}")),
        // An hour of the reader's clock says more than agy's words, which are in the tip.
        (3, CliError, "Rate limited until Jan 4, 8:00".to_string()),
    ] {
        let mut m = chat([account; 3]);
        m.nodes[5].status = NodeStatus::Error;
        m.nodes[5].content.end = Some(end);
        m.nodes[5].content.error = Some(format!("\n{quota}\n"));
        let Body::Thread { items, .. } = &window(&m, 1).body else {
            panic!("a chat");
        };
        let more = (end == CliError).then(|| quota.to_string());
        let failed = |it: &Item| {
            *it == Item::Failed {
                why: says.clone(),
                more: more.clone(),
            }
        };
        assert!(items.iter().any(failed), "{says}: {items:?}");
    }
}
