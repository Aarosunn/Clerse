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
    let why = RpcError::folder_question(clerse_protocol::Driver::Claude, "ask");
    m.on_response(call, Err(why))
}

const GET: Call = Call::FolderGet {
    project_id: 1,
    driver: clerse_protocol::Driver::Claude,
};

fn record() -> Value {
    json!({"project_id": 1, "seen": "ab", "files": [".mcp.json"], "found": [], "problems": []})
}

fn click(m: &mut Model, claude: FolderChoice) -> Vec<Call> {
    let shown = 50;
    m.folder_request(shown);
    m.answer_folder(
        None,
        clerse_protocol::Driver::Claude,
        claude,
        shown + MODAL_GRACE_MS,
    )
}

fn taken(claude: &str) -> Value {
    let mut record = record();
    record["answer"] = json!(claude);
    record
}

fn asked() -> Model {
    let mut m = model();
    assert_eq!(refuse(&mut m, &send(2, "go")), [GET]);
    assert!(m.folder_card(|_| true).is_none(), "nothing to show yet");
    assert_eq!(m.on_response(&GET, Ok(record())), []);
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
        driver: clerse_protocol::Driver::Claude,
        answer: FolderChoice::Yes,
    };
    assert_eq!(m.folder_answered(told), [send(2, "go\n\nand more"), retry]);
    assert_eq!(m.folder_answered(told), [], "never twice");
}

#[test]
fn another_clients_answer_found_on_reading_sends_at_once() {
    let mut m = model();
    refuse(&mut m, &send(2, "go"));
    let mut answered = record();
    answered["answer"] = json!("yes");
    assert_eq!(m.on_response(&GET, Ok(answered)), [send(2, "go")]);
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
    m.on_response(&GET, Err(RpcError::new(ErrorCode::Internal, "disk")));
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
        m.answer_folder(
            None,
            clerse_protocol::Driver::Claude,
            FolderChoice::Yes,
            1000
        ),
        []
    );
    m.folder_request(1000);
    assert_eq!(
        m.answer_folder(
            None,
            clerse_protocol::Driver::Claude,
            FolderChoice::Yes,
            1200
        ),
        []
    );
    let again = m.answer_folder(
        None,
        clerse_protocol::Driver::Claude,
        FolderChoice::Yes,
        1000 + MODAL_GRACE_MS,
    );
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
        assert_eq!(refuse(&mut m, &call), [GET], "{call:?}");
        assert_eq!(m.on_response(&GET, Ok(record())), []);
        let (from, _, later) = m.folder_card(|n| n == 2).unwrap();
        assert_eq!((from, later), (2, true));
        let told = FolderAnswered {
            project_id: 1,
            driver: clerse_protocol::Driver::Claude,
            answer: FolderChoice::No,
        };
        assert_eq!(m.folder_answered(told), [call]);
    }
    refuse(&mut m, &Call::ShellTell { shell_id: 3 });
    m.on_response(&GET, Ok(record()));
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
    assert_eq!(m.folder_request(0), Some(GET));
    assert_eq!(m.folder_request(0), None, "once");
    m.on_response(&GET, Ok(record()));
    let (from, _, later) = m.folder_card(|n| n == 2).unwrap();
    assert_eq!((from, later), (2, false), "nothing to take back");
    assert!(m.folder_card(|n| n == 3).is_none());
    assert!(!m.folder_not_now(|_| true));
    assert!(m.folder_card(|n| n == 2).is_some());
    assert_eq!(refuse(&mut m, &send(2, "go")), []);
    let answer = click(&mut m, FolderChoice::No).remove(0);
    assert_eq!(m.on_response(&answer, Ok(taken("no"))), [send(2, "go")]);
    assert_eq!(m.folder_request(0), None, "before the agents' own word");
    m.apply(agent(1, false));

    m.apply(agent(3, true));
    assert_eq!(m.folder_request(0), Some(GET));
    m.on_response(&GET, Ok(record()));
    m.apply(agent(3, false));
    assert_eq!(m.folder_request(0), None);
    assert!(m.folder_card(|_| true).is_none());

    m.apply(agent(4, true));
    assert_eq!(m.folder_request(0), Some(GET));
    m.on_response(&GET, Err(RpcError::new(ErrorCode::Internal, "disk")));
    assert_eq!(m.folder_request(0), None);
    assert_eq!(refuse(&mut m, &send(2, "go")), [GET]);
}

#[test]
fn an_answer_about_claude_sends_nothing_that_waits_for_antigravity() {
    use clerse_protocol::Driver;
    let mut m = asked();
    let other = send(4, "there");
    let get = Call::FolderGet {
        project_id: 1,
        driver: Driver::Antigravity,
    };
    let why = RpcError::folder_question(Driver::Antigravity, "ask");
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
    assert!(m.on_connected().contains(&GET));
    assert!(m.folder_card(|n| n == 2).is_some());
    let mut answered = record();
    answered["answer"] = json!("yes");
    assert_eq!(m.on_response(&GET, Ok(answered)), [send(2, "go")]);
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
