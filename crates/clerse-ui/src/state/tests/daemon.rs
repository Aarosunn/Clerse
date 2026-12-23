use super::super::daemon::{READING, push_new};
use super::*;

/// Of two notes asked for alike, the second was refused: the first answer is the first one's.
#[test]
fn a_note_goes_by_the_answer_to_its_own_call() {
    let mut m = Model::new("/w");
    m.on_connected();
    let call = Call::ViewCreate {
        project_id: 1,
        node_id: None,
        linked_id: None,
        state: Default::default(),
        item: clerse_protocol::ViewItem {
            kind: clerse_protocol::ViewKind::Note,
            title: "n".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
        },
    };
    let note = json!({"id": 7, "project_id": 1, "state": "open", "created_at": 0, "updated_at": 0,
        "item": {"kind": "note", "title": "n"}});
    m.go_to_new(call.clone(), String::new());
    let first = m.coming.typing().unwrap();
    m.go_to_new(call.clone(), String::new());
    let second = m.coming.typing().unwrap();
    m.on_response(&call, Ok(note));
    assert_eq!(m.coming.typed_note(), None, "the user is in the second");
    m.on_response(&call, Err(rpc(ErrorCode::BadRequest)));
    let refused: Vec<u64> = m.coming.settled.iter().map(|(c, _)| c.line).collect();
    assert_eq!(refused, [second]);
    assert_eq!(m.coming.take_note(7).map(|c| c.line), Some(first));
    assert_eq!(m.coming.all().count(), 0);
}

#[test]
fn modal_guard_blocks_only_briefly_after_the_front_changes() {
    let mut g = ModalGuard::default();
    g.sync(None, 0);
    assert!(!g.blocks(10));
    g.sync(Some(("a", 0)), 1000);
    assert!(g.blocks(1100));
    assert!(!g.blocks(1000 + MODAL_GRACE_MS));
    g.sync(Some(("a", 0)), 5000); // same front: clock not restarted
    assert!(!g.blocks(5000));
    g.sync(Some(("b", 0)), 6000); // queue advanced
    assert!(g.blocks(6100));
    g.sync(Some(("b", 1)), 6900); // its next question
    assert!(g.blocks(6950));
    g.sync(None, 7000);
    assert!(!g.blocks(7001));
}

#[test]
fn an_edit_saved_in_the_bubble_is_a_resend_with_the_new_text() {
    let mut m = model();
    m.select(Some(2)); // the chat the message is in
    assert_eq!(
        m.resend_edited(1, "edited"),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: Some("edited".into()),
            options: Default::default(),
        }]
    );
    // Only a sent user message: not a reply, not an unknown node.
    assert_eq!(m.resend_edited(2, "x"), vec![]);
    assert_eq!(m.resend_edited(999, "x"), vec![]);
    // Refused by the daemon, the text comes back in the box as an armed edit (no lost words).
    m.on_response(
        &Call::TurnResend {
            node_id: 1,
            prompt: Some("edited".into()),
            options: Default::default(),
        },
        Err(clerse_protocol::RpcError::new(
            clerse_protocol::ErrorCode::Busy,
            "a turn is already running",
        )),
    );
    assert_eq!((m.prompt.text.as_str(), m.resend), ("edited", Some(1)));
}

#[test]
fn retry_and_an_armed_edit_go_to_the_daemon_as_turn_resend() {
    let mut m = model();
    // Retry: the same message again, no text of ours.
    assert_eq!(
        m.retry(1),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: None,
            options: Default::default(),
        }]
    );
    // An armed edit (a refused bubble edit): the next Enter resends with the edited text.
    armed_edit(&mut m, 1, "edited");
    assert_eq!(
        m.submit("edited"),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: Some("edited".into()),
            options: Default::default(),
        }]
    );
    assert!(m.resend.is_none() && m.mode == Mode::Normal);
    // Esc drops the edit: the next send is an ordinary one again.
    armed_edit(&mut m, 1, "edited");
    press(&mut m, &["escape"]);
    assert!(m.resend.is_none());
    // Only a sent user message can be edited.
    assert!(m.resend_edited(2, "x").is_empty());
    assert!(m.resend.is_none());
    // A resend that never reached the daemon gives the text back.
    m.prompt.take();
    m.on_send_failed(&Call::TurnResend {
        node_id: 1,
        prompt: Some("x".into()),
        options: Default::default(),
    });
    assert_eq!(m.prompt.text, "x");
    // Its reply lands like any turn's.
    m.select(Some(3));
    let mut again = node(5, Some(2), Role::User);
    again.content.resend_of = Some(3);
    let started = json!({"user_node": again,
        "assistant_node": node(6, Some(5), Role::Assistant)});
    m.on_response(
        &Call::TurnResend {
            node_id: 3,
            prompt: None,
            options: Default::default(),
        },
        Ok(started),
    );
    assert_eq!(m.selected, Some(6));
}

#[test]
fn a_retried_first_message_is_followed_from_its_chat() {
    // R-A7: the retry of root 1 is a new root (5, `resend_of` 1), so its parent cannot say where
    // it was sent from; the message it re-asks does. Selected on reply 2, the reply is followed
    // even when the answer comes before `node_created`.
    let mut m = model();
    m.select(Some(2));
    let mut user = node(5, None, Role::User);
    user.content.resend_of = Some(1);
    let started = json!({"user_node": user, "assistant_node": node(6, Some(5), Role::Assistant)});
    let retry = Call::TurnResend {
        node_id: 1,
        prompt: None,
        options: Default::default(),
    };
    m.on_response(&retry, Ok(started));
    assert_eq!(m.selected, Some(6));
}

#[test]
fn why_the_daemon_did_not_start_shows_until_one_answers() {
    let mut m = Model::new("/w");
    let down = NoDaemon::Down("newer data".into());
    m.on_unreachable(down.clone());
    assert_eq!(m.status, "newer data");
    assert!(m.status_is_error());
    assert_eq!(m.menu_live(0).unreachable, Some(down));
    m.on_connected();
    assert!(!m.status_is_error());
    assert_eq!(m.menu_live(0).unreachable, None);
}

/// "Restart now" is pressed once: it goes at once, and stays away while the try under way still
/// finds the old daemon busy.
#[test]
fn restart_now_is_taken_by_the_next_try() {
    let old = NoDaemon::Old {
        work: clerse_protocol::Work {
            turns: 1,
            ..Default::default()
        },
        restarting: false,
    };
    let mut m = Model::new("/w");
    m.on_unreachable(old.clone());
    let offered = |m: &Model| m.menu_live(0).unreachable.unwrap().button();
    assert_eq!(offered(&m), Some("Restart now"));
    assert_eq!(m.perform(Action::RestartDaemon), vec![]);
    assert_eq!(m.pressed, Some(Press::RestartNow));
    assert_eq!(offered(&m), None);
    m.on_unreachable(old);
    assert_eq!(offered(&m), None);
    m.on_connected();
    assert_eq!(m.pressed, None);
}

/// "Try again": the reason gives way to the start it asks for, then to the next reason.
#[test]
fn try_again_shows_the_start_it_asks_for() {
    let mut m = Model::new("/w");
    m.on_unreachable(NoDaemon::Down("no room".into()));
    let shown = |m: &Model| m.menu_live(0).unreachable.unwrap();
    assert_eq!(shown(&m).button(), Some("Try again"));
    m.perform(Action::RestartDaemon);
    assert_eq!(m.pressed, Some(Press::TryAgain));
    assert_eq!(shown(&m), NoDaemon::Starting(None));
    assert_eq!(shown(&m).button(), None);
    m.pressed = None; // the loop took it
    m.on_unreachable(NoDaemon::Down("still no room".into()));
    assert_eq!(shown(&m), NoDaemon::Down("still no room".into()));
}

/// "Try again" was pressed while a try was under way that finds an old daemon at work: that press
/// is no "Restart now", which would end the work.
#[test]
fn a_press_does_not_answer_for_a_reason_that_came_after_it() {
    let old = NoDaemon::Old {
        work: Default::default(),
        restarting: false,
    };
    let mut m = Model::new("/w");
    m.on_unreachable(NoDaemon::Down("no room".into()));
    m.perform(Action::RestartDaemon);
    for (found, button) in [
        (old, "Restart now"),
        (NoDaemon::PutAside("/kept".into()), "Go on"),
    ] {
        m.on_unreachable(found);
        let shown = m.menu_live(0).unreachable.unwrap();
        assert_eq!(shown.button(), Some(button));
    }
}

