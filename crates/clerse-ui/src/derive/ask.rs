//! What a request would do beside what its card shows at once: every file an edit changes with all of
//! its rows, and a line for each part of the request that nothing else shows. The cards decide how many
//! rows show until they are opened.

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

/// What else an answer to `req` covers, a line each: what the daemon says, and for Claude, whose input
/// comes as it is, what that says beside the command, the question or the rows of an edit. The card
/// of any other tool has its whole input.
pub(crate) fn ask_details(req: &PermissionRequest) -> Vec<String> {
    let mut lines = match (req.driver, req.kind) {
        (_, ToolKind::Edit) => kept(req).1.to_vec(),
        (Driver::Claude, ToolKind::Command) => beside_command(&req.input),
        (_, ToolKind::Question) => beside_question(&req.input),
        _ => vec![],
    };
    let looks_like = named(req).into_iter().filter_map(|text| {
        let word = plain_line(look_alike(&text)?);
        Some(format!(
            "\u{201c}{word}\u{201d} mixes Latin letters with others that can look the same"
        ))
    });
    lines.splice(..0, looks_like);
    lines.extend(req.ask_rule.map(|whose| ask_rule(req, whose)));
    let why = (req.decision_reason.as_deref()).filter(|why| !why.trim().is_empty());
    lines.extend(why.map(|why| plain_line(&format!("asks because: {why}"))));
    let said = req.details.iter().map(|d| plain_line(d));
    said.chain(lines).collect()
}

/// Whose rule wants `req` asked, and that an "always" for its tool does not change that.
fn ask_rule(req: &PermissionRequest, whose: RuleSource) -> String {
    let tool = plain_line(&req.tool_name);
    let rule = match whose {
        RuleSource::Unnamed => {
            let cli = agent_name(req.driver);
            return format!(
                "asks because: a part of this command is on an ask list or needs a yes of its own \
                 ({cli} does not say which), even if {tool} is always allowed"
            );
        }
        RuleSource::Project => "a rule in the project's settings (.claude/settings.json)".into(),
        RuleSource::Local => {
            "a rule in your settings for this project (.claude/settings.local.json)".into()
        }
        RuleSource::User => format!("a rule in your own {} settings", agent_name(req.driver)),
        RuleSource::Managed => "a rule in your organization's settings".into(),
        RuleSource::Other => format!("one of {}'s rules", agent_name(req.driver)),
    };
    format!("asks because: {rule} wants this asked every time, even if {tool} is always allowed")
}

/// The texts of `req` that say what an answer opens: its command, address or paths, and the lines
/// the daemon adds.
fn named(req: &PermissionRequest) -> Vec<String> {
    let mut texts = match req.kind {
        ToolKind::Command => vec![str_of(&req.input, "command")],
        ToolKind::Web => vec![target(&req.input)],
        ToolKind::Edit => kept(req).0.iter().map(|f| f.path.clone()).collect(),
        _ => vec![],
    };
    texts.extend(req.details.iter().cloned());
    texts
}

/// The first word of `text` that has Latin letters and ones of a script with letters that look the
/// same (Greek, Cyrillic, Armenian, Cherokee, and the wide and mathematical forms).
fn look_alike(text: &str) -> Option<&str> {
    let latin = |c: char| c.is_ascii_alphabetic() || matches!(c, '\u{c0}'..='\u{24f}');
    let other = |c: char| {
        matches!(c, '\u{370}'..='\u{58f}' | '\u{13a0}'..='\u{13ff}' | '\u{1c80}'..='\u{1c8f}'
            | '\u{1f00}'..='\u{1fff}' | '\u{a640}'..='\u{a69f}' | '\u{ab70}'..='\u{abbf}'
            | '\u{ff21}'..='\u{ff5a}' | '\u{1d400}'..='\u{1d7ff}')
    };
    text.split(|c: char| !c.is_alphabetic())
        .find(|word| word.contains(latin) && word.contains(other))
}

