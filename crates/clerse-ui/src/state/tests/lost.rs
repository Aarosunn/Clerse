use super::*;
use crate::hub::live::Click;
use crate::undo::Surface;
use clerse_protocol::{Collection, Decision, ItemState};

const NODES: Call = Call::NodeList { project_id: 1 };

fn go_out(m: &mut Model, first: u64, calls: &[Call]) {
    let tokens = m.batch_tokens(calls);
    for (i, t) in tokens.into_iter().enumerate() {
        m.on_sent(first + i as u64, t);
    }
}

fn breaks(m: &mut Model, first: u64, calls: &[Call]) {
    for (i, c) in calls.iter().enumerate() {
        m.on_lost(first + i as u64, c);
    }
    m.on_closed("gone");
}

fn not_sent(m: &mut Model, calls: &[Call]) -> Vec<bool> {
    let tokens = m.batch_tokens(calls);
    (calls.iter().zip(tokens))
        .map(|(c, t)| {
            let again = m.on_unwritten(c, t);
            m.not_connected(c, again);
            again
        })
        .collect()
}

fn rename(m: &mut Model, name: &str) -> Vec<Call> {
    m.name_thread("rename", 1, name.into(), None)
}

fn title(m: &Model) -> Option<&str> {
    m.any_node(1)?.content.title.as_deref()
}

fn nodes(m: &Model, name: Option<&str>) -> Value {
    let mut all = m.nodes.clone();
    let c = &mut all.iter_mut().find(|n| n.id == 1).unwrap().content;
    c.title = name.map(str::to_string);
    c.title_by = name.map(|_| clerse_protocol::Author::Owner);
    json!(all)
}

fn changes(calls: Vec<Call>) -> Vec<Call> {
    let read = |c: &Call| {
        let m = method_name(c);
        m.ends_with(".list") || m.ends_with(".get") || m == "context.usage"
    };
    calls.into_iter().filter(|c| !read(c)).collect()
}

fn back(m: &mut Model, nodes: Value) -> Vec<Call> {
    connect_again(m);
    changes(m.on_response(&NODES, Ok(nodes)))
}

#[test]
fn a_name_that_did_not_arrive_goes_out_again_once() {
    let mut m = model();
    let calls = rename(&mut m, "Planner");
    go_out(&mut m, 1, &calls);
    let old = nodes(&m, None);
    breaks(&mut m, 1, &calls);
    assert_eq!(title(&m), Some("Planner"), "the screen does not go back");
    assert_eq!(back(&mut m, old.clone()), calls);
    assert_eq!(title(&m), Some("Planner"));
    assert_eq!(changes(m.on_response(&NODES, Ok(old))), []);
    let named = nodes(&m, Some("Planner"))[0].clone();
    m.on_response(&calls[0], Ok(named));
    assert!(m.again.is_empty());
    assert_eq!(m.undo().len(), 1);
    assert_eq!(m.undo(), []);
}

#[test]
fn a_name_that_arrived_is_not_sent_again() {
    let mut m = model();
    let calls = rename(&mut m, "Planner");
    go_out(&mut m, 1, &calls);
    breaks(&mut m, 1, &calls);
    let new = nodes(&m, Some("Planner"));
    assert_eq!(back(&mut m, new), []);
    assert!(m.again.is_empty());
    assert_eq!(m.undo().len(), 1);
    assert_eq!(m.undo(), []);
}

#[test]
fn another_windows_newer_name_stays_and_is_said() {
    let mut m = model();
    let calls = rename(&mut m, "Planner");
    go_out(&mut m, 1, &calls);
    breaks(&mut m, 1, &calls);
    let theirs = nodes(&m, Some("Theirs"));
    assert_eq!(back(&mut m, theirs), []);
    assert_eq!(title(&m), Some("Theirs"));
    let said = "the name of a chat was changed in another window too: that stays, not Planner";
    assert_eq!(m.status, said);
    assert!(!m.undo.can_undo(Surface::Canvas(1)), "it did not happen");
}