/// The Hub was opened while there was no daemon: the workspace behind it is subscribed to again.
#[test]
fn the_hub_opened_without_a_daemon_does_not_keep_the_workspace_from_loading() {
    let mut m = model();
    let list = |m: &mut Model| m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    let subscribe = Call::EventsSubscribe { project_id: 1 };
    for opened in [false, true] {
        m.on_disconnected("gone");
        m.menu_refresh();
        if opened {
            m.open_project(1);
        }
        m.on_connected();
        assert!(list(&mut m).contains(&subscribe), "opened: {opened}");
    }
    // Opened with one, the Hub only reads the others.
    m.menu_refresh();
    assert!(!list(&mut m).contains(&subscribe));
}

#[test]
fn send_when_disconnected_keeps_the_prompt() {
    let mut m = model();
    press(&mut m, &["enter"]);
    m.on_disconnected("gone");
    let calls = m.submit("x");
    assert!(calls.is_empty());
    assert_eq!(m.prompt.text, "x");
    assert!(m.status.contains("not connected — prompt kept"));
}

/// REV2 D3: whatever chat is selected by now, and whatever is typed there.
#[test]
fn a_send_that_failed_goes_back_to_the_chat_it_was_for() {
    let mut m = model();
    let call = Call::TurnSend {
        node_id: 2,
        prompt: "old".into(),
        options: Default::default(),
        attachments: vec![],
    };
    m.select(Some(4));
    m.prompt.set("newer");
    m.on_response(&call, Err(rpc(ErrorCode::Busy)));
    assert_eq!(m.returned, [(2, "old".into())]);
    assert_eq!(m.prompt.text, "newer");
    assert!(m.status_is_error());
    // So does an edit, which is only armed again in its own chat.
    m.prompt.take();
    let edit = Call::TurnResend {
        node_id: 1,
        prompt: Some("edited".into()),
        options: Default::default(),
    };
    m.on_send_failed(&edit);
    assert_eq!(m.returned[1..], [(1, "edited".into())]);
    assert!(m.resend.is_none() && m.prompt.text.is_empty());
}

/// REV2 D3: the first message of an empty project whose chat could not be made.
#[test]
fn a_first_message_that_failed_waits_for_its_own_workspace() {
    let mut m = Model::new("/");
    m.on_connected();
    let list = json!([project(1, "a"), project(2, "b")]);
    m.on_response(&Call::ProjectList {}, Ok(list));
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
    m.attach(att("a.rs"));
    let create = m.submit("hi").remove(0);
    m.open_project(2);
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!([])));
    m.on_response(&create, Err(rpc(ErrorCode::Internal)));
    assert!(m.prompt.text.is_empty() && m.attachments.is_empty());
    m.open_project(1);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
    assert_eq!((m.prompt.text.as_str(), m.attachments.len()), ("hi", 1));
}

#[test]
fn the_accounts_are_read_on_connect_and_replaced_by_the_event() {
    let account = crate::fixtures::account;
    let mut m = Model::new("/");
    assert!(m.accounts.is_empty());
    for view in [View::Canvas, View::Menu] {
        m.view = view;
        assert!(m.on_connected().contains(&Call::AccountList {}), "{view:?}");
    }
    let one = vec![account(1, "Claude Code")];
    m.on_response(&Call::AccountList {}, Ok(json!(one)));
    assert_eq!(m.accounts, one);
    let two = vec![account(1, "Claude Code"), account(2, "Work")];
    m.apply(Event::AccountsUpdated {
        accounts: two.clone(),
    });
    assert_eq!(m.accounts, two);
    m.on_response(&Call::AccountList {}, Ok(Value::Null));
    m.on_disconnected("gone");
    assert_eq!(m.accounts, two);
}

#[test]
fn an_account_with_another_folder_loses_the_limits_of_its_old_login() {
    let mut m = Model::new("/");
    let mut accounts = vec![
        crate::fixtures::account(1, "Claude Code"),
        crate::fixtures::account(2, "Work"),
    ];
    m.on_response(&Call::AccountList {}, Ok(json!(accounts)));
    for account_id in [1, 2] {
        m.apply(Event::UsageUpdated {
            usage: AccountUsage {
                account_id,
                windows: vec![],
                received_at: 1,
                refresh_failed: false,
            },
        });
    }
    let mut shown = |accounts: &[Account]| -> Vec<i64> {
        m.apply(Event::AccountsUpdated {
            accounts: accounts.to_vec(),
        });
        m.usage.iter().map(|u| u.account_id).collect()
    };
    accounts[1].name = "Job".into();
    assert_eq!(shown(&accounts), [1, 2], "a new name is the same login");
    accounts[1].config_dir = Some("/x/.claude-2".into());
    assert_eq!(shown(&accounts), [1]);
}

/// The launch splash ("Connecting to the daemon") waits for the first project list, not for the
/// socket: a daemon that has connected but not answered yet is still being waited for.
#[test]
fn loaded_means_the_first_project_list_is_in_not_that_the_socket_is_up() {
    let mut m = Model::new("/");
    assert!(!m.loaded);
    m.on_connected();
    assert!(m.connected && !m.loaded, "connected is not loaded");
    m.on_response(&Call::ProjectList {}, Err(rpc(ErrorCode::Internal)));
    assert!(!m.loaded, "an error is not the list");
    m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    assert!(m.loaded);
    m.on_disconnected("gone");
    assert!(m.loaded, "a reconnect never brings the splash back");
}

#[test]
fn disconnect_returns_queued_prompt_and_it_never_auto_sends() {
    let mut m = Model::new("/");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
    press(&mut m, &["enter"]);
    m.submit("hi");
    assert!(m.prompt.text.is_empty());
    m.on_disconnected("gone");
    assert_eq!(m.prompt.text, "hi");
    m.on_connected();
    m.key("escape"); // out of the text box, which kept the keys
    let calls = m.key("b");
    let next = m.on_response(&calls[0], Ok(json!(node(1, None, Role::User))));
    assert!(next.is_empty(), "stale prompt must not send: {next:?}");
    assert_eq!(m.prompt.text, "hi");
}

/// Rewritten (F verify4 t2): the branch reply used to wait for the modal to close, which drew a
/// composer whose keys still answered the card. Now the new branch's composer takes the keys
/// (typing is text, the safe failure); leaving it gives them back to the card.
#[test]
fn branch_reply_during_modal_takes_the_keys_for_its_composer() {
    let mut m = model();
    let calls = press(&mut m, &["b"]);
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    let mut draft = node(9, Some(4), Role::User);
    draft.status = NodeStatus::Draft;
    m.on_response(&calls[0], Ok(json!(draft)));
    assert_eq!(m.mode, Mode::Insert);
    m.key("escape");
    assert_eq!(m.mode, Mode::Modal);
    m.apply(Event::PermissionResolved {
        request_id: "r1".into(),
        node_id: None,
        agent_id: None,
        allowed: true,
        reason: String::new(),
        outcome: None,
        resolved_at: None,
        message: None,
        tool_use_id: None,
    });
    assert_eq!(m.mode, Mode::Normal);
}

#[test]
fn permissions_from_other_projects_are_queued() {
    let mut m = model();
    let mut req = permission("r1", "Bash", json!({}));
    req.project_id = 7;
    m.apply(Event::ControlRequest(req));
    // Queued for the inbox badge, but it does not take the keys here.
    assert_eq!(m.permissions.len(), 1);
    assert_eq!(m.mode, Mode::Normal);
    assert_eq!(m.front_request(), None);
    assert!(m.key("y").is_empty());
    // Switching to its project puts it in front once its node is loaded (its card drawn);
    // before that no key answers it (review-p4 high 1).
    m.projects.push(project(7, "b"));
    m.open_project(7);
    assert_ne!(m.mode, Mode::Modal);
    assert!(m.key("y").is_empty());
    let mut b = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    for n in &mut b {
        n.project_id = 7;
    }
    m.on_response(&Call::NodeList { project_id: 7 }, Ok(json!(b)));
    assert_eq!(m.mode, Mode::Modal);
    assert_eq!(m.key("y").len(), 1);
}

/// Verify A 49: one workspace's status does not show in the next one's composer.
#[test]
fn switching_workspace_clears_the_status() {
    let mut m = model();
    m.status = "redid delete branch".into();
    m.projects.push(project(7, "b"));
    m.open_project(7);
    assert_eq!(m.status, "");
}

