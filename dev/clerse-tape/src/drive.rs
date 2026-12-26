//! Scripted client for recording tapes: run it through `clerse-tape record`.

use clerse_protocol::{key_path, read_key};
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

fn decision(scenario: &str, req: &Value) -> Value {
    let id = &req["request_id"];
    if scenario == "deny" {
        return json!({"request_id": id, "decision": "deny", "message": "denied by the demo script"});
    }
    if scenario == "allow-rule" {
        return json!({"request_id": id, "decision": "allow_always"});
    }
    if req["tool_name"] == "AskUserQuestion" {
        // PROTOCOL.md, "Questions".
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

const SCENARIOS: [&str; 8] = [
    "allow",
    "ask",
    "deny",
    "fork",
    "archive",
    "collections",
    "allow-rule",
    "cost",
];

pub fn drive(socket: &Path, scenario: &str, project_path: &Path) -> io::Result<()> {
    if !SCENARIOS.contains(&scenario) {
        let known = SCENARIOS.join(", ");
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("no scenario {scenario:?}: one of {known}"),
        ));
    }
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut c = Client {
        reader: BufReader::new(stream.try_clone()?),
        writer: stream,
        next_id: 0,
        backlog: VecDeque::new(),
    };
    let key = match read_key(&key_path(socket)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        key => Some(key?),
    };
    c.call("daemon.version", json!({"key": key}))?;
    let project = c.call("project.add", json!({"path": project_path}))?;
    let pid = project["id"].clone();
    c.call("events.subscribe", json!({"project_id": pid}))?;
    c.call("node.list", json!({"project_id": pid}))?;
    let draft = c.call("branch.create", json!({"project_id": pid}))?;
    let assistant = run_turn(&mut c, scenario, &draft["id"], "say hi")?;
    match scenario {
        "fork" => {
            let draft = c.call(
                "branch.create",
                json!({"project_id": pid, "parent_id": assistant}),
            )?;
            run_turn(&mut c, scenario, &draft["id"], "say hi, differently")?;
        }
        "archive" => archive(&mut c, &pid, &draft["id"])?,
        "collections" => collections(&mut c, &pid)?,
        "allow-rule" => allow_rules(&mut c)?,
        "cost" => {
            c.call("usage.cost", json!({"days": 30, "tz_offset_min": 0}))?;
        }
        "allow" | "ask" | "deny" => {}
        _ => unreachable!("checked against SCENARIOS"),
    }
    c.call("node.list", json!({"project_id": pid}))?;
    Ok(())
}

fn archive(c: &mut Client, pid: &Value, root: &Value) -> io::Result<()> {
    c.call("collection.list", json!({}))?;
    for state in ["archived", "active"] {
        c.call(
            "chat.update",
            json!({"node_id": root, "by": "owner", "state": state}),
        )?;
    }
    c.call(
        "project.update_many",
        json!({"updates": [{"project_id": pid, "state": "archived"}]}),
    )?;
    c.call(
        "project.update",
        json!({"project_id": pid, "state": "active"}),
    )?;
    Ok(())
}

fn collections(c: &mut Client, pid: &Value) -> io::Result<()> {
    c.call("collection.list", json!({}))?;
    let work = c.call("collection.add", json!({"name": "Work"}))?["id"].clone();
    let play = c.call("collection.add", json!({"name": "Play"}))?["id"].clone();
    c.call(
        "project.update",
        json!({"project_id": pid, "collection_id": work}),
    )?;
    c.call("collection.move", json!({"collection_id": play, "to": 1}))?;
    let moved = c.call("collection.delete", json!({"collection_id": work}))?;
    c.call(
        "collection.restore",
        json!({"collection_id": work, "project_ids": moved}),
    )?;
    Ok(())
}

fn allow_rules(c: &mut Client) -> io::Result<()> {
    let rules = c.call("allow_rule.list", json!({}))?;
    let rule = rules[0]["id"].clone();
    c.call("allow_rule.delete", json!({"rule_id": rule}))?;
    c.call("allow_rule.list", json!({}))?;
    c.call("allow_rule.restore", json!({"rule_id": rule}))?;
    c.call("allow_rule.list", json!({}))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_scenario_is_refused_before_anything_is_sent() {
        let err = drive(Path::new("/nonexistent.sock"), "stream", Path::new("/tmp")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
        assert!(err.to_string().contains("allow-rule"), "{err}");
    }
}