#[test]
fn the_newest_name_wins_over_our_older_one_and_an_agents() {
    let mut m = model();
    let first = rename(&mut m, "One");
    go_out(&mut m, 1, &first);
    let second = rename(&mut m, "Two");
    go_out(&mut m, 2, &second);
    breaks(&mut m, 1, &[first[0].clone(), second[0].clone()]);
    let one = nodes(&m, Some("One"));
    assert_eq!(back(&mut m, one), second);

    let mut m = model();
    let calls = rename(&mut m, "Mine");
    m.on_disconnected("gone");
    assert_eq!(not_sent(&mut m, &calls), [true]);
    let mut auto = nodes(&m, Some("Auto"));
    auto[0]["content"]["title_by"] = json!("agent");
    assert_eq!(back(&mut m, auto), calls);
    assert_eq!(title(&m), Some("Mine"));
}

#[test]
fn a_name_taken_back_without_a_daemon_changes_nothing() {
    let mut m = model();
    m.on_disconnected("gone");
    let old = nodes(&m, None);
    let calls = rename(&mut m, "Planner");
    assert_eq!(not_sent(&mut m, &calls), [true]);
    assert_eq!(title(&m), Some("Planner"));
    assert_eq!(
        m.status,
        "not connected — it goes out when the daemon is back"
    );
    let undo = m.undo();
    assert_eq!(not_sent(&mut m, &undo), [true]);
    assert_eq!(title(&m), None);
    assert_eq!(back(&mut m, old), []);
    assert_eq!(m.redo(), calls, "the step is still there");
}

#[test]
fn a_name_waits_for_its_own_workspace() {
    let mut m = model();
    m.projects.push(project(2, "b"));
    let calls = rename(&mut m, "Planner");
    go_out(&mut m, 1, &calls);
    let old = nodes(&m, None);
    m.open_project(2);
    breaks(&mut m, 1, &calls);
    let asked = m.on_connected();
    assert!(asked.contains(&NODES), "{asked:?}");
    assert_eq!(changes(m.on_response(&NODES, Ok(old))), calls);
    assert_eq!(title(&m), Some("Planner"));
}

#[test]
fn a_name_refused_when_it_goes_again_is_back_in_its_field() {
    let mut m = model();
    let calls = rename(&mut m, "Planner");
    go_out(&mut m, 1, &calls);
    let old = nodes(&m, None);
    breaks(&mut m, 1, &calls);
    assert_eq!(back(&mut m, old), calls);
    m.on_response(&calls[0], Err(rpc(ErrorCode::Internal)));
    assert_eq!((title(&m), m.status.as_str()), (None, "Boom"));
    assert!(!m.undo.can_undo(Surface::Canvas(1)));
    assert_eq!(m.names_back, [(1, false, "Planner".to_string())]);
}

fn hub() -> Model {
    let mut m = model();
    m.projects.push(project(2, "b"));
    let named = |(i, n): (usize, &str)| Collection {
        id: i as i64 + 1,
        name: n.into(),
        position: i as u32,
    };
    m.collections = ["Inbox", "Work"]
        .into_iter()
        .enumerate()
        .map(named)
        .collect();
    m.timeout_secs = Some(60);
    m.view = View::Menu;
    m
}

fn toast(m: &Model) -> &str {
    m.menu.toast_text().unwrap_or_default()
}

fn timeout(secs: u64) -> Call {
    Call::SettingsSet {
        scope: "global".into(),
        key: "permission_timeout_secs".into(),
        value: json!(secs),
    }
}

fn read_timeout() -> Call {
    Call::SettingsGet {
        scope: "global".into(),
        key: "permission_timeout_secs".into(),
    }
}

