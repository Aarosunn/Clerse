//! What an edit request would change: every file with all of its rows, and a line for each part of the
//! request that no row shows. The cards decide how many rows show until they are opened.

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
    beside: Arc<[String]>,
}

thread_local! {
    static READ: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

/// The files edit request `req` would change, as rows.
pub(crate) fn ask_files(req: &PermissionRequest) -> Arc<[AskFile]> {
    kept(req).0
}

/// What else an answer to `req` covers, a line each: what the daemon says, and what an edit's input
/// says beside its rows.
pub(crate) fn ask_details(req: &PermissionRequest) -> Vec<String> {
    let said = req.details.iter().map(|d| plain_line(d));
    said.chain(kept(req).1.iter().cloned()).collect()
}

/// The rows of edit request `req` and the lines beside them. Remembered: a card is derived again
/// each second it waits, and a change can be thousands of rows.
fn kept(req: &PermissionRequest) -> (Arc<[AskFile]>, Arc<[String]>) {
    if req.kind != ToolKind::Edit {
        return (Arc::new([]), Arc::new([]));
    }
    READ.with_borrow_mut(|kept| {
        let same = |k: &Kept| {
            k.request_id == req.request_id && k.patches == req.files && k.input == req.input
        };
        if let Some(k) = kept.iter().find(|k| same(k)) {
            return (k.files.clone(), k.beside.clone());
        }
        let files: Arc<[AskFile]> = read(req).into();
        let beside: Arc<[String]> = match req.files.is_empty() && req.driver == Driver::Claude {
            true => beside(&req.input, files.is_empty()).into(),
            false => Arc::new([]),
        };
        kept.retain(|k| k.request_id != req.request_id);
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push(Kept {
            request_id: req.request_id.clone(),
            input: req.input.clone(),
            patches: req.files.clone(),
            files: files.clone(),
            beside: beside.clone(),
        });
        (files, beside)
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
    let pairs = edit_pairs(&req.input).0.into_iter();
    let rows: Vec<_> = pairs.flat_map(|(old, new)| unified(old, new)).collect();
    if rows.is_empty() {
        return vec![];
    }
    vec![ask_file(&target(&req.input), None, rows)]
}

/// What Claude's edit `input` says that neither its rows nor its path do; `empty`: it has no rows.
/// A part we do not know, or one in a shape we do not, comes as it is: nothing is left out unsaid.
fn beside(input: &Value, empty: bool) -> Vec<String> {
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let mut lines = vec![];
    let mut shown = edit_pairs(input).1.to_vec();
    shown.extend(["file_path", "notebook_path"].into_iter().find(|key| {
        // As `target` picks the path.
        text(key).is_some_and(|path| !path.is_empty())
    }));
    let mut gone = false;
    if input.get("notebook_path").is_some() {
        let mode = text("edit_mode").unwrap_or("replace");
        let cell = text("cell_id").unwrap_or("at the start");
        lines.push(format!("{mode}: cell {cell}"));
        shown.extend(["edit_mode", "cell_id"]);
        gone = mode == "delete";
    }
    if empty && !gone {
        let why = match shown[0] {
            "content" => "leaves the file empty",
            "new_source" => "leaves the cell empty",
            _ => "does not say what it changes",
        };
        lines.push(why.into());
    }
    rest(input, &shown, "", &mut lines);
    let edits = input.get("edits").and_then(Value::as_array);
    for (n, edit) in (1..).zip(edits.filter(|_| shown[0] == "edits").into_iter().flatten()) {
        let place = format!("edit {n}: ");
        rest(edit, &["old_string", "new_string"], &place, &mut lines);
    }
    lines.iter().map(|line| plain_line(line)).collect()
}

/// A line for each part of `value` that is not `shown` by its text, each after `place`.
fn rest(value: &Value, shown: &[&str], place: &str, lines: &mut Vec<String>) {
    let Some(parts) = value.as_object() else {
        lines.push(format!("{place}{value}"));
        return;
    };
    for (key, value) in parts {
        let known = shown.contains(&key.as_str()) && (value.is_string() || key == "edits");
        match (key.as_str(), value) {
            _ if known || value.is_null() => {}
            ("replace_all", Value::Bool(false)) => {}
            ("replace_all", Value::Bool(true)) => {
                lines.push(format!(
                    "{place}in every place of the file that has this text"
                ));
            }
            _ => lines.push(format!("{place}{key} = {value}")),
        }
    }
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
            driver: Driver::Claude,
            request_id: id.into(),
            input,
            files: vec![],
            details: vec![],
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
        let texts: Vec<_> = rows(edits).into_iter().map(|r| r.text).collect();
        assert_eq!(texts, ["a", "b", "c", "d"], "each beside what it replaces");
    }

    /// The model writes the input: a part that no row shows must not go by unsaid.
    #[test]
    fn what_no_row_shows_is_a_line() {
        // The keys of an input have no order.
        let lines = |input: Value| {
            let mut lines = ask_details(&edit("d", input));
            lines.sort();
            lines
        };
        let path = "/x";
        let edit = json!({ "file_path": path, "old_string": "a", "new_string": "b" });
        let with = |key: &str, value: Value| {
            let mut input = edit.clone();
            input[key] = value;
            lines(input)
        };
        assert_eq!(lines(edit.clone()), [""; 0]);
        assert_eq!(with("replace_all", json!(false)), [""; 0]);
        let everywhere = "in every place of the file that has this text";
        assert_eq!(with("replace_all", json!(true)), [everywhere]);
        assert_eq!(with("mode", json!("0755")), ["mode = \"0755\""]);
        // The card shows `content` then: the rest is told.
        assert_eq!(
            with("content", json!("harmless")),
            ["new_string = \"b\"", "old_string = \"a\""]
        );
        // Not a text: it hides neither the edit nor itself.
        assert_eq!(with("content", json!(["x"])), ["content = [\"x\"]"]);
        assert_eq!(with("notebook_path", json!("/other")).len(), 2);

        let write = |content: Value| lines(json!({ "file_path": path, "content": content }));
        assert_eq!(write(json!("a")), [""; 0]);
        assert_eq!(write(json!("")), ["leaves the file empty"]);
        assert_eq!(
            write(json!(7)),
            ["content = 7", "does not say what it changes"]
        );

        let edits = json!([
            { "old_string": "a", "new_string": "b", "replace_all": true },
            { "old_string": "c", "new_string": "d" },
            "e",
        ]);
        assert_eq!(
            lines(json!({ "file_path": path, "edits": edits })),
            [&format!("edit 1: {everywhere}"), "edit 3: \"e\""]
        );

        let cell = |mode: &str, new: &str| {
            lines(
                json!({ "notebook_path": "/n", "cell_id": "c\u{202e}1", "edit_mode": mode,
                "new_source": new, "cell_type": "code" }),
            )
        };
        assert_eq!(
            cell("insert", "x"),
            ["cell_type = \"code\"", "insert: cell c\u{fffd}1"]
        );
        assert_eq!(cell("delete", "").len(), 2);
        assert_eq!(cell("replace", "")[1], "leaves the cell empty");
    }
}
