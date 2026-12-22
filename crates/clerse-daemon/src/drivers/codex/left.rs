//! What a chat keeps of a command that Codex left running after its turn: a background shell for the
//! daemon (ADR 0026). Codex names no file with a command's output, so what it sends is written to one
//! of ours, which goes when the daemon has taken what it keeps.

use super::images::private_file;
use crate::data::store::now_ms;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A file that grows beyond this begins again with its last [`KEPT`] bytes: a server can run for days.
const MAX_FILE: u64 = 16 * 1024 * 1024;
const KEPT: usize = 64 * 1024;

pub(super) const PREFIX: &str = "codex-shell-";

pub(super) struct Left {
    /// Where it runs: the chat's thread, or a subagent's.
    pub thread: String,
    /// `None`: it could not be written.
    file: Option<Output>,
    pub stop: Stop,
    /// Codex did not list it the last time, and has not said how it ended.
    pub missing: bool,
}

/// Does the user want it ended?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    No,
    /// Codex is being asked.
    Asking,
    /// Codex was asked. Its end, or the next look at its list, says what came of it.
    Asked,
}

impl Left {
    pub(super) fn new(thread: &str, folder: &Path) -> io::Result<(Self, PathBuf)> {
        let file = Output::new(folder)?;
        let path = file.path.clone();
        let left = Self {
            file: Some(file),
            ..Self::without_file(thread)
        };
        Ok((left, path))
    }

    pub(super) fn without_file(thread: &str) -> Self {
        Self {
            thread: thread.to_owned(),
            file: None,
            stop: Stop::No,
            missing: false,
        }
    }

    /// Err: nothing more of it is kept.
    pub(super) fn wrote(&mut self, text: &str) -> io::Result<()> {
        let Some(file) = &mut self.file else {
            return Ok(());
        };
        let written = file.add(text, MAX_FILE);
        if written.is_err() {
            self.file = None;
        }
        written
    }

    /// Its end came with `output`, all it wrote. What it wrote before its first piece came is only
    /// there (`background-terminals` has such a line).
    pub(super) fn wrote_in_all(&mut self, output: &str) -> io::Result<()> {
        match &mut self.file {
            Some(file) if file.told < output.len() as u64 => file.begin_again(output),
            _ => Ok(()),
        }
    }
}

struct Output {
    path: PathBuf,
    file: File,
    len: u64,
    /// The bytes that came, those that were cut off too.
    told: u64,
}

impl Output {
    fn new(folder: &Path) -> io::Result<Self> {
        crate::create_private_dir(folder, 0o700)?;
        static LAST: AtomicU64 = AtomicU64::new(0);
        let n = LAST.fetch_add(1, Ordering::Relaxed);
        // The process too: tests of several processes share a folder.
        let (ms, pid) = (now_ms(), std::process::id());
        let path = folder.join(format!("{PREFIX}{ms}-{pid}-{n}.output"));
        let file = private_file(&path)?;
        Ok(Self {
            path,
            file,
            len: 0,
            told: 0,
        })
    }

    fn add(&mut self, text: &str, most: u64) -> io::Result<()> {
        self.told += text.len() as u64;
        if self.len + text.len() as u64 > most {
            let mut kept = std::fs::read_to_string(&self.path)?;
            kept.push_str(text);
            let from = kept.ceil_char_boundary(kept.len().saturating_sub(KEPT));
            // A reader that was further on sees that there is less now, and begins again.
            return self.begin_again(&kept[from..]);
        }
        self.put(text)
    }

    fn begin_again(&mut self, text: &str) -> io::Result<()> {
        self.file = File::create(&self.path)?;
        self.len = 0;
        self.put(text)
    }

    fn put(&mut self, text: &str) -> io::Result<()> {
        self.file.write_all(text.as_bytes())?;
        self.len += text.len() as u64;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_begins_again_with_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let mut output = Output::new(dir.path()).unwrap();
        let read = |o: &Output| std::fs::read_to_string(&o.path).unwrap();
        let most = KEPT as u64 + 10;
        output.add(&"é".repeat(KEPT / 2), most).unwrap();
        output.add("0123456789", most).unwrap();
        assert_eq!(output.len, most);
        output.add("more", most).unwrap();
        let kept = read(&output);
        assert!(kept.len() <= KEPT && kept.ends_with("é0123456789more"));
        assert_eq!(output.len, kept.len() as u64);
        output.add("!", most).unwrap();
        assert!(read(&output).ends_with("more!"));
    }
}
