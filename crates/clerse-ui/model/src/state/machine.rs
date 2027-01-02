use std::path::{Path, PathBuf};

use clerse_protocol::{MachineId, data_dir};

use super::{Model, unix_ms};
use crate::app::client::remote::Met;

/// With a chat's or card's number it names that one of all machines (REMOTE.md §2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum MachineKey {
    #[default]
    Here,
    NotMet,
    Far(MachineId),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FarPath {
    pub machine: MachineKey,
    pub path: String,
}

impl MachineKey {
    pub fn kept_in(&self) -> Option<PathBuf> {
        Some(data_dir())
    }
}

impl Model {
    pub fn is_of_far_machine(&mut self, _: &str) {}

    pub fn meet(&mut self, _: &Met) {}

    pub fn unix_ms(&self) -> i64 {
        unix_ms()
    }

    pub fn on_this_disk(&self, path: &Path) -> Result<PathBuf, FarPath> {
        Ok(path.to_owned())
    }
}