#[test]
fn an_archived_canvas_a_setting_and_a_collection_wait_for_the_daemon() {
    let mut m = hub();
    m.on_disconnected("gone");
    let archive = |state| Call::ProjectUpdateMany {
        updates: vec![clerse_protocol::ProjectPatch {
            project_id: 2,
            collection_id: None,
            state: Some(state),
        }],
    };
    let sent = m.perform(Action::Do {
        label: "archive 1 canvas".into(),
        undo: vec![archive(ItemState::Active)],
        redo: vec![archive(ItemState::Archived)],
    });
    assert_eq!(not_sent(&mut m, &sent), [true]);
    assert_eq!(
        toast(&m),
        "not connected — it goes out when the daemon is back"
    );
    assert_eq!(m.projects[1].state, ItemState::Archived);
    for secs in [70, 80] {
        let set = m.perform(Action::Send(Box::new(timeout(secs))));
        assert_eq!(not_sent(&mut m, &set), [true]);
    }
    assert_eq!(m.timeout_secs, Some(80));
    m.menu_click(Click::AddCollection);
    let add = press(&mut m, &["R", "enter"]);
    assert_eq!(not_sent(&mut m, &add), [true]);

    m.view = View::Canvas;
    let asked = m.on_connected();
    assert!(asked.contains(&read_timeout()) && asked.contains(&Call::CollectionList {}));
    let list = json!([project(1, "a"), project(2, "b")]);
    let next = changes(m.on_response(&Call::ProjectList {}, Ok(list)));
    let archived = Call::ProjectUpdate {
        project_id: 2,
        collection_id: None,
        state: Some(ItemState::Archived),
        rules_go: None,
    };
    assert!(next.contains(&archived), "{next:?}");
    assert_eq!(m.projects[1].state, ItemState::Archived);
    assert_eq!(m.on_response(&read_timeout(), Ok(json!(60))), [timeout(80)]);
    assert_eq!(m.timeout_secs, Some(80));
    let collections = json!(m.collections);
    assert_eq!(
        m.on_response(&Call::CollectionList {}, Ok(collections)),
        add
    );
}

#[test]
fn a_collection_that_was_made_is_not_made_again() {
    let mut m = hub();
    m.menu_click(Click::AddCollection);
    let add = press(&mut m, &["R", "enter"]);
    go_out(&mut m, 1, &add);
    breaks(&mut m, 1, &add);
    let mut all = m.collections.clone();
    all.push(Collection {
        id: 3,
        name: "R".into(),
        position: 2,
    });
    m.on_connected();
    assert_eq!(m.on_response(&Call::CollectionList {}, Ok(json!(all))), []);
    assert!(m.again.is_empty());
}

#[test]
fn another_windows_newer_setting_stays() {
    let mut m = hub();
    m.on_disconnected("gone");
    not_sent(&mut m, &[timeout(80)]);
    m.on_connected();
    assert_eq!(m.on_response(&read_timeout(), Ok(json!(45))), []);
    assert_eq!(m.timeout_secs, Some(45));
    assert_eq!(
        toast(&m),
        "a setting was changed in another window too: that stays"
    );
}

#[test]
fn a_refused_name_of_a_collection_is_in_its_field_again() {
    let mut m = hub();
    m.menu_click(Click::AddCollection);
    let add = press(&mut m, &["R", "enter"]);
    let taken = || {
        RpcError::new(
            ErrorCode::AlreadyExists,
            "a collection already has that name",
        )
    };
    m.on_response(&add[0], Err(taken()));
    let field = |m: &Model| (m.menu.editing, m.menu.text.clone());
    assert_eq!(field(&m), (Editing::Collection, "R".into()));
    assert_eq!(toast(&m), "A collection already has that name");

    let known = press(&mut m, &["backspace", "W", "o", "r", "k", "enter"]);
    assert_eq!(known, []);
    assert_eq!(field(&m), (Editing::Collection, "Work".into()));
    assert_eq!(toast(&m), "A collection already has that name");

    press(&mut m, &["escape"]);
    m.view = View::Canvas;
    m.on_response(&add[0], Err(taken()));
    assert_eq!(field(&m), (Editing::None, String::new()));
    m.view = View::Menu;
    m.menu_click(Click::AddCollection);
    assert_eq!(field(&m), (Editing::Collection, "R".into()));
}

