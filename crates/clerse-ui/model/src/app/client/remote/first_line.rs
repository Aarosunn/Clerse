use clerse_protocol::{BRIDGE, BridgeLine};
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::net::UnixStream;
use std::time::Instant;

const MAX_LINE: usize = 4 * 1024;
const MAX_SKIPPED_BYTES: usize = 64 * 1024;
const MAX_SKIPPED_LINES: usize = 200;
const MARK: &str = r#"{"clerse_bridge":"#;

pub(super) enum First {
    Line(BridgeLine),
    NotYet,
    Ended,
    NoBridge,
}

#[derive(Default)]
pub(super) struct Skipped {
    line: Vec<u8>,
    bytes: usize,
    lines: usize,
}

/// What a login shell prints before the bridge's line is skipped, also on the same line.
pub(super) fn read(
    reader: &mut BufReader<UnixStream>,
    skipped: &mut Skipped,
    until: Instant,
) -> First {
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return First::NotYet;
        }
        if reader.get_ref().set_read_timeout(Some(left)).is_err() {
            return First::Ended;
        }
        let there = match reader.fill_buf() {
            Ok([]) => return First::Ended,
            Ok(there) => there,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Err(_) => return First::Ended,
        };
        let end = there.iter().position(|b| *b == b'\n');
        let take = end.map_or(there.len(), |end| end + 1);
        skipped.line.extend_from_slice(&there[..take]);
        skipped.bytes += take;
        reader.consume(take);
        if end.is_some() {
            let line = std::mem::take(&mut skipped.line);
            let line = String::from_utf8_lossy(&line);
            if let Some(at) = line.find(MARK) {
                return bridge(&line[at..]).map_or(First::NoBridge, First::Line);
            }
            skipped.lines += 1;
        }
        if skipped.bytes > MAX_SKIPPED_BYTES + MAX_LINE || skipped.lines > MAX_SKIPPED_LINES {
            return First::NoBridge;
        }
    }
}

fn bridge(line: &str) -> Option<BridgeLine> {
    let line = Some(line).filter(|line| line.len() <= MAX_LINE)?;
    let line: BridgeLine = serde_json::from_str(line).ok()?;
    (line.clerse_bridge == BRIDGE).then_some(line)
}