/// H verify4 new 1: back in a workspace, the selection is where it was left (with the camera),
/// not the newest chat off screen, so "branch from the selected message" acts on what shows.
#[test]
fn returning_to_a_workspace_restores_its_selection() {
    let mut m = model();
    let p1 = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, None, Role::User),
        node(4, Some(3), Role::Assistant),
    ];
    let load = |m: &mut Model, id: i64, nodes: &[clerse_protocol::Node]| {
        let mut nodes = nodes.to_vec();
        for n in &mut nodes {
            n.project_id = id;
        }
        m.on_response(&Call::NodeList { project_id: id }, Ok(json!(nodes)));
    };
    m.projects.push(project(7, "b"));
    load(&mut m, 1, &p1);
    m.select(Some(2)); // the older chat
    m.open_project(7);
    load(&mut m, 7, &[node(9, None, Role::User)]);
    assert_eq!(m.selected, Some(9));
    m.open_project(1);
    load(&mut m, 1, &p1);
    assert_eq!(m.selected, Some(2), "not the newest chat (4)");
    // A selection whose node is gone falls back to the newest.
    m.open_project(7);
    m.open_project(1);
    load(&mut m, 1, &p1[2..]);
    assert_eq!(m.selected, Some(4));
}

/// W verify4 new 2: a turn started over the socket (not from this UI) is followed and its
/// status forgets what was said before it.
#[test]
fn a_turn_started_elsewhere_is_followed_and_ends_the_last_words() {
    let mut m = model();
    m.status = "message copied".into();
    let mut reply = node(5, Some(4), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    m.apply(Event::NodeCreated { node: reply });
    assert_eq!(m.selected, Some(5));
    assert_eq!(m.status, "", "the chat shows that it runs");
}

/// F verify4 t2 (safety): a new chat made while a request waits gets the keys, so typed text
/// is text and never answers the card; leaving its composer gives the keys back to the card.
#[test]
fn a_new_chat_takes_the_keys_from_a_waiting_request() {
    for parent in [None, Some(2)] {
        let mut m = model();
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        assert_eq!(m.mode, Mode::Modal);
        let call = Call::BranchCreate {
            project_id: 1,
            parent_id: parent,
            message_id: None,
            options: Default::default(),
        };
        let mut draft = node(9, parent, Role::User);
        draft.status = NodeStatus::Draft;
        m.on_response(&call, Ok(json!(draft)));
        assert_eq!(m.mode, Mode::Insert, "{parent:?}");
        // The view sends typed text to the input; the model only sees named keys here.
        assert!(m.key("a").is_empty(), "no answer while typing");
        assert_eq!(m.permissions.len(), 1);
        m.key("escape");
        assert_eq!(m.mode, Mode::Modal, "the card has the keys again");
    }
}

#[test]
fn a_request_selects_its_thread_unless_typing() {
    let mut m = model();
    m.select(Some(4));
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    assert_eq!(m.selected, Some(2), "the owning node is selected");
    assert_eq!(m.mode, Mode::Modal);
    // Esc then resolve: back to normal, not insert.
    let mut m = model();
    press(&mut m, &["enter"]);
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    assert_eq!(m.selected, Some(4));
    m.key("escape");
    m.apply(Event::PermissionResolved {
        request_id: "r1".into(),
        node_id: None,
        agent_id: None,
        allowed: true,
        reason: String::new(),
        outcome: None,
        resolved_at: None,
        message: None,
        tool_use_id: None,
    });
    assert_eq!(m.mode, Mode::Normal);
}

#[test]
fn a_new_branch_and_a_new_chat_are_selected_without_a_word() {
    let mut m = model();
    let calls = press(&mut m, &["b"]);
    let mut draft = heads_branch(node(9, Some(4), Role::User));
    draft.status = NodeStatus::Draft;
    // Nothing about it is stored by this client: the node says that it heads a branch.
    assert_eq!(m.on_response(&calls[0], Ok(json!(draft))), []);
    assert_eq!((m.selected, m.status.as_str()), (Some(9), ""));
    let made = Call::BranchCreate {
        project_id: 1,
        parent_id: None,
        message_id: None,
        options: Default::default(),
    };
    m.on_response(&made, Ok(json!(node(20, None, Role::User))));
    assert_eq!((m.selected, m.status.as_str()), (Some(20), ""));
    // Made at the chat's first message, a branch has nothing above it either.
    let mut beside = heads_branch(node(21, None, Role::User));
    beside.content.branch_of = Some(1);
    m.on_response(&made, Ok(json!(beside)));
    assert_eq!((m.selected, m.status.as_str()), (Some(21), ""));
}

#[test]
fn malformed_question_falls_back_to_yes_no_and_decline_works() {
    for input in [json!({}), json!({"questions": []})] {
        let mut m = model();
        m.apply(Event::ControlRequest(permission(
            "q",
            "AskUserQuestion",
            input.clone(),
        )));
        assert!(!is_question(&m.permissions[0]));
        assert!(matches!(
            &m.key("y")[..],
            [Call::PermissionRespond {
                decision: Decision::Allow,
                ..
            }]
        ));
    }
    // With real questions, n declines (even with zero options), and Esc does not.
    let input = json!({"questions": [{"question": "q?", "options": []}]});
    let mut m = model();
    m.apply(Event::ControlRequest(permission(
        "q",
        "AskUserQuestion",
        input,
    )));
    assert_eq!(m.key("escape"), []);
    assert!(matches!(
        &m.key("n")[..],
        [Call::PermissionRespond {
            decision: Decision::Deny,
            ..
        }]
    ));
}

/// Call ids are the CLI's own: two chats, or a chat and an agent, can have the same one.
#[test]
fn an_answer_marks_the_call_that_asked_and_no_other_with_its_id() {
    use clerse_protocol::PermissionOutcome;
    const AGENT: i64 = 7;
    let call = || clerse_protocol::ToolCall {
        id: "call_1".into(),
        ..Default::default()
    };
    // Who asks: (the reply the request names, the agent), and which message has the call.
    for (asks, agent, has) in [(4, None, 4), (4, Some(AGENT), 6)] {
        let mut m = model();
        let mut nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            node(3, None, Role::User),
            node(4, Some(3), Role::Assistant),
        ];
        let mut own = node(6, None, Role::Assistant);
        own.content.agent_id = Some(AGENT);
        nodes[1].content.tools = vec![call()];
        match agent {
            None => nodes[3].content.tools = vec![call()],
            Some(_) => own.content.tools = vec![call()],
        }
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        m.agent_chat_open(AGENT);
        m.apply(Event::NodeCreated { node: own });
        let mut req = permission("r1", "Bash", json!({}));
        (req.node_id, req.agent_id) = (asks, agent);
        m.apply(Event::ControlRequest(req));
        // The second one: the CLI never heard the yes. The request is forgotten by then.
        for outcome in [PermissionOutcome::Allowed, PermissionOutcome::Cancelled] {
            m.apply(Event::PermissionResolved {
                request_id: "r1".into(),
                node_id: Some(asks),
                agent_id: agent,
                allowed: outcome == PermissionOutcome::Allowed,
                reason: String::new(),
                tool_use_id: Some("call_1".into()),
                outcome: Some(outcome),
                resolved_at: Some(5),
                message: None,
            });
            let said = |n: &Node| n.content.tools.first()?.permission.clone();
            let marked: Vec<_> = (m.messages())
                .filter_map(|n| Some((n.id, said(n)?.outcome)))
                .collect();
            assert_eq!(marked, [(has, outcome)]);
        }
    }
}

#[test]
fn permission_respond_reply_removes_the_request() {
    for result in [Ok(json!(null)), Err(rpc(ErrorCode::NotFound))] {
        let mut m = model();
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        m.apply(Event::ControlRequest(permission("r2", "Bash", json!({}))));
        m.on_response(&respond_call("r1"), result);
        assert_eq!(m.front_request(), Some("r2"));
        assert_eq!(m.mode, Mode::Modal);
        m.on_response(&respond_call("r2"), Ok(json!(null)));
        assert_eq!(m.mode, Mode::Normal);
    }
    // Other errors keep the modal answerable.
    let mut m = model();
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    m.on_response(&respond_call("r1"), Err(rpc(ErrorCode::Internal)));
    assert_eq!(m.mode, Mode::Modal);
    assert_eq!(m.permissions.len(), 1);
    assert!(m.status_is_error());
    assert_eq!(m.key("y").len(), 1);
}

#[test]
fn project_add_error_reopens_the_input_with_the_path() {
    let mut m = Model::new("/c");
    m.on_connected();
    m.home = Some("/home/me".into());
    press(&mut m, &["ctrl-n", "ctrl-u", "~", "/", "x", "enter"]);
    let call = Call::ProjectAdd {
        path: "/home/me/x".into(),
        collection_id: None,
    };
    m.on_response(&call, Err(rpc(ErrorCode::BadRequest)));
    assert_eq!(m.mode, Mode::AddProject);
    assert_eq!(m.path_input.text, "/home/me/x");
}