#[test]
fn nothing_a_cli_may_do_is_sent_again() {
    let deny_and_stop = Call::SettingsSet {
        scope: "global".into(),
        key: "permission_on_timeout".into(),
        value: json!("continue"),
    };
    let all = [
        Call::PermissionRespond {
            request_id: "r".into(),
            decision: Decision::Allow,
            updated_input: None,
            message: None,
        },
        Call::ChatSetMode {
            node_id: 1,
            mode: clerse_protocol::PermissionMode::Bypass,
            account_id: None,
        },
        Call::AllowRuleRestore { rule_id: 1 },
        Call::AllowRuleDelete { rule_id: 1 },
        Call::FolderAnswer {
            project_id: 1,
            path: None,
            driver: Driver::Claude,
            answer: clerse_protocol::FolderChoice::Yes,
            seen: None,
        },
        deny_and_stop,
    ];
    for call in all {
        let one = std::slice::from_ref(&call);
        for away in [false, true] {
            let mut m = hub();
            if away {
                m.on_disconnected("gone");
                assert_eq!(not_sent(&mut m, one), [false], "{call:?}");
                assert_eq!(toast(&m), "not connected");
            } else {
                go_out(&mut m, 1, one);
                breaks(&mut m, 1, one);
            }
            let mut sent = m.on_connected();
            let lists = [
                (Call::ProjectList {}, json!([project(1, "a")])),
                (NODES, json!(m.nodes)),
                (Call::AllowRuleList {}, json!([])),
                (Call::FolderList {}, json!([])),
            ];
            for (list, value) in lists {
                sent.extend(m.on_response(&list, Ok(value)));
            }
            sent.retain(|c| method_name(c) == method_name(&call));
            assert_eq!(sent, [], "{away}");
        }
    }
}

#[test]
fn a_lost_click_is_said_only_if_it_was_not_done() {
    for done in [false, true] {
        let mut m = model();
        let delete = [Call::NodeDelete { node_id: 4 }];
        go_out(&mut m, 1, &delete);
        breaks(&mut m, 1, &delete);
        let mut nodes = m.nodes.clone();
        nodes.retain(|n| !done || n.id != 4);
        assert_eq!(back(&mut m, json!(nodes)), []);
        let not = m.status == "connection lost — not done: delete a branch";
        assert_eq!(not, !done, "{}", m.status);
    }
    let mut m = model();
    let answer = [Call::PermissionRespond {
        request_id: "r".into(),
        decision: Decision::Allow,
        updated_input: None,
        message: None,
    }];
    go_out(&mut m, 1, &answer);
    breaks(&mut m, 1, &answer);
    connect_again(&mut m);
    m.on_response(&Call::EventsSubscribe { project_id: 1 }, Ok(json!([])));
    assert_eq!(m.status, "connection lost — may not be done: your answer");
    for stored in [json!(null), json!(false)] {
        let mut m = model();
        let (scope, key) = (String::from("global"), String::from("questions_wait"));
        let get = Call::SettingsGet {
            scope: scope.clone(),
            key: key.clone(),
        };
        let value = json!(false);
        let set = [Call::SettingsSet { scope, key, value }];
        go_out(&mut m, 1, &set);
        breaks(&mut m, 1, &set);
        connect_again(&mut m);
        m.on_response(&get, Ok(stored.clone()));
        let not = m.status == "connection lost — not done: change a setting";
        assert_eq!(not, stored.is_null(), "{}", m.status);
    }
    let mut m = model();
    let calls = [
        Call::ChatClear { node_id: 1 },
        Call::ShellStop { shell_id: 1 },
    ];
    go_out(&mut m, 1, &calls);
    breaks(&mut m, 1, &calls);
    connect_again(&mut m);
    let said = "connection lost — may not be done: /clear, stop a shell";
    assert_eq!(m.status, said);
}

