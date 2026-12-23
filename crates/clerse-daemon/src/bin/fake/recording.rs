//! What `clerse-fake-acp` and `clerse-fake-codex` play: a recording's lines as steps, each the line
//! that Clerse sent with what came back before the next one.

use super::fail;
use serde_json::Value;

pub struct Step {
    pub sent: Value,
    pub received: Vec<Value>,
}

pub fn steps(recording: &str) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    for line in recording.lines().filter(|l| !l.trim().is_empty()) {
        let mut entry: Value = serde_json::from_str(line).expect("recordings are JSON lines");
        let message = entry["msg"].take();
        match (entry["dir"].as_str(), steps.last_mut()) {
            (Some("send"), _) => steps.push(Step {
                sent: message,
                received: Vec::new(),
            }),
            (Some("recv"), Some(step)) => step.received.push(message),
            _ => fail(2, "a recording starts with a `send` line"),
        }
    }
    steps
}
