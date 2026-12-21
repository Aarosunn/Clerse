//! Every line of every tape in `dev/fixtures/tapes/` is a protocol message: a client line a
//! `Request`, a daemon line a `ServerMsg`. A tape that drifts from the protocol fails here, not
//! in a UI test that happens to replay it.

use clerse_protocol::{Request, ServerMsg};
use clerse_tape::{Dir, Tape};
use std::path::Path;

#[test]
fn recorded_tapes_parse_as_protocol_messages() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dev/fixtures/tapes");
    let mut tapes = 0;
    for file in std::fs::read_dir(&dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|e| e != "ndjson") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let tape = Tape::load(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!tape.entries.is_empty(), "{name} is empty");
        for (i, e) in tape.entries.iter().enumerate() {
            let line = i + 1;
            match e.dir {
                Dir::ClientToDaemon => {
                    serde_json::from_value::<Request>(e.msg.clone())
                        .unwrap_or_else(|err| panic!("{name}:{line}: not a Request: {err}"));
                }
                Dir::DaemonToClient => {
                    serde_json::from_value::<ServerMsg>(e.msg.clone())
                        .unwrap_or_else(|err| panic!("{name}:{line}: not a ServerMsg: {err}"));
                }
            }
        }
        tapes += 1;
    }
    assert!(tapes >= 9, "only {tapes} tapes found in {dir:?}");
}
