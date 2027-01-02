//! The way to a daemon on another machine: REMOTE.md §1.

mod ssh;
mod words;

pub(super) use self::ssh::Line;
use super::Connection;
use crate::app::machines::Machine;
use crate::state::no_daemon::NoDaemon;
use clerse_protocol::{Can, MachineId, Place};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

pub type Ssh = Arc<dyn Fn() -> Command + Send + Sync>;

pub struct Patience {
    pub says_it_waits: Duration,
    pub gives_up: Duration,
}

impl Default for Patience {
    fn default() -> Patience {
        Patience {
            says_it_waits: Duration::from_secs(30),
            gives_up: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Met {
    pub machine: MachineId,
    pub can: Vec<Can>,
    pub at: Option<Place>,
    pub clock_ahead: i64,
}

pub struct Finder {
    machine: Machine,
    list: PathBuf,
    ssh: Ssh,
    patience: Patience,
    opening: Option<Opening>,
    daemon: i64,
}

struct Opening {
    line: Line,
}

impl Finder {
    pub fn with(machine: Machine, list: PathBuf, ssh: Ssh, patience: Patience) -> Finder {
        Finder {
            machine,
            list,
            ssh,
            patience,
            opening: None,
            daemon: 0,
        }
    }

    pub fn daemon(&self) -> i64 {
        self.daemon
    }

    pub fn find(&mut self) -> Result<Connection, NoDaemon> {
        let _ = (&self.list, &self.ssh, &self.patience);
        Err(words::of_ssh(&self.machine, None, ""))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
