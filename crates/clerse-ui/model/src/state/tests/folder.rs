use super::*;
use clerse_protocol::{FolderAnswered, FolderChoice};

fn send(node_id: NodeId, prompt: &str) -> Call {
    Call::TurnSend {
        node_id,
        prompt: prompt.into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    }
}

fn refuse(m: &mut Model, call: &Call) -> Vec<Call> {
    let why = RpcError::folder_question(clerse_protocol::Driver::Claude, "/tmp/a", "ask");
    m.on_response(call, Err(why))
}

fn get() -> Call {
    get_at("/tmp/a")
}

fn get_at(path: &str) -> Call {
    Call::FolderGet {
        project_id: 1,
        path: Some(path.into()),
        driver: clerse_protocol::Driver::Claude,
    }
}

fn claudes(path: &str) -> AskedFolder {
    (clerse_protocol::Driver::Claude, path.into())
}

fn record() -> Value {
    json!({"project_id": 1, "seen": "ab", "files": [".mcp.json"], "found": [], "problems": []})
}

fn click(m: &mut Model, claude: FolderChoice) -> Vec<Call> {
    let shown = 50;
    m.folder_request(shown);
    m.answer_folder(claudes("/tmp/a"), claude, shown + MODAL_GRACE_MS)
}

fn taken(claude: &str) -> Value {
    let mut record = record();
    record["answer"] = json!(claude);
    record
}

fn asked() -> Model {
    let mut m = model();
    assert_eq!(refuse(&mut m, &send(2, "go")), [get()]);
    assert!(m.folder_card(|_| true).is_none(), "nothing to show yet");
    assert_eq!(m.on_response(&get(), Ok(record())), []);
    m
}

#[test]
fn a_refused_send_waits_and_goes_out_with_the_answer() {
    let mut m = asked();
    assert!(m.prompt.text.is_empty() && m.returned.is_empty());
    assert_eq!(m.folder_card(|n| n == 2).unwrap().0, 2);
    assert!(m.folder_card(|n| n == 3).is_none(), "only in its window");
    let calls = click(&mut m, FolderChoice::No);
    let answer = Call::FolderAnswer {
        project_id: 1,
        path: Some("/tmp/a".into()),
        driver: clerse_protocol::Driver::Claude,
        answer: FolderChoice::No,
        seen: Some("ab".into()),
    };
    assert_eq!(calls, std::slice::from_ref(&answer));
    assert_eq!(click(&mut m, FolderChoice::Yes), [], "one click counts");
    assert_eq!(m.on_response(&answer, Ok(taken("no"))), [send(2, "go")]);
    assert!(m.folder_card(|_| true).is_none());
    assert_eq!(m.folders.len(), 1);
}

#[test]
fn a_question_about_no_known_cli_gives_the_message_back() {
    use clerse_protocol::Driver;
    for about in [None, Some(Driver::Unknown), Some(Driver::Codex)] {
        let mut m = model();
        let mut why = RpcError::new(ErrorCode::FolderQuestion, "say first");
        why.driver = about;
        assert_eq!(m.on_response(&send(2, "go"), Err(why)), [], "{about:?}");
        assert_eq!(m.returned, [(2, "go".into())], "{about:?}");
        assert!(m.status.contains("Say first"), "{}", m.status);
        assert!(m.folder_asks.is_empty());
    }
}

#[test]
fn one_answer_lets_every_window_go_in_order() {
    let mut m = asked();
    let retry = Call::TurnResend {
        node_id: 3,
        prompt: None,
        options: Default::default(),
    };
    assert_eq!(refuse(&mut m, &retry), []);
    assert_eq!(refuse(&mut m, &send(2, "and more")), []);
    let told = FolderAnswered {
        project_id: 1,
        path: Some("/tmp/a".into()),
        driver: clerse_protocol::Driver::Claude,
        answer: FolderChoice::Yes,
    };
    assert_eq!(
        m.folder_answered(told.clone()),
        [send(2, "go\n\nand more"), retry]
    );
    assert_eq!(m.folder_answered(told), [], "never twice");
}

#[test]
fn another_clients_answer_found_on_reading_sends_at_once() {
    let mut m = model();
    refuse(&mut m, &send(2, "go"));
    let mut answered = record();
    answered["answer"] = json!("yes");
    assert_eq!(m.on_response(&get(), Ok(answered)), [send(2, "go")]);
}

#[test]
fn not_now_gives_back_what_waits_in_that_window_only() {
    let mut m = asked();
    refuse(&mut m, &send(4, "other"));
    let edit = Call::TurnResend {
        node_id: 3,
        prompt: Some("edited".into()),
        options: Default::default(),
    };
    refuse(&mut m, &edit);
    let waits = |m: &Model, at| m.folder_waits(|n| n == at);
    assert_eq!(
        [2, 3, 4].map(|n| waits(&m, n)),
        [["go"], ["edited"], ["other"]]
    );
    assert!(m.folder_not_now(|n| n == 2));
    assert!(waits(&m, 2).is_empty());
    assert_eq!(m.returned, [(2, "go".into())]);
    assert!(!m.folder_not_now(|n| n == 2));
    m.select(Some(3));
    assert!(m.folder_not_now(|n| n == 3));
    assert_eq!((m.prompt.text.as_str(), m.resend), ("edited", Some(3)));
    assert!(m.folder_card(|n| n == 4).is_some());
}

