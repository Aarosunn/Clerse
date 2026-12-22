use super::*;
use crate::execution::start::restore_attempt;
use clerse_protocol::NodeContent;

/// Undo and then redo, pressed while the turn still runs: the undo has to stop it first.
#[tokio::test]
async fn the_later_of_two_undo_steps_holds_though_the_first_had_to_wait() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let project = store.add_project("/tmp/undo", "demo").unwrap().id;
    let app = App::for_test(store);
    let node = |parent, role, content| {
        let n = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
        n.unwrap().id
    };
    let chat = node(None, Role::User, NodeContent::default());
    let reply = node(Some(chat), Role::Assistant, NodeContent::default());

    let message = node(Some(reply), Role::User, NodeContent::default());
    let again = NodeContent {
        resend_of: Some(message),
        ..Default::default()
    };
    let retry = node(Some(reply), Role::User, again);
    let runs = app.claim_turn(Some(chat), 1).unwrap();
    let (undo, redo) = (restore_attempt(&app, message), restore_attempt(&app, retry));
    let (undone, redone, ()) = tokio::join!(undo, redo, async { drop(runs) });
    assert!(undone.is_ok() && redone.is_ok());
    assert_eq!(app.store.standing(message).unwrap(), retry);

    let head = NodeContent {
        branch_head: true,
        ..Default::default()
    };
    let branch = node(Some(reply), Role::User, head);
    mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
    let runs = app.claim_turn(Some(branch), 1).unwrap();
    let (undo, redo) = (delete_branch(&app, branch), restore_branch(&app, branch));
    let (undone, redone, ()) = tokio::join!(undo, redo, async { drop(runs) });
    assert!(undone.is_ok());
    assert_eq!(redone.unwrap().len(), 1, "it came back");
    assert!(!app.store.is_hidden(branch).unwrap());
}

#[test]
fn shorten_cuts_at_a_word() {
    assert_eq!(shorten("short", 10), "short");
    let s = shorten("alpha beta gamma delta epsilon", 20);
    assert!(s.ends_with('…') && s.chars().count() <= 20, "{s}");
    assert_eq!(s, "alpha beta gamma…");
}

#[test]
fn clean_description_trims_collapses_and_rejects_empty() {
    assert_eq!(clean_description("", DESCRIBE_MAX), None);
    assert_eq!(clean_description("   \n\t  \r\n ", DESCRIBE_MAX), None);
    assert_eq!(
        clean_description(
            "  Debugging\n\tthe   Unix   socket reconnect loop.  ",
            DESCRIBE_MAX
        )
        .as_deref(),
        Some("Debugging the Unix socket reconnect loop.")
    );
}

#[test]
fn clean_description_cuts_to_max_at_word_boundary() {
    // Exact boundary stays untouched without ellipsis.
    let exact = "a".repeat(DESCRIBE_MAX);
    assert_eq!(
        clean_description(&exact, DESCRIBE_MAX).as_deref(),
        Some(exact.as_str())
    );

    // Over MAX cuts at a word boundary, strips trailing punctuation, and fits within MAX.
    let long = "Investigating why the daemon socket reconnects twice after waking from suspend \
                when multiple chats are streaming concurrently and a linked View has pending \
                changes waiting to be flushed to disk right now.";
    assert!(long.chars().count() > DESCRIBE_MAX);
    let out = clean_description(long, DESCRIBE_MAX).unwrap();
    assert!(out.ends_with('…'), "{out}");
    assert!(out.chars().count() <= DESCRIBE_MAX, "{out}");
    // Must not end mid-word: the text before '…' is a prefix ending on a word boundary.
    let body = out.trim_end_matches('…');
    assert!(long.starts_with(body), "{out}");
    assert!(
        matches!(
            long[body.len()..].chars().next(),
            Some(' ' | ',' | ';' | ':' | '.')
        ),
        "cut mid-word: {out}"
    );

    // Exact word boundary right before the ellipsis keeps the complete word.
    assert_eq!(
        clean_description("one two three four five", 19).as_deref(),
        Some("one two three four…")
    );

    // Single overlong token with no spaces hard-cuts cleanly.
    let token = "x".repeat(30);
    let cut = clean_description(&token, 10).unwrap();
    assert_eq!(cut.chars().count(), 10);
    assert!(cut.ends_with('…'));

    // Multi-byte UTF-8 characters are counted by char, never panicking.
    let utf8 = "Café résumé naïve — debugging Unicode handling across multiple workspaces";
    let cut = clean_description(utf8, 25).unwrap();
    assert!(cut.chars().count() <= 25, "{cut}");
    assert!(cut.ends_with('…'));
}

#[test]
fn describe_prompt_asks_for_one_sentence_within_max() {
    assert!(DESCRIBE_PROMPT.contains("one"));
    assert!(DESCRIBE_PROMPT.contains("sentence"));
    assert!(DESCRIBE_PROMPT.contains(&DESCRIBE_MAX.to_string()));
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

    // Owner types a description while `chat.describe` is in flight (started with None/None).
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

    // If the owner had already written that text BEFORE `chat.describe` started and did not
    // change it while running, the explicit describe replaces it.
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

    // If the chat was soft-deleted while `chat.describe` was running, storing refuses with
    // NotFound and does not overwrite.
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
