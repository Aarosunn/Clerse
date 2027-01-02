use super::*;
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserializer, Serializer, de::Error};
use std::fmt;

pub type TerminalId = i64;

const TERMINAL_METHODS: [&str; 8] = [
    "terminal.list",
    "terminal.open",
    "terminal.start",
    "terminal.rename",
    "terminal.close",
    "terminal.read",
    "terminal.write",
    "terminal.resize",
];

pub fn is_like_a_terminals(method: &str) -> bool {
    method.to_lowercase().contains("terminal")
}

pub fn terminal_method(name: &str) -> Option<&'static str> {
    TERMINAL_METHODS.into_iter().find(|known| *known == name)
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
#[serde(transparent)]
pub struct ShellName(pub String);

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Terminal {
    pub id: TerminalId,
    pub project_id: ProjectId,
    pub folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub shell: ShellName,
    pub state: TerminalState,
    #[serde(default)]
    pub busy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub opened_at: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerminalState {
    Open,
    Ended,
    Lost,
    Away,
    OtherVersion,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TerminalOutput {
    #[serde(flatten)]
    pub shown: TerminalShown,
    #[serde(default)]
    pub answers: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TerminalShown {
    pub from: u64,
    pub end: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<TerminalBytes>,
    pub pieces: Vec<TerminalPiece>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<ShellEnded>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TerminalPiece {
    pub cols: u16,
    pub rows: u16,
    pub data: TerminalBytes,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellEnded {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<i32>,
    pub typed: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct TerminalBytes(pub Vec<u8>);

impl fmt::Debug for TerminalBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

impl Serialize for TerminalBytes {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&BASE64_STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for TerminalBytes {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let given = Value::deserialize(from)?;
        (given.as_str())
            .and_then(|text| BASE64_STANDARD.decode(text).ok())
            .map(Self)
            .ok_or_else(|| D::Error::custom("not base64"))
    }
}