#[test]
fn a_lost_connection_or_a_failed_read_gives_everything_back() {
    let mut m = asked();
    click(&mut m, FolderChoice::Yes);
    m.on_disconnected("gone");
    assert_eq!(m.returned, [(2, "go".into())]);
    assert!(m.folder_card(|_| true).is_none());

    let mut m = model();
    refuse(&mut m, &send(2, "go"));
    m.on_response(&get(), Err(RpcError::new(ErrorCode::Internal, "disk")));
    assert_eq!(m.returned, [(2, "go".into())]);
}

#[test]
fn a_failed_answer_can_be_given_again() {
    let mut m = asked();
    let call = click(&mut m, FolderChoice::Yes).remove(0);
    assert!(!m.folder_not_now(|_| true), "it is on its way");
    m.on_response(&call, Err(RpcError::new(ErrorCode::Internal, "disk")));
    assert_eq!(click(&mut m, FolderChoice::Yes), [call]);
}

#[test]
fn a_yes_that_came_too_late_shows_what_the_files_hold_now() {
    let mut m = asked();
    let call = click(&mut m, FolderChoice::Yes).remove(0);
    let mut now = record();
    now["seen"] = json!("cd");
    now["changed"] = json!([".mcp.json changed"]);
    assert_eq!(m.on_response(&call, Ok(now)), [], "nothing goes out");
    let (_, card, _) = m.folder_card(|n| n == 2).unwrap();
    assert_eq!(
        card.parts[0].label.as_ref(),
        "Why it asks again: .mcp.json changed"
    );
    assert_eq!(
        m.answer_folder(claudes("/tmp/a"), FolderChoice::Yes, 1000),
        []
    );
    m.folder_request(1000);
    assert_eq!(
        m.answer_folder(claudes("/tmp/a"), FolderChoice::Yes, 1200),
        []
    );
    let again = m.answer_folder(claudes("/tmp/a"), FolderChoice::Yes, 1000 + MODAL_GRACE_MS);
    let [Call::FolderAnswer { seen, .. }] = &again[..] else {
        panic!("{again:?}");
    };
    assert_eq!(seen.as_deref(), Some("cd"));
}

#[test]
fn every_call_that_starts_a_turn_waits_with_the_card_in_its_window() {
    let mut m = model();
    let shell = json!({"id": 3, "project_id": 1, "chat_id": 1, "parent_node_id": 2,
        "tool_call_id": "t", "command": "make", "status": "done", "started_at": 1});
    m.apply(Event::ShellUpdated {
        shell: serde_json::from_value(shell).unwrap(),
    });
    let aside = json!({"id": 5, "project_id": 1, "node_id": 2, "question": "q",
        "status": "done", "content": {"text": "a"}, "created_at": 1});
    m.asides = vec![serde_json::from_value(aside).unwrap()];
    for call in [
        Call::ShellTell { shell_id: 3 },
        Call::AsideBranch { aside_id: 5 },
    ] {
        assert_eq!(refuse(&mut m, &call), [get()], "{call:?}");
        assert_eq!(m.on_response(&get(), Ok(record())), []);
        let (from, _, waits) = m.folder_card(|n| n == 2).unwrap();
        assert_eq!((from, waits), (2, FolderWait::Message));
        let told = FolderAnswered {
            project_id: 1,
            path: Some("/tmp/a".into()),
            driver: clerse_protocol::Driver::Claude,
            answer: FolderChoice::No,
        };
        assert_eq!(m.folder_answered(told), [call]);
    }
    refuse(&mut m, &Call::ShellTell { shell_id: 3 });
    m.on_response(&get(), Ok(record()));
    assert!(m.folder_not_now(|n| n == 2));
    assert!(m.returned.is_empty() && m.folder_card(|_| true).is_none());
}

#[test]
fn agents_that_wait_for_the_folder_ask_once() {
    let mut m = model();
    m.connected = true;
    let agent = |id: i64, asks: bool| Event::AgentUpdated {
        agent: serde_json::from_value(json!({"id": id, "project_id": 1, "chat_id": 1,
            "parent_node_id": 2, "tool_call_id": format!("t{id}"), "description": "d",
            "status": "running", "asks_folder": asks, "started_at": 1}))
        .unwrap(),
    };
    assert_eq!(m.folder_request(0), None);
    m.apply(agent(1, true));
    m.apply(agent(2, true));
    assert_eq!(m.folder_request(0), Some(get()));
    assert_eq!(m.folder_request(0), None, "once");
    m.on_response(&get(), Ok(record()));
    let (from, _, waits) = m.folder_card(|n| n == 2).unwrap();
    assert_eq!(
        (from, waits),
        (2, FolderWait::Agent),
        "nothing to take back"
    );
    assert!(m.folder_card(|n| n == 3).is_none());
    assert!(!m.folder_not_now(|_| true));
    assert!(m.folder_card(|n| n == 2).is_some());
    assert_eq!(refuse(&mut m, &send(2, "go")), []);
    let answer = click(&mut m, FolderChoice::No).remove(0);
    assert_eq!(m.on_response(&answer, Ok(taken("no"))), [send(2, "go")]);
    assert_eq!(m.folder_request(0), None, "before the agents' own word");
    m.apply(agent(1, false));

    m.apply(agent(3, true));
    assert_eq!(m.folder_request(0), Some(get()));
    m.on_response(&get(), Ok(record()));
    m.apply(agent(3, false));
    assert_eq!(m.folder_request(0), None);
    assert!(m.folder_card(|_| true).is_none());

    m.apply(agent(4, true));
    assert_eq!(m.folder_request(0), Some(get()));
    m.on_response(&get(), Err(RpcError::new(ErrorCode::Internal, "disk")));
    assert_eq!(m.folder_request(0), None);
    assert_eq!(refuse(&mut m, &send(2, "go")), [get()]);
}

