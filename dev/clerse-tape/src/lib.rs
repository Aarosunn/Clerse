//! Record and replay the daemon's NDJSON socket, so UI work needs no live `claude`.
//!
//! A tape is NDJSON, one message per line, `t` in ms since the first; `dir` is `c2d` (client to daemon)
//! or `d2c`:
//! `{"t": 120, "dir": "c2d", "msg": {"id":1,"method":"project.list","params":{}}}`
//! `msg` is unchanged but for what can be a secret: a folder's files (`folder.get`), a terminal's bytes.

mod drive;
mod play;
mod record;
mod synth;

pub use drive::drive;
pub use play::serve;
pub use record::record;
pub use synth::synth;

use clerse_protocol::{key_path, read_key};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{io, path::Path};

fn key_of(daemon: &Path) -> io::Result<Option<String>> {
    match read_key(&key_path(daemon)) {
        Err(from_before_the_keys) if from_before_the_keys.kind() == io::ErrorKind::NotFound => {
            Ok(None)
        }
        key => key.map(Some),
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    #[serde(rename = "c2d")]
    ClientToDaemon,
    #[serde(rename = "d2c")]
    DaemonToClient,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Entry {
    pub t: u64,
    pub dir: Dir,
    pub msg: Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tape {
    pub entries: Vec<Entry>,
}

impl Tape {
    pub fn parse(text: &str) -> io::Result<Tape> {
        let entries = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).map_err(io::Error::from))
            .collect::<io::Result<_>>()?;
        Ok(Tape { entries })
    }

    pub fn load(path: &Path) -> io::Result<Tape> {
        Tape::parse(&std::fs::read_to_string(path)?)
    }

    pub fn to_ndjson(&self) -> String {
        self.entries.iter().map(clerse_protocol::encode).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let text = concat!(
            r#"{"t":0,"dir":"c2d","msg":{"id":1,"method":"project.list","params":{}}}"#,
            "\n",
            r#"{"t":4,"dir":"d2c","msg":{"id":1,"result":[]}}"#,
            "\n"
        );
        let tape = Tape::parse(text).unwrap();
        assert_eq!(tape.entries.len(), 2);
        assert_eq!(tape.entries[1].dir, Dir::DaemonToClient);
        assert_eq!(tape.to_ndjson(), text);
    }

    #[test]
    fn bad_line_is_an_error() {
        assert!(Tape::parse("not json\n").is_err());
    }
}
