//! Fake daemon. Responses: the next unused recorded response for the request's `method`, with the
//! client's `id` (fallback: the recorded `project.add` results for `project.list`, `[]` for other
//! `*.list`, else `null`); `daemon.version` is always this build's, whatever recorded the tape, as
//! the app goes on with no other. Events: sent in recorded order after
//! their recorded gap, but only once the client has sent as many requests as had been seen on the
//! tape when the event was recorded.

use crate::{Dir, Tape};
use clerse_protocol::{DaemonVersion, PROTOCOL};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    io::{self, BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, UNIX_EPOCH},
};

/// Asked before the app goes on with a daemon: opens no gate, on the tape or live.
const VERSION: &str = "daemon.version";

#[derive(Clone)]
struct Event {
    /// Requests the client must have sent before this event may go out.
    gate: usize,
    /// Recorded wait since the previous event or the triggering request, whichever was later.
    delay: Duration,
    msg: Value,
}

#[derive(Clone, Default)]
struct Plan {
    responses: HashMap<String, VecDeque<Value>>,
    events: Vec<Event>,
    /// Results of the recorded `project.add`s: the `project.list` answer when the tape has none
    /// (tapes made by `drive` start with `project.add`; the UI starts with `project.list`).
    projects: Vec<Value>,
    started_at: i64,
}

fn plan(tape: &Tape) -> Plan {
    let mut plan = Plan::default();
    let mut methods: HashMap<u64, String> = HashMap::new();
    let (mut requests, mut last_request_t, mut last_event_t) = (0, 0, 0);
    for e in &tape.entries {
        match (e.dir, e.msg["method"].as_str(), e.msg["id"].as_u64()) {
            (Dir::ClientToDaemon, Some(method), id) if method != VERSION => {
                methods.insert(id.unwrap_or(0), method.to_owned());
                requests += 1;
                last_request_t = e.t;
            }
            (Dir::DaemonToClient, _, _) if e.msg.get("event").is_some() => {
                let delay = e.t.saturating_sub(last_request_t.max(last_event_t));
                last_event_t = e.t;
                plan.events.push(Event {
                    gate: requests,
                    delay: Duration::from_millis(delay),
                    msg: e.msg.clone(),
                });
            }
            (Dir::DaemonToClient, _, Some(id)) => {
                if let Some(method) = methods.get(&id) {
                    if method == "project.add" && e.msg["result"].is_object() {
                        plan.projects.push(e.msg["result"].clone());
                    }
                    plan.responses
                        .entry(method.clone())
                        .or_default()
                        .push_back(e.msg.clone());
                }
            }
            _ => {}
        }
    }
    plan
}

/// Serve `tape` on `listener` forever; each connection restarts the tape from the top.
pub fn serve(tape: Tape, listener: UnixListener, speed: f32) -> io::Result<()> {
    if !(speed > 0.0 && speed.is_finite()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "speed must be > 0",
        ));
    }
    let mut plan = plan(&tape);
    plan.started_at = UNIX_EPOCH
        .elapsed()
        .map_or(0, |since| since.as_millis() as i64);
    for stream in listener.incoming() {
        let (plan, stream) = (plan.clone(), stream?);
        std::thread::spawn(move || {
            let _ = connection(plan, stream, speed);
        });
    }
    Ok(())
}

/// (requests seen, client gone)
type Progress = Arc<(Mutex<(usize, bool)>, Condvar)>;

fn connection(mut plan: Plan, stream: UnixStream, speed: f32) -> io::Result<()> {
    let writer = Arc::new(Mutex::new(stream.try_clone()?));
    let progress: Progress = Arc::default();
    let events = std::mem::take(&mut plan.events);
    {
        let (writer, progress) = (Arc::clone(&writer), Arc::clone(&progress));
        std::thread::spawn(move || {
            let _ = release_events(events, speed, &writer, &progress);
        });
    }
    let result = answer_requests(plan, stream, &writer, &progress);
    progress.0.lock().unwrap().1 = true;
    progress.1.notify_all();
    result
}

fn answer_requests(
    mut plan: Plan,
    stream: UnixStream,
    writer: &Mutex<UnixStream>,
    progress: &Progress,
) -> io::Result<()> {
    for line in BufReader::new(stream).lines() {
        let Ok(req) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        let Some(method) = req["method"].as_str() else {
            continue;
        };
        let reply = reply_for(&mut plan, method, req["id"].clone());
        // Response first, then open the gate: events triggered by this request follow it.
        write_line(writer, &reply)?;
        if method == VERSION {
            continue;
        }
        progress.0.lock().unwrap().0 += 1;
        progress.1.notify_all();
    }
    Ok(())
}

fn reply_for(plan: &mut Plan, method: &str, id: Value) -> Value {
    if method == VERSION {
        let version = DaemonVersion {
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL,
            started_at: plan.started_at,
            work: Default::default(),
            put_aside: None,
            replaced: false,
        };
        return json!({"id": id, "result": version});
    }
    let mut reply = plan
        .responses
        .get_mut(method)
        .and_then(|q| q.pop_front())
        .unwrap_or_else(|| {
            let result = if method == "project.list" {
                json!(plan.projects)
            } else if method.ends_with("list") {
                json!([])
            } else {
                Value::Null
            };
            json!({ "result": result })
        });
    reply["id"] = id;
    reply
}