#[test]
fn a_lost_wipe_and_a_lost_undo_are_said_and_not_sent_again() {
    let wipe = |now| Call::ChatWipe {
        node_id: 1,
        keep_window: true,
        now,
    };
    let calls = [
        wipe(false),
        wipe(true),
        Call::ChatUnwipe { wipe_id: 5 },
        Call::WipeList {},
    ];
    let waits = |id: i64, chat: NodeId| {
        json!({"wipe_id": id, "node_id": chat, "heir_id": 90, "project_id": 1,
            "wiped_at": 0, "erase_at": 1})
    };
    let (not_wiped, not_back) = ("wipe a chat", "bring back a wiped chat");
    for (waiting, not_done) in [
        (json!([]), vec![not_wiped]),
        (json!([waits(5, 70)]), vec![not_wiped, not_back]),
        (json!([waits(6, 1)]), vec![]),
        (json!([waits(5, 70), waits(6, 1)]), vec![not_back]),
    ] {
        let mut m = model();
        go_out(&mut m, 1, &calls);
        breaks(&mut m, 1, &calls);
        let mut sent = m.on_connected();
        let lists = [
            (Call::ProjectList {}, json!([project(1, "a")])),
            (NODES, json!(m.nodes)),
        ];
        for (list, value) in lists {
            sent.extend(m.on_response(&list, Ok(value)));
        }
        assert!(!sent.iter().any(|call| calls.contains(call)), "{sent:?}");
        let erasing = "may not be done: erase a chat";
        let said = format!("connection lost — {erasing}");
        assert_eq!(m.status, said, "the list tells of the others");
        assert_eq!(m.wipes_request(), Some(Call::WipeList {}));
        assert_eq!(m.wipes_request(), None);
        m.on_response(&Call::WipeList {}, Ok(waiting));
        let said = match not_done.join(", ") {
            none if none.is_empty() => said,
            some => format!("connection lost — not done: {some}; {erasing}"),
        };
        assert_eq!(m.status, said);
    }
}

#[test]
fn a_lost_answer_about_a_folder_is_looked_for_at_that_folder() {
    let of_project = json!({"project_id": 1, "path": "/tmp/a", "answer": "no"});
    let of_repo = |answer: &str| json!({"path": "/repo", "answer": answer});
    let undone = "connection lost — not done: your answer about the folder";
    for (path, list, says) in [
        (Some("/repo"), json!([of_project]), undone),
        (Some("/repo"), json!([of_project, of_repo("yes")]), undone),
        (Some("/repo"), json!([of_repo("no")]), ""),
        (None, json!([of_repo("no")]), undone),
        (None, json!([of_project]), ""),
    ] {
        let mut m = model();
        let answer = [Call::FolderAnswer {
            project_id: 1,
            path: path.map(str::to_owned),
            driver: Driver::Claude,
            answer: clerse_protocol::FolderChoice::No,
            seen: None,
        }];
        go_out(&mut m, 1, &answer);
        breaks(&mut m, 1, &answer);
        connect_again(&mut m);
        m.on_response(&Call::FolderList {}, Ok(list.clone()));
        assert_eq!(m.status, says, "{path:?} in {list}");
    }
}

#[test]
fn a_step_that_does_more_than_set_values_does_not_go_again_in_part() {
    let mut m = model();
    let update = Call::ProjectUpdate {
        project_id: 1,
        collection_id: None,
        state: Some(ItemState::Archived),
        rules_go: None,
    };
    let mixed = vec![update, Call::ViewDelete { view_id: 7 }];
    let calls = m.act("mixed", vec![], mixed);
    go_out(&mut m, 1, &calls);
    breaks(&mut m, 1, &calls);
    assert!(m.again.is_empty());
}

