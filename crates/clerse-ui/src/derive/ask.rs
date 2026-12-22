//! What an edit request would change: every file with all of its rows. The cards decide how much of
//! it shows until it is opened.

use super::*;
use std::cell::RefCell;
use std::sync::Arc;

/// Rows of an edit's change a request card shows until it is opened (UX page `askEdit`).
pub(crate) const PREVIEW_ROWS: usize = 9;

/// Requests whose rows are kept: more never wait at once in practice, and one that is not kept is
/// only read again.
const KEPT: usize = 16;

struct Kept {
    request_id: String,
    input: Value,
    patches: Vec<FilePatch>,
    files: Arc<[AskFile]>,
}

thread_local! {
    static READ: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

/// The files edit request `req` would change, as rows. Remembered: a card is derived again each
/// second it waits, and a change can be thousands of rows.
pub(crate) fn ask_files(req: &PermissionRequest) -> Arc<[AskFile]> {
    if req.kind != ToolKind::Edit {
        return Arc::new([]);
    }
    READ.with_borrow_mut(|kept| {
        let same = |k: &Kept| {
            k.request_id == req.request_id && k.patches == req.files && k.input == req.input
        };
        if let Some(k) = kept.iter().find(|k| same(k)) {
            return k.files.clone();
        }
        let files: Arc<[AskFile]> = read(req).into();
        kept.retain(|k| k.request_id != req.request_id);
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push(Kept {
            request_id: req.request_id.clone(),
            input: req.input.clone(),
            patches: req.files.clone(),
            files: files.clone(),
        });
        files
    })
}

/// How many rows of each file a card draws: all once it is `open`, before that the first
/// [`PREVIEW_ROWS`] of them all together.
pub(crate) fn rows_shown(files: &[AskFile], open: bool) -> impl Iterator<Item = usize> {
    let mut room = if open { usize::MAX } else { PREVIEW_ROWS };
    files.iter().map(move |f| {
        let shown = f.rows.len().min(room);
        room -= shown;
        shown
    })
}

fn read(req: &PermissionRequest) -> Vec<AskFile> {
    if !req.files.is_empty() {
        let file = |f: &FilePatch| {
            let change = match f.change {
                FileChange::Added => Some("new"),
                FileChange::Deleted => Some("deleted"),
                FileChange::Edited | FileChange::Unknown => None,
            };
            ask_file(&f.path, change, patch_rows(&f.hunks, &mut Some(1)))
        };
        return req.files.iter().map(file).collect();
    }
    let (old, new) = edit_pair(&req.input);
    let rows = unified(&old, &new);
    if rows.is_empty() {
        return vec![];
    }
    vec![ask_file(&target(&req.input), None, rows)]
}

fn ask_file(path: &str, change: Option<&'static str>, mut rows: Vec<DiffLine>) -> AskFile {
    for row in &mut rows {
        row.text = plain_text(&row.text);
    }
    let count = |kind| rows.iter().filter(|r| r.kind == kind).count();
    AskFile {
        path: plain_line(path),
        change,
        added: count(DiffKind::Added),
        removed: count(DiffKind::Removed),
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn edit(id: &str, input: Value) -> PermissionRequest {
        PermissionRequest {
            request_id: id.into(),
            kind: ToolKind::Edit,
            input,
            files: vec![],
            ..crate::fixtures::sections::several_files_ask(1, 0)
        }
    }

    #[test]
    fn a_change_is_read_once_and_again_when_the_request_differs() {
        let one = edit("r", json!({ "file_path": "/x", "content": "a\nb" }));
        let read = ask_files(&one);
        assert_eq!((read[0].added, read[0].removed), (2, 0));
        assert!(Arc::ptr_eq(&read, &ask_files(&one)));
        let other = edit("r", json!({ "file_path": "/x", "content": "a" }));
        assert_eq!(ask_files(&other)[0].rows.len(), 1);
        for n in 0..KEPT {
            ask_files(&edit(&n.to_string(), one.input.clone()));
        }
        assert_eq!(READ.with_borrow(Vec::len), KEPT);
        assert_eq!(ask_files(&other)[0].rows.len(), 1, "read again");
    }

    #[test]
    fn the_files_share_the_rows_a_closed_card_has() {
        let file = |n: usize| ask_file("a", None, unified("", &"x\n".repeat(n)));
        let files = [file(7), file(5), file(0), file(3)];
        let shown = |open| rows_shown(&files, open).collect::<Vec<_>>();
        assert_eq!(shown(false), [7, 2, 0, 0]);
        assert_eq!(shown(true), [7, 5, 0, 3]);
    }

    #[test]
    fn every_edit_tool_says_what_it_writes() {
        let rows = |input| ask_files(&edit("t", input))[0].rows.clone();
        let cell = json!({ "notebook_path": "/n.ipynb", "new_source": "x = 1\ny = 2" });
        assert_eq!(rows(cell).len(), 2);
        let edits = json!({ "file_path": "/x", "edits": [
            { "old_string": "a", "new_string": "b" },
            { "old_string": "c", "new_string": "d" },
        ] });
        assert_eq!(rows(edits).len(), 4);
    }
}
