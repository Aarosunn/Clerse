//! A chat that its CLI summarised: the line that says so, the tab's word, the meter.

use clerse_protocol::{Call, Compaction, ContextCategory, ContextUsage, ToolCall};
use serde_json::json;

use super::*;
use crate::state::tests::{model, node};

/// Chat 1 with one reply, 2, of account 1.
fn chat(status: NodeStatus, text: &str, compactions: Vec<Compaction>) -> Model {
    let mut m = model();
    m.on_response(
        &Call::AccountList {},
        Ok(json!(crate::fixtures::accounts())),
    );
    let mut reply = node(2, Some(1), Role::Assistant);
    reply.status = status;
    reply.content.text = text.into();
    reply.content.compactions = compactions;
    let mut asked = node(1, None, Role::User);
    asked.content.text = "asked".into();
    m.nodes = vec![asked, reply];
    m
}

fn window(m: &Model) -> Win {
    let d = derive(m, &UiState::default(), 0);
    d.scene.validate().unwrap();
    let mut windows = d.scene.windows.iter();
    windows.find(|w| w.id == 1).unwrap().clone()
}

/// What stands under the user's message: the lines, "text" and "tool".
fn reply(m: &Model) -> Vec<String> {
    let Body::Thread { items, .. } = &window(m).body else {
        panic!("a chat");
    };
    (items.iter().skip(1))
        .map(|it| match it {
            Item::Compacted(words) => words.clone(),
            Item::Assistant { .. } => "text".into(),
            _ => "tool".into(),
        })
        .collect()
}

fn meter(m: &Model) -> String {
    match window(m).body {
        Body::Thread {
            composer: Composer::Full { context_tokens, .. },
            ..
        } => context_tokens,
        _ => panic!("a chat has its text box"),
    }
}

fn done(tools_before: u32, text_offset: u32) -> Compaction {
    Compaction {
        text_offset,
        tools_before,
        started_at: 1,
        finished_at: Some(2),
        before_tokens: Some(98_000),
        after_tokens: Some(12_000),
        ..Default::default()
    }
}

const LINE: &str = "Claude summarised the chat so far, 98k to 12k tokens";

#[test]
fn a_compact_is_one_line_and_no_empty_reply() {
    assert_eq!(reply(&chat(NodeStatus::Done, "", vec![done(0, 0)])), [LINE]);
    let mut bare = done(0, 0);
    bare.before_tokens = None;
    let words = "Claude summarised the chat so far";
    assert_eq!(reply(&chat(NodeStatus::Done, "", vec![bare])), [words]);
}

#[test]
fn it_says_that_it_runs_and_only_while_it_does() {
    let mut runs = done(0, 0);
    (runs.finished_at, runs.before_tokens, runs.after_tokens) = (None, None, None);
    let m = chat(NodeStatus::Streaming, "", vec![runs.clone()]);
    assert_eq!(reply(&m)[0], "compacting\u{2026}");
    assert_eq!(window(&m).status, TabStatus::Compacting);
    // A CLI that does not say how it ended goes on all the same.
    let on = chat(NodeStatus::Streaming, "Hi.", vec![runs.clone()]);
    assert_eq!(reply(&on), ["text"]);
    assert_eq!(window(&on).status, TabStatus::Writing);
    // The turn was stopped meanwhile, or it did not work: nothing happened to the chat.
    let cut = chat(NodeStatus::Done, "Hi.", vec![runs.clone()]);
    assert_eq!(reply(&cut), ["text"]);
    runs.finished_at = Some(3);
    runs.failed = true;
    let m = chat(NodeStatus::Streaming, "Hi.", vec![runs]);
    assert_eq!(reply(&m), ["text"]);
    assert_ne!(window(&m).status, TabStatus::Compacting);
}

#[test]
fn the_line_stands_where_it_happened() {
    let with_tool = |c: Compaction, text: &str| {
        let mut m = chat(NodeStatus::Done, text, vec![c]);
        m.nodes[1].content.tools = vec![ToolCall {
            id: "t1".into(),
            name: "Bash".into(),
            kind: clerse_protocol::ToolKind::Command,
            text_offset: Some(3),
            ..Default::default()
        }];
        m
    };
    assert_eq!(
        reply(&with_tool(done(1, 3), "Hi.On.")),
        ["text", "tool", LINE, "text"]
    );
    assert_eq!(
        reply(&with_tool(done(1, 6), "Hi.On.")),
        ["text", "tool", "text", LINE]
    );
    assert_eq!(
        reply(&with_tool(done(0, 0), "Hi.On.")),
        [LINE, "text", "tool", "text"]
    );
}

/// The CLI's sizes are of the chat alone; the system prompt and the tools stay in the window.
#[test]
fn the_meter_is_right_before_the_next_full_answer() {
    let row = |id: &str, tokens, kind| ContextCategory {
        id: Some(id.into()),
        name: id.into(),
        tokens,
        kind,
        items: vec![],
    };
    let mut m = chat(NodeStatus::Done, "Hi.", vec![]);
    let answer = |node_id| ContextUsage {
        node_id,
        captured_at: 0,
        model: "m".into(),
        total_tokens: 46_000,
        max_tokens: 200_000,
        auto_compact_threshold: None,
        categories: Some(vec![
            row("tools", 24_000, clerse_protocol::ContextKind::Used),
            row("messages", 22_000, clerse_protocol::ContextKind::Used),
        ]),
    };
    m.context.insert(2, answer(2));
    assert_eq!(meter(&m), "46k");
    let mut next = node(4, Some(3), Role::Assistant);
    next.status = NodeStatus::Streaming;
    next.content.compactions = vec![done(0, 0)];
    m.nodes.extend([node(3, Some(2), Role::User), next]);
    assert_eq!(meter(&m), "36k");
    // The next call to the model says it exactly.
    m.nodes[3].content.context_tokens = Some(37_500);
    assert_eq!(meter(&m), "37.5k");
    // Its own answer has come: that one counts.
    m.context.insert(4, answer(4));
    assert_eq!(meter(&m), "46k");
}

/// R36: the first reply has no full answer before it, and can take many minutes.
#[test]
fn the_meter_runs_in_the_first_reply() {
    let mut m = chat(NodeStatus::Streaming, "Hi.", vec![]);
    assert_eq!(meter(&m), "");
    m.apply(clerse_protocol::Event::ContextFill {
        node_id: 2,
        tokens: 38_900,
    });
    assert_eq!(meter(&m), "38.9k");
    // It was summarised: until the next call nothing says how much is left.
    m.apply(clerse_protocol::Event::Compaction {
        node_id: 2,
        index: 0,
        compaction: done(0, 3),
    });
    assert_eq!(meter(&m), "");
}