#[test]
fn the_card_of_a_waiting_agent_is_about_the_folder_and_the_cli_it_names() {
    use clerse_protocol::Driver::{Antigravity, Claude};
    let mut m = model();
    m.connected = true;
    let waits = |id: i64, at: NodeId, driver: Value, path: &str| Event::AgentUpdated {
        agent: serde_json::from_value(json!({"id": id, "project_id": 1, "chat_id": 1,
            "parent_node_id": at, "tool_call_id": format!("t{id}"), "description": "d",
            "status": "running", "asks_folder": true, "started_at": id,
            "asks_about": {"driver": driver, "path": path}}))
        .unwrap(),
    };
    m.apply(waits(1, 2, json!("claude"), "/a"));
    m.apply(waits(2, 4, json!("antigravity"), "/a"));
    m.apply(waits(3, 2, json!("claude"), "/b"));
    let mut read = vec![];
    while let Some(call) = m.folder_request(0) {
        let Call::FolderGet { driver, path, .. } = &call else {
            panic!("{call:?}");
        };
        read.push((path.clone().unwrap(), *driver));
        let mut its = record();
        (its["driver"], its["path"]) = (json!(driver), json!(path));
        m.on_response(&call, Ok(its));
    }
    read.sort_by_key(|(path, driver)| (path.clone(), *driver == Antigravity));
    let all = [("/a", Claude), ("/a", Antigravity), ("/b", Claude)];
    assert_eq!(read, all.map(|(path, cli)| (path.to_owned(), cli)));
    let shown = |m: &Model, at| {
        let (from, card, waits) = m.folder_card(|n| n == at)?;
        assert_eq!((from, waits), (at, FolderWait::Agent));
        Some((card.path.to_string(), card.driver))
    };
    assert_eq!(shown(&m, 2), Some(("/a".into(), Claude)));
    assert_eq!(shown(&m, 4), Some(("/a".into(), Antigravity)));

    let sent = m.folder_request(50);
    assert_eq!(sent, None, "each is read once");
    let yes = |m: &mut Model, about| m.answer_folder(about, FolderChoice::Yes, 50 + MODAL_GRACE_MS);
    let answer = yes(&mut m, claudes("/a")).remove(0);
    let Call::FolderAnswer { path, driver, .. } = &answer else {
        panic!("{answer:?}");
    };
    assert_eq!((path.as_deref(), *driver), (Some("/a"), Claude));
    let mut done = taken("yes");
    done["path"] = json!("/a");
    m.on_response(&answer, Ok(done));
    let left = |m: &Model| -> Vec<i64> { m.folder_waits.iter().map(|a| a.id).collect() };
    assert_eq!(left(&m), [2, 3]);
    assert_eq!(shown(&m, 2), Some(("/b".into(), Claude)));
    assert_eq!(shown(&m, 4), Some(("/a".into(), Antigravity)));

    m.apply(waits(1, 2, json!("claude"), "/b"));
    assert_eq!(left(&m), [1, 2, 3], "it asks about its next folder");
    assert_eq!(m.folder_request(60), None, "that card is there");
    m.folder_answered(FolderAnswered {
        project_id: 1,
        path: Some("/b".into()),
        driver: Claude,
        answer: FolderChoice::No,
    });
    assert_eq!(left(&m), [2]);
    assert_eq!(shown(&m, 2), None);
}

#[test]
fn an_answer_about_claude_sends_nothing_that_waits_for_antigravity() {
    use clerse_protocol::Driver;
    let mut m = asked();
    let other = send(4, "there");
    let get = Call::FolderGet {
        project_id: 1,
        path: Some("/tmp/a".into()),
        driver: Driver::Antigravity,
    };
    let why = RpcError::folder_question(Driver::Antigravity, "/tmp/a", "ask");
    let read = m.on_response(&other, Err(why));
    assert_eq!(read, std::slice::from_ref(&get));
    let mut its = record();
    its["driver"] = json!("antigravity");
    m.on_response(&get, Ok(its));
    assert_eq!(
        m.folder_card(|n| n == 4).unwrap().1.driver,
        Driver::Antigravity
    );
    assert_eq!(m.folder_card(|n| n == 2).unwrap().1.driver, Driver::Claude);
    let told = |driver| FolderAnswered {
        project_id: 1,
        path: Some("/tmp/a".into()),
        driver,
        answer: FolderChoice::Yes,
    };
    assert_eq!(m.folder_answered(told(Driver::Claude)), [send(2, "go")]);
    assert!(m.folder_card(|n| n == 4).is_some());
    assert_eq!(m.folder_answered(told(Driver::Antigravity)), [other]);
    assert_eq!(m.folders.len(), 2);
}

#[test]
fn the_question_stays_while_a_lost_connection_is_made_again_at_once() {
    let mut m = asked();
    m.on_closed("socket closed");
    assert!(m.folder_card(|n| n == 2).is_some() && m.returned.is_empty());
    assert!(m.on_connected().contains(&get()));
    assert!(m.folder_card(|n| n == 2).is_some());
    let mut answered = record();
    answered["answer"] = json!("yes");
    assert_eq!(m.on_response(&get(), Ok(answered)), [send(2, "go")]);
}

