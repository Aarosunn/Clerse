use super::*;
use crate::features::chat::{ChatPatch, update_chat};
use clerse_protocol::NodeContent;

#[test]
fn shorten_cuts_at_a_word() {
    assert_eq!(shorten("short", 10), "short");
    let s = shorten("alpha beta gamma delta epsilon", 20);
    assert!(s.ends_with('…') && s.chars().count() <= 20, "{s}");
    assert_eq!(s, "alpha beta gamma…");
}

#[test]
fn a_name_from_a_message_shows_its_formula_as_it_was_typed() {
    let said = "please solve \\(\\frac{1}{2} x^2 = 3\\) for x";
    let typed = "solve 1/2 x^2 = 3 for x";
    let branch = auto_branch_title(said).unwrap();
    assert!(branch.starts_with("please solve 1/2"), "{branch}");
    assert_eq!(nice_title(said).unwrap(), "Solve 1/2 x^2 = 3 for x");
    for (said, name) in [
        ("\\(x^2\\)", "x^2"),
        ("compute \\(5!\\)", "Compute 5!"),
        ("so \\(n!\\) is large", "So n! is large"),
        ("\\(x^2 = 4\\) solve it", "x^2 = 4 solve it"),
        ("\\(x^2 = 4\\) solve it. Then stop", "x^2 = 4 solve it"),
        ("is \\(n! = 5\\) or \\(\\frac{a}{b}\\)?", "Is n! = 5 or a/b"),
        ("a \u{fffc} b \\(c\\)", "A b c"),
    ] {
        assert_eq!(nice_title(said).unwrap(), name);
    }
    let described = auto_branch_description(said).unwrap();
    assert_eq!(described, format!("please {typed}"));
}

#[test]
fn clean_description_trims_collapses_and_rejects_empty() {
    assert_eq!(clean_description("", MAX_DESCRIPTION), None);
    assert_eq!(clean_description("   \n\t  \r\n ", MAX_DESCRIPTION), None);
    assert_eq!(
        clean_description(
            "  Debugging\n\tthe   Unix   socket reconnect loop.  ",
            MAX_DESCRIPTION
        )
        .as_deref(),
        Some("Debugging the Unix socket reconnect loop.")
    );
}

#[test]
fn clean_description_cuts_to_max_at_word_boundary() {
    let exact = "a".repeat(MAX_DESCRIPTION);
    assert_eq!(
        clean_description(&exact, MAX_DESCRIPTION).as_deref(),
        Some(exact.as_str())
    );

    let long = "Investigating why the daemon socket reconnects twice after waking from suspend \
                when multiple chats are streaming concurrently and a linked View has pending \
                changes waiting to be flushed to disk right now.";
    assert!(long.chars().count() > MAX_DESCRIPTION);
    let out = clean_description(long, MAX_DESCRIPTION).unwrap();
    assert!(out.ends_with('…'), "{out}");
    assert!(out.chars().count() <= MAX_DESCRIPTION, "{out}");
    let body = out.trim_end_matches('…');
    assert!(long.starts_with(body), "{out}");
    assert!(
        matches!(
            long[body.len()..].chars().next(),
            Some(' ' | ',' | ';' | ':' | '.')
        ),
        "cut mid-word: {out}"
    );

    assert_eq!(
        clean_description("one two three four five", 19).as_deref(),
        Some("one two three four…")
    );

    let token = "x".repeat(30);
    let cut = clean_description(&token, 10).unwrap();
    assert_eq!(cut.chars().count(), 10);
    assert!(cut.ends_with('…'));

    let utf8 = "Café résumé naïve — debugging Unicode handling across multiple workspaces";
    let cut = clean_description(utf8, 25).unwrap();
    assert!(cut.chars().count() <= 25, "{cut}");
    assert!(cut.ends_with('…'));
}

#[test]
fn describe_prompt_asks_for_one_sentence_within_max() {
    assert!(DESCRIBE_PROMPT.contains("one"));
    assert!(DESCRIBE_PROMPT.contains("sentence"));
    assert!(DESCRIBE_PROMPT.contains(&MAX_DESCRIPTION.to_string()));
}

