use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use clerse_daemon::{Config, start};
use clerse_protocol::{Call, NodeStatus};
use serde_json::json;

use crate::section_restart_tests::{Client, config};
use crate::state::Model;
use crate::state::copy_cards::Note;

fn git(folder: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    git.arg("-C").arg(folder);
    git.args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]);
    let out = git.args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

fn commit(folder: &Path, files: &[&str], text: &str) {
    for file in files {
        std::fs::write(folder.join(file), text).unwrap();
    }
    git(folder, &["add", "."]);
    git(folder, &["commit", "-q", "-m", "files"]);
}

fn claude_that_edits(file: &Path, dir: &Path) -> PathBuf {
    let input = json!({"file_path": file, "old_string": "a", "new_string": "b"});
    let lines = [
        json!({"type": "system", "subtype": "init", "session_id": "s", "model": "m"}),
        json!({"type": "assistant", "message": {"role": "assistant", "content":
            [{"type": "tool_use", "id": "t1", "name": "Edit", "input": input}]}}),
        json!({"type": "user", "message": {"role": "user", "content":
            [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]}}),
        json!({"type": "result", "subtype": "success", "is_error": false, "result": "ok",
            "session_id": "s"}),
    ];
    let said: String = lines.iter().map(|l| format!("echo '{l}'\n")).collect();
    let script = format!(
        r#"#!/bin/sh
while read -r line; do
case "$line" in
*'"subtype":"initialize"'*)
id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"'"$id"'","response":{{}}}}}}' ;;
*'"type":"user"'*)
{said};;
esac
done
"#
    );
    let path = dir.join("claude");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn send(c: &mut Client, m: &mut Model, calls: Vec<Call>) {
    let mut calls = calls;
    while !calls.is_empty() {
        let mut next = vec![];
        for call in calls {
            let answer = c.ask(call.clone());
            next.extend(m.on_response(&call, answer));
        }
        calls = next;
    }
}

fn note_of_a_conflict_in(files: &[&str]) -> Note {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (repo, copy) = (root.join("proj"), root.join("one"));
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    commit(&repo, files, "before\n");
    let copy_path = copy.display().to_string();
    git(&repo, &["worktree", "add", "-q", &copy_path, "-b", "one"]);
    commit(&repo, files, "main's\n");
    commit(&copy, files, "the copy's\n");

    let rt = tokio::runtime::Runtime::new().unwrap();
    let config = Config {
        claude_bin: claude_that_edits(&copy.join(files[0]), &root),
        ..config(dir.path())
    };
    let daemon = rt.block_on(start(config)).expect("the daemon starts");
    let mut c = Client::connect(dir.path());
    let project = c.call(Call::ProjectAdd {
        path: repo.display().to_string(),
        collection_id: None,
    });
    let project_id = project["id"].as_i64().unwrap();
    let chat = json!({"method": "branch.create", "params": {"project_id": project_id}});
    let chat = c.call(serde_json::from_value(chat).unwrap());
    let node_id = chat["id"].as_i64().unwrap();
    c.call(Call::TurnSend {
        node_id,
        prompt: "go".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    });
    let end = Instant::now() + Duration::from_secs(20);
    let mut m = loop {
        let mut m = c.model(project_id);
        send(&mut c, &mut m, vec![Call::CopyList { project_id }]);
        let done = (m.nodes.iter()).any(|n| n.id != node_id && n.status == NodeStatus::Done);
        if done && m.copies().next().is_some() {
            break m;
        }
        assert!(Instant::now() < end, "no copy is listed: {:?}", m.nodes);
    };

    let (_, opens) = m.open_copy(node_id, &copy_path);
    send(&mut c, &mut m, opens);
    let reads = m.copies_to_read();
    assert!(matches!(reads[..], [Call::CopyDiff { .. }]), "{reads:?}");
    send(&mut c, &mut m, reads);
    let card = m.views[0].id;
    let looks = m.add_copy(card);
    assert!(matches!(looks[..], [Call::CopyDiff { .. }]), "{looks:?}");
    send(&mut c, &mut m, looks);
    assert_eq!(m.copies_going_in(), [copy_path.as_str()]);
    let merges = m.merge_copy(&copy_path, None);
    assert!(matches!(merges[..], [Call::CopyMerge { .. }]), "{merges:?}");
    send(&mut c, &mut m, merges);
    let card = m.copy_card(&copy_path).expect("the card stays");
    let note = card.note.clone().expect("it says why");
    drop(c);
    rt.block_on(daemon.shutdown());
    note
}

#[test]
fn the_daemons_own_words_for_a_conflict_name_the_files_on_the_card() {
    let note = note_of_a_conflict_in(&["a.rs", "b.rs"]);
    assert_eq!(note, Note::ChangedOnBothSides(vec![0, 1]));
}

#[test]
fn a_file_with_a_comma_in_its_name_leaves_the_daemons_sentence_as_it_is() {
    let note = note_of_a_conflict_in(&["a.rs", "b, c.rs"]);
    let words = "nothing is merged: both sides changed a.rs, b, c.rs";
    assert_eq!(note, Note::Refused(words.into()));
}
