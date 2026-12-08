//! Turning files and Viewer windows into `turn.send` attachments
//! (docs/archive/plans/backend-attach-btw.md).
//! Pure apart from `read_file`: the daemon never opens a user path, so the client reads the bytes.

use base64::Engine;
use clerse_protocol::{AttachmentInput, AttachmentKind, ToolCall};
use std::path::Path;

use crate::canvas::scene::WinKind;
use crate::derive::{attach_kind, edit_strings, file_name, str_of, target};

/// The daemon's limits (`PROTOCOL.md`); checked here too so the chip can say why at once.
pub const MAX_ATTACHMENTS: usize = 20;
pub const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_TEXT_BYTES: u64 = 256 * 1024;

fn image_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// An image the clipboard holds (`format` is its extension, "png"), as an attachment.
pub fn image_input(name: &str, media_type: &str, bytes: &[u8]) -> Result<AttachmentInput, String> {
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(format!("{name}: image over 5 MB"));
    }
    Ok(AttachmentInput {
        kind: AttachmentKind::Image,
        name: name.into(),
        media_type: Some(media_type.into()),
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

/// Read a file the user picked or dropped: an image by its extension, anything else as UTF-8 text.
pub fn read_file(path: &Path) -> Result<AttachmentInput, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |f| f.to_string_lossy().into(),
    );
    let meta = std::fs::metadata(path).map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name}: not a file"));
    }
    let limit = if image_type(path).is_some() {
        MAX_IMAGE_BYTES
    } else {
        MAX_TEXT_BYTES
    };
    if meta.len() > limit {
        return Err(format!("{name}: over {} KB", limit / 1024));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    match image_type(path) {
        Some(mt) => image_input(&name, mt, &bytes),
        None => Ok(AttachmentInput {
            kind: AttachmentKind::File,
            name: name.clone(),
            media_type: None,
            data: String::from_utf8(bytes)
                .map_err(|_| format!("{name}: not text or a known image"))?,
        }),
    }
}

/// What an open Viewer window shows, as an attachment: a read file (the text Claude was shown), or
/// the old and new text of an edit. Other windows (terminals) have none. Diffs come from the tool
/// call's strings, not the file on disk (port-map-2 row 5).
pub fn viewer_input(t: &ToolCall) -> Option<AttachmentInput> {
    let path = str_of(&t.input, "file_path");
    match attach_kind(&t.name)? {
        WinKind::File => Some(AttachmentInput {
            kind: AttachmentKind::File,
            name: if path.is_empty() {
                target(&t.input)
            } else {
                path
            },
            media_type: None,
            data: t.result.clone().filter(|r| !r.is_empty())?,
        }),
        WinKind::Diff => {
            let (old, new) = edit_strings(t);
            Some(AttachmentInput {
                kind: AttachmentKind::Diff,
                name: format!("diff of {}", file_name(&path)),
                media_type: None,
                data: format!("--- before\n{old}\n+++ after\n{new}"),
            })
        }
        _ => None,
    }
}

/// Add `a` to `list` unless it is a copy or the list is full; the error is for the status line.
pub fn push(list: &mut Vec<AttachmentInput>, a: AttachmentInput) -> Result<(), String> {
    if list.len() >= MAX_ATTACHMENTS {
        return Err(format!("at most {MAX_ATTACHMENTS} attachments"));
    }
    if !list.contains(&a) {
        list.push(a);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(name: &str, input: serde_json::Value, result: Option<&str>) -> ToolCall {
        ToolCall {
            id: "t".into(),
            name: name.into(),
            input,
            result: result.map(Into::into),
            ..Default::default()
        }
    }

    #[test]
    fn files_become_text_or_images_and_limits_say_why() {
        let dir = std::env::temp_dir().join(format!("clerse-attach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("a.rs");
        std::fs::write(&txt, "fn main() {}").unwrap();
        let a = read_file(&txt).unwrap();
        assert_eq!(
            (a.kind, a.name.as_str(), a.data.as_str()),
            (AttachmentKind::File, "a.rs", "fn main() {}")
        );
        let png = dir.join("p.PNG");
        std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
        let i = read_file(&png).unwrap();
        assert_eq!(
            (i.kind, i.media_type.as_deref(), i.data.as_str()),
            (AttachmentKind::Image, Some("image/png"), "iVBORw==")
        );
        let bin = dir.join("b.bin");
        std::fs::write(&bin, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_file(&bin).unwrap_err().contains("not text"));
        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'x'; MAX_TEXT_BYTES as usize + 1]).unwrap();
        assert!(read_file(&big).unwrap_err().contains("over 256 KB"));
        assert!(read_file(&dir).unwrap_err().contains("not a file"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn viewers_become_file_and_diff_attachments_and_terminals_do_not() {
        let r = tool(
            "Read",
            json!({"file_path": "/p/src/store.rs"}),
            Some("1\tfn x"),
        );
        let a = viewer_input(&r).unwrap();
        assert_eq!(
            (a.kind, a.name.as_str(), a.data.as_str()),
            (AttachmentKind::File, "/p/src/store.rs", "1\tfn x")
        );
        assert!(viewer_input(&tool("Read", json!({"file_path": "/p/x"}), None)).is_none());
        let e = tool(
            "Edit",
            json!({"file_path": "/p/ipc.rs", "old_string": "a", "new_string": "b"}),
            Some("ok"),
        );
        let d = viewer_input(&e).unwrap();
        assert_eq!(
            (d.kind, d.name.as_str()),
            (AttachmentKind::Diff, "diff of ipc.rs")
        );
        assert!(d.data.contains("--- before\na\n+++ after\nb"));
        assert!(viewer_input(&tool("Bash", json!({"command": "ls"}), Some("x"))).is_none());
    }

    #[test]
    fn push_skips_copies_and_stops_at_the_limit() {
        let one = |n: &str| AttachmentInput {
            kind: AttachmentKind::Note,
            name: n.into(),
            media_type: None,
            data: "x".into(),
        };
        let mut l = vec![];
        push(&mut l, one("a")).unwrap();
        push(&mut l, one("a")).unwrap();
        assert_eq!(l.len(), 1);
        for i in 0..MAX_ATTACHMENTS {
            let _ = push(&mut l, one(&format!("n{i}")));
        }
        assert!(push(&mut l, one("late")).is_err());
        assert_eq!(l.len(), MAX_ATTACHMENTS);
    }
}
