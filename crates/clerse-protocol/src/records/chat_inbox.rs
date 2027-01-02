use super::*;

pub type MessageId = i64;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Writer {
    Owner,
    Chat,
    Clerse,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrittenBy {
    pub writer: Writer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<NodeId>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MessageState {
    Waiting,
    Sent,
    Removed,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ChatMessage {
    pub id: MessageId,
    pub node_id: NodeId,
    #[serde(flatten)]
    pub by: WrittenBy,
    pub state: MessageState,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub goes_along: bool,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_as: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_id: Option<ScheduleId>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Pause {
    Row,
    Stopped,
    Failed,
    Restart,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ChatInbox {
    pub node_id: NodeId,
    pub project_id: ProjectId,
    pub receives: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<Pause>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks_about: Option<FolderAsked>,
    pub in_row: u32,
    pub waiting: Vec<ChatMessage>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Call, Event, Request, TurnOptions};
    use serde_json::json;

    fn same<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
        value: T,
        on_the_wire: Value,
    ) {
        assert_eq!(serde_json::to_value(&value).unwrap(), on_the_wire);
        assert_eq!(serde_json::from_value::<T>(on_the_wire).unwrap(), value);
    }

    #[test]
    fn the_calls_of_an_inbox_round_trip() {
        let options = TurnOptions {
            account_id: Some(2),
            ..Default::default()
        };
        let post = Call::MessagePost {
            node_id: 3,
            text: "next".into(),
            options,
            attachments: vec![],
        };
        let all = [
            (
                Call::MessageInbox { node_id: 3 },
                "inbox",
                json!({"node_id": 3}),
            ),
            (Call::MessageWaiting {}, "waiting", json!({})),
            (
                Call::MessageSent { node_id: 3 },
                "sent",
                json!({"node_id": 3}),
            ),
            (
                post,
                "post",
                json!({"node_id": 3, "text": "next", "account_id": 2}),
            ),
            (
                Call::MessageDelete { message_id: 5 },
                "delete",
                json!({"message_id": 5}),
            ),
            (
                Call::MessageGoOn { node_id: 3 },
                "go_on",
                json!({"node_id": 3}),
            ),
            (
                Call::MessageReceive {
                    node_id: 3,
                    on: false,
                },
                "receive",
                json!({"node_id": 3, "on": false}),
            ),
        ];
        for (call, name, params) in all {
            let line = json!({"id": 1, "method": format!("message.{name}"), "params": params});
            same(
                Request {
                    id: 1,
                    call,
                    once: None,
                },
                line,
            );
        }
    }

    #[test]
    fn an_inbox_and_its_messages_round_trip() {
        let by = WrittenBy {
            writer: Writer::Chat,
            chat: Some(4),
            reply: Some(6),
        };
        let message = ChatMessage {
            id: 5,
            node_id: 3,
            by,
            state: MessageState::Waiting,
            text: "look".into(),
            attachments: vec![],
            goes_along: false,
            created_at: 9,
            sent_as: None,
            schedule_id: Some(7),
        };
        let inbox = ChatInbox {
            node_id: 3,
            project_id: 1,
            receives: true,
            paused: Some(Pause::Failed),
            error: Some("no more today".into()),
            asks_about: None,
            in_row: 2,
            waiting: vec![message],
        };
        same(
            Event::ChatInboxUpdated { inbox },
            json!({"event": "chat_inbox_updated", "inbox": {"node_id": 3, "project_id": 1,
                "receives": true, "paused": "failed", "error": "no more today", "in_row": 2,
                "waiting": [{"id": 5, "node_id": 3, "writer": "chat", "chat": 4, "reply": 6,
                    "state": "waiting", "text": "look", "created_at": 9, "schedule_id": 7}]}}),
        );
        let asks = ChatInbox {
            node_id: 3,
            project_id: 1,
            receives: true,
            paused: None,
            error: None,
            asks_about: Some(FolderAsked {
                driver: Driver::Claude,
                path: "/repo".into(),
            }),
            in_row: 0,
            waiting: vec![],
        };
        same(
            asks,
            json!({"node_id": 3, "project_id": 1, "receives": true, "in_row": 0, "waiting": [],
                "asks_about": {"driver": "claude", "path": "/repo"}}),
        );
        let content = NodeContent {
            written_by: Some(by),
            ..Default::default()
        };
        let content = serde_json::to_value(&content).unwrap();
        assert_eq!(
            content["written_by"],
            json!({"writer": "chat", "chat": 4, "reply": 6})
        );
    }

    #[test]
    fn a_writer_a_state_and_a_pause_of_later_read_as_unknown() {
        assert_eq!(
            serde_json::from_value::<Writer>(json!("robot")).unwrap(),
            Writer::Unknown
        );
        let state = serde_json::from_value::<MessageState>(json!("lost")).unwrap();
        assert_eq!(state, MessageState::Unknown);
        assert_eq!(
            serde_json::from_value::<Pause>(json!("moon")).unwrap(),
            Pause::Unknown
        );
    }
}