#[test]
fn tilde_expands_only_at_the_start() {
    assert_eq!(expand_tilde("~", Some("/h")), "/h");
    assert_eq!(expand_tilde("~/a/b", Some("/h")), "/h/a/b");
    assert_eq!(expand_tilde("~bob/a", Some("/h")), "~bob/a");
    assert_eq!(expand_tilde("/a/~", Some("/h")), "/a/~");
    assert_eq!(expand_tilde("~/a", None), "~/a");
}

#[test]
fn tildify_shortens_only_paths_under_home() {
    assert_eq!(
        tildify("/h/.local/share/clerse", Some("/h")),
        "~/.local/share/clerse"
    );
    assert_eq!(tildify("/h/", Some("/h/")), "~/");
    assert_eq!(tildify("/h", Some("/h")), "~");
    assert_eq!(tildify("/hx/a", Some("/h")), "/hx/a");
    assert_eq!(
        tildify("/run/user/1/clerse.sock", Some("/h")),
        "/run/user/1/clerse.sock"
    );
    assert_eq!(tildify("/h/a", None), "/h/a");
    assert_eq!(tildify("/a", Some("")), "/a");
}

#[test]
fn b_on_a_draft_or_its_parent_reuses_the_empty_draft() {
    let mut m = model();
    let mut draft = node(9, Some(3), Role::User);
    draft.status = NodeStatus::Draft;
    m.apply(Event::NodeCreated { node: draft });
    // On the draft itself.
    m.select(Some(9));
    assert!(m.key("b").is_empty());
    assert_eq!((m.selected, m.mode), (Some(9), Mode::Insert));
    // On its parent.
    m.key("escape");
    m.select(Some(3));
    assert!(m.key("b").is_empty());
    assert_eq!((m.selected, m.mode), (Some(9), Mode::Insert));
    // Elsewhere still forks.
    m.key("escape");
    m.select(Some(4));
    assert_eq!(m.key("b").len(), 1);
}

#[test]
fn multi_codepoint_text_is_inserted() {
    let mut i = Input::default();
    i.edit("e\u{301}");
    i.edit("👍🏽");
    assert_eq!(i.text, "e\u{301}👍🏽");
    i.edit("tab"); // a key name, not text
    assert_eq!(i.text, "e\u{301}👍🏽");
}

#[test]
fn status_error_flag_and_turn_outcomes() {
    let mut m = model();
    m.on_response(&Call::ProjectList {}, Err(rpc(ErrorCode::Internal)));
    assert!(m.status_is_error());
    m.status = "ok".into();
    assert!(!m.status_is_error());
    m.apply(Event::Result {
        node_id: 2,
        text: "it broke\nmore".into(),
        cost_usd: None,
        is_error: true,
        session_id: None,
        usage: Value::Null,
        reason: None,
    });
    assert_eq!(m.status, "turn failed: it broke");
    assert!(m.status_is_error());
    // The typed reason decides, not the text: a bare "cancelled" with no reason is an error.
    m.apply(Event::Error {
        node_id: Some(2),
        message: "cancelled".into(),
        reason: None,
    });
    // The status line draws its own red "error" before it (`status_words`).
    assert_eq!(m.status, "cancelled");
    assert!(m.status_is_error());
    m.apply(Event::Error {
        node_id: Some(2),
        message: "cancelled".into(),
        reason: Some(EndReason::Cancelled),
    });
    assert_eq!(m.status, "", "the reply says it");
    assert!(!m.status_is_error());
}

#[test]
fn c_tab_switch_the_view_and_keep_the_rest() {
    let mut m = model();
    m.apply(Event::ControlRequest(permission("r9", "Bash", json!({}))));
    m.select(Some(3));
    m.prompt.set("half typed");
    let before = (m.permissions.len(), m.prompt.clone());
    press(&mut m, &["tab"]);
    assert_eq!(m.view, View::Menu);
    press(&mut m, &["c"]);
    assert_eq!(m.view, View::Canvas, "c leaves the menu for the canvas");
    press(&mut m, &["tab"]);
    assert_eq!(m.view, View::Menu);
    press(&mut m, &["tab"]);
    assert_eq!(m.view, View::Canvas, "tab goes back where it came from");
    // The modal brought its card on screen (node 2 owns it); nothing else moved.
    assert_eq!(m.selected, Some(2));
    assert_eq!((m.permissions.len(), m.prompt.clone()), before);
    assert_eq!(m.mode, Mode::Modal);
}

#[test]
fn view_keys_are_text_while_typing() {
    let mut m = model();
    press(&mut m, &["i"]);
    assert_eq!(m.mode, Mode::Insert);
    press(&mut m, &["r", "c", "tab"]);
    assert_eq!(m.view, View::Canvas);
    press(&mut m, &["escape", "ctrl-n", "ctrl-u", "r", "c"]);
    assert_eq!(m.mode, Mode::AddProject);
    assert_eq!(m.view, View::Canvas);
    assert_eq!(m.path_input.text, "rc", "typed into the path field");
}

#[test]
fn request_keys_do_nothing_in_the_menu() {
    let mut m = model();
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    assert_eq!(m.mode, Mode::Modal);
    assert!(press(&mut m, &["tab", "y", "a", "n", "d"]).is_empty());
    assert_eq!(m.view, View::Menu);
    assert_eq!(
        press(&mut m, &["tab", "y"]).len(),
        1,
        "back on the canvas, y answers"
    );
}

#[test]
fn request_keys_only_answer_the_card_on_screen() {
    let mut m = model();
    m.select(Some(4));
    press(&mut m, &["i"]);
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    // A click left the composer without a key: the model is in request mode, typed in 4.
    m.mode = Mode::Modal;
    assert!(
        press(&mut m, &["y"]).is_empty(),
        "the card is not on screen"
    );
    assert_eq!(m.selected, Some(2), "it is brought on screen instead");
    assert_eq!(press(&mut m, &["y"]).len(), 1, "now y answers it");
}

#[test]
fn esc_in_request_mode_brings_the_card_on_screen() {
    let mut m = model();
    m.select(Some(4));
    press(&mut m, &["i"]);
    // Arrives while typing on node 4: the selection stays under the cursor.
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    assert_eq!(m.selected, Some(4));
    press(&mut m, &["escape"]);
    assert_eq!(m.selected, Some(2), "the card's thread is selected");
}