#[test]
fn an_agent_of_a_workspace_that_is_not_open_waits_in_the_hub() {
    let mut m = model();
    assert!(m.on_connected().contains(&Call::AgentWaiting {}));
    let agent = |id: i64, project: i64, asks: bool| -> clerse_protocol::Agent {
        serde_json::from_value(json!({"id": id, "project_id": project, "chat_id": 70,
            "parent_node_id": 71, "tool_call_id": format!("t{id}"), "description": "d",
            "status": "running", "asks_folder": asks, "started_at": id}))
        .unwrap()
    };
    let waits = |m: &Model| -> Vec<i64> {
        let live = m.menu_live(0);
        live.folder_waits.iter().map(|a| a.id).collect()
    };
    let tell = |m: &mut Model, agent| m.apply(Event::AgentUpdated { agent });
    m.on_response(&Call::AgentWaiting {}, Ok(json!([agent(5, 2, true)])));
    tell(&mut m, agent(6, 2, true));
    tell(&mut m, agent(7, 3, true));
    assert_eq!((waits(&m), m.waiting_count()), (vec![5, 6, 7], 2));
    tell(&mut m, agent(5, 2, false));
    assert_eq!(waits(&m), [6, 7]);
    m.folder_answered(FolderAnswered {
        project_id: 2,
        path: None,
        driver: Driver::Claude,
        answer: FolderChoice::No,
    });
    assert_eq!(waits(&m), [7]);
    let mut stopped = agent(7, 3, true);
    stopped.status = clerse_protocol::AgentStatus::Stopped;
    tell(&mut m, stopped);
    assert_eq!((waits(&m), m.waiting_count()), (vec![], 0));
    tell(&mut m, agent(8, 3, true));
    let unread = clerse_protocol::RpcError::new(ErrorCode::Internal, "disk");
    let again = m.on_response(&Call::AgentWaiting {}, Err(unread));
    assert_eq!((again, waits(&m)), (vec![Call::AgentWaiting {}], vec![8]));
    m.on_answer(0, &Call::AgentWaiting {}, Ok(json!("?")));
    assert_eq!(waits(&m), [8]);
    assert!(m.menu_refresh().contains(&Call::AgentWaiting {}));
    m.on_disconnected("gone");
    assert!(waits(&m).is_empty());
}

fn refuse_at(m: &mut Model, call: &Call, path: &str) -> Vec<Call> {
    let why = RpcError::folder_question(clerse_protocol::Driver::Claude, path, "ask");
    m.on_response(call, Err(why))
}

fn told(project_id: i64, path: &str) -> FolderAnswered {
    FolderAnswered {
        project_id,
        path: Some(path.into()),
        driver: Driver::Claude,
        answer: FolderChoice::Yes,
    }
}

#[test]
fn two_folders_of_a_project_have_a_question_each() {
    let mut m = asked();
    assert_eq!(
        refuse_at(&mut m, &send(4, "there"), "/repo"),
        [get_at("/repo")]
    );
    m.on_response(&get_at("/repo"), Ok(record()));
    let path = |m: &Model, at| m.folder_card(|n| n == at).unwrap().1.path.to_string();
    assert_eq!(
        (path(&m, 2), path(&m, 4)),
        ("/tmp/a".into(), "/repo".into())
    );
    m.folder_request(50);
    let answer = m.answer_folder(claudes("/repo"), FolderChoice::Yes, 50 + MODAL_GRACE_MS);
    let [call @ Call::FolderAnswer { path: Some(at), .. }] = &answer[..] else {
        panic!("{answer:?}");
    };
    assert_eq!(at, "/repo");
    assert_eq!(m.on_response(call, Ok(taken("yes"))), [send(4, "there")]);
    assert_eq!(
        m.folder_answered(told(0, "/repo")),
        [],
        "it is of another folder"
    );
    assert!(m.folder_card(|n| n == 2).is_some());
    assert_eq!(
        m.folders,
        [told(0, "/repo")],
        "no workspace has that folder"
    );
    assert_eq!(m.folder_answered(told(1, "/tmp/a")), [send(2, "go")]);
    assert_eq!(m.folders, [told(1, "/tmp/a"), told(0, "/repo")]);
}

#[test]
fn an_answer_about_a_folder_of_no_workspace_has_one_place_in_the_list() {
    let mut m = model();
    let no = |project_id, path| FolderAnswered {
        answer: FolderChoice::No,
        ..told(project_id, path)
    };
    let agy = FolderAnswered {
        driver: Driver::Antigravity,
        ..told(0, "/api")
    };
    for a in [told(0, "/web"), agy.clone(), told(0, "/api"), told(1, "/w")] {
        m.folder_answered(a);
    }
    m.folder_answered(no(0, "/api"));
    let web = told(0, "/web");
    assert_eq!(
        m.folders,
        [told(1, "/w"), agy.clone(), no(0, "/api"), web.clone()]
    );
    m.folder_answered(told(5, "/api"));
    let listed = [told(1, "/w"), told(5, "/api"), agy.clone(), web.clone()];
    assert_eq!(m.folders, listed, "it was made a workspace since");
    m.folder_answered(no(0, "/api"));
    let listed = [told(1, "/w"), agy, no(0, "/api"), web];
    assert_eq!(m.folders, listed, "its workspace has another folder by now");
}

#[test]
fn an_answer_counts_in_every_project_with_that_folder() {
    let mut m = asked();
    m.projects.push(project(2, "a"));
    m.projects.push(project(3, "b"));
    m.projects.push(project(4, "c"));
    m.folders = vec![told(3, "/tmp/a"), told(4, "/tmp/c")];
    let mut no = told(2, "/tmp/a");
    no.answer = FolderChoice::No;
    let waits = |id: i64| -> clerse_protocol::Agent {
        serde_json::from_value(json!({"id": id, "project_id": id, "chat_id": 70,
            "parent_node_id": 71, "tool_call_id": "t", "description": "d",
            "status": "running", "asks_folder": true, "started_at": id}))
        .unwrap()
    };
    for id in [1, 3, 4] {
        m.apply(Event::AgentUpdated { agent: waits(id) });
    }
    let of = |project_id| FolderAnswered {
        project_id,
        ..no.clone()
    };
    let sent: Vec<Call> = (1..=3).flat_map(|id| m.folder_answered(of(id))).collect();
    assert_eq!(sent, [send(2, "go")]);
    assert_eq!(m.folders, [of(1), of(2), of(3), told(4, "/tmp/c")]);
    assert_eq!(m.folder_waits, [waits(4)]);
}

