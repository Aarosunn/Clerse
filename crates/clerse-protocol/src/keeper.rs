use crate::messages::Response;
use crate::records::{ShellEnded, ShellName, TerminalBytes};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::Value;
use std::fmt;

pub const PROTOCOL: u32 = 1;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub call: Call,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum Call {
    Hello {},
    List {},
    Open(Open),
    Read {
        shell: ShellName,
        #[serde(default)]
        from: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wait: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        most: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        skip: bool,
    },
    Write {
        shell: ShellName,
        data: TerminalBytes,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        answer: bool,
    },
    Resize {
        shell: ShellName,
        cols: u16,
        rows: u16,
    },
    Close {
        shell: ShellName,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        anyway: bool,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub shell: ShellName,
    pub program: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    pub folder: String,
    pub env: Env,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Serialize, Clone, PartialEq, Eq)]
#[serde(transparent)]
pub struct Env(pub Vec<(TerminalBytes, TerminalBytes)>);

impl fmt::Debug for Env {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} variables", self.0.len())
    }
}

impl<'de> Deserialize<'de> for Env {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        serde_json::from_value(Value::deserialize(from)?)
            .map(Self)
            .map_err(|_| D::Error::custom("not pairs of base64"))
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub protocol: u32,
    pub release: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct HeldShell {
    pub shell: ShellName,
    pub cols: u16,
    pub rows: u16,
    pub busy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<ShellEnded>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(untagged)]
pub enum Said {
    Response(Response),
    Event(Event),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    ShellChanged(HeldShell),
    #[serde(other)]
    Unknown,
}
