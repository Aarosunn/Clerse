use clerse_daemon::eprintln;
use serde_json::{Value, json};

pub(crate) fn answered(line: &Value) -> bool {
    let Some(path) = std::env::var_os("FAKE_CLAUDE_REMOTE") else {
        return false;
    };
    let id = &line["request_id"];
    let request = &line["request"];
    let key = match (request["subtype"].as_str(), request["enabled"].as_bool()) {
        (Some("remote_control"), Some(true)) => "on",
        (Some("remote_control"), Some(false)) => "off",
        (Some("initialize"), _) if id.as_str().is_some_and(|id| id.contains("remote")) => {
            "initialize"
        }
        (Some("interrupt"), _) => "interrupt",
        _ => return false,
    };
    let text = std::fs::read_to_string(path).expect("read FAKE_CLAUDE_REMOTE");
    let answers: Value = serde_json::from_str(&text).expect("JSON");
    if key == "interrupt" && answers[key].is_null() {
        return false;
    }
    let unknown = json!([{"type": "control_response", "response": {"subtype": "error",
        "error": "Unsupported control request subtype: remote_control"}}]);
    let lines = answers[key].as_array().or(unknown.as_array());
    for said in lines.into_iter().flatten() {
        if let Some(why) = said["exit"].as_str() {
            eprintln!("{why}");
            std::process::exit(1);
        }
        let mut said = said.clone();
        if said["type"] == "control_response" {
            said["response"]["request_id"] = id.clone();
        }
        println!("{said}");
    }
    true
}
