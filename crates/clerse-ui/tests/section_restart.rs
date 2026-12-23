//! C33: a chat's section comes back after a daemon restart: the layout the UI stores when the
//! owner arranges it (size, chat width, tree, folds, the Views window's name, the flip) goes to a
//! real daemon over its socket, the daemon restarts, and a fresh UI model fed what `canvas.get`
//! returns draws the same section.
//!
//! This keeps the guardrail that the UI reaches the daemon only through the socket. `clerse-daemon`
//! is a dev-dependency, so no shipped UI code can link it; the test uses it to start and stop a
//! server ([`start`], [`Handle::shutdown`]) and for nothing else. Everything the UI side reads or
//! writes goes over that server's socket as `clerse-protocol` messages, as in the app.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

use clerse_daemon::{Config, Handle, start};
use clerse_protocol::{Call, Outcome, Request, SectionTile, ServerMsg};
use serde_json::{Value, json};

use crate::canvas::section::Drawn;
use crate::derive::{UiState, derive};
use crate::state::Model;

pub fn config(dir: &Path) -> Config {
    Config {
        agent_tools: None,
        socket: dir.join("run/clerse.sock"),
        db_path: dir.join("data/clerse.db"),
        // No turn is sent: the binary is never started.
        claude_bin: dir.join("no-claude"),
        codex_bin: None,
        agy_bin: None,
        transcripts_dir: dir.join("transcripts"),
    }
}

/// A line-per-message client on the daemon's socket.
pub struct Client {
    rd: BufReader<UnixStream>,
    wr: UnixStream,
    next: u64,
}

impl Client {
    pub fn connect(dir: &Path) -> Client {
        let s = UnixStream::connect(dir.join("run/clerse.sock")).expect("the daemon answers");
        s.set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        Client {
            rd: BufReader::new(s.try_clone().unwrap()),
            wr: s,
            next: 1,
        }
    }

    /// Send `call` and return its result (events in between are skipped).
    pub fn call(&mut self, call: Call) -> Value {
        let id = self.next;
        self.next += 1;
        let mut line = serde_json::to_string(&Request { id, call }).unwrap();
        line.push('\n');
        self.wr.write_all(line.as_bytes()).unwrap();
        loop {
            let mut got = String::new();
            assert!(
                self.rd.read_line(&mut got).unwrap() > 0,
                "the daemon hung up"
            );
            if let Ok(ServerMsg::Response(r)) = serde_json::from_str::<ServerMsg>(&got)
                && r.id == id
            {
                return match r.outcome {
                    Outcome::Result(v) => v,
                    Outcome::Error(e) => panic!("{e:?}"),
                };
            }
        }
    }

    /// A UI model of project `pid` as it loads: projects, nodes, the saved canvas.
    fn model(&mut self, pid: i64) -> Model {
        let mut m = Model::new("/w");
        m.on_connected();
        let projects = self.call(Call::ProjectList {});
        m.on_response(&Call::ProjectList {}, Ok(projects));
        let list = Call::NodeList { project_id: pid };
        let nodes = self.call(list.clone());
        m.on_response(&list, Ok(nodes));
        let get = Call::CanvasGet { project_id: pid };
        let layout = self.call(get.clone());
        m.on_response(&get, Ok(layout));
        m
    }
}

fn section(m: &Model) -> Drawn {
    let ui = UiState {
        new_chat_size: Some((440., 300.)),
        zoom_percent: 100,
        ..Default::default()
    };
    let d = derive(m, &ui, 0);
    d.sections.into_iter().next().expect("the chat's section")
}

#[test]
fn an_arranged_section_comes_back_after_a_daemon_restart() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("proj")).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let up = |rt: &tokio::runtime::Runtime| -> Handle {
        rt.block_on(start(config(dir.path())))
            .expect("the daemon starts")
    };
    let daemon = up(&rt);
    let mut c = Client::connect(dir.path());
    let p = c.call(
        serde_json::from_value(json!({"method": "project.add",
        "params": {"path": dir.path().join("proj")}}))
        .unwrap(),
    );
    let pid = p["id"].as_i64().unwrap();
    let root = c.call(
        serde_json::from_value(json!({"method": "branch.create",
        "params": {"project_id": pid}}))
        .unwrap(),
    );
    let root = root["id"].as_i64().unwrap();
    // The owner arranges it: wider and taller, the chat narrower, a Views window opened
    // beside it and renamed, a second one stacked on it, a third minimised.
    let mut m = c.model(pid);
    let drawn = section(&m);
    assert_eq!(drawn.layout.root, root);
    let mut arranged = drawn.layout.clone();
    arranged.w += 300.;
    arranged.h += 120.;
    arranged.chat_w = 420.;
    use crate::canvas::views_window as windows;
    let first = windows::add(&mut arranged, &drawn.open);
    arranged.windows[0].name = "Notes".into();
    windows::add(&mut arranged, &drawn.open);
    let third = windows::add(&mut arranged, &drawn.open);
    windows::minimise(&mut arranged, third, true);
    windows::show(&mut arranged, first);
    let arranged = crate::canvas::section::settle(&arranged, &drawn.home, &drawn.open);
    let calls = m.arrange(
        std::slice::from_ref(&drawn.layout),
        std::slice::from_ref(&arranged),
        Some("arrange"),
    );
    assert!(
        matches!(calls.as_slice(), [Call::CanvasSet { .. }]),
        "{calls:?}"
    );
    for call in calls {
        c.call(call);
    }
    let before = section(&m).layout;
    assert_eq!(before.windows[0].name, "Notes");
    assert_eq!(windows::tabs(&before, &drawn.open, first), [1, 2]);
    assert_eq!(windows::minimised(&before, &drawn.open), [(third, 0)]);
    let tiles = before
        .tree
        .as_ref()
        .expect("a tile beside the chat")
        .leaves();
    assert_eq!(tiles, [&SectionTile::Views(first)], "the stack is one tile");

    drop(c);
    rt.block_on(daemon.shutdown());
    let daemon = up(&rt);
    let mut c = Client::connect(dir.path());
    let after = section(&c.model(pid)).layout;
    assert_eq!(after, before, "the same section after the restart");
    drop(c);
    rt.block_on(daemon.shutdown());
}