/// Only a turn's start marks its reply followed (the view then follows its stream); the user
/// moving onto a streaming reply just selects it.
#[test]
fn only_a_turn_start_marks_its_reply_followed() {
    let mut m = model();
    m.upsert(node(5, Some(4), Role::Assistant));
    m.select(Some(5));
    let send = Call::TurnSend {
        node_id: 5,
        prompt: "p".into(),
        options: Default::default(),
        attachments: vec![],
    };
    let mut reply = node(7, Some(6), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    let started = TurnStarted {
        user_node: node(6, Some(5), Role::User),
        assistant_node: reply,
    };
    m.on_response(&send, Ok(json!(started)));
    assert_eq!((m.selected, m.followed), (Some(7), Some(7)));
    m.select(Some(6));
    assert_eq!(m.followed, None, "moved off it");
    m.select(Some(7));
    assert_eq!(
        (m.selected, m.followed),
        (Some(7), None),
        "moved back: selected only"
    );
    // A turn started elsewhere (another client, the socket) is followed too.
    let mut other = node(9, Some(8), Role::Assistant);
    other.status = NodeStatus::Streaming;
    m.apply(Event::NodeCreated {
        node: node(8, Some(7), Role::User),
    });
    m.apply(Event::NodeCreated { node: other });
    assert_eq!((m.selected, m.followed), (Some(9), Some(9)));
}

/// A chat and its branches run turns side by side: one that starts in another window than the
/// selected one streams there, and the user stays where they are.
#[test]
fn a_reply_in_another_window_does_not_take_the_selection() {
    let mut m = model();
    m.select(Some(3));
    m.status = "here".into();
    m.upsert(heads_branch(node(5, Some(2), Role::User)));
    let mut reply = node(6, Some(5), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    m.apply(Event::NodeCreated { node: reply });
    assert_eq!((m.selected, m.followed), (Some(3), None));
    assert_eq!(m.status, "here");
}

/// H1 review: migration 0017 turned old trashed projects into archived ones, and `project.list`
/// now returns them too. Launch opens the first workspace not archived, and only falls back to an
/// archived one when every workspace is archived.
#[test]
fn launch_opens_the_first_unarchived_workspace_and_falls_back_to_an_archived_one() {
    let archived = |id, name| Project {
        state: clerse_protocol::ItemState::Archived,
        ..project(id, name)
    };
    let mut m = Model::new("/");
    m.on_connected();
    let list = json!([archived(1, "old"), project(2, "live"), project(3, "next")]);
    let calls = m.on_response(&Call::ProjectList {}, Ok(list));
    assert_eq!(m.project, Some(2));
    assert_eq!(calls[0], Call::EventsSubscribe { project_id: 2 });

    let mut m = Model::new("/");
    m.on_connected();
    let list = json!([archived(1, "old"), archived(2, "older")]);
    m.on_response(&Call::ProjectList {}, Ok(list));
    assert_eq!(m.project, Some(1));
}

#[test]
fn a_clear_answer_that_overtakes_its_event_still_says_so_once() {
    // R-B4: the answer moved the epoch first, so the event found nothing to move and the
    // "chat cleared" status never showed (seen live in the e2e /clear shot).
    use clerse_protocol::ChatCleared;
    let mut m = model();
    m.on_response(
        &Call::ChatClear { node_id: 1 },
        Ok(json!(ChatCleared {
            node_id: 1,
            session_epoch: 1
        })),
    );
    assert!(m.status.starts_with("chat cleared"), "{}", m.status);
    m.status = String::new();
    m.apply(Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    });
    assert_eq!(m.status, "", "said once");
}

#[test]
fn a_no_op_clear_of_a_window_made_after_a_clear_moves_nothing() {
    // R-B4 nit: a branch made in epoch 1 carries `session_epoch = 1` and no window epoch; a
    // clear with nothing to clear answers 1, which is not a move (and says nothing).
    use clerse_protocol::ChatCleared;
    let mut m = model();
    let i = m.nodes.iter().position(|n| n.id == 3).unwrap();
    m.nodes[i].content.session_epoch = 1;
    m.on_response(
        &Call::ChatClear { node_id: 3 },
        Ok(json!(ChatCleared {
            node_id: 3,
            session_epoch: 1
        })),
    );
    assert_eq!(m.nodes[i].content.window_session_epoch, None);
    assert!(!m.status.starts_with("chat cleared"), "{}", m.status);
}

#[test]
fn a_clear_moves_the_window_epoch_once_and_a_busy_refusal_changes_nothing() {
    use clerse_protocol::{ChatCleared, ErrorCode, RpcError};
    let mut m = model();
    let clear = Call::ChatClear { node_id: 1 };
    let epoch = |m: &Model| {
        m.nodes
            .iter()
            .find(|n| n.id == 1)
            .unwrap()
            .content
            .window_session_epoch
    };
    assert_eq!(epoch(&m), None);
    // The event comes first and says so; the answer repeating it moves nothing and says nothing.
    m.apply(Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    });
    assert_eq!(epoch(&m), Some(1));
    assert!(m.status.starts_with("chat cleared"));
    m.status = String::new();
    m.on_response(
        &clear,
        Ok(json!(ChatCleared {
            node_id: 1,
            session_epoch: 1
        })),
    );
    assert_eq!((epoch(&m), m.status.as_str()), (Some(1), ""));
    // A clear of a window with nothing to clear answers with the epoch it already had.
    m.on_response(
        &Call::ChatClear { node_id: 3 },
        Ok(json!(ChatCleared {
            node_id: 3,
            session_epoch: 0
        })),
    );
    assert_eq!(
        m.nodes
            .iter()
            .find(|n| n.id == 3)
            .unwrap()
            .content
            .window_session_epoch,
        None
    );
    // A turn is running: the refusal is kept for the composer, no toast, nothing moves.
    m.on_response(&clear, Err(RpcError::new(ErrorCode::Busy, "busy")));
    assert!(m.take_clear_busy());
    assert!(!m.take_clear_busy(), "told once");
    assert_eq!((epoch(&m), m.status.as_str()), (Some(1), ""));
}

#[test]
fn switching_projects_clears_per_project_node_maps() {
    let mut m = Model::new("/tmp/p1");
    let p1 = Project {
        id: 1,
        name: "p1".into(),
        path: "/tmp/p1".into(),
        ..Default::default()
    };
    let p2 = Project {
        id: 2,
        name: "p2".into(),
        path: "/tmp/p2".into(),
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(json!([p1, p2])));
    assert_eq!(m.project, Some(1));
    m.context.insert(
        10,
        clerse_protocol::ContextUsage {
            node_id: 10,
            captured_at: 0,
            model: "sonnet".into(),
            total_tokens: 100,
            max_tokens: 200_000,
            auto_compact_threshold: None,
            categories: None,
        },
    );
    m.question_answers.insert("q1".into(), "yes".into());
    m.apply(Event::ChatModeUpdated {
        node_id: 10,
        mode: clerse_protocol::PermissionMode::Bypass,
        bypass_cli: None,
    });
    assert_eq!(
        m.permission_mode(10),
        clerse_protocol::PermissionMode::Bypass
    );

    // Switch to project 2 via the Hub.
    m.open_project(2);
    assert_eq!(m.project, Some(2));
    assert!(m.context.is_empty());
    assert!(m.question_answers.is_empty());
    assert_eq!(
        m.permission_mode(10),
        clerse_protocol::PermissionMode::default()
    );
}

/// The daemon goes between an undo and its answer. What it lists once it is back says whether the
/// branch or View came back: then it is `u` or `ctrl-r` that takes the step, and neither is lost.
/// What the workspace had when it was last left says nothing of it.
#[test]
fn an_undo_without_an_answer_is_settled_by_the_lists_after_the_reconnect() {
    let node_list = Call::NodeList { project_id: 1 };
    let view_list = Call::ViewList { project_id: 1 };
    for (came_back, went_away) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut m = model();
        let nodes = m.nodes.clone();
        if went_away {
            m.open_project(2);
            m.open_project(1);
            m.on_response(&node_list, Ok(json!(nodes)));
        }
        let mut left = nodes.clone();
        left.retain(|n| n.id != 2);
        let delete = Call::NodeDelete { node_id: 2 };
        let restore = Call::NodeRestore { node_id: 2 };
        let older = Call::ViewDelete { view_id: 9 };
        m.act(
            "older",
            vec![Call::ViewRestore { view_id: 9 }],
            vec![older.clone()],
        );
        m.on_response(&older, Ok(Value::Null));
        m.act("delete branch", vec![restore.clone()], vec![delete.clone()]);
        m.on_response(&delete, Ok(Value::Null));
        assert_eq!(m.undo(), std::slice::from_ref(&restore));
        m.on_disconnected("gone");

        m.on_connected();
        let s = Surface::Canvas(1);
        m.on_response(&view_list, Ok(json!([])));
        assert!(m.undo.next(s, true).is_some(), "the older one");
        assert!(m.undo().is_empty() && m.redo().is_empty(), "not that one");
        let listed = if came_back { &nodes } else { &left };
        m.on_response(&node_list, Ok(json!(listed)));
        if came_back {
            assert_eq!(m.redo(), [delete]);
        } else {
            assert_eq!(m.undo(), [restore]);
        }
    }
}

/// REV2 D10: the socket closed after the daemon stored a message and before it answered. Whether it
/// has it is known with the next list.
#[test]
fn a_send_whose_answer_was_lost_comes_back_only_if_the_daemon_does_not_have_it() {
    let list = Call::NodeList { project_id: 1 };
    let old = || {
        let mut asked = node(3, Some(2), Role::User);
        asked.content.text = "go".into();
        vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            asked,
        ]
    };
    let lost = |stored: Option<Node>| {
        let mut m = model();
        m.on_response(&list, Ok(json!(old())));
        let call = Call::TurnSend {
            node_id: 2,
            prompt: "go".into(),
            options: Default::default(),
            attachments: vec![],
        };
        m.batch_tokens(std::slice::from_ref(&call));
        m.on_lost(9, &call);
        m.on_disconnected("gone");
        assert!(m.returned.is_empty(), "not known yet");
        m.on_connected();
        let nodes: Vec<Node> = old().into_iter().chain(stored).collect();
        m.on_response(&list, Ok(json!(nodes)));
        m.returned
    };
    let mut stored = node(5, Some(2), Role::User);
    stored.content.text = "go".into();
    assert_eq!(lost(Some(stored)), []);
    // The same words sent there before are not this message.
    assert_eq!(lost(None), [(2, "go".into())]);
}

