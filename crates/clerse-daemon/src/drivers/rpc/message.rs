use crate::drivers::json::mend;
use serde::de::{DeserializeOwned, DeserializeSeed, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::fmt;

pub(crate) const NOT_SERVED: i64 = -32601;
pub(crate) const REFUSED: i64 = -32600;

pub(crate) fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    d: D,
) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Shown<T> {
    #[default]
    Absent,
    Is(T),
    Unreadable,
}

impl<T> Shown<T> {
    pub(crate) fn readable(&self) -> bool {
        !matches!(self, Self::Unreadable)
    }

    pub(crate) fn get(self) -> Option<T> {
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

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum RequestId {
    Number(i64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub(crate) struct RpcError {
    #[serde(default, deserialize_with = "lenient")]
    pub code: i64,
    #[serde(default, deserialize_with = "lenient")]
    pub message: String,
    #[serde(default)]
    pub data: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Line {
    Reply {
        id: RequestId,
        result: Result<Value, RpcError>,
    },
    Request {
        id: RequestId,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    UnreadRequest(RequestId),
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

pub(crate) fn read(line: &[u8]) -> Line {
    let m = match serde_json::from_slice::<Envelope>(line) {
        Ok(m) => m,
        Err(_) => match mend(line).and_then(|line| serde_json::from_str::<Envelope>(&line).ok()) {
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

pub(crate) fn unread(start: &[u8], end: &[u8]) -> Line {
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
                        fields.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(())
        }
    }
    let mut head = Head::default();
    let _ = serde_json::Deserializer::from_slice(start).deserialize_map(&mut head);
    match head.id.or_else(|| last_id(end)) {
        Some(id) if head.method => Line::UnreadRequest(id),
        Some(id) => Line::UnreadReply(id),
        None => Line::Broken,
    }
}

pub(crate) fn text_at(line: &[u8], path: &[&str]) -> Option<String> {
    value_at(line, path)
}

pub(crate) fn value_at<T: DeserializeOwned>(line: &[u8], path: &[&str]) -> Option<T> {
    struct Find<'a, T> {
        path: &'a [&'a str],
        found: &'a mut Option<T>,
    }
    impl<'de, T: DeserializeOwned> DeserializeSeed<'de> for Find<'_, T> {
        type Value = ();

        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_map(self)
        }
    }
    impl<'de, T: DeserializeOwned> Visitor<'de> for Find<'_, T> {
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
    let _ = find.deserialize(&mut serde_json::Deserializer::from_slice(line));
    found
}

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
        assert_eq!(unread(start, br#"aaaa","id":7}}"#), Line::Broken);
    }
}