fn release_events(
    events: Vec<Event>,
    speed: f32,
    writer: &Mutex<UnixStream>,
    progress: &Progress,
) -> io::Result<()> {
    let (state, cv) = &**progress;
    for ev in events {
        let guard = cv
            .wait_while(state.lock().unwrap(), |(seen, gone)| {
                *seen < ev.gate && !*gone
            })
            .unwrap();
        if guard.1 {
            return Ok(());
        }
        drop(guard);
        std::thread::sleep(ev.delay.div_f32(speed));
        write_line(writer, &ev.msg)?;
    }
    Ok(())
}

fn write_line(writer: &Mutex<UnixStream>, msg: &Value) -> io::Result<()> {
    let mut w = writer.lock().unwrap();
    w.write_all(clerse_protocol::encode(msg).as_bytes())?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn tape(lines: &[&str]) -> Tape {
        Tape::parse(&lines.join("\n")).unwrap()
    }

    /// Serve on a private socket; returns a connected client.
    fn start(tape: Tape, name: &str) -> (BufReader<UnixStream>, UnixStream) {
        let path =
            std::env::temp_dir().join(format!("clerse-tape-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || serve(tape, listener, 1.0));
        let w = UnixStream::connect(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        w.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        (BufReader::new(w.try_clone().unwrap()), w)
    }

    fn send(w: &mut UnixStream, v: Value) {
        w.write_all(clerse_protocol::encode(&v).as_bytes()).unwrap();
    }

    fn recv(r: &mut BufReader<UnixStream>) -> Value {
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        serde_json::from_str(&l).unwrap()
    }

    const LIST_REQ: &str =
        r#"{"t":0,"dir":"c2d","msg":{"id":1,"method":"project.list","params":{}}}"#;
    const LIST_RES: &str = r#"{"t":1,"dir":"d2c","msg":{"id":1,"result":[{"id":7}]}}"#;

    #[test]
    fn answers_with_recorded_response_and_client_id() {
        let (mut r, mut w) = start(tape(&[LIST_REQ, LIST_RES]), "resp");
        send(
            &mut w,
            json!({"id": 42, "method": "project.list", "params": {}}),
        );
        assert_eq!(recv(&mut r), json!({"id": 42, "result": [{"id": 7}]}));
    }

    #[test]
    fn project_list_falls_back_to_the_recorded_project_add() {
        // The recorded tapes start with `project.add` (the driver), the UI with `project.list`:
        // an empty list left the replayed canvas empty.
        let add =
            r#"{"t":0,"dir":"c2d","msg":{"id":1,"method":"project.add","params":{"path":"/p"}}}"#;
        let res = r#"{"t":1,"dir":"d2c","msg":{"id":1,"result":{"id":3,"path":"/p"}}}"#;
        let (mut r, mut w) = start(tape(&[add, res]), "projects");
        for id in [1, 2] {
            send(
                &mut w,
                json!({"id": id, "method": "project.list", "params": {}}),
            );
            assert_eq!(
                recv(&mut r),
                json!({"id": id, "result": [{"id": 3, "path": "/p"}]})
            );
        }
    }

    #[test]
    fn unknown_method_gets_fallback() {
        let (mut r, mut w) = start(tape(&[LIST_REQ, LIST_RES]), "fallback");
        send(
            &mut w,
            json!({"id": 1, "method": "node.list", "params": {}}),
        );
        assert_eq!(recv(&mut r), json!({"id": 1, "result": []}));
        send(
            &mut w,
            json!({"id": 2, "method": "turn.cancel", "params": {}}),
        );
        assert_eq!(recv(&mut r), json!({"id": 2, "result": null}));
        send(
            &mut w,
            json!({"id": 3, "method": "daemon.version", "params": {}}),
        );
        assert_eq!(recv(&mut r)["result"]["protocol"], json!(PROTOCOL));
    }

    #[test]
    fn events_wait_for_their_request() {
        let ev =
            r#"{"t":300,"dir":"d2c","msg":{"event":"assistant_delta","node_id":1,"text":"hi"}}"#;
        let send_req = r#"{"t":200,"dir":"c2d","msg":{"id":2,"method":"turn.send","params":{}}}"#;
        let (mut r, mut w) = start(tape(&[LIST_REQ, LIST_RES, send_req, ev]), "gate");
        send(
            &mut w,
            json!({"id": 1, "method": "project.list", "params": {}}),
        );
        recv(&mut r);
        // The event belongs after turn.send, which has not been sent yet.
        r.get_ref()
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let mut l = String::new();
        assert!(r.read_line(&mut l).is_err());
        r.get_ref()
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let t = Instant::now();
        send(
            &mut w,
            json!({"id": 2, "method": "turn.send", "params": {}}),
        );
        assert_eq!(recv(&mut r)["id"], 2); // fallback response comes first
        assert_eq!(recv(&mut r)["event"], "assistant_delta");
        assert!(t.elapsed() >= Duration::from_millis(90)); // recorded gap 300 - 200
    }
}