/// Two windows send the same words from the same reply, and only the other one's message arrived.
#[test]
fn another_windows_message_is_not_taken_for_the_lost_one() {
    let list = Call::NodeList { project_id: 1 };
    let sends = [
        Call::TurnSend {
            node_id: 2,
            prompt: "go".into(),
            options: Default::default(),
            attachments: vec![att("a")],
        },
        Call::TurnResend {
            node_id: 3,
            prompt: Some("go".into()),
            options: Default::default(),
        },
    ];
    for (call, by) in sends.iter().flat_map(|c| [(c, 9), (c, 77)]) {
        let mut m = model();
        m.batch_tokens(std::slice::from_ref(call));
        m.on_lost(9, call);
        m.on_disconnected("gone");
        m.on_connected();
        let mut nodes = m.nodes.clone();
        let mut stored = node(5, Some(2), Role::User);
        stored.content.text = "go".into();
        stored.content.resend_of = matches!(call, Call::TurnResend { .. }).then_some(3);
        nodes.push(stored);
        let mut nodes = json!(nodes);
        nodes[4]["content"]["send_id"] = json!(by);
        m.on_response(&list, Ok(nodes));
        let back = m.returned.len() + usize::from(!m.prompt.text.is_empty());
        assert_eq!(back, usize::from(by != 9), "{call:?}, sent by {by}");
    }
}

/// What this window reads of a chat before it is told of changes would stay as it was: another
/// window's Bypass, an agent or a shell that ended.
#[test]
fn a_chat_is_read_again_only_after_its_events_are_asked_for() {
    let mut m = model();
    m.on_closed("socket closed");
    m.on_connected();
    let reads = |m: &mut Model| {
        [
            m.mode_request(2),
            m.agents_request(1),
            m.shells_request(1),
            m.commands_request(1, 1),
            m.agent_chat_open(7),
        ]
        .into_iter()
        .flatten()
        .count()
    };
    assert_eq!(reads(&mut m), 0);
    let next = m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    assert_eq!(next[0], Call::EventsSubscribe { project_id: 1 });
    assert_eq!(reads(&mut m), 5);
    assert_eq!(reads(&mut m), 0, "once");
}

/// The daemon answers a restore late when a turn had to stop first. By then another attempt may
/// stand there again.
#[test]
fn a_late_restore_does_not_put_its_attempt_back_over_a_newer_one() {
    let mut m = model();
    let mut old = node(3, Some(2), Role::User);
    old.content.replaced = true;
    let mut new = node(5, Some(2), Role::User);
    new.content.resend_of = Some(3);
    for node in [old.clone(), new] {
        m.apply(Event::NodeUpdated { node });
    }
    m.on_response(&Call::TurnRestore { node_id: 3 }, Ok(json!(old)));
    assert_eq!(m.standing(3), 5);
}

/// As with a send: the daemon has taken the edit and lets go of the app before it answers. The edit
/// is no draft any more, a second Enter would ask it a second time.
#[test]
fn an_edit_whose_answer_was_lost_comes_back_only_if_the_daemon_does_not_have_it() {
    let list = Call::NodeList { project_id: 1 };
    let lost = |stored: bool| {
        let mut m = model();
        let mut nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            node(3, Some(2), Role::User),
            node(4, Some(3), Role::Assistant),
        ];
        nodes[2].content.text = "go".into();
        m.on_response(&list, Ok(json!(nodes)));
        m.select(Some(4));
        let calls = m.resend_edited(3, "go on");
        assert!(
            matches!(calls[..], [Call::TurnResend { node_id: 3, .. }]),
            "{calls:?}"
        );
        m.batch_tokens(&calls);
        m.on_lost(9, &calls[0]);
        m.on_closed("socket closed");
        m.on_connected();
        if stored {
            nodes[2].content.replaced = true;
            let mut new = node(5, Some(2), Role::User);
            new.content.text = "go on".into();
            new.content.resend_of = Some(3);
            nodes.push(new);
            nodes.push(node(6, Some(5), Role::Assistant));
        }
        m.on_response(&list, Ok(json!(nodes)));
        // Once: a later list changes nothing.
        let told = (m.prompt.text.clone(), m.resend, m.returned.len());
        m.on_response(&list, Ok(json!(m.nodes)));
        assert_eq!(
            told,
            (m.prompt.text.clone(), m.resend, m.returned.len()),
            "once"
        );
        if stored {
            assert_eq!(m.selected, Some(6), "as if it had been answered");
            assert_eq!(m.undo(), [Call::TurnRestore { node_id: 3 }]);
        }
        told
    };
    let (text, resend, returned) = lost(false);
    assert!(text == "go on" && resend == Some(3) || returned == 1);
    assert_eq!(lost(true), (String::new(), None, 0));
}

/// An edit of a message that is itself an edit is another attempt at the first one.
#[test]
fn an_edit_of_an_edit_whose_answer_was_lost_is_found() {
    let list = Call::NodeList { project_id: 1 };
    let mut m = model();
    let edit = |id, text: &str| {
        let mut n = node(id, Some(2), Role::User);
        n.content.resend_of = Some(3);
        n.content.text = text.into();
        n
    };
    let mut nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, Some(2), Role::User),
        edit(5, "one"),
    ];
    nodes[2].content.replaced = true;
    m.on_response(&list, Ok(json!(nodes)));
    let calls = m.resend_edited(5, "two");
    m.batch_tokens(&calls);
    m.on_lost(9, &calls[0]);
    m.on_closed("socket closed");
    m.on_connected();
    nodes[3].content.replaced = true;
    nodes.push(edit(7, "two"));
    m.on_response(&list, Ok(json!(nodes)));
    assert!(m.prompt.text.is_empty() && m.returned.is_empty());
    assert_eq!(m.undo(), [Call::TurnRestore { node_id: 5 }]);
}

/// The model after `call` was lost with its connection, connected again.
fn lost_and_back(mut m: Model, call: &Call) -> Model {
    m.batch_tokens(std::slice::from_ref(call));
    lose(m, call)
}

fn lose(mut m: Model, call: &Call) -> Model {
    m.on_lost(9, call);
    m.on_closed("socket closed");
    connect_again(&mut m);
    let nodes = json!(m.nodes);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(nodes));
    m
}

#[test]
fn a_side_question_whose_answer_was_lost_comes_back_only_if_the_daemon_does_not_have_it() {
    let list = Call::AsideList { project_id: 1 };
    let ask = Call::AsideAsk {
        node_id: 2,
        prompt: "why?".into(),
    };
    let asked = |id| {
        let mut a = aside(id, Some(2), NodeStatus::Streaming);
        a.question = "why?".into();
        a
    };
    let back = |there: Value, seen: bool| {
        let mut m = model();
        m.on_response(&list, Ok(json!([asked(4)])));
        m.batch_tokens(std::slice::from_ref(&ask));
        if seen {
            m.apply(Event::AsideUpdated { aside: asked(5) });
        }
        let mut m = lose(m, &ask);
        assert!(m.refused_asks.is_empty(), "not known yet");
        m.on_response(&list, Ok(there.clone()));
        let back = std::mem::take(&mut m.refused_asks);
        m.on_response(&list, Ok(there));
        assert!(m.refused_asks.is_empty(), "once");
        back
    };
    let both = json!([asked(5), asked(4)]);
    assert_eq!(back(both.clone(), false), []);
    // The daemon tells of the aside before it answers.
    assert_eq!(back(both, true), []);
    // The same words asked there before are not this question.
    assert_eq!(back(json!([asked(4)]), false), [(2, "why?".into())]);
}

/// Nothing of these goes back to a box: the lists say whether they can be done again.
#[test]
fn a_btw_made_a_branch_whose_answer_was_lost_is_not_made_one_twice() {
    let list = Call::AsideList { project_id: 1 };
    let branch = Call::AsideBranch { aside_id: 5 };
    for taken in [true, false] {
        let mut a = aside(5, Some(2), NodeStatus::Done);
        let mut m = model();
        m.on_response(&list, Ok(json!([a])));
        assert_eq!(m.aside_branch(5), std::slice::from_ref(&branch));
        let mut m = lost_and_back(m, &branch);
        a.branch_node_id = taken.then_some(4);
        m.on_response(&list, Ok(json!([a])));
        m.select(Some(1));
        match taken {
            true => {
                assert_eq!(m.aside_branch(5), []);
                assert_eq!(m.selected, Some(4));
            }
            false => assert_eq!(m.aside_branch(5), std::slice::from_ref(&branch)),
        }
    }
}

