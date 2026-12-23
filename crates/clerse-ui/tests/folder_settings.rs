//! Settings > Permissions, "Folders' own Claude settings": a click on a folder's answer reaches a real
//! daemon, and the next process in that folder starts without its settings, or with them again.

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

/// The command lines of the turns so far, once there are `n`.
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
    let dir = tempfile::tempdir().unwrap();
    let (folder, log) = (dir.path().join("proj"), dir.path().join("log"));
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join(".mcp.json"), "{}").unwrap();
    // It writes down how it was started, and ends: the turn fails, which is enough here.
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
        c.call(Call::TurnSend {
            node_id: chat["id"].as_i64().unwrap(),
            prompt: "go".into(),
            options: Default::default(),
            attachments: vec![],
        });
    };
    // The user's yes on the card.
    let shown = c.call(Call::FolderGet {
        project_id,
        driver: Driver::Claude,
    });
    c.call(Call::FolderAnswer {
        project_id,
        driver: Driver::Claude,
        claude: FolderChoice::Yes,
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
        let calls = m.menu_click(Click::Folder(project_id));
        assert_eq!(calls.len(), 1, "{calls:?}");
        for call in calls {
            let answer = c.call(call.clone());
            m.on_response(&call, Ok(answer));
        }
        assert_eq!(m.folders[0].claude, claude, "what the page shows");
        message(&mut c);
        let all = turns(&log, n);
        assert_eq!(all[n - 1].contains(LEFT_OUT), claude == FolderChoice::No);
    }
    drop(c);
    rt.block_on(daemon.shutdown());
}
