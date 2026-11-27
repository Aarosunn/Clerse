use clerse_protocol::{Event, Node, Request, ServerMsg, preorder};
use clerse_tape::{Dir, Tape, serve, synth};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    time::Duration,
};

fn events(tape: &Tape) -> Vec<Event> {
    tape.entries
        .iter()
        .filter_map(|e| serde_json::from_value(e.msg.clone()).ok())
        .collect()
}

fn node_list(tape: &Tape) -> Vec<Node> {
    let e = &tape.entries[5]; // third response: node.list
    serde_json::from_value(e.msg["result"].clone()).unwrap()
}

#[test]
fn parses_and_is_deterministic() {
    let a = synth(50, 10, 15).to_ndjson();
    assert_eq!(a, synth(50, 10, 15).to_ndjson());
    assert_eq!(Tape::parse(&a).unwrap().to_ndjson(), a);
}

#[test]
fn every_message_is_a_protocol_message() {
    for e in &synth(50, 10, 15).entries {
        match e.dir {
            Dir::ClientToDaemon => {
                serde_json::from_value::<Request>(e.msg.clone()).unwrap();
            }
            Dir::DaemonToClient => {
                serde_json::from_value::<ServerMsg>(e.msg.clone()).unwrap();
            }
        }
    }
}

#[test]
fn final_text_is_the_concatenated_deltas() {
    let evs = events(&synth(200, 10, 15));
    let text: String = evs
        .iter()
        .filter_map(|e| match e {
            Event::AssistantDelta { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        evs.iter()
            .filter(|e| matches!(e, Event::AssistantDelta { .. }))
            .count(),
        200
    );
    let Some(Event::NodeUpdated { node }) = evs.last() else {
        panic!("last event is not node_updated")
    };
    assert_eq!(node.content.text, text);
    assert!(matches!(&evs[evs.len() - 2], Event::Result { text: t, .. } if *t == text));
}

#[test]
fn tree_is_consistent() {
    let tape = synth(10, 10, 15);
    let nodes = node_list(&tape);
    let ids: Vec<_> = nodes.iter().map(|n| n.id).collect();
    assert!(
        nodes
            .iter()
            .all(|n| n.parent_id.is_none_or(|p| ids.contains(&p)))
    );
    assert_eq!(preorder(&nodes).len(), nodes.len());
    let forks = nodes.iter().filter(|n| n.parent_id == Some(2)).count();
    assert!(forks >= 1);
    let new_user = nodes.len() as i64 + 1;
    assert!(events(&tape).iter().any(
        |e| matches!(e, Event::NodeCreated { node } if node.id == new_user && node.parent_id == Some(8))
    ));
}

#[test]
fn plays_n_deltas_then_result() {
    let tape = synth(100, 10, 15);
    let path = std::env::temp_dir().join(format!("clerse-tape-synth-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || serve(tape, listener, 200.0));
    let mut w = UnixStream::connect(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    w.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut r = BufReader::new(w.try_clone().unwrap());
    for (id, m, p) in [
        (1, "project.add", json!({"path": "/home/user/code/demo"})),
        (2, "events.subscribe", json!({"project_id": 1})),
        (3, "node.list", json!({"project_id": 1})),
        (4, "turn.send", json!({"node_id": 8, "prompt": "go"})),
    ] {
        writeln!(w, "{}", json!({"id": id, "method": m, "params": p})).unwrap();
    }
    let (mut deltas, mut kinds) = (0, vec![]);
    while !kinds.contains(&"result".to_owned()) {
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        let msg: Value = serde_json::from_str(&l).unwrap();
        if let Some(k) = msg["event"].as_str() {
            deltas += (k == "assistant_delta") as usize;
            kinds.push(k.to_owned());
        }
    }
    assert_eq!(deltas, 100);
    assert_eq!(kinds.last().unwrap(), "result");
}
