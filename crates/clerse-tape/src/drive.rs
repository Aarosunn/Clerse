//! Scripted client for recording tapes (run it through `clerse-tape record`).
//! Scenarios: `allow`, `deny`, `ask` (one turn, every permission answered that way) and
//! `fork` (a finished turn, then a second turn from a new draft under its assistant reply).

use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{self, BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
    /// Events that arrived while waiting for a response.
    backlog: VecDeque<Value>,
}

fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

impl Client {
    fn read(&mut self) -> io::Result<Value> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err(invalid("daemon closed the connection"));
        }
        Ok(serde_json::from_str(&line)?)
    }

    fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let req = json!({"id": id, "method": method, "params": params});
        self.writer
            .write_all(clerse_protocol::encode(&req).as_bytes())?;
        loop {
            let msg = self.read()?;
            if msg.get("event").is_some() {
                self.backlog.push_back(msg);
            } else if msg["id"] == id {
                return match msg.get("result") {
                    Some(r) => Ok(r.clone()),
                    None => Err(invalid(format!("{method} failed: {msg}"))),
                };
            }
        }
    }

    fn next_event(&mut self) -> io::Result<Value> {
        match self.backlog.pop_front() {
            Some(ev) => Ok(ev),
            None => self.read(),
        }
    }
}

/// How the scenario answers a `control_request`.
fn decision(scenario: &str, req: &Value) -> Value {
    let id = &req["request_id"];
    if scenario == "deny" {
        return json!({"request_id": id, "decision": "deny", "message": "denied by the demo script"});
    }
    if req["tool_name"] == "AskUserQuestion" {
        // PROTOCOL.md: updated_input = input + answers {question text: chosen option label}.
        let mut input = req["input"].clone();
        let answers: serde_json::Map<String, Value> = input["questions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|q| (q["question"].clone(), q["options"][0]["label"].clone()))
            .filter_map(|(k, v)| Some((k.as_str()?.to_owned(), v)))
            .collect();
        input["answers"] = Value::Object(answers);
        return json!({"request_id": id, "decision": "allow", "updated_input": input});
    }
    json!({"request_id": id, "decision": "allow"})
}

/// Send `prompt` from `node`, answer permissions, return the assistant node id once it is final.
fn run_turn(c: &mut Client, scenario: &str, node: &Value, prompt: &str) -> io::Result<Value> {
    let started = c.call("turn.send", json!({"node_id": node, "prompt": prompt}))?;
    let assistant = started["assistant_node"]["id"].clone();
    loop {
        let ev = c.next_event()?;
        match ev["event"].as_str() {
            Some("control_request") => {
                c.call("permission.respond", decision(scenario, &ev))?;
            }
            Some("node_updated")
                if ev["node"]["id"] == assistant
                    && matches!(ev["node"]["status"].as_str(), Some("done" | "error")) =>
            {
                return Ok(assistant);
            }
            _ => {}
        }
    }
}

pub fn drive(socket: &Path, scenario: &str, project_path: &Path) -> io::Result<()> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut c = Client {
        reader: BufReader::new(stream.try_clone()?),
        writer: stream,
        next_id: 0,
        backlog: VecDeque::new(),
    };
    let project = c.call("project.add", json!({"path": project_path}))?;
    let pid = project["id"].clone();
    c.call("events.subscribe", json!({"project_id": pid}))?;
    c.call("node.list", json!({"project_id": pid}))?;
    let draft = c.call("branch.create", json!({"project_id": pid}))?;
    let assistant = run_turn(&mut c, scenario, &draft["id"], "say hi")?;
    if scenario == "fork" {
        let draft = c.call(
            "branch.create",
            json!({"project_id": pid, "parent_id": assistant}),
        )?;
        run_turn(&mut c, scenario, &draft["id"], "say hi, differently")?;
    }
    c.call("node.list", json!({"project_id": pid}))?;
    Ok(())
}
