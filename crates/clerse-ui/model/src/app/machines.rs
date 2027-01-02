//! The list of machines, `machines.json`: REMOTE.md §1.

use clerse_protocol::{MachineId, data_dir};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const VERSION: u32 = 1;
const MOST: usize = 32;
const LONGEST_NAME: usize = 255;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct List {
    version: u32,
    #[serde(default)]
    machines: Vec<Machine>,
    #[serde(flatten)]
    newer: Map<String, Value>,
}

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

pub fn named(list: &Path, name: &str) -> Result<Machine, String> {
    let found = load(list)?.machines.into_iter().find(|m| m.name == name);
    let machine = found.ok_or_else(|| format!("{} has no machine {name:?}", list.display()))?;
    check_ssh_name(&machine.ssh)?;
    Ok(machine)
}

pub fn check_ssh_name(name: &str) -> Result<(), String> {
    let begins_well = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '['))
    };
    let may_be_there = |c: char| c.is_ascii_alphanumeric() || "._-:@[]".contains(c);
    let is_good = name.len() <= LONGEST_NAME
        && name.chars().all(may_be_there)
        && name.split('@').all(begins_well);
    match is_good {
        true => Ok(()),
        false => Err(format!(
            "{name:?} is no name that Clerse gives to ssh: 1 to 255 letters, digits or . _ - : @ [ ], \
             beginning with a letter or digit. For more, write a Host entry in the settings of ssh."
        )),
    }
}

pub fn met(list: &Path, name: &str, id: &MachineId) -> Result<(), String> {
    let mut all = load(list)?;
    let mut others = all.machines.iter().filter(|m| m.name != name);
    if let Some(other) = others.find(|m| m.id.as_ref() == Some(id)) {
        return Err(format!("That is {} already.", other.name));
    }
    let Some(machine) = all.machines.iter_mut().find(|m| m.name == name) else {
        return Err(format!("{name} is not in the list of machines any more."));
    };
    if machine.id.as_ref() == Some(id) {
        return Ok(());
    }
    machine.id = Some(id.clone());
    save(list, &all).map_err(|e| format!("Clerse can't write {}: {e}", list.display()))
}

fn load(path: &Path) -> Result<List, String> {
    let wrong = |why: &dyn std::fmt::Display| format!("{} can't be used: {why}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| wrong(&e))?;
    let list: List = serde_json::from_str(&text).map_err(|e| wrong(&e))?;
    if list.version != VERSION {
        return Err(wrong(&format!("its version is {}", list.version)));
    }
    if list.machines.len() > MOST {
        return Err(wrong(&format!("it has more than {MOST} machines")));
    }
    for (nth, machine) in list.machines.iter().enumerate() {
        let name = &machine.name;
        if name.is_empty() || name.len() > LONGEST_NAME || name.chars().any(char::is_control) {
            return Err(wrong(&format!("{name:?} is no name")));
        }
        if list.machines[..nth].iter().any(|other| other.name == *name) {
            return Err(wrong(&format!("two machines are called {name:?}")));
        }
    }
    Ok(list)
}

fn save(path: &Path, list: &List) -> io::Result<()> {
    let beside = path.with_extension(format!("json.new-{}", std::process::id()));
    let _ = std::fs::remove_file(&beside);
    let write = || {
        let mut new = OpenOptions::new();
        let mut file = new.write(true).create_new(true).mode(0o600).open(&beside)?;
        file.write_all(serde_json::to_string_pretty(list)?.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&beside, path)
    };
    write().inspect_err(|_| drop(std::fs::remove_file(&beside)))
}

#[cfg(test)]
pub(crate) mod tests;
