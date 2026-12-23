//! What is on disk where an edit would write. The CLI only names a path: that can lead somewhere
//! else, or to a file whose text would be lost.

use crate::drivers::event::Ask;
use crate::in_time::Late;
use clerse_protocol::{FileChange, ToolKind};
use serde_json::Value;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Links and missing names we follow in one path: as many links as Linux does.
const MAX_STEPS: usize = 40;

/// How long a request waits for the disk: a folder of the network can hang.
const LIMIT: Duration = Duration::from_secs(1);

const UNSEEN: &str = "Clerse could not see where this path leads";

/// Puts what the paths of an edit do not say before the other details of `ask`. `folder`: where the
/// chat works. Its turn waits for this, so that what the CLI says stays in order. `looking`: one look at
/// a time in each folder.
pub(crate) fn look(looking: &Late, ask: &mut Ask, folder: &Path) {
    let paths = edited(ask);
    let Some((first, _)) = paths.first() else {
        return;
    };
    let one = paths.len() == 1;
    let named = move |path: &str, fact: String| match one {
        true => fact,
        false => format!("{path}: {fact}"),
    };
    let unseen = match one {
        true => UNSEEN.to_owned(),
        false => format!("Clerse could not see where {first} and the other paths lead"),
    };
    let at = folder.to_owned();
    let said = looking.run(folder, LIMIT, move |_| {
        let facts = |(path, change): &(String, FileChange)| {
            let facts = facts(path, &at, *change).into_iter();
            facts.map(|fact| named(path, fact)).collect::<Vec<_>>()
        };
        paths.iter().flat_map(facts).collect()
    });
    let said = said.unwrap_or_else(|| vec![unseen]);
    ask.details.splice(0..0, said);
}

/// The paths an edit writes to, and what it does there.
fn edited(ask: &Ask) -> Vec<(String, FileChange)> {
    if ask.kind != ToolKind::Edit {
        return vec![];
    }
    let to = (ask.moves_to.iter()).map(|to| (to.clone(), FileChange::Added));
    if !ask.files.is_empty() {
        let files = ask.files.iter().map(|f| (f.path.clone(), f.change));
        return files.chain(to).collect();
    }
    let text = |key: &str| ask.input.get(key).and_then(Value::as_str);
    let path = ["file_path", "notebook_path"].into_iter().find_map(text);
    // With `content` it is a tool that writes the whole file.
    let change = match text("content") {
        Some(_) => FileChange::Added,
        None => FileChange::Edited,
    };
    path.map(|path| (path.to_owned(), change))
        .into_iter()
        .collect()
}

/// What a user who allows `change` at `path` has to know beside the path, a line each; as it is now.
/// `folder`: where the chat works. `Added`: the file is written whole, there or not.
fn facts(path: &str, folder: &Path, change: FileChange) -> Vec<String> {
    let named = folder.join(path);
    let real = match (change, named.parent(), named.file_name()) {
        // A CLI may read this as the home folder, or not.
        _ if path.starts_with('~') => None,
        // Deleting a link leaves what it leads to.
        (FileChange::Deleted, Some(parent), Some(name)) => real(parent).map(|p| p.join(name)),
        _ => real(&named),
    };
    let Some(real) = real else {
        return vec![UNSEEN.into()];
    };
    let mut facts = vec![];
    // That the chat's folder itself is behind a link is no news.
    let inside = (named.strip_prefix(folder).ok())
        .and_then(|rest| Some(std::fs::canonicalize(folder).ok()?.join(rest)));
    if real != named && Some(&real) != inside.as_ref() {
        facts.push(format!("this path is really {}", real.display()));
    }
    if change == FileChange::Added
        && let Ok(now) = std::fs::metadata(&real)
        && now.is_file()
    {
        facts.push(format!(
            "replaces the whole file: {} bytes are in it now",
            now.len()
        ));
    }
    facts
}

