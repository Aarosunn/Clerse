//! One line of a JSON-RPC agent. Pure: bytes in, values out.

use crate::drivers::json::mend;
use serde::de::{DeserializeOwned, DeserializeSeed, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::fmt;

/// JSON-RPC's "method not found" and "invalid request".
pub const NOT_SERVED: i64 = -32601;
pub const REFUSED: i64 = -32600;

/// Reads any JSON value; one that does not fit `T` becomes `T::default()`.
pub fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    d: D,
) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

/// A field of an ask that the user must see before they allow it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Shown<T> {
    #[default]
    Absent,
    Is(T),
    /// It is there, in a shape we do not know.
    Unreadable,
}

impl<T> Shown<T> {
    pub fn readable(&self) -> bool {
        !matches!(self, Self::Unreadable)
    }

    pub fn get(self) -> Option<T> {
        match self {
            Self::Is(value) => Some(value),
            Self::Absent | Self::Unreadable => None,
        }
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Shown<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Value::deserialize(d)? {
            Value::Null => Self::Absent,
            value => serde_json::from_value(value).map_or(Self::Unreadable, Self::Is),
        })
    }
}

/// The agent's requests and ours count separately; the two kinds of id are never mixed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    Number(i64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct RpcError {
    #[serde(default, deserialize_with = "lenient")]
    pub code: i64,
    #[serde(default, deserialize_with = "lenient")]
    pub message: String,
    /// Free-form details (`null`: none).
    #[serde(default)]
    pub data: Value,
}

/// One line, before anybody looks at its method.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// The answer to one of our requests.
    Reply {
        id: RequestId,
        result: Result<Value, RpcError>,
    },
    /// The agent waits until this is answered.
    Request {
        id: RequestId,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// The agent waits for an answer to something we could not read.
    UnreadRequest(RequestId),
    /// An answer to one of our requests that we could not read.
    UnreadReply(RequestId),
    Broken,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default, deserialize_with = "lenient")]
    id: Option<RequestId>,
    #[serde(default, deserialize_with = "lenient")]
    method: Option<String>,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    result: Value,
    #[serde(default, deserialize_with = "lenient")]
    error: Option<RpcError>,
}

pub fn read(line: &[u8]) -> Line {
    let m = match serde_json::from_slice::<Envelope>(line) {
        Ok(m) => m,
        Err(_) => match mend(line).and_then(|line| serde_json::from_str::<Envelope>(&line).ok()) {
            // What is asked must be shown as it is, so a request is not mended.
            Some(m) if m.id.is_none() || m.method.is_none() => m,
            _ => return unread(line, line),
        },
    };
    match (m.id, m.method) {
        (Some(id), Some(method)) => Line::Request {
            id,
            method,
            params: m.params,
        },
        (Some(id), None) => Line::Reply {
            id,
            result: m.error.map_or(Ok(m.result), Err),
        },
        (None, Some(method)) => Line::Notification {
            method,
            params: m.params,
        },
        (None, None) => Line::Broken,
    }
}

/// What a line was that cannot be read as a whole: nested too deep, or so long that only its
/// `start` and `end` were kept. The id can stand before the long part (Codex) or after it (agy).
pub fn unread(start: &[u8], end: &[u8]) -> Line {
    #[derive(Default)]
    struct Head {
        method: bool,
        id: Option<RequestId>,
    }
    impl<'de> Visitor<'de> for &mut Head {
        type Value = ();

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a message")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<(), A::Error> {
            while let Some(name) = fields.next_key::<String>()? {
                match name.as_str() {
                    "id" => self.id = fields.next_value()?,
                    name => {
                        self.method |= name == "method";
                        // Skips any depth.
                        fields.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(())
        }
    }
    let mut head = Head::default();
    // An error only says where the readable part ends; what came before it counts.
    let _ = serde_json::Deserializer::from_slice(start).deserialize_map(&mut head);
    match head.id.or_else(|| last_id(end)) {
        Some(id) if head.method => Line::UnreadRequest(id),
        Some(id) => Line::UnreadReply(id),
        None => Line::Broken,
    }
}

/// The text at `path`, if it stands before the part of `line` that cannot be read. Skips any depth.
pub fn text_at(line: &[u8], path: &[&str]) -> Option<String> {
    struct Find<'a> {
        path: &'a [&'a str],
        found: &'a mut Option<String>,
    }
    impl<'de> DeserializeSeed<'de> for Find<'_> {
        type Value = ();

        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_map(self)
        }
    }
    impl<'de> Visitor<'de> for Find<'_> {
        type Value = ();

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<(), A::Error> {
            while let Some(name) = fields.next_key::<String>()? {
                match self.path {
                    [last] if name == *last => *self.found = Some(fields.next_value()?),
                    [first, rest @ ..] if name == *first => {
                        let found = &mut *self.found;
                        fields.next_value_seed(Find { path: rest, found })?;
                    }
                    _ => {
                        fields.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(())
        }
    }
    let mut found = None;
    let find = Find {
        path,
        found: &mut found,
    };
    // An error only says where the readable part ends; what came before it counts.
    let _ = find.deserialize(&mut serde_json::Deserializer::from_slice(line));
    found
}

/// The id at the very end of a message: `…,"id":7}`. Only the message itself can close there.
fn last_id(end: &[u8]) -> Option<RequestId> {
    const KEY: &[u8] = b"\"id\":";
    let end = end.trim_ascii_end().strip_suffix(b"}")?;
    let at = end.windows(KEY.len()).rposition(|w| w == KEY)?;
    serde_json::from_slice(&end[at + KEY.len()..]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_cut_inside_an_emoji_costs_only_the_emoji() {
        let line = br#"{"method":"m","params":{"x":"a\ud83d"}}"#;
        let params = serde_json::json!({ "x": "a\u{fffd}" });
        let method = "m".to_owned();
        assert_eq!(read(line), Line::Notification { method, params });
        let ask = br#"{"method":"m","id":7,"params":{"x":"a\ud83d"}}"#;
        assert_eq!(read(ask), Line::UnreadRequest(RequestId::Number(7)));
    }

    #[test]
    fn the_id_of_an_unreadable_line_is_found_before_or_after_the_long_part() {
        let seven = || RequestId::Number(7);
        let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
        let after = format!(r#"{{"jsonrpc":"2.0","method":"m","params":{deep},"id":7}}"#);
        assert_eq!(read(after.as_bytes()), Line::UnreadRequest(seven()));
        let reply = format!(r#"{{"jsonrpc":"2.0","result":{deep},"id":7}}"#);
        assert_eq!(read(reply.as_bytes()), Line::UnreadReply(seven()));
        // Only the ends of a huge line were kept.
        let start = br#"{"method":"m","params":{"x":"aaaa"#;
        assert_eq!(
            unread(start, br#"aaaa"},"id":7}"#),
            Line::UnreadRequest(seven())
        );
        let text = RequestId::Text("a".into());
        assert_eq!(
            unread(start, br#"a"},"id": "a"}"#),
            Line::UnreadRequest(text)
        );
        // An id inside the params is not the message's.
        assert_eq!(unread(start, br#"aaaa","id":7}}"#), Line::Broken);
    }
}
