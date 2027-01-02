use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use clerse_daemon::start;
use clerse_protocol::{Call, NodeId};
use futures::StreamExt;
use serde_json::{Value, json};

use crate::app::client::{Finder, Incoming};
use crate::chat::live::Live;
use crate::section_restart_tests::{Client, config};

struct App {
    live: Live,
    comes: Receiver<Incoming>,
}

impl App {
    fn open(dir: &Path) -> App {
        let mut app = App {
            live: Live::new("/w"),
            comes: channel().1,
        };
        app.connects(dir);
        app
    }

    fn connects(&mut self, dir: &Path) {
        let found = Finder::default().find(&dir.join("run/clerse.sock"), None);
        let (conn, mut said) = found.expect("the daemon runs");
        let (tell, comes) = channel();
        std::thread::spawn(move || {
            while let Some(msg) = futures::executor::block_on(said.next()) {
                if tell.send(msg).is_err() {
                    break;
                }
            }
        });
        self.comes = comes;
        self.live.outbox.clear();
        self.live.connected(conn);
        self.settles_until(|_| true);
    }

    fn settles_until(&mut self, is: impl Fn(&Live) -> bool) {
        let asks = |l: &Live| l.conn.as_ref().is_some_and(|c| c.unanswered().count() > 0);
        while asks(&self.live) || !is(&self.live) {
            let limit = Duration::from_secs(30);
            let msg = self.comes.recv_timeout(limit).expect("it comes in time");
            self.live.on_incoming(msg);
        }
    }

    fn loses_the_line(&mut self) {
        self.live.on_incoming(Incoming::Closed("cut".into()));
    }

    fn lists_read(&self) -> Vec<&Call> {
        let is_list = |c: &&Call| {
            matches!(
                c,
                Call::ProjectList {}
                    | Call::CollectionList {}
                    | Call::NodeList { .. }
                    | Call::ViewList { .. }
                    | Call::AsideList { .. }
            )
        };
        self.live.outbox.iter().filter(is_list).collect()
    }

    fn shows(&self) -> Value {
        let m = &self.live.model;
        json!([m.projects, m.collections, m.nodes, m.views, m.asides])
    }
}

fn call(method: &str, params: Value) -> Call {
    serde_json::from_value(json!({"method": method, "params": params})).unwrap()
}

#[test]
fn an_app_that_comes_back_to_a_real_daemon_reads_no_list_anew() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("proj")).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let daemon = rt.block_on(start(config(dir.path()))).expect("it starts");
    let mut other = Client::connect(dir.path());
    let path = dir.path().join("proj");
    let project = other.call(call("project.add", json!({"path": path})))["id"].clone();
    let chat = |other: &mut Client| -> NodeId {
        let made = other.call(call("branch.create", json!({"project_id": project})));
        made["id"].as_i64().unwrap()
    };
    let note = |other: &mut Client, text: &str| {
        let item = json!({"kind": "note", "title": "note", "text": text});
        let made = call("view.create", json!({"project_id": project, "item": item}));
        other.call(made)["id"].clone()
    };
    let first = chat(&mut other);
    let (gone, stays) = (note(&mut other, "goes"), note(&mut other, "stays"));
    let mut app = App::open(dir.path());
    assert!(!app.lists_read().is_empty(), "the first time all is read");
    let live = chat(&mut other);
    app.settles_until(|l| l.model.index_of(live).is_some());

    app.loses_the_line();
    let named = json!({"node_id": first, "title": "named", "by": "owner"});
    other.call(call("chat.update", named));
    other.call(call("view.delete", json!({"view_id": gone})));
    let item = json!({"kind": "note", "title": "note", "text": "changed"});
    let changed = json!({"view_id": stays, "item": item});
    other.call(call("view.update", changed));
    other.call(call("collection.add", json!({"name": "work"})));
    chat(&mut other);
    app.connects(dir.path());
    assert_eq!(app.lists_read(), [&Call::ProjectList {}; 0]);
    assert_eq!(app.shows(), App::open(dir.path()).shows());

    app.loses_the_line();
    drop(other);
    rt.block_on(daemon.shutdown());
    let daemon = rt.block_on(start(config(dir.path()))).expect("it starts");
    app.connects(dir.path());
    assert_eq!(app.lists_read(), [&Call::ProjectList {}; 0]);
    assert_eq!(app.shows(), App::open(dir.path()).shows());
    drop(app);
    rt.block_on(daemon.shutdown());
}

#[test]
fn a_chat_wiped_or_archived_while_the_line_was_down_is_so_after_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("proj")).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let daemon = rt.block_on(start(config(dir.path()))).expect("it starts");
    let mut other = Client::connect(dir.path());
    let path = dir.path().join("proj");
    let project = other.call(call("project.add", json!({"path": path})))["id"].clone();
    let mut chats = vec![];
    for _ in 0..3 {
        let made = other.call(call("branch.create", json!({"project_id": project})));
        chats.push(made["id"].as_i64().unwrap());
    }
    let mut app = App::open(dir.path());
    app.live.model.select(Some(chats[1]));
    app.loses_the_line();
    other.call(call("chat.wipe", json!({"node_id": chats[1]})));
    let archived = json!({"node_id": chats[2], "state": "archived", "by": "owner"});
    other.call(call("chat.update", archived));
    app.connects(dir.path());
    let id = app.live.model.project.unwrap();
    let nodes = Call::NodeList { project_id: id };
    assert!(
        app.lists_read().contains(&&nodes),
        "a wipe reads the canvas anew"
    );
    assert!(!app.lists_read().contains(&&Call::ProjectList {}));
    let mut fresh = App::open(dir.path());
    assert_eq!(app.shows(), fresh.shows());
    assert!(app.live.model.index_of(chats[1]).is_none());
    assert!(app.live.model.index_of(chats[0]).is_some());
    let heir = app.live.model.nodes.iter().find(|n| !chats.contains(&n.id));
    let heir = heir.map(|n| n.id).expect("an empty chat in its place");
    assert_eq!(app.live.model.selected, Some(heir));

    app.loses_the_line();
    fresh.loses_the_line();
    app.connects(dir.path());
    assert_eq!(app.lists_read(), [&Call::ProjectList {}; 0]);
    fresh.connects(dir.path());
    assert_eq!(app.shows(), fresh.shows());
    drop((app, fresh, other));
    rt.block_on(daemon.shutdown());
}
