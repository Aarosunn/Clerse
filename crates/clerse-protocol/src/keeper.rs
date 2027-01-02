use crate::messages::Response;
use crate::records::{ShellEnded, ShellName, TerminalBytes};
use serde::{Deserialize, Serialize};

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
        from: u64,
        wait: bool,
        most: Option<u32>,
        skip: bool,
    },
    Write {
        shell: ShellName,
        data: TerminalBytes,
        answer: bool,
    },
    Resize {
        shell: ShellName,
        cols: u16,
        rows: u16,
    },
    Close {
        shell: ShellName,
        anyway: bool,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub shell: ShellName,
    pub program: String,
    pub args: Vec<String>,
    pub folder: String,
    pub env: Env,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Env(pub Vec<(TerminalBytes, TerminalBytes)>);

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
    Unknown,
}