#[test]
fn an_answer_for_the_folder_behind_a_link_reaches_the_question_about_the_link() {
    let mut m = model();
    refuse(&mut m, &send(2, "go"));
    let mut behind = record();
    behind["path"] = json!("/moved");
    m.on_response(&get(), Ok(behind));
    assert_eq!(m.folder_answered(told(9, "/elsewhere")), []);
    assert_eq!(m.folders, [told(9, "/elsewhere")]);
    assert_eq!(m.folder_answered(told(9, "/moved")), [send(2, "go")]);

    m.connected = true;
    let agent = json!({"id": 1, "project_id": 1, "chat_id": 1, "parent_node_id": 2,
        "tool_call_id": "t", "description": "d", "status": "running", "asks_folder": true,
        "started_at": 1});
    let agent = serde_json::from_value(agent).unwrap();
    m.apply(Event::AgentUpdated { agent });
    assert_eq!(m.folder_request(0), Some(get()));
    let mut behind = record();
    behind["path"] = json!("/moved");
    m.on_response(&get(), Ok(behind));
    assert_eq!(m.folder_card(|_| true).unwrap().0, 2, "the agent's card");
}

#[test]
fn an_answer_read_through_a_link_counts_for_the_folder_behind_it() {
    let mut m = asked();
    refuse_at(&mut m, &send(4, "there"), "/moved");
    m.on_response(&get_at("/moved"), Ok(record()));
    let mut behind = taken("yes");
    behind["path"] = json!("/moved");
    let sent = m.on_response(&get(), Ok(behind));
    assert_eq!(sent, [send(4, "there"), send(2, "go")]);
    assert!(m.folder_card(|_| true).is_none());
    assert_eq!(m.folders, [told(1, "/moved")]);
}

#[test]
fn what_counts_after_an_answer_is_what_the_daemon_says() {
    let mut m = model();
    let click = Call::FolderAnswer {
        project_id: 1,
        path: Some("/tmp/a".into()),
        driver: Driver::Claude,
        answer: FolderChoice::No,
        seen: None,
    };
    let mut behind = taken("yes");
    behind["path"] = json!("/moved");
    assert_eq!(m.on_response(&click, Ok(behind)), []);
    assert_eq!(m.folders, [told(1, "/moved")]);
}

#[test]
fn an_answer_that_nobody_can_read_leaves_the_card_to_be_clicked_again() {
    let mut m = asked();
    let first = click(&mut m, FolderChoice::Yes);
    assert_eq!(click(&mut m, FolderChoice::Yes), [], "it is on its way");
    assert_eq!(m.on_response(&first[0], Ok(json!("?"))), []);
    assert_eq!(m.folders, []);
    assert_eq!(click(&mut m, FolderChoice::Yes), first);
}

#[test]
fn a_question_two_projects_share_is_seen_anew_in_the_other_one() {
    let mut m = asked();
    m.folder_request(50);
    m.projects.push(project(2, "a"));
    m.open_project(2);
    let mut there = node(20, None, Role::User);
    there.project_id = 2;
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!([there])));
    assert_eq!(refuse(&mut m, &send(20, "too")), [], "it is read already");
    assert!(
        m.folder_card(|n| n == 2).is_none(),
        "of the project that is not open"
    );
    assert_eq!(m.folder_waits(|_| true), ["too"]);
    assert_eq!(m.folder_card(|_| true).unwrap().0, 20);
    let later = 50 + MODAL_GRACE_MS;
    let yes = |m: &mut Model, now| m.answer_folder(claudes("/tmp/a"), FolderChoice::Yes, now);
    assert_eq!(yes(&mut m, later), [], "nobody has read it here");
    m.folder_request(later);
    assert_eq!(yes(&mut m, later), []);
    assert!(m.folder_not_now(|_| true));
    assert_eq!(m.returned, [(20, "too".into())]);
    refuse(&mut m, &send(20, "again"));
    m.folder_request(later);
    assert_eq!(yes(&mut m, later + MODAL_GRACE_MS).len(), 1);
    assert_eq!(
        m.folder_answered(told(1, "/tmp/a")),
        [send(2, "go"), send(20, "again")]
    );
}

#[test]
fn a_question_without_a_path_is_about_the_folder_of_its_project() {
    let mut m = model();
    let mut why = RpcError::folder_question(Driver::Claude, "", "ask");
    why.path = None;
    assert_eq!(m.on_response(&send(2, "go"), Err(why)), [get()]);
}

#[test]
fn a_question_that_could_not_be_read_again_is_read_anew_for_the_next_message() {
    let mut m = model();
    refuse_at(&mut m, &send(2, "go"), "/repo");
    m.on_response(&get_at("/repo"), Ok(record()));
    m.on_closed("socket closed");
    assert!(m.on_connected().contains(&get_at("/repo")));
    let disk = RpcError::new(ErrorCode::Internal, "disk");
    m.on_response(&get_at("/repo"), Err(disk));
    assert_eq!(m.returned, [(2, "go".into())]);
    assert_eq!(m.folder_request(0), None);
    let again = refuse_at(&mut m, &send(2, "go"), "/repo");
    assert_eq!(again, [get_at("/repo")], "not the old card");
}

