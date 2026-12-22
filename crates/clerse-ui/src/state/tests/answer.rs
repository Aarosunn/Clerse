//! Questions a reply left: the card's picks are the chat's next message.

use super::*;

/// The model of [`model`], its reply 2 replaced by one that asks `questions` (text, options).
fn asked(questions: &[(&str, &[&str])]) -> Model {
    let mut m = Model::new("/w");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    let list: Vec<_> = (questions.iter())
        .map(|(q, options)| {
            let options: Vec<_> = options.iter().map(|o| json!({ "label": o })).collect();
            json!({ "question": q, "options": options })
        })
        .collect();
    let mut reply = node(2, Some(1), Role::Assistant);
    reply.content.tools = vec![ToolCall {
        id: "q".into(),
        name: "question".into(),
        kind: ToolKind::Question,
        input: json!({ "questions": list }),
        result: Some(String::new()),
        ..Default::default()
    }];
    let nodes = [node(1, None, Role::User), reply];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m
}

/// The message `calls` sends on reply 2.
fn message(calls: &[Call]) -> &str {
    let [
        Call::TurnSend {
            node_id: 2, prompt, ..
        },
    ] = calls
    else {
        panic!("{calls:?}")
    };
    prompt
}

#[test]
fn a_choice_is_the_next_message() {
    let mut m = asked(&[("Which DB?", &["SQLite", "Postgres"])]);
    assert_eq!(m.selected, Some(2));
    assert!(m.key("3").is_empty(), "there are two answers");
    let calls = m.key("2");
    assert_eq!(message(&calls), "Postgres");
    // On its way: the same key again sends nothing more.
    assert!(m.key("2").is_empty());
    // The daemon says no: the card asks again, and nothing lands in the text box.
    m.on_send_failed(&calls[0]);
    assert!(m.prompt.text.is_empty() && m.returned.is_empty());
    assert_eq!(message(&m.key("1")), "SQLite");
}

#[test]
fn several_questions_are_answered_in_one_message() {
    let mut m = asked(&[
        ("Which DB?", &["SQLite", "Postgres"]),
        ("Tests\ntoo?", &["Yes", "No"]),
    ]);
    assert!(m.answer_question(2, 0).is_empty(), "one more to go");
    assert_eq!(m.open_question(2).unwrap().question, "Tests\ntoo?");
    let sent = m.answer_question(2, 1);
    assert_eq!(message(&sent), "Which DB?: SQLite\nTests too?: No");
    // What was picked is read back from that message.
    let mut next = node(3, Some(2), Role::User);
    next.content.text = message(&sent).into();
    let left = |next: &Node| m.left(&m.nodes[m.index_of(2).unwrap()], Some(next));
    assert_eq!(left(&next), Left::Chose("SQLite, No".into()));
    next.content.text = "Neither, use a file".into();
    assert_eq!(left(&next), Left::Words);
}

/// Typed text that fails to go out comes back to the box, picks or not.
#[test]
fn a_typed_answer_is_no_pick() {
    let mut m = asked(&[("A?", &["x"]), ("B?", &["y"])]);
    m.answer_question(2, 0);
    m.on_send_failed(&Call::TurnSend {
        node_id: 2,
        prompt: "my own words".into(),
        options: Default::default(),
        attachments: vec![],
    });
    assert_eq!(m.returned, [(2, "my own words".into())]);
}

#[test]
fn only_a_finished_reply_nobody_waits_for_and_nothing_follows_leaves_a_question() {
    let open = |change: &dyn Fn(&mut Model)| {
        let mut m = asked(&[("Which DB?", &["SQLite"])]);
        change(&mut m);
        m.open_question(2).is_some()
    };
    let at = |m: &Model| m.index_of(2).unwrap();
    assert!(open(&|_| ()));
    assert!(!open(&|m| {
        let i = at(m);
        m.nodes[i].status = NodeStatus::Streaming;
    }));
    assert!(!open(&|m| {
        let i = at(m);
        m.nodes[i].content.tools[0].permission = Some(ToolPermission {
            outcome: PermissionOutcome::TimedOut,
            requested_at: 0,
            resolved_at: None,
            message: None,
        });
    }));
    let follow = |m: &mut Model| {
        m.apply(Event::NodeCreated {
            node: node(3, Some(2), Role::User),
        })
    };
    assert!(!open(&|m| {
        follow(m);
    }));
    // A branch from the reply does not answer it.
    assert!(open(&|m| {
        m.apply(Event::NodeCreated {
            node: heads_branch(node(3, Some(2), Role::User)),
        });
    }));
}
