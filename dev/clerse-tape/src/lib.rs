//! Record and replay the daemon's NDJSON socket, so UI work needs no live `claude`.
//!
//! # Tape format
//! NDJSON, one object per line:
//!
//! ```text
//! {"t": 120, "dir": "c2d", "msg": {"id":1,"method":"project.list","params":{}}}
//! {"t": 124, "dir": "d2c", "msg": {"id":1,"result":[]}}
//! ```
//!
//! `t` is milliseconds since the first message on the tape, `dir` is `c2d` (client to daemon)
//! or `d2c` (daemon to client), `msg` is the original JSON message, unchanged but for
//! what the files of a folder hold (`folder.get`): that can be a secret.
//!
//! - [`record`]: transparent proxy between a client and the real daemon, logging a tape.
//! - [`serve`]: fake daemon that replays a tape (see `play.rs` for the matching rules).
//! - [`synth`]: generates a long-stream tape (see `dev/fixtures/tapes/long-stream.ndjson`).
//! - [`drive`]: scripted client used to record the tapes in `dev/fixtures/tapes/`.

mod drive;
mod play;
mod record;
mod synth;

pub use drive::drive;
pub use play::serve;
pub use record::record;
pub use synth::synth;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{io, path::Path};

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
