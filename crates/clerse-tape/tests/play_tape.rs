//! Play `dev/fixtures/tapes/stream-allow.ndjson` and watch a scripted client's view of a turn.

use clerse_tape::{Tape, serve};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    time::Duration,
};

fn read(r: &mut BufReader<UnixStream>) -> Value {
    let mut l = String::new();
    r.read_line(&mut l).unwrap();
    serde_json::from_str(&l).unwrap()
}

#[test]
fn deltas_then_result() {
    let tape = Tape::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../dev/fixtures/tapes/stream-allow.ndjson"),
    )
    .unwrap();
    let path = std::env::temp_dir().join(format!("clerse-tape-it-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || serve(tape, listener, 50.0));
    let mut w = UnixStream::connect(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    w.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut r = BufReader::new(w.try_clone().unwrap());

    let mut id = 0;
    let mut request = |w: &mut UnixStream, method: &str, params: Value| {
        id += 1;
        let line = json!({"id": id, "method": method, "params": params});
        writeln!(w, "{line}").unwrap();
        id
    };
    request(
        &mut w,
        "project.add",
        json!({"path": "/home/user/code/demo"}),
    );
    request(&mut w, "events.subscribe", json!({"project_id": 1}));
    request(&mut w, "node.list", json!({"project_id": 1}));
    request(&mut w, "branch.create", json!({"project_id": 1}));
    request(&mut w, "turn.send", json!({"node_id": 1, "prompt": "hi"}));

    let mut seen = vec![];
    let mut permission = None;
    while !seen.contains(&"result".to_owned()) {
        let msg = read(&mut r);
        let Some(ev) = msg["event"].as_str() else {
            continue;
        };
        if ev == "control_request" {
            permission = Some(msg["request_id"].clone());
            request(
                &mut w,
                "permission.respond",
                json!({"request_id": msg["request_id"], "decision": "allow"}),
            );
        }
        seen.push(ev.to_owned());
    }
    assert!(permission.is_some());
    let first_delta = seen.iter().position(|e| e == "assistant_delta").unwrap();
    assert!(
        first_delta < seen.len() - 1,
        "deltas before result: {seen:?}"
    );
    assert!(seen.contains(&"permission_resolved".to_owned()));
}
