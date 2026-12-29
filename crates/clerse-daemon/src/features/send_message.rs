use crate::App;
use crate::features::actions::Action;
use crate::features::agent_tools::SEND;
use crate::features::inbox;
use crate::features::spawned::Made;
use clerse_protocol::{NodeId, RpcError};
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
                "text": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": inbox::MOST_WORDS,
                    "description": "What to say.",
                },
            },
            "required": ["to", "text"],
            "additionalProperties": false,
        },
    })
}

pub(crate) fn send(app: &Arc<App>, made: &Made) -> Result<Value, String> {
    let to = chat(&made.input)?;
    let sent = inbox::write_to(app, made.reply, text(&made.input), || {
        inbox::window(app, to)
    });
    let sent = sent.map_err(|e| e.message)?;
    let mut said = json!({"message": sent.message, "chat": sent.chat, "state": "waiting"});
    if sent.is_paused {
        said["note"] =
            "That chat is paused: your message waits until the user goes on there.".into();
    }
    Ok(said)
}

pub(crate) fn goes_to(app: &App, reply: NodeId, input: &Value) -> String {
    let goes = || {
        Action::Write.check(app)?;
        let to = chat(input)?;
        where_it_goes(app, reply, to, text(input)).map_err(|e| e.message)
    };
    goes().unwrap_or_else(|why: String| format!("it will not be sent: {why}"))
}

fn where_it_goes(app: &App, reply: NodeId, to: NodeId, text: &str) -> Result<String, RpcError> {
    let writer = inbox::may_write(app, reply, text)?;
    let head = inbox::window(app, to)?;
    let there = inbox::may_receive(app, writer, head.id)?;
    let then = match there.paused {
        Some(_) => "which is paused: it waits there until you go on",
        None => "whose agent answers it",
    };
    let title = inbox::title(head);
    Ok(format!(
        "it goes to the chat \u{201c}{title}\u{201d}, {then}"
    ))
}

fn chat(input: &Value) -> Result<NodeId, String> {
    let to = input["to"].as_i64();
    to.ok_or_else(|| "to must be the number of a chat".into())
}

pub(crate) fn text(input: &Value) -> &str {
    input["text"].as_str().unwrap_or_default()
}