/// What the `input` of Claude's Bash says beside its command: first what changes how that runs.
fn beside_command(input: &Value) -> Vec<String> {
    let text = |key: &str| input.get(key).is_some_and(Value::is_string);
    if !text("command") {
        return vec![]; // the card shows all of the input
    }
    let said = |key: &str| {
        let value = (input.get(key)).filter(|v| !matches!(v, Value::Null | Value::Bool(false)))?;
        Some(match (key, value) {
            ("dangerouslyDisableSandbox", Value::Bool(true)) => "runs outside the sandbox".into(),
            ("wantsUnfiltered", Value::Bool(true)) => "runs without the network filter".into(),
            ("wantsLocalPorts", Value::Bool(true)) => "may use local ports and sockets".into(),
            ("allowed_domains", Value::Array(hosts)) if hosts.iter().all(Value::is_string) => {
                let hosts: Vec<_> = hosts.iter().filter_map(Value::as_str).collect();
                format!("may reach: {}", hosts.join(", "))
            }
            ("run_in_background", Value::Bool(true)) => {
                "runs in the background, and can go on after the reply".into()
            }
            ("timeout", Value::Number(ms)) => match ms.as_i64() {
                Some(ms) if ms >= 60_000 => format!("time limit: {}", format_duration(ms)),
                _ => format!("time limit: {} s", ms.as_f64()? / 1000.),
            },
            _ => format!("{key} = {value}"),
        })
    };
    // The names and what they do: from the tool's description in Claude Code 2.1.355.
    let how = [
        "dangerouslyDisableSandbox",
        "wantsUnfiltered",
        "wantsLocalPorts",
        "allowed_domains",
        "run_in_background",
        "timeout",
    ];
    let mut lines: Vec<_> = how.into_iter().filter_map(said).collect();
    let mut shown = [&["command"], &how[..]].concat();
    if text("description") {
        shown.push("description"); // the cards say whose words it is
    }
    lines.extend(input_beside(input, &shown));
    lines.iter().map(|line| plain_line(line)).collect()
}

/// What the `input` of a question says beside the questions and their options.
fn beside_question(input: &Value) -> Vec<String> {
    let list = |of: &Value, key: &str| of.get(key).and_then(Value::as_array).cloned();
    let mut lines = vec![];
    rest(input, &["questions"], "", &mut lines);
    let questions = list(input, "questions").unwrap_or_default();
    for (n, question) in (1..).zip(&questions) {
        let of = match questions.len() {
            1 => String::new(),
            _ => format!("question {n}: "),
        };
        rest(
            question,
            &["question", "header", "options"],
            &of,
            &mut lines,
        );
        for (m, option) in (1..).zip(list(question, "options").unwrap_or_default()) {
            let place = format!("{of}option {m}: ");
            rest(&option, &["label", "description"], &place, &mut lines);
        }
    }
    lines.iter().map(|line| plain_line(line)).collect()
}

