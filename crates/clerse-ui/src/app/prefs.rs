use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    pub sidebar_collapsed: bool,
}

pub fn path() -> PathBuf {
    clerse_protocol::data_dir().join("ui-prefs.json")
}

impl UiPrefs {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, serde_json::to_string_pretty(self)?)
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
        };
        p.save(&file);
        assert_eq!(UiPrefs::load(&file), p);
        std::fs::write(&file, "{not json").unwrap();
        assert_eq!(UiPrefs::load(&file), UiPrefs::default());
        std::fs::write(&file, r#"{"later_pref": 1}"#).unwrap();
        assert_eq!(UiPrefs::load(&file), UiPrefs::default());
        let old = r#"{"sidebar_collapsed": true, "details_collapsed": true, "suggested_collapsed": false}"#;
        std::fs::write(&file, old).unwrap();
        assert_eq!(UiPrefs::load(&file), p);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
