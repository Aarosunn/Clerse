mod programs;

use self::programs::{Programs, number};
use super::remote::Ssh;
use super::remote::ssh::Version;
use crate::app::machines::Machine;
use crate::state::no_daemon::NoDaemon;
use clerse_protocol::Work;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub(super) struct Reach {
    pub(super) machine: Machine,
    pub(super) ssh: Ssh,
    pub(super) version: Option<Version>,
}

pub(super) enum What {
    Start,
    Put {
        programs: Arc<Programs>,
        force: bool,
    },
}

pub(super) enum End {
    Done(Option<String>),
    Busy(Work),
    Newer,
    Failed(NoDaemon),
}

impl Reach {
    fn install(&self, _what: &What, _doing: &dyn Fn(&str)) -> End {
        End::Failed(NoDaemon::Down("not built".into()))
    }
}

pub(super) struct Shipped;

impl Shipped {
    pub(super) fn in_folder(_folder: PathBuf) -> Shipped {
        Shipped
    }

    pub(super) fn programs(&self) -> Option<Result<Arc<Programs>, String>> {
        None
    }
}

pub enum Updated {
    Done,
    Waits(String),
    No(String),
}

#[derive(Clone)]
pub struct Updater {
    pub(super) reach: Reach,
    pub(super) shipped: Arc<Shipped>,
}

impl Updater {
    pub fn update(&self) -> Updated {
        Updated::Done
    }
}

fn free_bytes(_row_of_df: &str) -> Option<u64> {
    None
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