#[test]
fn a_move_on_its_way_is_saved_again() {
    use clerse_protocol::CanvasLayout;
    let home = crate::canvas::section::Home::new((860., 900.), false);
    let layout = |x| CanvasLayout {
        sections: vec![home.layout(1, (x, 0.))],
        ..Default::default()
    };
    let get = Call::CanvasGet { project_id: 1 };
    let mut m = model();
    m.on_response(&get, Ok(json!(layout(0.))));
    let calls = m.set_layout(layout(50.), Some("move section"));
    go_out(&mut m, 1, &calls);
    breaks(&mut m, 1, &calls);
    connect_again(&mut m);
    assert_eq!(m.on_response(&get, Ok(json!(layout(0.)))), calls);
    assert_eq!(m.layout, Some(layout(50.)));
    m.on_response(&calls[0], Ok(Value::Null));
    assert_eq!(m.undo().len(), 1);
    assert_eq!(m.undo(), []);
}

#[test]
fn a_typed_path_that_got_lost_is_in_its_field() {
    let mut m = model();
    m.on_disconnected("gone");
    press(&mut m, &["ctrl-n"]);
    m.path_input.set("/srv/x");
    let add = press(&mut m, &["enter"]);
    assert_eq!(add.len(), 1);
    assert_eq!(not_sent(&mut m, &add), [false]);
    assert_eq!(
        (m.mode, m.path_input.text.as_str()),
        (Mode::AddProject, "/srv/x")
    );
}

#[test]
fn what_was_never_written_is_as_if_it_was_not_sent() {
    let mut m = model();
    let calls = [
        rename(&mut m, "Planner").remove(0),
        Call::ShellStop { shell_id: 1 },
        Call::PermissionRespond {
            request_id: "r".into(),
            decision: Decision::Allow,
            updated_input: None,
            message: None,
        },
        Call::TurnSend {
            node_id: 2,
            prompt: "hello".into(),
            options: Default::default(),
            attachments: vec![],
            goes_on: true,
        },
    ];
    go_out(&mut m, 1, &calls);
    for (i, c) in calls.iter().enumerate() {
        m.on_never_written(1 + i as u64, c);
    }
    assert_eq!(m.returned.len(), 1, "the message is in its box at once");
    m.on_closed("gone");
    assert_eq!(title(&m), Some("Planner"));
    let nodes = nodes(&m, None);
    assert_eq!(back(&mut m, nodes), [calls[0].clone()]);
    m.on_response(&Call::ProjectList {}, Ok(json!(m.projects)));
    m.on_response(&Call::EventsSubscribe { project_id: 1 }, Ok(json!([])));
    let said = "connection lost — not done: stop a shell, your answer";
    assert_eq!(m.status, said);
}

#[test]
fn a_daemon_that_does_not_read_is_said_until_it_does() {
    let mut m = model();
    m.on_stuck(true);
    let said = m.status.clone();
    assert!(
        m.status_is_error() && said.contains("does not answer"),
        "{said}"
    );
    m.on_stuck(false);
    assert_eq!(m.status, "");
    m.on_stuck(true);
    m.status = "message copied".into();
    m.on_stuck(false);
    assert_eq!(m.status, "message copied");
    m.on_stuck(true);
    m.on_closed("gone");
    connect_again(&mut m);
    assert_ne!(m.status, said);
}

fn new_project(m: &mut Model) -> Vec<Call> {
    m.menu_click(Click::New);
    let sent = press(m, &["w", "e", "b", "enter"]);
    let create = Call::ProjectCreate {
        name: Some("web".into()),
        collection_id: None,
    };
    assert_eq!(sent, [create]);
    sent
}

fn blank(id: i64, name: &str) -> Project {
    let mut p = project(id, name);
    p.home = Some(p.path.clone());
    p
}