/// A line for each part of `input` whose name is not among `shown`.
pub(crate) fn input_beside(input: &Value, shown: &[&str]) -> Vec<String> {
    (input.as_object().into_iter().flatten())
        .filter(|(key, value)| !shown.contains(&key.as_str()) && !value.is_null())
        .map(|(key, value)| plain_line(&format!("{key} = {value}")))
        .collect()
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
        let (files, mut lines) = read(req);
        if req.files.is_empty() && req.driver == Driver::Claude {
            lines.extend(beside(&req.input, files.is_empty()));
        }
        let (files, beside) = (Arc::<[_]>::from(files), Arc::<[_]>::from(lines));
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

/// The files of an edit, and a line for each whose rows look the same before and after: one that
/// only changes white space has no rows then, else the line names the characters.
fn read(req: &PermissionRequest) -> (Vec<AskFile>, Vec<String>) {
    let mut lines = vec![];
    if !req.files.is_empty() {
        let file = |f: &FilePatch| {
            let change = match f.change {
                FileChange::Added => Some("new"),
                FileChange::Deleted => Some("deleted"),
                FileChange::Edited | FileChange::Unknown => None,
            };
            let rows = patch_rows(&f.hunks, &mut Some(1));
            let changed = |r: &DiffLine| matches!(r.kind, DiffKind::Added | DiffKind::Removed);
            let places = rows
                .split(|r| !changed(r))
                .filter(|place| !place.is_empty());
            let (unseen, hidden) = (unseen(places.clone()), hidden_change(places));
            let mut file = ask_file(&f.path, change, rows);
            let of = match req.files.len() {
                1 => String::new(),
                _ => format!("{}: ", file.path),
            };
            if let Some(what) = unseen {
                lines.push(format!("{of}{}", only(what, &file)));
                file.rows.clear();
            } else if let Some(says) = hidden {
                lines.push(format!("{of}{says}"));
            }
            file
        };
        return (req.files.iter().map(file).collect(), lines);
    }
    let pairs = edit_pairs(&req.input).0;
    let same = !pairs.is_empty() && pairs.iter().all(|(old, new)| old == new);
    let places: Vec<_> = (pairs.into_iter())
        .map(|(old, new)| unified(old, new))
        .filter(|rows| !rows.is_empty())
        .collect();
    if places.is_empty() {
        return (vec![], lines);
    }
    let places = places.iter().map(Vec::as_slice);
    let (unseen, hidden) = (unseen(places.clone()), hidden_change(places.clone()));
    let mut file = ask_file(
        &target(&req.input),
        None,
        places.collect::<Vec<_>>().concat(),
    );
    if let Some(what) = unseen {
        lines.push(match same {
            true => "changes nothing: the new text is the old one".into(),
            false => only(what, &file),
        });
        file.rows.clear();
    } else {
        lines.extend(hidden);
    }
    (vec![file], lines)
}

/// The rows of `kind` in one place of an edit, each as `as_seen` has it.
fn side(place: &[DiffLine], kind: DiffKind, as_seen: fn(&str) -> String) -> Vec<String> {
    let rows = place.iter().filter(|r| r.kind == kind);
    rows.map(|r| as_seen(&r.text)).collect()
}

/// Is each of `places` the same before and after, `as_seen`?
fn same<'a>(
    mut places: impl Iterator<Item = &'a [DiffLine]> + Clone,
    as_seen: fn(&str) -> String,
) -> bool {
    let of = |p: &[DiffLine], kind| side(p, kind, as_seen);
    places.clone().next().is_some()
        && places.all(|p| of(p, DiffKind::Removed) == of(p, DiffKind::Added))
}

/// A line without the white space that does not show: what is at its end, and which one a tab is.
fn without_space(line: &str) -> String {
    line.trim_end_matches([' ', '\t', '\r'])
        .replace('\t', "    ")
}

/// What an edit changes if all of that is white space nobody sees. By the characters themselves, not
/// by how they are drawn: one that hides can change what the text does.
fn unseen<'a>(places: impl Iterator<Item = &'a [DiffLine]> + Clone) -> Option<&'static str> {
    if same(places.clone(), |line| {
        line.trim_end_matches('\r').to_owned()
    }) {
        Some("line endings")
    } else if same(places, without_space) {
        Some("white space that does not show (at the ends of lines, or tabs)")
    } else {
        None
    }
}

/// How many characters [`hidden_change`] names.
const NAMED: usize = 8;

/// For an edit whose rows look the same before and after, and are not: which characters change.
fn hidden_change<'a>(places: impl Iterator<Item = &'a [DiffLine]> + Clone) -> Option<String> {
    if !same(places.clone(), |line| plain_line(&without_space(line))) {
        return None;
    }
    let text = |p, kind| side(p, kind, without_space).join("\n");
    let mut changes = vec![];
    for place in places {
        let (old, new) = (text(place, DiffKind::Removed), text(place, DiffKind::Added));
        for (a, b) in old.chars().zip(new.chars()).filter(|(a, b)| a != b) {
            let says = format!("U+{:04X} becomes U+{:04X}", a as u32, b as u32);
            if !changes.contains(&says) {
                changes.push(says);
            }
        }
    }
    let more = changes.len().saturating_sub(NAMED);
    changes.truncate(NAMED);
    changes.extend((more > 0).then(|| format!("{more} more")));
    (!changes.is_empty()).then(|| {
        let changes = changes.join(", ");
        format!("changes characters that do not show, or that look the same: {changes}")
    })
}

