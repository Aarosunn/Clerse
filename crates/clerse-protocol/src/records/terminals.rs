use super::*;

pub type TerminalId = i64;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
#[serde(transparent)]
pub struct ShellName(pub String);

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Terminal {
    pub id: TerminalId,
    pub project_id: ProjectId,
    pub folder: String,
    pub name: Option<String>,
    pub shell: ShellName,
    pub state: TerminalState,
    pub busy: bool,
    pub cols: Option<u16>,
    pub rows: Option<u16>,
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
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TerminalOutput {
    #[serde(flatten)]
    pub shown: TerminalShown,
    pub answers: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TerminalShown {
    pub from: u64,
    pub end: u64,
    pub start: Option<TerminalBytes>,
    pub pieces: Vec<TerminalPiece>,
    pub skipped: Option<u64>,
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
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub typed: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TerminalBytes(pub Vec<u8>);