#[test]
fn a_shell_told_whose_answer_was_lost_is_told_only_if_the_daemon_says_so() {
    let shell = |told| {
        json!([{"id": 7, "project_id": 1, "chat_id": 1, "parent_node_id": 2, "tool_call_id": "t", "command": "ls",
            "status": "done", "started_at": 1, "told": told}])
    };
    let list = Call::ShellList { node_id: 1 };
    for taken in [true, false] {
        let mut m = model();
        m.on_response(&list, Ok(shell(false)));
        assert!(m.shell(7).is_some());
        let tell = m.tell_shell(7).remove(0);
        let mut m = lost_and_back(m, &tell);
        assert_eq!(m.shells_request(1), Some(list.clone()), "read again");
        m.on_response(&list, Ok(shell(taken)));
        let s = m.shell(7).unwrap().clone();
        assert_eq!((s.told, m.shell_told_by_user(&s)), (taken, taken));
        assert!(m.returned.is_empty());
    }
}

/// The card of a request whose answer was lost: gone if the daemon has it, else it asks again. All
/// its questions had an answer, so no key did anything on it any more.
#[test]
fn an_answer_to_a_card_that_was_lost_is_given_again_only_if_the_daemon_does_not_have_it() {
    let question = |q: &str| {
        json!({"question": q, "header": "h", "options": [
            {"label": "A", "description": ""}, {"label": "B", "description": ""}]})
    };
    let input = json!({"questions": [question("one?"), question("two?")]});
    let ask = permission("r1", "AskUserQuestion", input);
    for taken in [true, false] {
        let mut m = model();
        m.apply(Event::ControlRequest(ask.clone()));
        let calls = press(&mut m, &["1", "2"]);
        assert!(
            matches!(calls[..], [Call::PermissionRespond { .. }]),
            "{calls:?}"
        );
        m.on_lost(9, &calls[0]);
        m.on_closed("socket closed");
        let waiting = if taken { json!([]) } else { json!([ask]) };
        read_again(&mut m, waiting);
        assert_eq!(m.permissions.is_empty(), taken);
        if !taken {
            assert_eq!(m.question_index(), 1, "the last question again");
            assert_eq!(press(&mut m, &["2"]), calls);
        }
    }
}

#[test]
fn a_reason_for_a_no_that_was_lost_is_there_again_only_if_the_request_still_waits() {
    let ask = permission("r1", "Bash", json!({}));
    for taken in [true, false] {
        let mut m = model();
        m.apply(Event::ControlRequest(ask.clone()));
        let calls = m.deny_with_reply("r1", "not there");
        m.on_lost(9, &calls[0]);
        m.on_closed("socket closed");
        read_again(&mut m, if taken { json!([]) } else { json!([ask]) });
        let reason = (!taken).then(|| "not there".to_string());
        assert_eq!(m.take_lost_reason("r1"), reason);
        assert_eq!(m.take_lost_reason("r1"), None, "once");
    }
}

/// The answers of a card in the user's words, when the last one got lost: the card has them again, or
/// they are in the chat's box, or the daemon had them.
#[test]
fn lost_answers_in_words_come_back_with_their_card_or_go_to_the_box() {
    use clerse_protocol::PermissionOutcome::{self, Allowed, Cancelled, Pending};
    let question = |q: &str| json!({"question": q, "options": [{"label": "A"}]});
    let input = json!({"questions": [question("one?"), question("two?")]});
    let mut ask = permission("r1", "AskUserQuestion", input);
    ask.tool_use_id = Some("t1".into());
    let list = Call::NodeList { project_id: 1 };
    let nodes = |outcome: PermissionOutcome, status| {
        let mut reply = node(2, Some(1), Role::Assistant);
        reply.status = status;
        reply.content.tools = vec![clerse_protocol::ToolCall {
            id: "t1".into(),
            permission: Some(clerse_protocol::ToolPermission {
                outcome,
                requested_at: 1,
                resolved_at: None,
                message: None,
            }),
            ..Default::default()
        }];
        vec![node(1, None, Role::User), reply]
    };
    let lost = |written: bool| {
        let mut m = model();
        m.apply(Event::ControlRequest(ask.clone()));
        m.answer_in_words("r1", 0, "mine");
        let calls = m.answer_in_words("r1", 1, "too");
        match written {
            true => m.on_lost(9, &calls[0]),
            false => m.on_never_written(9, &calls[0]),
        }
        m.on_disconnected("gone");
        assert_eq!(m.returned, [], "not known yet");
        (m, calls)
    };
    let both = || vec![(2, crate::chat::queue::Message::from("mine\n\ntoo"))];
    for written in [true, false] {
        // It still waits.
        let (mut m, calls) = lost(written);
        read_again(&mut m, json!([ask]));
        m.on_response(&list, Ok(json!(nodes(Pending, NodeStatus::Streaming))));
        assert_eq!((m.returned.len(), m.question_index()), (0, 1));
        assert_eq!(m.take_lost_reason("r1").as_deref(), Some("too"));
        assert_eq!(m.answer_in_words("r1", 1, "too"), calls);
        // It ended with the daemon.
        let (mut m, _) = lost(written);
        read_again(&mut m, json!([]));
        m.on_response(&list, Ok(json!(nodes(Cancelled, NodeStatus::Error))));
        assert_eq!(m.returned, both());
        assert_eq!(m.take_lost_reason("r1"), None);
    }
    // The daemon had it, and says so at once or with the end of the reply.
    let (mut m, _) = lost(true);
    read_again(&mut m, json!([]));
    m.on_response(&list, Ok(json!(nodes(Allowed, NodeStatus::Streaming))));
    assert_eq!((m.returned.len(), m.lost_answers.len()), (0, 0));
    for (outcome, back) in [(Allowed, vec![]), (Cancelled, both())] {
        let (mut m, _) = lost(true);
        read_again(&mut m, json!([]));
        m.on_response(&list, Ok(json!(nodes(Pending, NodeStatus::Streaming))));
        assert_eq!((m.returned.len(), m.lost_answers.len()), (0, 1));
        let node = nodes(outcome, NodeStatus::Done).remove(1);
        m.apply(Event::NodeUpdated { node });
        assert_eq!((m.returned, m.lost_answers.len()), (back, 0));
    }
    // It was listed as waiting, and the daemon came to the lost answer after that.
    let (mut m, _) = lost(true);
    read_again(&mut m, json!([ask]));
    m.on_response(&list, Ok(json!(nodes(Pending, NodeStatus::Streaming))));
    m.apply(Event::PermissionResolved {
        request_id: "r1".into(),
        node_id: Some(2),
        agent_id: None,
        allowed: true,
        reason: "allowed".into(),
        outcome: Some(Allowed),
        resolved_at: Some(5),
        message: None,
        tool_use_id: Some("t1".into()),
    });
    assert_eq!((m.returned.len(), m.permissions.len()), (0, 0));
}

/// The meter kept the number of the reply before it: the event that says it is stored was missed.
#[test]
fn the_context_of_a_reply_that_ended_in_a_gap_is_read_with_the_reload() {
    let list = Call::NodeList { project_id: 1 };
    let mut m = model();
    let mut nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, Some(2), Role::User),
        node(4, Some(3), Role::Assistant),
    ];
    nodes[3].status = NodeStatus::Streaming;
    let none = m.on_response(&list, Ok(json!(nodes)));
    assert!(none.is_empty(), "{none:?}");
    m.on_closed("socket closed");
    m.on_connected();
    nodes[3].status = NodeStatus::Done;
    let usage = Call::ContextUsage { node_id: 4 };
    assert_eq!(m.on_response(&list, Ok(json!(nodes))), [usage]);
}

/// The meters were empty until one was clicked, although the daemon knows the numbers.
#[test]
fn the_context_of_every_window_is_read_when_a_workspace_opens() {
    let mut m = Model::new("/p");
    m.on_connected();
    m.project = Some(1);
    let mut nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, Some(2), Role::User),
        node(4, Some(3), Role::Assistant),
        node(5, Some(2), Role::User),
        node(6, Some(5), Role::Assistant),
        node(7, None, Role::User),
        node(8, Some(7), Role::Assistant),
    ];
    nodes[3].status = NodeStatus::Error;
    nodes[4].content.branch_head = true;
    nodes[7].status = NodeStatus::Streaming;
    let list = Call::NodeList { project_id: 1 };
    let asked = |calls: Vec<Call>| {
        let of = |c: &Call| match c {
            Call::ContextUsage { node_id } => Some(*node_id),
            _ => None,
        };
        calls.iter().filter_map(of).collect::<Vec<_>>()
    };
    // Of the chat its failed reply and the whole one before it, which the branch goes on from too;
    // the reply that runs says its own when it ends.
    assert_eq!(asked(m.on_response(&list, Ok(json!(nodes)))), [2, 4, 6]);
    assert!(
        asked(m.on_response(&list, Ok(json!(nodes)))).is_empty(),
        "once"
    );
}