#[tokio::test]
async fn describe_refuses_soft_deleted_node_before_running() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let proj = store.add_project("/tmp/describe-hidden", "demo").unwrap();
    let app = App::for_test(store);
    let root = app
        .store
        .insert_node(
            proj.id,
            None,
            Role::User,
            NodeStatus::Done,
            NodeContent::default(),
        )
        .unwrap();
    let a1 = app
        .store
        .insert_node(
            proj.id,
            Some(root.id),
            Role::Assistant,
            NodeStatus::Done,
            NodeContent::default(),
        )
        .unwrap();
    app.store.soft_delete_node(a1.id).unwrap();

    let err = describe(&app, a1.id).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound, "{err:?}");

    app.store.soft_delete_node(root.id).unwrap();
    let err_root = describe(&app, root.id).await.unwrap_err();
    assert_eq!(err_root.code, ErrorCode::NotFound, "{err_root:?}");
}

#[test]
fn store_agent_description_refuses_to_overwrite_concurrent_owner_edit() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let proj = store.add_project("/tmp/describe-race", "demo").unwrap();
    let app = App::for_test(store);
    let root = app
        .store
        .insert_node(
            proj.id,
            None,
            Role::User,
            NodeStatus::Done,
            NodeContent::default(),
        )
        .unwrap();

    update_chat(
        &app,
        root.id,
        ChatPatch {
            title: None,
            tab_named: None,
            description: Some("Typed by owner".into()),
            by: Author::Owner,
            collection: None,
            state: None,
            off_canvas: None,
        },
    )
    .unwrap();

    let err = store_agent_description(&app, root.id, "Claude summary", None, None).unwrap_err();
    assert_eq!(err.code, ErrorCode::Busy, "{err:?}");
    let stored = app.store.get_node(root.id).unwrap().unwrap();
    assert_eq!(
        stored.content.description.as_deref(),
        Some("Typed by owner")
    );
    assert_eq!(stored.content.described_by, Some(Author::Owner));

    let updated = store_agent_description(
        &app,
        root.id,
        "Claude summary",
        Some("Typed by owner"),
        Some(Author::Owner),
    )
    .unwrap();
    assert_eq!(
        updated.content.description.as_deref(),
        Some("Claude summary")
    );
    assert_eq!(updated.content.described_by, Some(Author::Agent));

    app.store.soft_delete_node(root.id).unwrap();
    let err_deleted = store_agent_description(
        &app,
        root.id,
        "After delete",
        Some("Claude summary"),
        Some(Author::Agent),
    )
    .unwrap_err();
    assert_eq!(err_deleted.code, ErrorCode::NotFound, "{err_deleted:?}");
    let stored_after = app.store.get_node(root.id).unwrap().unwrap();
    assert_eq!(
        stored_after.content.description.as_deref(),
        Some("Claude summary")
    );
}

#[test]
fn a_chat_is_titled_from_its_first_message_or_says_why_not() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let proj = store.add_project("/tmp/describe-title", "demo").unwrap();
    let app = App::for_test(store);
    let text = "fix the login bug. Then the rest".to_owned();
    let content = NodeContent {
        text,
        ..Default::default()
    };
    let root = (app.store)
        .insert_node(proj.id, None, Role::User, NodeStatus::Done, content)
        .unwrap();

    title_from_first_message(&app, root.id).unwrap();
    let titled = app.store.get_node(root.id).unwrap().unwrap();
    assert_eq!(titled.content.title.as_deref(), Some("Fix the login bug"));
    assert_eq!(titled.content.title_by, Some(Author::Agent));

    app.store.hide_table("nodes", true);
    assert!(title_from_first_message(&app, root.id).is_err());
    crate::log::take_said();
    on_turn_completed(&app, root.id);
    let said = crate::log::take_said();
    let [line] = &said[..] else {
        panic!("{said:?}")
    };
    assert!(
        line.contains("got no title from its first message"),
        "{line}"
    );
}