#[test]
fn an_answer_goes_to_the_folder_that_the_card_showed() {
    let mut m = model();
    m.projects.push(project(2, "b"));
    refuse(&mut m, &send(2, "go"));
    let mut behind = record();
    behind["path"] = json!("/moved");
    m.on_response(&get(), Ok(behind.clone()));
    let sent = click(&mut m, FolderChoice::Yes);
    let [call @ Call::FolderAnswer { path, .. }] = &sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(
        path.as_deref(),
        Some("/moved"),
        "not where the link leads by now"
    );

    behind["seen"] = json!("cd");
    assert_eq!(m.on_response(call, Ok(behind)), [], "it changed meanwhile");
    let again = click(&mut m, FolderChoice::Yes);
    let disk = RpcError::new(ErrorCode::Internal, "disk");
    assert_eq!(m.on_response(&again[0], Err(disk)), []);
    let again = click(&mut m, FolderChoice::Yes);
    let [Call::FolderAnswer { seen, .. }] = &again[..] else {
        panic!("{again:?}");
    };
    assert_eq!(seen.as_deref(), Some("cd"));
    assert_eq!(m.on_response(&again[0], Ok(taken("yes"))), [send(2, "go")]);
    assert_eq!(m.folders, [], "whose folder it is comes with the events");
    for id in [1, 2] {
        assert_eq!(m.folder_answered(told(id, "/moved")), []);
    }
    assert_eq!(m.folders, [told(1, "/moved"), told(2, "/moved")]);
}

fn add(node_id: NodeId, path: &str) -> Call {
    let path = path.into();
    Call::RepoAdd { node_id, path }
}

fn with(paths: &[&str]) -> Value {
    let repos: Vec<_> = paths
        .iter()
        .map(|path| json!({"path": path, "there": true}))
        .collect();
    json!({"chat_id": 1, "repos": repos})
}

fn added() -> Model {
    let mut m = model();
    let calls = m.on_response(&add(4, "/link"), Ok(with(&["/tmp/a", "/web"])));
    assert_eq!(calls, [get_at("/web")], "with its links resolved");
    assert_eq!(m.on_response(&get_at("/web"), Ok(record())), []);
    m
}

#[test]
fn an_added_repo_asks_in_the_window_where_it_was_added() {
    let mut m = added();
    let shown = m.folder_card(|n| n == 4).unwrap();
    assert_eq!((shown.0, shown.1.path.as_ref()), (4, "/web"));
    assert!(m.folder_card(|n| n == 2).is_none(), "another window");
    m.folder_request(0);
    assert!(m.folder_card(|n| n == 4).is_some(), "it stays");

    assert!(m.folder_not_now(|n| n == 4));
    assert!(m.folder_card(|_| true).is_none());
    assert!(m.returned.is_empty(), "there was no message");
    let why = RpcError::folder_question(clerse_protocol::Driver::Claude, "/web", "ask");
    m.on_response(&send(4, "go"), Err(why));
    m.on_response(&get_at("/web"), Ok(record()));
    assert!(m.folder_card(|n| n == 4).is_some(), "the send asks again");
}

#[test]
fn a_message_that_comes_to_the_card_of_an_added_repo_waits_with_it() {
    let mut m = added();
    let why = RpcError::folder_question(clerse_protocol::Driver::Claude, "/web", "ask");
    assert_eq!(m.on_response(&send(4, "go"), Err(why)), []);
    assert_eq!(m.folder_waits(|n| n == 4), ["go"]);
    let answered = FolderAnswered {
        project_id: 1,
        path: Some("/web".into()),
        driver: clerse_protocol::Driver::Claude,
        answer: FolderChoice::Yes,
    };
    assert_eq!(m.folder_answered(answered), [send(4, "go")]);
    assert!(m.folder_card(|_| true).is_none());
}

#[test]
fn no_card_for_an_added_repo_that_brings_nothing_is_answered_or_goes_again() {
    let read = |record: Value| {
        let mut m = model();
        m.on_response(&add(4, "/web"), Ok(with(&["/web"])));
        m.on_response(&get_at("/web"), Ok(record));
        m
    };
    let mut nothing = record();
    nothing["files"] = json!([]);
    assert!(read(nothing).folder_card(|_| true).is_none(), "nothing");
    for answer in ["yes", "no"] {
        let m = read(taken(answer));
        assert!(m.folder_card(|_| true).is_none(), "{answer}");
    }

    let mut m = added();
    let left = serde_json::from_value(with(&["/tmp/a"])).unwrap();
    m.apply(Event::ChatReposUpdated { chat: left });
    assert!(m.folder_card(|_| true).is_none(), "removed again");

    let mut m = model();
    m.on_response(&add(4, "/web"), Ok(with(&["/web"])));
    let why = RpcError::new(ErrorCode::Internal, "disk");
    m.on_response(&get_at("/web"), Err(why));
    assert!(m.returned.is_empty() && m.folder_card(|_| true).is_none());
}

#[test]
fn an_added_repo_asks_only_for_a_cli_that_takes_settings_from_it() {
    use clerse_protocol::Driver;
    for (account, asks) in [
        (1, Some(Driver::Claude)),
        (4, None),
        (3, Some(Driver::Antigravity)),
    ] {
        let mut m = model();
        let accounts = json!(crate::fixtures::accounts());
        m.on_response(&Call::AccountList {}, Ok(accounts));
        for n in &mut m.nodes {
            n.account_id = account;
        }
        let calls = m.on_response(&add(4, "/web"), Ok(with(&["/web"])));
        let asked: Vec<_> = (calls.iter())
            .filter_map(|c| match c {
                Call::FolderGet { driver, .. } => Some(*driver),
                _ => None,
            })
            .collect();
        assert_eq!(asked, Vec::from_iter(asks), "account {account}");
    }
}

