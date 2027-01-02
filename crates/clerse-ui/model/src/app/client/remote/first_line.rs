use clerse_protocol::{BRIDGE, BridgeLine};
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::net::UnixStream;
use std::time::Instant;

const MAX_LINE: usize = 4 * 1024;
const MAX_SKIPPED_BYTES: usize = 64 * 1024;
const MAX_SKIPPED_LINES: usize = 200;
const MARK: &str = r#"{"clerse_bridge":"#;

pub(in crate::app::client) enum Marked {
    Line(String),
    NotYet,
    Ended,
    TooMuch,
}

pub(super) enum First {
    Line(BridgeLine),
    NotYet,
    Ended,
    NoBridge,
}

#[derive(Default)]
pub(in crate::app::client) struct Skipped {
    line: Vec<u8>,
    bytes: usize,
    lines: usize,
}

pub(super) fn read(
    reader: &mut BufReader<UnixStream>,
    skipped: &mut Skipped,
    until: Instant,
) -> First {
    match marked(reader, skipped, until, MARK) {
        Marked::Line(line) => bridge(&line).map_or(First::NoBridge, First::Line),
        Marked::NotYet => First::NotYet,
        Marked::Ended => First::Ended,
        Marked::TooMuch => First::NoBridge,
    }
}

pub(in crate::app::client) fn marked(
    reader: &mut BufReader<UnixStream>,
    skipped: &mut Skipped,
    until: Instant,
    mark: &str,
) -> Marked {
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Marked::NotYet;
        }
        if reader.get_ref().set_read_timeout(Some(left)).is_err() {
            return Marked::Ended;
        }
        let there = match reader.fill_buf() {
            Ok([]) => return Marked::Ended,
            Ok(there) => there,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Err(_) => return Marked::Ended,
        };
        let end = there.iter().position(|b| *b == b'\n');
        let take = end.map_or(there.len(), |end| end + 1);
        skipped.line.extend_from_slice(&there[..take]);
        skipped.bytes += take;
        reader.consume(take);
        if end.is_some() {
            let line = std::mem::take(&mut skipped.line);
            let line = String::from_utf8_lossy(&line);
            if let Some(at) = line.find(mark) {
                return Marked::Line(line[at..].to_owned());
            }
            skipped.lines += 1;
        }
        if skipped.bytes > MAX_SKIPPED_BYTES + MAX_LINE || skipped.lines > MAX_SKIPPED_LINES {
            return Marked::TooMuch;
        }
    }
}

fn bridge(line: &str) -> Option<BridgeLine> {
    let line = Some(line).filter(|line| line.len() <= MAX_LINE)?;
    let line: BridgeLine = serde_json::from_str(line).ok()?;
    (line.clerse_bridge == BRIDGE).then_some(line)
}
