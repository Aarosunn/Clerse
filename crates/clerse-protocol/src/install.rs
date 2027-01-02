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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_an_install_reads_as_the_design_has_it() {
        let busy = r#"{"clerse_install":1,"is":"busy","work":{"turns":2}}"#;
        let busy: InstallLine = serde_json::from_str(busy).unwrap();
        assert_eq!(busy.work.unwrap().turns, 2);
        let newer = r#"{"clerse_install":1,"is":"asleep","why":"w","x":1}"#;
        let newer: InstallLine = serde_json::from_str(newer).unwrap();
        assert_eq!(newer.is, Installing::Unknown);
        let done = serde_json::to_string(&InstallLine::new(Installing::Done)).unwrap();
        assert_eq!(done, r#"{"clerse_install":1,"is":"done"}"#);
    }

    #[test]
    fn releases_are_compared_by_their_numbers() {
        assert!(release("0.10.0") > release("0.9.9"));
        assert_eq!(release("0.2.7-beta+5"), release("0.2.7"));
    }
}