fn creates(calls: &[Call]) -> bool {
    (calls.iter()).any(|c| matches!(c, Call::ProjectCreate { .. }))
}

#[test]
fn a_new_project_that_was_made_as_the_connection_broke_is_there_once() {
    for told_before in [false, true] {
        let mut m = hub();
        let sent = new_project(&mut m);
        go_out(&mut m, 1, &sent);
        let made = blank(3, "web");
        if told_before {
            m.apply(Event::ProjectUpdated {
                project: made.clone(),
            });
        }
        breaks(&mut m, 1, &sent);
        assert!(!creates(&m.on_connected()));
        let list = json!([project(1, "a"), project(2, "b"), made]);
        assert!(!creates(&m.on_response(&Call::ProjectList {}, Ok(list))));
        let named = m.projects.iter().filter(|p| p.name == "web").count();
        assert_eq!(named, 1);
        assert_eq!((toast(&m), m.menu.text.as_str()), ("", ""));
    }
}

#[test]
fn a_new_project_that_was_not_made_is_said_and_its_name_is_in_the_field_again() {
    let same_name = [
        blank(2, "web"),
        project(3, "web"),
        blank(3, "something else"),
    ];
    for other in same_name {
        let mut m = hub();
        m.projects = vec![project(1, "a"), blank(2, "web")];
        let sent = new_project(&mut m);
        go_out(&mut m, 1, &sent);
        breaks(&mut m, 1, &sent);
        assert_eq!(m.menu.text, "", "nobody knows yet");
        assert!(!creates(&m.on_connected()));
        let mut list = vec![project(1, "a"), blank(2, "web")];
        list.retain(|p| p.id != other.id);
        list.push(other);
        assert!(!creates(
            &m.on_response(&Call::ProjectList {}, Ok(json!(list)))
        ));
        assert_eq!(toast(&m), "connection lost — not done: add a canvas");
        assert_eq!(m.menu.text, "web");
        assert_eq!(press(&mut m, &["enter"]), sent);
    }
}

#[test]
fn a_new_project_without_a_daemon_keeps_its_name_in_the_field() {
    let mut m = hub();
    m.on_disconnected("gone");
    let sent = new_project(&mut m);
    assert_eq!(not_sent(&mut m, &sent), [false]);
    assert_eq!((toast(&m), m.menu.text.as_str()), ("not connected", "web"));
    assert!(!creates(&m.on_connected()));

    let mut m = hub();
    let sent = new_project(&mut m);
    go_out(&mut m, 1, &sent);
    m.on_never_written(1, &sent[0]);
    m.on_closed("gone");
    assert_eq!(m.menu.text, "web");
    assert!(!creates(&m.on_connected()));
    let list = json!([project(1, "a"), project(2, "b")]);
    m.on_response(&Call::ProjectList {}, Ok(list));
    assert_eq!(toast(&m), "connection lost — not done: add a canvas");
    assert_eq!(press(&mut m, &["enter"]), sent);
}

#[test]
fn a_chat_opened_while_away_that_finds_no_room_is_closed_again() {
    let mut m = model();
    for id in [20, 30] {
        let mut closed = node(id, None, Role::User);
        closed.content.off_canvas = true;
        m.upsert(closed);
    }
    let theirs = json!(m.nodes);
    m.select(Some(2));
    m.on_disconnected("gone");
    let mut opens = m.open_node(20);
    assert_eq!(not_sent(&mut m, &opens), [true]);
    let second = m.open_node(30);
    assert_eq!(not_sent(&mut m, &second), [true]);
    opens.extend(second);
    assert_eq!(back(&mut m, theirs.clone()), opens);
    go_out(&mut m, 1, &opens);
    for open in &opens {
        let full = RpcError::new(ErrorCode::CanvasFull, "the canvas is full");
        m.on_response(open, Err(full));
    }
    m.on_response(&NODES, Ok(theirs));
    assert_eq!([20, 30].map(|id| m.is_off_canvas(id)), [true, true]);
    assert_eq!(m.live_selected(), Some(4));
    assert_eq!(m.status, "The canvas is full");
}

