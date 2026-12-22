//! Damage to one line that a fake CLI prints, or to the fake itself.
//!
//! `FAKE_BREAK` names a file that holds `<n> <how>`: what happens to the `n`-th line (from 0) of the
//! first process that finds it; that process removes it, so the next one is whole. The damaged line
//! says first what it is and whose, as the real CLIs do, so its first half does too, whatever order
//! `serde_json` was built to write.
//!
//! - `cut`: only its first half comes, with a line end. `glue`: without one.
//! - `bytes`: a byte in its middle is no UTF-8. `long`: it is 50 MB long. `type`: its texts are numbers.
//! - `drop`: it does not come. `twice`: it comes twice. `swap`: it comes after the next one.
//! - `mute`: nothing comes any more and nothing is read, but the process stays.
//! - `dies`: half of it comes, then words on stderr and exit code 3. `quiet`: the same without words.
//!   `leaves`: exit code 0 before it. `killed`: SIGKILL before it. `orphan`: as `dies`, and a child holds
//!   its stdout and stderr open.

use serde_json::Value;
use std::io::{Result, Write};
use std::process::{Command, exit};
use std::time::Duration;

pub struct Damaged<W> {
    out: W,
    line: Vec<u8>,
    /// How many lines were written before this one.
    written: usize,
    damage: Option<(usize, String)>,
    held: Option<Vec<u8>>,
}

impl<W: Write> Damaged<W> {
    pub fn new(out: W) -> Self {
        let damage = std::env::var_os("FAKE_BREAK").and_then(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            std::fs::remove_file(path).ok()?;
            let (at, how) = text.trim().split_once(' ').expect("<n> <how>");
            Some((at.parse().expect("a number"), how.to_owned()))
        });
        Self {
            out,
            line: Vec::new(),
            written: 0,
            damage,
            held: None,
        }
    }

    fn print(&mut self, line: Vec<u8>) -> Result<()> {
        let at = self.written;
        self.written += 1;
        let how = match &self.damage {
            Some((n, how)) if *n == at => how.clone(),
            _ => {
                self.out.write_all(&line)?;
                return match self.held.take() {
                    Some(held) => self.out.write_all(&held),
                    None => Ok(()),
                };
            }
        };
        let line = named_first(&line);
        let half = line.len() / 2;
        let die = |out: &mut W, code| -> ! {
            let _ = out.write_all(&line[..half]).and_then(|()| out.flush());
            exit(code)
        };
        match how.as_str() {
            "cut" => self.out.write_all(&[&line[..half], b"\n"].concat()),
            "glue" => self.out.write_all(&line[..half]),
            "bytes" => {
                let mut line = line.clone();
                let text = |i: &usize| line[*i].is_ascii_alphanumeric();
                let at = (half..line.len()).find(text).unwrap_or(half);
                line[at] = 0xff;
                self.out.write_all(&line)
            }
            "long" => {
                let end = line.iter().rposition(|b| *b == b'}').expect("an object");
                self.out.write_all(&line[..end])?;
                self.out.write_all(b",\"more\":\"")?;
                for _ in 0..50 {
                    self.out.write_all(&vec![b'x'; 1 << 20])?;
                }
                self.out.write_all(b"\"}\n")
            }
            "type" => {
                let mut v: Value = serde_json::from_slice(&line).expect("JSON");
                numbers(&mut v);
                writeln!(self.out, "{v}")
            }
            "drop" => Ok(()),
            "twice" => self.out.write_all(&[&line[..], &line[..]].concat()),
            "swap" => {
                self.held = Some(line);
                Ok(())
            }
            "mute" => loop {
                std::thread::sleep(Duration::from_secs(3600));
            },
            "dies" => {
                std::io::stderr().write_all(b"fake: out of memory\n")?;
                die(&mut self.out, 3)
            }
            "quiet" => die(&mut self.out, 3),
            "leaves" => exit(0),
            "killed" => {
                let me = std::process::id().to_string();
                Command::new("kill").args(["-KILL", &me]).status()?;
                unreachable!("killed")
            }
            "orphan" => {
                let _child = Command::new("sleep").arg("60").spawn()?;
                die(&mut self.out, 3)
            }
            other => panic!("FAKE_BREAK: {other}?"),
        }
    }
}

/// `line` with what it is and its ids in front.
fn named_first(line: &[u8]) -> Vec<u8> {
    let Value::Object(mut fields) = serde_json::from_slice(line).expect("JSON") else {
        panic!("an object");
    };
    let mut parts = Vec::new();
    for name in ["type", "subtype", "request_id", "method", "id"] {
        if let Some(v) = fields.remove(name) {
            parts.push(format!("\"{name}\":{v}"));
        }
    }
    let rest = Value::Object(fields).to_string();
    let rest = rest.strip_prefix('{').expect("an object");
    let comma = if parts.is_empty() || rest == "}" {
        ""
    } else {
        ","
    };
    format!("{{{}{comma}{rest}\n", parts.join(",")).into_bytes()
}

/// Every text in `v` but the names of what it is becomes a number.
fn numbers(v: &mut Value) {
    match v {
        Value::Object(fields) => (fields.iter_mut())
            .filter(|(name, _)| !["type", "subtype", "method"].contains(&name.as_str()))
            .for_each(|(_, v)| numbers(v)),
        Value::Array(entries) => entries.iter_mut().for_each(numbers),
        Value::String(_) => *v = 7.into(),
        _ => {}
    }
}

impl<W: Write> Write for Damaged<W> {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            self.line.extend_from_slice(part);
            if part.ends_with(b"\n") {
                let line = std::mem::take(&mut self.line);
                self.print(line)?;
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> Result<()> {
        self.out.flush()
    }
}
