//! Damage to one line that a fake CLI prints, or to the fake itself: `FAKE_BREAK`,
//! docs/spec/DRIVERS.md §10.

use serde_json::Value;
use std::fs::File;
use std::io::{Result, Write};
use std::path::PathBuf;
use std::process::{Command, exit};
use std::time::Duration;

pub(crate) struct Damaged<W> {
    out: W,
    line: Vec<u8>,
    written: usize,
    damage: Option<Damage>,
    held: Option<Vec<u8>>,
}

struct Damage {
    file: PathBuf,
    _lock: File,
    at: usize,
    how: String,
}

impl Damage {
    fn first_to_find() -> Option<Self> {
        let file = PathBuf::from(std::env::var_os("FAKE_BREAK")?);
        let lock = File::open(&file).ok()?;
        lock.try_lock().ok()?;
        let text = std::fs::read_to_string(&file).expect("read FAKE_BREAK");
        let (at, how) = text.trim().split_once(' ').expect("<n> <how>");
        Some(Self {
            at: at.parse().expect("a number"),
            how: how.to_owned(),
            file,
            _lock: lock,
        })
    }
}

impl<W: Write> Damaged<W> {
    pub(crate) fn new(out: W) -> Self {
        Self {
            out,
            line: Vec::new(),
            written: 0,
            damage: Damage::first_to_find(),
            held: None,
        }
    }

    fn print(&mut self, line: Vec<u8>) -> Result<()> {
        let at = self.written;
        self.written += 1;
        let Some(damage) = self.damage.take_if(|damage| damage.at == at) else {
            self.out.write_all(&line)?;
            return match self.held.take() {
                Some(held) => self.out.write_all(&held),
                None => Ok(()),
            };
        };
        std::fs::remove_file(&damage.file).expect("remove FAKE_BREAK");
        let line = named_first(&line);
        let half = line.len() / 2;
        let die = |out: &mut W, code| -> ! {
            let _ = out.write_all(&line[..half]).and_then(|()| out.flush());
            exit(code)
        };
        match damage.how.as_str() {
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
