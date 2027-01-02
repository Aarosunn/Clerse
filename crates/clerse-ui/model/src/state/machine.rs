use std::collections::HashSet;
use std::path::{Path, PathBuf};

use clerse_protocol::{MachineId, ProjectId, data_dir};

use super::{Model, unix_ms};
use crate::app::client::remote::Met;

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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Of {
    key: MachineKey,
    name: String,
    clock_ahead: i64,
}

impl MachineKey {
    pub fn kept_in(&self) -> Option<PathBuf> {
        match self {
            MachineKey::Here => Some(data_dir()),
            MachineKey::NotMet => None,
            MachineKey::Far(id) => {
                let id = String::from(id.0.clone());
                Some(data_dir().join("far").join(id))
            }
        }
    }
}

impl Model {
    pub fn is_of_far_machine(&mut self, name: &str) {
        self.daemon_paths = Default::default();
        self.cwd = String::new();
        self.of = Of {
            key: MachineKey::NotMet,
            name: name.into(),
            clock_ahead: 0,
        };
    }

    pub fn meet(&mut self, met: &Met) {
        self.of.key = MachineKey::Far(met.machine.clone());
        self.of.clock_ahead = met.clock_ahead;
    }

    pub fn working_projects(&self) -> HashSet<ProjectId> {
        let working = self.activity.iter().filter(|(_, since)| since.is_some());
        working.map(|(project, _)| *project).collect()
    }

    pub fn machine(&self) -> &MachineKey {
        &self.of.key
    }

    pub fn is_of_this_machine(&self) -> bool {
        self.of.key == MachineKey::Here
    }

    pub fn unix_ms(&self) -> i64 {
        unix_ms().saturating_add(self.of.clock_ahead)
    }

    pub fn by_our_clock(&self, at: i64) -> i64 {
        at.saturating_sub(self.of.clock_ahead)
    }

    pub fn on_this_disk(&self, path: &Path) -> Result<PathBuf, FarPath> {
        match &self.of.key {
            MachineKey::Here => Ok(path.to_owned()),
            far => Err(FarPath {
                machine: far.clone(),
                path: path.to_string_lossy().into_owned(),
            }),
        }
    }

    pub fn file_is_elsewhere(&self) -> String {
        format!("This file is on {}.", self.of.name)
    }

    pub fn folders_are_elsewhere(&self) -> Option<String> {
        let words = || format!("The folders are on {}: type the path.", self.of.name);
        (!self.is_of_this_machine()).then(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::Hex32;

    fn met(digit: &str, clock_ahead: i64) -> Met {
        Met {
            machine: MachineId(Hex32::try_from(digit.repeat(32)).unwrap()),
            can: vec![],
            at: None,
            clock_ahead,
        }
    }

    #[test]
    fn a_path_of_another_machine_is_never_one_of_this_disk() {
        let file = Path::new("/etc/hostname");
        let mut model = Model::new("/w");
        assert_eq!(model.on_this_disk(file), Ok(file.to_owned()));
        model.is_of_far_machine("Server");
        assert!(
            model.on_this_disk(file).is_err(),
            "not even before it is met"
        );
        model.meet(&met("a", 0));
        let far = model.on_this_disk(file).unwrap_err();
        assert_eq!(far.machine, MachineKey::Far(met("a", 0).machine));
        assert_eq!(far.path, "/etc/hostname");
    }

    #[test]
    fn times_of_another_machine_are_compared_with_its_clock() {
        let mut model = Model::new("/w");
        let hour = 3_600_000;
        assert!((model.unix_ms() - unix_ms()).abs() < hour / 2);
        model.meet(&met("a", -hour));
        assert!((model.unix_ms() - unix_ms() + hour).abs() < hour / 2);
    }

    #[test]
    fn each_machine_keeps_its_things_in_a_folder_of_its_own() {
        let far = |digit| MachineKey::Far(met(digit, 0).machine).kept_in().unwrap();
        assert_eq!(MachineKey::Here.kept_in(), Some(data_dir()));
        assert_ne!(far("a"), far("b"));
        assert!(far("a").ends_with(format!("far/{}", "a".repeat(32))));
        assert_eq!(MachineKey::NotMet.kept_in(), None);
    }
}
