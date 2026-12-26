use crate::App;
use crate::features::actions::Action;
use crate::features::agent_tools::SEND;
use crate::features::inbox;
use crate::features::spawned::Calls;
use clerse_protocol::NodeId;
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) fn tool() -> Value {
    json!({
        "name": SEND,
        "description": "Writes to another chat of the user in Clerse. The text waits there until \
             that chat is free, then its agent gets it as a message from you, not from the user. \
             Returns at once; no answer comes back by itself: ask for one, and it reaches you as a \
             message of its own, in a later turn. The other agent knows nothing of this \
             conversation, so say all it needs. A few messages in a row without a word of the user \
             are allowed, then you can write no more.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "to": {
                    "type": "integer",
                    "description": "The number of the chat, as in a message you got from it.",
                },
                "text": {"type": "string", "minLength": 1, "description": "What to say."},
            },
            "required": ["to", "text"],
            "additionalProperties": false,
        },
    })
}

pub(crate) async fn send(app: &Arc<App>, calls: &Calls, input: &Value) -> Result<Value, String> {
    let made = calls.take(SEND, input).await?;
    Action::Write.check(app)?;
    let to = chat(&made.input)?;
    let text = made.input["text"].as_str().unwrap_or_default();
    let message = inbox::write(app, made.reply, to, text).map_err(|e| e.message)?;
    let there = inbox::get(app, to).map_err(|e| e.message)?;
    let mut said = json!({"message": message.id, "chat": message.node_id, "state": "waiting"});
    if there.paused.is_some() {
        said["note"] =
            "That chat is paused: your message waits until the user goes on there.".into();
    }
    Ok(said)
}

pub(crate) fn goes_to(app: &App, input: &Value) -> String {
    let title = chat(input).and_then(|to| inbox::title(app, to).map_err(|e| e.message));
    match title {
        Ok(title) => format!("it goes to the chat \u{201c}{title}\u{201d}, whose agent answers it"),
        Err(why) => format!("it will not be sent: {why}"),
    }
}

fn chat(input: &Value) -> Result<NodeId, String> {
    let to = input["to"].as_i64();
    to.ok_or_else(|| "to must be the number of a chat".into())
}
