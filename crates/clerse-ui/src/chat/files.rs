//! The files of a message. Those still being read belong to it too, so they go wherever it goes.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use clerse_protocol::AttachmentInput;
use serde::{Deserialize, Serialize};

use super::attach;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Files {
    read: Vec<AttachmentInput>,
    #[serde(skip)]
    reading: Vec<Reading>,
}

#[derive(Debug, Clone, Default)]
pub struct Reading(Arc<OnceLock<WasRead>>);

#[derive(Debug, Clone, Default)]
pub struct WasRead {
    files: Vec<AttachmentInput>,
    report: Report,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    refused: Vec<String>,
    pub attached_twice: Option<String>,
}

impl PartialEq for Reading {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Reading {
    pub fn is_over(self, was_read: WasRead) {
        self.0.get_or_init(|| was_read);
    }
}

pub fn read_all(picked: Vec<Result<PathBuf, String>>) -> WasRead {
    let mut all = WasRead::default();
    for path in picked {
        match path.and_then(|p| attach::read_file(&p)) {
            Ok(file) => all.report.add(&mut all.files, file),
            Err(why) => all.report.refused.push(why),
        }
    }
    all
}

impl Report {
    fn add(&mut self, files: &mut Vec<AttachmentInput>, file: AttachmentInput) {
        let name = file.name.clone();
        match attach::push(files, file) {
            Ok(true) => self.attached_twice = None,
            Ok(false) => self.attached_twice = Some(name),
            Err(why) => self.refused.push(why),
        }
    }

    pub fn refusal(&self) -> Option<String> {
        match &self.refused[..] {
            [] => None,
            [why] => Some(why.clone()),
            [why, more @ ..] => Some(format!("{why} (and {} more not attached)", more.len())),
        }
    }
}

impl std::ops::Deref for Files {
    type Target = [AttachmentInput];

    fn deref(&self) -> &Self::Target {
        &self.read
    }
}

impl From<Vec<AttachmentInput>> for Files {
    fn from(read: Vec<AttachmentInput>) -> Self {
        let reading = vec![];
        Files { read, reading }
    }
}

impl FromIterator<AttachmentInput> for Files {
    fn from_iter<T: IntoIterator<Item = AttachmentInput>>(files: T) -> Self {
        Vec::from_iter(files).into()
    }
}

impl Files {
    pub fn is_empty(&self) -> bool {
        self.read.is_empty() && self.reading.is_empty()
    }

    pub fn all_read(&self) -> bool {
        self.reading.is_empty()
    }

    pub fn read_mut(&mut self) -> &mut Vec<AttachmentInput> {
        &mut self.read
    }

    pub fn push(&mut self, file: AttachmentInput) {
        self.read.push(file);
    }

    pub fn append(&mut self, other: Files) {
        self.read.extend(other.read);
        self.reading.extend(other.reading);
    }

    pub fn push_front(&mut self, mut other: Files) {
        other.append(std::mem::take(self));
        *self = other;
    }

    pub fn wait_for(&mut self, reading: Reading) {
        self.reading.push(reading);
    }

    pub fn take_if_all_read(&mut self) -> Option<Vec<AttachmentInput>> {
        self.all_read().then(|| std::mem::take(&mut self.read))
    }

    pub fn settle(&mut self) -> Option<Report> {
        let mut settled = None;
        while (self.reading.first()).is_some_and(|r| r.0.get().is_some()) {
            let was_read = Arc::unwrap_or_clone(self.reading.remove(0).0).into_inner()?;
            let report = settled.get_or_insert_with(Report::default);
            report.refused.extend(was_read.report.refused);
            report.attached_twice = was_read.report.attached_twice;
            for file in was_read.files {
                report.add(&mut self.read, file);
            }
        }
        settled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::MAX_ATTACHMENTS;

    #[test]
    fn a_read_keeps_no_more_files_than_a_message_takes() {
        let dir = tempfile::tempdir().unwrap();
        let picked = (0..MAX_ATTACHMENTS + 5).map(|i| {
            let path = dir.path().join(format!("{i}.txt"));
            std::fs::write(&path, "one").unwrap();
            Ok(path)
        });
        let all = read_all(picked.collect());
        assert_eq!(all.files.len(), MAX_ATTACHMENTS);
        let why = all.report.refusal().unwrap();
        assert!(why.ends_with("(and 4 more not attached)"), "{why}");
    }

    #[test]
    fn files_keep_the_order_they_were_picked_in() {
        let dir = tempfile::tempdir().unwrap();
        let read = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, "one").unwrap();
            read_all(vec![Ok(path)])
        };
        let (a, b) = (Reading::default(), Reading::default());
        let mut files = Files::default();
        files.wait_for(a.clone());
        files.wait_for(b.clone());
        b.is_over(read("b.txt"));
        assert!(files.settle().is_none());
        a.is_over(read("a.txt"));
        assert!(files.settle().is_some());
        assert_eq!([&*files[0].name, &*files[1].name], ["a.txt", "b.txt"]);
        assert!(files.all_read());
    }
}