fn only(what: &str, file: &AskFile) -> String {
    let n = file.added.max(file.removed);
    let s = if n == 1 { "" } else { "s" };
    format!("changes only {what}, in {n} line{s}")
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

/// A line for each part of `value` that is not `shown` by its text, or one by one, each after `place`.
fn rest(value: &Value, shown: &[&str], place: &str, lines: &mut Vec<String>) {
    let Some(parts) = value.as_object() else {
        lines.push(format!("{place}{value}"));
        return;
    };
    for (key, value) in parts {
        let listed = value.is_array() && ["edits", "questions", "options"].contains(&key.as_str());
        let known = shown.contains(&key.as_str()) && (value.is_string() || listed);
        match (key.as_str(), value) {
            _ if known || value.is_null() => {}
            ("replace_all" | "multiSelect", Value::Bool(false)) => {}
            // The card has rows for it.
            ("optional" | "multiSelect", Value::Bool(true)) => {}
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

    /// Equal rows with a minus and a plus would say that something changes, and not what.
    #[test]
    fn a_change_that_does_not_show_is_said_in_words() {
        let of = |old: &str, new: &str| {
            let input = json!({ "file_path": "/x", "old_string": old, "new_string": new });
            let ask = edit("w", input);
            (ask_files(&ask)[0].rows.len(), ask_details(&ask))
        };
        let ends = "changes only line endings, in 2 lines";
        assert_eq!(of("a\r\nb\r\n", "a\nb\n"), (0, vec![ends.to_owned()]));
        let space = "changes only white space that does not show (at the ends of lines, or tabs), \
                     in 1 line";
        assert_eq!(of("\ta", "    a  "), (0, vec![space.to_owned()]));
        let nothing = "changes nothing: the new text is the old one";
        assert_eq!(of("a", "a"), (0, vec![nothing.to_owned()]));
        // How far a line is indented shows, and can change what it does.
        assert_eq!(of("a", "  a"), (2, vec![]));
        // These draw alike, and the second turns the line around: no white space.
        let named = |said: &str| {
            let what = "changes characters that do not show, or that look the same: ";
            vec![format!("{what}{said}")]
        };
        let turned = "U+200B becomes U+202E";
        assert_eq!(of("a\u{200b}b", "a\u{202e}b"), (2, named(turned)));
        assert_eq!(of("a \u{200b}", "a \u{202e} "), (2, named(turned)));
        let hidden = |from: u32| (from..from + 10).filter_map(char::from_u32).collect();
        let (old, new): (String, String) = (hidden(0xe0020), hidden(0xe0040));
        let (rows, says) = of(&old, &new);
        assert_eq!(rows, 2);
        assert!(
            says[0].ends_with("U+E0027 becomes U+E0047, 2 more"),
            "{says:?}"
        );
        assert_eq!(of("a\u{200b}b", "ab"), (2, vec![]), "that shows");
        assert_eq!(of("a \nb", "a\nc").0, 4);

        let patch = |path: &str, lines: &[&str]| FilePatch {
            path: path.into(),
            hunks: vec![clerse_protocol::PatchHunk {
                old_start: 1,
                new_start: 1,
                lines: lines.iter().map(|l| (*l).to_owned()).collect(),
            }],
            ..Default::default()
        };
        let ask = PermissionRequest {
            driver: Driver::Codex,
            files: vec![
                patch("/a", &["-x\r", "+x", " y", "-z\r", "+z"]),
                // The line moves: it goes at one place and comes at another.
                patch("/b", &["-x", " y", "+x"]),
            ],
            ..edit("m", Value::Null)
        };
        let rows: Vec<_> = ask_files(&ask).iter().map(|f| f.rows.len()).collect();
        assert_eq!(rows, [0, 3]);
        assert_eq!(ask_details(&ask), [format!("/a: {ends}")]);
    }

    #[test]
    fn letters_that_look_like_others_are_named() {
        for (text, word) in [
            ("/home/p\u{430}ypal/x", Some("p\u{430}ypal")),
            ("cat \u{3bf}ne", Some("\u{3bf}ne")),
            ("https://g\u{ff4f}od.example", Some("g\u{ff4f}od")),
            // A name in one script is what it seems.
            ("/home/\u{434}\u{43e}\u{43c}/file.rs", None),
            ("/home/caf\u{e9}/\u{65e5}\u{672c}", None),
            ("ls", None),
        ] {
            assert_eq!(look_alike(text), word, "{text}");
        }
        let write =
            |path: &str| ask_details(&edit("l", json!({ "file_path": path, "content": "a" })));
        let says =
            "\u{201c}\u{440}ath\u{201d} mixes Latin letters with others that can look the same";
        assert_eq!(write("/\u{440}ath"), [says]);
        assert_eq!(write("/path"), [""; 0]);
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

    /// What decides how a command runs comes first and in words; a part we do not know as it is.
    #[test]
    fn what_a_command_says_beside_itself_is_a_line() {
        let lines = |input: Value| {
            ask_details(&PermissionRequest {
                kind: ToolKind::Command,
                ..edit("c", input)
            })
        };
        let all = json!({ "command": "ls", "description": "List", "later": "x\u{202e}", "timeout": 1500,
            "run_in_background": true, "allowed_domains": ["a.example", "b.example"],
            "wantsLocalPorts": true, "wantsUnfiltered": true, "dangerouslyDisableSandbox": true });
        assert_eq!(
            lines(all),
            [
                "runs outside the sandbox",
                "runs without the network filter",
                "may use local ports and sockets",
                "may reach: a.example, b.example",
                "runs in the background, and can go on after the reply",
                "time limit: 1.5 s",
                "later = \"x\u{fffd}\"",
            ]
        );
        let long = json!({ "command": "ls", "timeout": 600_000 });
        assert_eq!(lines(long), ["time limit: 10m 0s"]);
        let no = json!({ "command": "ls", "run_in_background": false,
            "dangerouslyDisableSandbox": false, "timeout": null });
        assert_eq!(lines(no), [""; 0]);
        // In a shape we do not know it is still said.
        let odd = json!({ "command": "ls", "dangerouslyDisableSandbox": "yes" });
        assert_eq!(lines(odd), ["dangerouslyDisableSandbox = \"yes\""]);
        let odd = json!({ "command": "", "description": ["x"] });
        assert_eq!(lines(odd), ["description = [\"x\"]"]);
        // The card has the whole input then.
        assert_eq!(lines(json!({ "command": ["ls"], "timeout": 1 })), [""; 0]);
    }

    #[test]
    fn what_a_question_says_beside_its_options_is_a_line() {
        let lines = |questions: Value| {
            ask_details(&PermissionRequest {
                kind: ToolKind::Question,
                decision_reason: Some("the user has to".into()),
                ..edit("q", json!({ "questions": questions }))
            })
        };
        let option = json!({ "label": "A", "description": "first" });
        let plain = json!({ "question": "Which?", "header": "H", "options": [option],
            "multiSelect": false });
        let why = "asks because: the user has to";
        assert_eq!(lines(json!([plain])), [why]);
        let mut more = plain.clone();
        more["multiSelect"] = json!(true);
        more["options"][0]["preview"] = json!("p");
        let mut said = lines(json!([plain, more]));
        said.sort();
        assert_eq!(said, [why, "question 2: option 1: preview = \"p\""]);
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