/// Where a write to `path` ends, also if nothing is there yet: every link and `..` followed. `None`:
/// that cannot be told.
fn real(path: &Path) -> Option<PathBuf> {
    let mut at = path.to_owned();
    let mut missing = vec![]; // the last name first
    for _ in 0..MAX_STEPS {
        match std::fs::canonicalize(&at) {
            Ok(real) => return Some(missing.iter().rev().fold(real, |p, name| p.join(name))),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        match std::fs::read_link(&at) {
            // A link to what is not there: a write makes that.
            Ok(to) => at = at.parent()?.join(to),
            Err(_) => {
                missing.push(at.file_name()?.to_owned());
                at.pop();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::FilePatch;
    use serde_json::json;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_path_that_leads_elsewhere_says_where() {
        let root = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(root.path()).unwrap();
        let (folder, out) = (root.join("p"), root.join("out"));
        for dir in [&folder.join("src"), &out] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(out.join("keys"), "k").unwrap();
        symlink(out.join("keys"), folder.join("notes.txt")).unwrap();
        symlink("../out/later", folder.join("later.txt")).unwrap();
        symlink(&out, folder.join("dir")).unwrap();
        symlink("loop", folder.join("loop")).unwrap();
        let said = |path: &str, change| facts(path, &folder, change);
        let really = |name: &str| vec![format!("this path is really {}/{name}", root.display())];
        let edited = FileChange::Edited;

        assert_eq!(said("notes.txt", edited), really("out/keys"));
        let whole = format!("{}/notes.txt", folder.display());
        assert_eq!(said(&whole, edited), really("out/keys"));
        assert_eq!(said("later.txt", FileChange::Added), really("out/later"));
        assert_eq!(said("dir/new/x", FileChange::Added), really("out/new/x"));
        assert_eq!(said("src/../../out/new", edited), really("out/new"));
        // The link goes, not the file behind it.
        assert_eq!(said("notes.txt", FileChange::Deleted), [""; 0]);
        assert_eq!(said("dir/keys", FileChange::Deleted), really("out/keys"));

        assert_eq!(said("src/new", FileChange::Added), [""; 0]);
        for path in ["loop", "no/../x", "~/x", "notes.txt/x"] {
            assert_eq!(said(path, edited), [UNSEEN], "{path}");
        }
        // The folder of the chat behind a link: its own files are where they seem.
        symlink(&folder, root.join("link")).unwrap();
        let linked = |path| facts(path, &root.join("link"), edited);
        assert_eq!(linked("src/x"), [""; 0]);
        assert_eq!(linked("notes.txt"), really("out/keys"));
    }

    #[test]
    fn a_whole_file_over_one_that_is_there_says_so() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a"), "12345").unwrap();
        let said = |path, change| facts(path, folder.path(), change);
        assert_eq!(
            said("a", FileChange::Added),
            ["replaces the whole file: 5 bytes are in it now"]
        );
        assert_eq!(said("a", FileChange::Edited), [""; 0]);
        assert_eq!(said("b", FileChange::Added), [""; 0]);
    }

    fn ask(kind: ToolKind, input: Value) -> Ask {
        Ask {
            id: crate::drivers::event::AskId::next(),
            tool_id: None,
            agent: None,
            tool: "X".into(),
            kind,
            input,
            files: vec![],
            moves_to: vec![],
            details: vec!["last".into()],
            description: None,
            reason: None,
            ask_rule: None,
            allow: clerse_protocol::Allow::Always,
        }
    }

    #[test]
    fn an_edits_request_says_what_is_on_disk() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a"), "12345").unwrap();
        let file = |path: &str| FilePatch {
            path: path.into(),
            change: FileChange::Added,
            hunks: vec![],
        };
        let whole = "replaces the whole file: 5 bytes are in it now";
        let write = json!({ "file_path": folder.path().join("a"), "content": "x" });
        let edit = json!({ "file_path": "a", "old_string": "1", "new_string": "2" });
        let named = format!("a: {whole}");
        for (kind, input, files, moves_to, said) in [
            (ToolKind::Edit, write.clone(), vec![], vec![], Some(whole)),
            // No edit, so its path is not one that is written.
            (ToolKind::Other, write, vec![], vec![], None),
            (ToolKind::Edit, edit, vec![], vec![], None),
            (ToolKind::Edit, json!({}), vec![], vec![], None),
            (
                ToolKind::Edit,
                json!({}),
                vec![file("b"), file("a")],
                vec![],
                Some(&named),
            ),
            (
                ToolKind::Edit,
                json!({}),
                vec![file("b")],
                vec!["a".to_owned()],
                Some(&named),
            ),
        ] {
            let mut ask = Ask {
                files,
                moves_to,
                ..ask(kind, input)
            };
            look(&Late::default(), &mut ask, folder.path());
            let want: Vec<_> = said.into_iter().chain(["last"]).collect();
            assert_eq!(ask.details, want);
        }
    }

    /// Each request left one more thread behind.
    #[test]
    fn a_folder_that_hangs_keeps_one_thread_and_is_not_waited_for_again() {
        let (looking, folder) = (Late::default(), tempfile::tempdir().unwrap());
        let (hold, held) = std::sync::mpsc::channel::<()>();
        let hangs = move |_| held.recv().is_ok();
        let late = looking.run(folder.path(), Duration::from_millis(1), hangs);
        assert_eq!(late, None);
        let edit = json!({ "file_path": "a", "content": "x" });
        for _ in 0..3 {
            let mut ask = ask(ToolKind::Edit, edit.clone());
            let since = std::time::Instant::now();
            look(&looking, &mut ask, folder.path());
            assert_eq!(ask.details, [UNSEEN, "last"]);
            assert!(since.elapsed() < LIMIT, "it is known to hang");
        }
        drop(hold);
        while looking.is_at_work(folder.path()) {
            std::thread::yield_now();
        }
        let mut ask = ask(ToolKind::Edit, edit);
        look(&looking, &mut ask, folder.path());
        assert_eq!(ask.details, ["last"], "it answers again");
    }
}
