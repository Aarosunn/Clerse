//! Images of a message. Codex reads them from files, so each lies in our data folder for one turn.

use crate::App;
use crate::data::store::now_ms;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use clerse_protocol::{AttachmentInput, AttachmentKind};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const PREFIX: &str = "codex-image-";

pub(super) fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("tmp")
}

/// The files of one message; removed when this is dropped.
#[derive(Default)]
pub(super) struct Images(Vec<PathBuf>);

impl Images {
    pub(super) fn write(data_dir: &Path, attachments: &[AttachmentInput]) -> io::Result<Self> {
        let mut images = Self::default();
        for a in (attachments.iter()).filter(|a| a.kind == AttachmentKind::Image) {
            let bytes = BASE64_STANDARD.decode(&a.data).map_err(io::Error::other)?;
            let folder = folder(data_dir);
            crate::create_private_dir(&folder, 0o700)?;
            static LAST: AtomicU64 = AtomicU64::new(0);
            let n = LAST.fetch_add(1, Ordering::Relaxed);
            // `check_attachments` lets only a few plain types through.
            let kind = a
                .media_type
                .as_deref()
                .and_then(|m| m.strip_prefix("image/"));
            let (ms, pid) = (now_ms(), std::process::id());
            let name = format!("{PREFIX}{ms}-{pid}-{n}.{}", kind.unwrap_or("png"));
            let path = folder.join(name);
            let mut file = private_file(&path)?;
            images.0.push(path); // before the write: half a file is removed too
            file.write_all(&bytes)?;
        }
        Ok(images)
    }

    pub(super) fn paths(&self) -> &[PathBuf] {
        &self.0
    }
}

impl Drop for Images {
    fn drop(&mut self) {
        for path in &self.0 {
            remove(path);
        }
    }
}

/// Never one that is there already, nor through a link.
pub(super) fn private_file(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn remove(path: &Path) {
    if let Err(e) = std::fs::remove_file(path) {
        eprintln!("clerse-daemon: could not remove {}: {e}", path.display());
    }
}

/// Removes what a daemon that was killed left behind, the output of its shells too. At the start only:
/// no turn runs yet.
pub(crate) fn remove_old_files(app: &App) {
    let Ok(entries) = std::fs::read_dir(folder(&app.data_dir)) else {
        return; // nothing was written yet
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if [PREFIX, super::left::PREFIX]
            .iter()
            .any(|p| name.starts_with(p))
        {
            remove(&entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn attachment(kind: AttachmentKind, data: &str) -> AttachmentInput {
        let media_type = (kind == AttachmentKind::Image).then(|| "image/webp".to_owned());
        AttachmentInput {
            kind,
            name: "a/../b".into(),
            media_type,
            data: data.into(),
        }
    }

    #[test]
    fn an_image_is_a_private_file_for_one_turn() {
        let dir = tempfile::tempdir().unwrap();
        let all = [
            attachment(AttachmentKind::Note, "x"),
            attachment(AttachmentKind::Image, "aGk="),
        ];
        let images = Images::write(dir.path(), &all).unwrap();
        let [path] = images.paths() else {
            panic!("only the image is a file");
        };
        let path = path.clone();
        assert_eq!(path.parent(), Some(&*dir.path().join("tmp")));
        assert_eq!(path.extension().unwrap(), "webp");
        assert_eq!(std::fs::read(&path).unwrap(), b"hi");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));
        drop(images);
        assert!(!path.exists());

        let broken = [all[1].clone(), attachment(AttachmentKind::Image, "%")];
        assert!(Images::write(dir.path(), &broken).is_err());
        let left = std::fs::read_dir(dir.path().join("tmp")).unwrap().count();
        assert_eq!(left, 0, "the first one is gone too");
    }
}
