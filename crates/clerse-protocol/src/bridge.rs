use serde::{Deserialize, Serialize};
use std::fs::{File, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub const BRIDGE_ARG: &str = "connect";
pub const BRIDGE: u32 = 1;

/// Not v0.1.0's `clerse.db` (ADR 0027).
pub const DB_FILE: &str = "canvas.db";

const MAX_HOLDER: u64 = 16 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct BridgeLine {
    pub clerse_bridge: u32,
    pub release: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(flatten)]
    pub says: BridgeSays,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(untagged)]
pub enum BridgeSays {
    Key { key: String },
    No { no: NoBridge, why: String },
}

impl std::fmt::Debug for BridgeSays {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BridgeSays::Key { .. } => f.write_str("Key { a secret }"),
            BridgeSays::No { no, why } => write!(f, "No {{ {no:?}, {why:?} }}"),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NoBridge {
    NoDaemon,
    NoKey,
    NoAnswer,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub pid: u32,
    pub socket: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    Free,
    By(Holder),
    NotNamedYet,
}

pub fn lock_path(of: &Path) -> PathBuf {
    let mut path = of.as_os_str().to_owned();
    path.push(".lock");
    path.into()
}

pub fn daemon_socket() -> PathBuf {
    let given = std::env::var_os("CLERSE_SOCKET").is_some();
    let db = (!given).then(|| crate::data_dir().join(DB_FILE));
    db.and_then(|db| socket_of_holder(&db))
        .unwrap_or_else(crate::socket_path)
}

pub fn socket_of_holder(db: &Path) -> Option<PathBuf> {
    match holder(db) {
        Ok(Held::By(by)) => Some(by.socket),
        _ => None,
    }
}

pub fn holder(db: &Path) -> io::Result<Held> {
    let db = db.canonicalize().unwrap_or_else(|_| db.to_owned());
    let lock = match File::open(lock_path(&db)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Held::Free),
        opened => opened?,
    };
    match lock.try_lock_shared() {
        Ok(()) => return Ok(Held::Free),
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(e)) => return Err(e),
    }
    let mut text = String::new();
    lock.take(MAX_HOLDER).read_to_string(&mut text)?;
    Ok(serde_json::from_str(&text).map_or(Held::NotNamedYet, Held::By))
}

#[cfg(test)]
mod tests;
