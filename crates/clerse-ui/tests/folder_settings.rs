use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use clerse_daemon::{Config, start};
use clerse_protocol::{Call, Driver, FolderChoice};
use serde_json::json;

use crate::hub::live::Click;
use crate::hub::model::Section;
use crate::section_restart_tests::{Client, config};
use crate::state::Model;

/// The flags that leave a folder's settings out (ADR 0032).
const LEFT_OUT: &str = "--setting-sources user";

fn turns(log: &Path, n: usize) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let all = std::fs::read_to_string(log).unwrap_or_default();
        let all: Vec<_> = all.lines().filter(|l| l.contains("stream-json")).collect();
        if all.len() >= n {
            return all.into_iter().map(str::to_string).collect();
        }
        assert!(Instant::now() < end, "{n} turns, there are: {all:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_click_on_a_folders_answer_counts_for_the_next_message() {
    clicks_count_for_the_next_message(false);
}

#[test]
fn a_click_on_an_added_repos_answer_counts_for_the_next_message() {
    clicks_count_for_the_next_message(true);
}

fn clicks_count_for_the_next_message(is_added_repo: bool) {
    let dir = tempfile::tempdir().unwrap();
    let (folder, log) = (dir.path().join("proj"), dir.path().join("log"));
    std::fs::create_dir(&folder).unwrap();
    let repo = dir.path().canonicalize().unwrap().join("api");
    std::fs::create_dir(&repo).unwrap();
    let asked = if is_added_repo { &repo } else { &folder };
    std::fs::write(asked.join(".mcp.json"), "{}").unwrap();
    let path = is_added_repo.then(|| repo.display().to_string());
    let claude = dir.path().join("claude");
    let script = format!(
        "#!/bin/sh\necho \"$*\" | tr '\\n' ' ' >> '{0}'\necho >> '{0}'\n",
        log.display()
    );
    std::fs::write(&claude, script).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let config = Config {
        claude_bin: claude,
        ..config(dir.path())
    };
    let daemon = rt.block_on(start(config)).expect("the daemon starts");
    let mut c = Client::connect(dir.path());
    let project = c.call(Call::ProjectAdd {
        path: folder.display().to_string(),
        collection_id: None,
    });
    let project_id = project["id"].as_i64().unwrap();
    let message = |c: &mut Client| {
        let chat = json!({"method": "branch.create", "params": {"project_id": project_id}});
        let chat = c.call(serde_json::from_value(chat).unwrap());
        let node_id = chat["id"].as_i64().unwrap();
        if let Some(path) = path.clone() {
            c.call(Call::RepoAdd { node_id, path });
        }
        c.call(Call::TurnSend {
            node_id,
            prompt: "go".into(),
            options: Default::default(),
            attachments: vec![],
            goes_on: true,
        });
    };
    let shown = c.call(Call::FolderGet {
        project_id,
        path: path.clone(),
        driver: Driver::Claude,
    });
    c.call(Call::FolderAnswer {
        project_id,
        path: path.clone(),
        driver: Driver::Claude,
        answer: FolderChoice::Yes,
        seen: shown["seen"].as_str().map(str::to_string),
    });
    message(&mut c);
    assert!(!turns(&log, 1)[0].contains(LEFT_OUT));

    let mut m = Model::new("/w");
    m.on_connected();
    for list in [Call::ProjectList {}, Call::FolderList {}] {
        let answer = c.call(list.clone());
        m.on_response(&list, Ok(answer));
    }
    m.menu_click(Click::Settings);
    m.menu_click(Click::Section(Section::Permissions));
    for (n, claude) in [(2, FolderChoice::No), (3, FolderChoice::Yes)] {
        let calls = m.menu_click(Click::Folder(m.folders[0].clone()));
        assert_eq!(calls.len(), 1, "{calls:?}");
        for call in calls {
            let answer = c.call(call.clone());
            m.on_response(&call, Ok(answer));
        }
        if is_added_repo {
            let list = Call::FolderList {};
            m.on_response(&list, Ok(c.call(list.clone())));
        }
        let answers: Vec<_> = m.folders.iter().map(|f| f.answer).collect();
        assert_eq!(answers, [claude], "what the page shows");
        message(&mut c);
        let all = turns(&log, n);
        assert_eq!(all[n - 1].contains(LEFT_OUT), claude == FolderChoice::No);
    }
    drop(c);
    rt.block_on(daemon.shutdown());
}