#[test]
fn the_up_key_takes_back_the_message_and_leaves_the_question_of_the_add() {
    let mut m = added();
    let why = RpcError::folder_question(clerse_protocol::Driver::Claude, "/web", "ask");
    m.on_response(&send(4, "go"), Err(why));
    let waits = |m: &Model| m.folder_card(|n| n == 4).unwrap().2;
    assert_eq!(waits(&m), FolderWait::Message);
    assert!(m.take_back_kept(|n| n == 4));
    assert_eq!(m.returned, [(4, "go".into())]);
    assert_eq!(waits(&m), FolderWait::Nothing);
    assert!(!m.take_back_kept(|n| n == 4), "nothing more to take");
    assert!(m.folder_not_now(|n| n == 4));
    assert!(m.folder_card(|_| true).is_none());
}

const LIST: Call = Call::RepoList { project_id: 1 };

fn has(chat_id: NodeId, paths: &[&str]) -> Value {
    let mut chat = with(paths);
    chat["chat_id"] = json!(chat_id);
    chat
}

fn two_chats(paths: &[&str]) -> Model {
    let mut m = model();
    m.upsert(node(20, None, Role::User));
    let lists = json!([has(1, paths), has(20, paths)]);
    assert_eq!(m.on_response(&LIST, Ok(lists)), []);
    m
}

fn waits_for_web(m: &mut Model, call: &Call) {
    refuse_at(m, call, "/web");
    m.on_response(&get_at("/web"), Ok(record()));
}

fn left(m: &mut Model, chat: Value) -> Vec<Call> {
    let chat = serde_json::from_value(chat).unwrap();
    m.apply(Event::ChatReposUpdated { chat });
    std::mem::take(&mut m.view_calls)
}

#[test]
fn a_message_goes_out_when_the_repo_it_waits_for_leaves_the_chat() {
    let remove = Call::RepoRemove {
        node_id: 4,
        path: "/web".into(),
    };
    type Leaves = fn(&mut Model, &Call) -> Vec<Call>;
    let ways: [(&str, Leaves); 3] = [
        ("removed here", |m, remove| {
            m.on_response(remove, Ok(has(1, &["/api"])))
        }),
        ("removed by another window", |m, _| {
            left(m, has(1, &["/api"]))
        }),
        ("found on reading", |m, _| {
            m.on_response(&LIST, Ok(json!([has(1, &["/api"])])))
        }),
    ];
    for (how, leaves) in ways {
        let mut m = two_chats(&["/api", "/web"]);
        waits_for_web(&mut m, &send(4, "with both"));
        assert!(m.folder_card(|n| n == 4).is_some(), "{how}");
        assert_eq!(leaves(&mut m, &remove), [send(4, "with both")], "{how}");
        assert!(m.folder_card(|_| true).is_none(), "{how}");
        assert!(m.folder_waits(|_| true).is_empty(), "{how}");
        assert_eq!(left(&mut m, has(1, &["/api"])), [], "{how}: once");
        assert_eq!(m.folder_answered(told(0, "/web")), [], "{how}: once");
        assert!(m.returned.is_empty(), "{how}");
    }
}

#[test]
fn a_message_goes_on_waiting_for_a_folder_its_chat_still_has() {
    let mut m = two_chats(&["/api", "/web"]);
    waits_for_web(&mut m, &send(4, "one"));
    waits_for_web(&mut m, &send(20, "two"));
    assert_eq!(left(&mut m, has(1, &["/web"])), [], "another repo left");
    assert_eq!(left(&mut m, has(20, &[])), [send(20, "two")]);
    assert_eq!(m.folder_waits(|_| true), ["one"], "another chat's");
    assert!(m.folder_card(|n| n == 4).is_some());

    let mut m = two_chats(&["/api"]);
    m.projects[0].home = Some("/web".into());
    waits_for_web(&mut m, &send(4, "go"));
    assert_eq!(left(&mut m, has(1, &[])), [], "the project's own folder");
    assert!(m.folder_card(|n| n == 4).is_some());
}

#[test]
fn a_yes_on_its_way_does_not_send_a_message_again_that_went_out() {
    let mut m = two_chats(&["/web"]);
    waits_for_web(&mut m, &send(4, "go"));
    m.folder_request(50);
    let yes = m.answer_folder(claudes("/web"), FolderChoice::Yes, 50 + MODAL_GRACE_MS);
    assert_eq!(yes.len(), 1);
    assert_eq!(left(&mut m, has(1, &[])), [send(4, "go")]);
    assert_eq!(m.on_response(&yes[0], Ok(taken("yes"))), []);
}

fn canvas_opened_again_with_the_list_first(m: &mut Model, repos: Value) -> Vec<Call> {
    m.projects.push(project(2, "b"));
    let nodes = json!(m.nodes);
    m.open_project(2);
    let other = Call::RepoList { project_id: 2 };
    assert_eq!(m.on_response(&other, Ok(json!([]))), []);
    m.open_project(1);
    let early = m.on_response(&LIST, Ok(json!([repos])));
    assert_eq!(early, [], "the messages are not there yet");
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(nodes))
}

#[test]
fn a_repo_that_left_while_another_canvas_was_open_is_found_when_the_messages_are_there() {
    let mut m = two_chats(&["/web"]);
    waits_for_web(&mut m, &send(4, "go"));
    let calls = canvas_opened_again_with_the_list_first(&mut m, has(1, &[]));
    assert!(calls.contains(&send(4, "go")), "{calls:?}");
    assert!(m.folder_card(|_| true).is_none());
}

