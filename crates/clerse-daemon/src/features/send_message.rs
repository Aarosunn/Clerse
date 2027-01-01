use crate::App;
use crate::features::actions::Action;
use crate::features::agent_tools::SEND;
use crate::features::spawned::Made;
use crate::features::{chat, inbox};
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
    let to = chat_number(&made.input)?;
    let mut is_put_away = None;
    let sent = inbox::write_to(app, made.reply, text(&made.input), || {
        let head = inbox::window(app, to)?;
        is_put_away = chat::is_put_away(app, head.id);
        Ok(head)
    });
    let sent = sent.map_err(|e| e.message)?;
    let mut said = json!({"message": sent.message, "chat": sent.chat, "state": "waiting"});
    if let (_, Some(note)) = when_it_is_read(is_put_away, sent.is_paused) {
        said["note"] = note.into();
    }
    Ok(said)
}

pub(crate) fn goes_to(app: &App, reply: NodeId, input: &Value) -> String {
    let goes = || {
        Action::Write.check(app)?;
        let to = chat_number(input)?;
        where_it_goes(app, reply, to, text(input)).map_err(|e| e.message)
    };
    goes().unwrap_or_else(|why: String| format!("it will not be sent: {why}"))
}

fn where_it_goes(app: &App, reply: NodeId, to: NodeId, text: &str) -> Result<String, RpcError> {
    let writer = inbox::may_write(app, reply, text)?;
    let head = inbox::window(app, to)?;
    let there = inbox::may_receive(app, writer, head.id)?;
    let is_put_away = chat::is_put_away(app, head.id);
    let (then, _) = when_it_is_read(is_put_away, there.paused.is_some());
    let title = inbox::title(head);
    Ok(format!(
        "it goes to the chat \u{201c}{title}\u{201d}, {then}"
    ))
}

fn when_it_is_read(
    is_put_away: Option<bool>,
    is_paused: bool,
) -> (&'static str, Option<&'static str>) {
    match is_put_away {
        Some(true) => (
            "which is archived, or its folder is: it waits there until you bring it back",
            Some(
                "That chat or its folder is archived: your message waits until the user brings it \
                 back.",
            ),
        ),
        None => (
            "and whether that is archived could not be read: it may wait there until you bring it \
             back",
            Some(
                "Whether that chat is archived could not be read: your message may wait until the \
                 user brings it back.",
            ),
        ),
        Some(false) if is_paused => (
            "which is paused: it waits there until you go on",
            Some("That chat is paused: your message waits until the user goes on there."),
        ),
        Some(false) => ("whose agent answers it", None),
    }
}

fn chat_number(input: &Value) -> Result<NodeId, String> {
    let to = input["to"].as_i64();
    to.ok_or_else(|| "to must be the number of a chat".into())
}

pub(crate) fn text(input: &Value) -> &str {
    input["text"].as_str().unwrap_or_default()
}
