//! The list of machines, `machines.json`: REMOTE.md §1.

use clerse_protocol::{MachineId, data_dir};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Machine {
    pub name: String,
    pub ssh: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<MachineId>,
    #[serde(flatten)]
    newer: Map<String, Value>,
}

impl Machine {
    pub fn new(name: &str, ssh: &str) -> Machine {
        Machine {
            name: name.into(),
            ssh: ssh.into(),
            id: None,
            newer: Map::new(),
        }
    }
}

pub fn path() -> PathBuf {
    data_dir().join("machines.json")
}

pub fn named(_: &Path, _: &str) -> Result<Machine, String> {
    Err("not built".into())
}

pub fn check_ssh_name(_: &str) -> Result<(), String> {
    Ok(())
}

pub fn met(_: &Path, _: &str, _: &MachineId) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