/// REV2 D13: a list that is refused, or does not read, is not an empty canvas.
#[test]
fn a_list_that_does_not_read_keeps_what_is_shown_and_is_asked_once_more() {
    let mut m = model();
    let list = Call::NodeList { project_id: 1 };
    let again = m.on_response(&list, Ok(json!([{"id": "?"}])));
    assert_eq!(again, std::slice::from_ref(&list));
    assert_eq!(m.nodes.len(), 4);
    assert!(m.status_is_error());
    let refused = Err(rpc(ErrorCode::Internal));
    assert_eq!(m.on_response(&list, refused.clone()), [], "once");
    m.on_response(&list, Ok(json!([node(1, None, Role::User)])));
    assert_eq!(m.nodes.len(), 1);
    assert_eq!(m.on_response(&list, refused), [list]);
}

/// The answers up to the open workspace's nodes, from a daemon in which `waiting` wait.
fn read_again(m: &mut Model, waiting: Value) {
    connect_again(m);
    m.on_response(&Call::EventsSubscribe { project_id: 1 }, Ok(waiting));
}

/// The daemon lets go of an app that missed events; it is back at once, and nothing tells of it.
#[test]
fn a_card_stays_while_a_lost_connection_is_made_again_at_once() {
    let mut m = model();
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    m.apply(Event::ControlRequest(permission("r2", "Bash", json!({}))));
    m.status = "as it was".into();
    m.on_closed("socket closed");
    m.on_unreachable(NoDaemon::Down("no room".into()));
    assert_eq!((m.permissions.len(), m.mode), (2, Mode::Modal));
    assert_eq!((m.status.as_str(), m.is_away()), ("as it was", false));
    // One was answered while nobody listened, and one is new.
    let there = json!([
        permission("r2", "Bash", json!({})),
        permission("r3", "Bash", json!({}))
    ]);
    read_again(&mut m, there);
    let nodes = json!(m.nodes);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(nodes));
    let ids: Vec<_> = m.permissions.iter().map(|r| &r.request_id[..]).collect();
    assert_eq!((ids, m.mode), (vec!["r2", "r3"], Mode::Modal));
    m.on_late();
    assert_eq!(m.status, "as it was");
}

#[test]
fn a_reload_that_takes_longer_than_a_second_is_told() {
    let list = Call::NodeList { project_id: 1 };
    // No daemon.
    let mut m = model();
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    m.on_closed("socket closed");
    m.on_late();
    assert!(m.is_away() && m.permissions.is_empty());
    assert!(m.status.contains("reconnecting"), "{}", m.status);
    m.on_unreachable(NoDaemon::Down("no room".into()));
    assert_eq!(m.status, "no room");
    // One, and a workspace that takes long to read.
    let mut m = model();
    let nodes = json!(m.nodes);
    m.on_closed("socket closed");
    read_again(&mut m, json!([]));
    m.on_late();
    assert_eq!((m.status.as_str(), m.is_away()), (READING, false));
    m.on_response(&list, Ok(nodes));
    assert_eq!(m.status, "");
}

/// A project's running state from before the gap goes with its list, which has the newer one.
#[test]
fn what_ran_before_a_gap_shows_until_the_project_is_read_again() {
    let mut m = model();
    m.apply(Event::ProjectActivity {
        project_id: 1,
        running_since: Some(5),
    });
    m.on_closed("socket closed");
    read_again(&mut m, json!([]));
    assert_eq!(m.activity.get(&1), Some(&Some(5)));
    let nodes = json!(m.nodes);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(nodes));
    assert_eq!(m.activity.get(&1), None);
}

#[test]
fn a_piece_that_came_after_a_gap_waits_for_the_list() {
    let mut have = "one".to_string();
    push_new(&mut have, " three", Some(7));
    assert_eq!(have, "one");
    push_new(&mut have, "e two", Some(2));
    push_new(&mut have, "!", None);
    assert_eq!(have, "one two!");

    let mut m = model();
    let think = |index, text: &str, offset| Event::ThinkingDelta {
        node_id: 2,
        index,
        text: text.into(),
        offset: Some(offset),
        started_at: None,
    };
    m.apply(think(0, "late", 9));
    let thinking = |m: &Model| m.nodes[m.index_of(2).unwrap()].content.thinking.clone();
    assert!(thinking(&m).is_empty());
    m.apply(think(0, "early", 0));
    assert_eq!(thinking(&m)[0].text, "early");
}

/// Every other end of a request is the user's answer, and the tool's line shows that.
#[test]
fn an_ask_that_ended_by_itself_is_said_in_the_window_that_asked() {
    use PermissionOutcome::{Allowed, Cancelled, Deferred, Denied, TimedOut};
    let after = |outcome, reason: &str, message: Option<&str>| {
        let mut m = model();
        m.status = "as it was".into();
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        m.apply(Event::PermissionResolved {
            request_id: "r1".into(),
            node_id: None,
            agent_id: None,
            allowed: outcome == Allowed,
            reason: reason.into(),
            tool_use_id: None,
            outcome: Some(outcome),
            resolved_at: Some(9),
            message: message.map(str::to_owned),
        });
        (m.status.clone(), m.status_scope())
    };
    for (outcome, reason, message) in [
        (Allowed, "allowed", None),
        (Allowed, "Bash is always allowed for this project", None),
        (Denied, "denied", None),
        (Denied, "use rg", Some("use rg")),
        (Deferred, "deferred", None),
    ] {
        let as_it_was = ("as it was".to_owned(), None);
        assert_eq!(after(outcome, reason, message), as_it_was, "{reason}");
    }
    for (outcome, reason) in [(TimedOut, "timed out"), (Cancelled, "no longer asked")] {
        // The request of `permission` is node 2's.
        let said = (format!("denied: {reason}"), Some(2));
        assert_eq!(after(outcome, reason, None), said);
    }
}

/// The agent decides what the user was to choose, and nothing that needed their permission.
#[test]
fn a_question_nobody_answered_says_who_decides() {
    use clerse_protocol::Allow;
    for (allow, says) in [
        (Allow::Once, "no answer in time: the agent decides"),
        (Allow::No, "denied: timed out"),
    ] {
        let mut m = model();
        let input = json!({"questions": [{"question": "Which?", "options": [{"label": "A"}]}]});
        let mut ask = permission("q", "AskUserQuestion", input);
        ask.allow = allow;
        m.apply(Event::ControlRequest(ask));
        m.apply(Event::PermissionResolved {
            request_id: "q".into(),
            node_id: None,
            agent_id: None,
            allowed: false,
            reason: "timed out".into(),
            tool_use_id: None,
            outcome: Some(PermissionOutcome::TimedOut),
            resolved_at: Some(9),
            message: None,
        });
        assert_eq!(m.status, says);
    }
}

/// A new note from a menu is a step: `u` took back the one before it instead. A View made with
/// something in it is none: the daemon may have handed back one that stood already.
#[test]
fn u_takes_back_a_new_note() {
    let mut m = model();
    m.connected = true;
    m.view = View::Canvas;
    let make = |text: Option<&str>| {
        let mut item = clerse_protocol::ViewItem {
            kind: clerse_protocol::ViewKind::Note,
            title: "note".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: text.map(Into::into),
            media_type: None,
            data: None,
        };
        if text == Some("fn main() {}") {
            item.kind = clerse_protocol::ViewKind::File;
        }
        Call::ViewCreate {
            project_id: 1,
            node_id: None,
            linked_id: None,
            state: Default::default(),
            item,
        }
    };
    let answered = |m: &mut Model, call: &Call, id: i64| {
        let Call::ViewCreate { item, .. } = call else {
            unreachable!()
        };
        let view = json!({"id": id, "project_id": 1, "node_id": null, "linked_id": null,
            "state": "open", "item": item, "created_at": 0, "updated_at": 0});
        m.on_response(call, Ok(view));
        assert!(m.views.iter().any(|v| v.id == id), "read");
    };
    answered(&mut m, &make(Some("")), 7);
    answered(&mut m, &make(Some("fn main() {}")), 8);
    assert_eq!(m.undo(), [Call::ViewDelete { view_id: 7 }]);
    assert_eq!(m.status, "undid new note");
    assert_eq!(m.redo(), [Call::ViewRestore { view_id: 7 }]);
}