#[test]
fn two_refused_opens_leave_the_user_in_an_open_chat_wherever_he_went_between() {
    for (last, refused, lands_in) in [(20, [20, 30], 2), (20, [30, 20], 2), (30, [30, 20], 2)] {
        let mut m = model();
        for id in [20, 30] {
            let mut closed = node(id, None, Role::User);
            closed.content.off_canvas = true;
            m.upsert(closed);
        }
        let theirs = json!(m.nodes);
        m.select(Some(2));
        m.on_disconnected("gone");
        let mut opens = m.open_node(20);
        assert_eq!(not_sent(&mut m, &opens), [true]);
        let second = m.open_node(30);
        assert_eq!(not_sent(&mut m, &second), [true]);
        opens.extend(second);
        assert_eq!(m.open_node(last), [], "it is open already");
        assert_eq!(back(&mut m, theirs), opens);
        go_out(&mut m, 1, &opens);
        for id in refused {
            let full = RpcError::new(ErrorCode::CanvasFull, "the canvas is full");
            let open = Call::ChatCanvas {
                node_id: id,
                off_canvas: false,
            };
            m.on_response(&open, Err(full));
        }
        let now = (m.is_off_canvas(20), m.is_off_canvas(30), m.live_selected());
        assert_eq!(now, (true, true, Some(lands_in)), "{last}, {refused:?}");
    }
}

#[test]
fn a_refused_open_never_leads_to_a_branch_hidden_with_its_closed_chat() {
    let mut m = model();
    for id in [20, 30] {
        let mut closed = node(id, None, Role::User);
        closed.content.off_canvas = true;
        m.upsert(closed);
    }
    let mut at_first_message = node(40, None, Role::User);
    at_first_message.content.branch_head = true;
    at_first_message.content.branch_of = Some(20);
    m.upsert(at_first_message);
    let theirs = json!(m.nodes);
    m.select(Some(2));
    m.on_disconnected("gone");
    let mut opens = m.open_node(20);
    assert_eq!(not_sent(&mut m, &opens), [true]);
    let second = m.open_node(30);
    assert_eq!(not_sent(&mut m, &second), [true]);
    opens.extend(second);
    assert_eq!(back(&mut m, theirs), opens);
    go_out(&mut m, 1, &opens);
    for open in &opens {
        let full = RpcError::new(ErrorCode::CanvasFull, "the canvas is full");
        m.on_response(open, Err(full));
    }
    assert_eq!([20, 30, 40].map(|id| m.is_off_canvas(id)), [true; 3]);
    assert_eq!(m.live_selected(), Some(4));
    m.select(Some(2));
    press(&mut m, &["G"]);
    assert_eq!(m.live_selected(), Some(4), "the last message that is drawn");
}

#[test]
fn a_chat_made_active_while_away_that_finds_no_room_is_archived_again() {
    let mut m = model();
    m.nodes[0].content.state = ItemState::Archived;
    let theirs = json!(m.nodes);
    let active = Call::ChatUpdate {
        node_id: 1,
        title: None,
        tab_named: None,
        description: None,
        by: clerse_protocol::Author::Owner,
        collection: None,
        state: Some(ItemState::Active),
    };
    m.on_disconnected("gone");
    let calls = std::slice::from_ref(&active);
    assert_eq!(not_sent(&mut m, calls), [true]);
    assert_eq!(back(&mut m, theirs.clone()), calls);
    go_out(&mut m, 1, calls);
    let full = RpcError::new(ErrorCode::CanvasFull, "the canvas is full");
    m.on_response(&active, Err(full));
    m.on_response(&NODES, Ok(theirs));
    assert_eq!(m.nodes[0].content.state, ItemState::Archived);
}
