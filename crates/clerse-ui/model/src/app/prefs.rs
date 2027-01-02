use clerse_protocol::NodeId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    pub sidebar_collapsed: bool,
    pub closed_said: bool,
    pub dock_pick: HashMap<NodeId, NodeId>,
}

pub fn path() -> PathBuf {
    clerse_protocol::data_dir().join("ui-prefs.json")
}

impl UiPrefs {
    pub fn load(path: &Path) -> Self {
        Self::read(path).unwrap_or_default()
    }

    pub fn read(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self, path: &Path) {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let new = path.with_extension("json.new");
            let mut file = std::fs::File::create(&new)?;
            file.write_all(serde_json::to_string_pretty(self)?.as_bytes())?;
            file.sync_data()?;
            std::fs::rename(&new, path)
        };
        if let Err(e) = write() {
            eprintln!("clerse: could not save {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("clerse-prefs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn prefs_round_trip_and_a_missing_or_broken_file_is_defaults() {
        let dir = temp("rt");
        let file = dir.join("nested").join("ui-prefs.json");
        assert_eq!(UiPrefs::load(&file), UiPrefs::default());
        let p = UiPrefs {
            sidebar_collapsed: true,
            closed_said: true,
            dock_pick: [(3, 5), (7, 9)].into(),
        };
        p.save(&file);
        assert_eq!(UiPrefs::load(&file), p);
        std::fs::write(&file, "{not json").unwrap();
        assert_eq!(UiPrefs::load(&file), UiPrefs::default());
        std::fs::write(&file, r#"{"later_pref": 1}"#).unwrap();
        assert_eq!(UiPrefs::load(&file), UiPrefs::default());
        let old = r#"{"sidebar_collapsed": true, "details_collapsed": true, "suggested_collapsed": false}"#;
        std::fs::write(&file, old).unwrap();
        let unsaid = UiPrefs {
            sidebar_collapsed: true,
            ..UiPrefs::default()
        };
        assert_eq!(UiPrefs::load(&file), unsaid);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_replaces_the_file_whole() {
        use std::io::Read;
        let dir = temp("whole");
        let file = dir.join("ui-prefs.json");
        UiPrefs::default().save(&file);
        let before = std::fs::read_to_string(&file).unwrap();
        let mut open = std::fs::File::open(&file).unwrap();
        UiPrefs {
            sidebar_collapsed: true,
            ..UiPrefs::default()
        }
        .save(&file);
        let mut seen = String::new();
        open.read_to_string(&mut seen).unwrap();
        assert_eq!(seen, before, "a reader of the old file sees it whole");
        assert!(UiPrefs::load(&file).sidebar_collapsed);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
