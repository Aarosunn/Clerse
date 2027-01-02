use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub const BRIDGE_ARG: &str = "connect";
pub const BRIDGE: u32 = 1;

/// What `clerse-daemon connect` writes before it passes bytes on (REMOTE.md §1). It has no `Debug`:
/// the key is in it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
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

pub fn holder(_: &Path) -> io::Result<Held> {
    Ok(Held::NotNamedYet)
}

#[cfg(test)]
mod tests;
