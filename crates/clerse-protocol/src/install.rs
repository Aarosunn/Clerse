use crate::Work;
use serde::{Deserialize, Serialize};

pub const INSTALL_ARG: &str = "install";
pub const FORCE_ARG: &str = "--force";
pub const INSTALL: u32 = 1;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct InstallLine {
    pub clerse_install: u32,
    pub is: Installing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<Work>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
}

impl InstallLine {
    pub fn new(is: Installing) -> InstallLine {
        InstallLine {
            clerse_install: INSTALL,
            is,
            why: None,
            work: None,
            release: None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Installing {
    Doing,
    Done,
    Busy,
    Newer,
    Failed,
    #[serde(other)]
    Unknown,
}

pub fn release(version: &str) -> Vec<u32> {
    let numbers = version.split(['-', '+']).next().unwrap_or_default();
    let numbers = numbers.split('.').map(|n| n.parse().unwrap_or(0));
    numbers.collect()
}