#[test]
fn an_added_repo_still_asks_when_its_canvas_is_opened_again() {
    let mut m = added();
    canvas_opened_again_with_the_list_first(&mut m, with(&["/tmp/a", "/web"]));
    assert!(m.folder_card(|n| n == 4).is_some());

    let mut m = added();
    canvas_opened_again_with_the_list_first(&mut m, with(&["/tmp/a"]));
    assert!(m.folder_card(|_| true).is_none(), "it left meanwhile");
}

fn a_helper_asks() -> Model {
    let mut m = model();
    let agent = json!({"id": 1, "project_id": 1, "chat_id": 1, "parent_node_id": 2,
        "tool_call_id": "t", "description": "d", "status": "running", "asks_folder": true,
        "started_at": 1});
    let agent = serde_json::from_value(agent).unwrap();
    m.apply(Event::AgentUpdated { agent });
    assert_eq!(m.folder_request(0), Some(get()));
    m
}

#[test]
fn a_helpers_question_lost_with_the_connection_is_read_again() {
    let mut m = a_helper_asks();
    m.on_lost(1, &get());
    m.on_closed("socket closed");
    assert!(m.on_connected().contains(&get()));
    assert_eq!(refuse(&mut m, &send(4, "go")), [], "it is being read");
    m.on_response(&get(), Ok(record()));
    assert_eq!(m.folder_card(|n| n == 2).unwrap().2, FolderWait::Agent);
}

fn asking(chat: NodeId, project: ProjectId, path: Option<&str>) -> Event {
    let asks = path.map(|path| json!({"driver": "claude", "path": path}));
    let inbox = json!({"node_id": chat, "project_id": project, "receives": true, "in_row": 1,
        "asks_about": asks, "waiting": [{"id": chat + 100, "node_id": chat, "writer": "chat",
            "chat": 3, "state": "waiting", "text": "look at it\nall of it", "created_at": chat}]});
    Event::ChatInboxUpdated {
        inbox: serde_json::from_value(inbox).unwrap(),
    }
}

#[test]
fn a_chat_with_a_waiting_message_asks_about_its_folder_by_itself() {
    let mut m = model();
    m.connected = true;
    m.apply(asking(1, 1, None));
    assert_eq!((m.folder_request(0), m.waiting_count()), (None, 0));
    m.apply(asking(1, 1, Some("/tmp/a")));
    assert_eq!(m.waiting_count(), 1);
    assert_eq!(m.folder_request(0), Some(get()));
    assert_eq!(m.folder_request(0), None, "once");
    m.on_response(&get(), Ok(record()));
    let (from, _, waits) = m.folder_card(|n| n == 1).unwrap();
    assert_eq!((from, waits), (1, FolderWait::Inbox));
    assert!(m.folder_card(|n| n == 3).is_none(), "only in its window");
    assert!(!m.folder_not_now(|_| true), "nothing to take back");
    assert_eq!(m.inbox(1).unwrap().halted, None, "no reply failed");

    let answer = click(&mut m, FolderChoice::Yes).remove(0);
    assert_eq!(m.on_response(&answer, Ok(taken("yes"))), []);
    assert_eq!((m.folder_request(0), m.waiting_count()), (None, 0));
    m.apply(asking(1, 1, Some("/tmp/a")));
    assert_eq!(m.folder_request(0), Some(get()), "its files changed since");
    m.on_response(&get(), Ok(record()));
    m.apply(asking(1, 1, None));
    assert_eq!(m.folder_request(0), None);
    assert!(m.folder_card(|_| true).is_none());
}

#[test]
fn a_chat_that_asks_in_another_workspace_waits_in_the_hub() {
    let mut m = model();
    m.connected = true;
    m.apply(asking(70, 2, Some("/tmp/b")));
    m.apply(asking(71, 2, Some("/tmp/b")));
    m.apply(asking(80, 3, Some("/tmp/c")));
    let asks = |m: &Model| -> Vec<NodeId> {
        let live = m.menu_live(0);
        live.asking_chats.iter().map(|a| a.chat).collect()
    };
    assert_eq!((asks(&m), m.waiting_count()), (vec![70, 71, 80], 2));
    assert_eq!(m.folder_request(0), None, "it is not open here");
    m.folder_answered(told(2, "/tmp/b"));
    assert_eq!(asks(&m), [80]);
    let Event::ChatInboxUpdated { inbox } = asking(90, 3, Some("/tmp/c")) else {
        unreachable!()
    };
    m.on_response(&Call::MessageWaiting {}, Ok(json!([inbox])));
    assert_eq!(asks(&m), [90], "the whole list, read again");
    m.on_disconnected("gone");
    assert_eq!(asks(&m), [0; 0]);
}

#[test]
fn what_he_sends_while_the_chat_asks_goes_out_behind_what_waited() {
    let mut m = model();
    m.connected = true;
    m.apply(asking(1, 1, Some("/tmp/a")));
    assert_eq!(refuse(&mut m, &send(2, "and then this")), [get()]);
    assert_eq!(refuse(&mut m, &send(4, "in a branch")), []);
    m.on_response(&get(), Ok(record()));
    let calls = m.folder_answered(told(1, "/tmp/a"));
    assert_eq!(calls, [send(4, "in a branch")]);
    let behind: Vec<_> = m.went_on.iter().map(|(n, m)| (*n, &*m.text)).collect();
    assert_eq!(behind, [(2, "and then this")]);
}
