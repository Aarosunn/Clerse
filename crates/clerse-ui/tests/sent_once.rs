use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use clerse_daemon::start;
use clerse_protocol::{Call, DaemonVersion, Node, NodeId, Role};
use futures::StreamExt;
use serde_json::{Value, json};

use crate::app::client::{Finder, Incoming, pair_with};
use crate::chat::live::Live;
use crate::section_restart_tests::{Client, config};

const PATIENCE: Duration = Duration::from_secs(30);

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
        let (conn, mut said) = found.ok().expect("the daemon runs");
        let (tell, comes) = channel();
        std::thread::spawn(move || {
            while let Some(msg) = futures::executor::block_on(said.next()) {
                if tell.send(msg).is_err() {
                    break;
                }
            }
        });
        self.comes = comes;
        self.live.connected(conn);
        self.settles();
    }

    fn settles(&mut self) {
        while self.live.unanswered().count() > 0 {
            let msg = self.comes.recv_timeout(PATIENCE).expect("it comes in time");
            self.live.on_incoming(msg);
        }
    }

    fn loses_the_line(&mut self) {
        self.live.on_incoming(Incoming::Closed("cut".into()));
    }

    fn loses_the_answer(&mut self) {
        let sends = self.live.unanswered();
        let sends = sends.filter(|(_, call)| matches!(call, Call::TurnSend { .. }));
        let sends: Vec<_> = sends.map(|(id, _)| Some(id)).collect();
        assert_eq!(sends.len(), 1);
        let is_it = |msg: Incoming| msg.answers() == sends[0];
        while !is_it(self.comes.recv_timeout(PATIENCE).expect("it is answered")) {}
        self.loses_the_line();
    }

    fn says_to_a_wall(&mut self, daemon: &mut Client, chat: NodeId, text: &str) {
        let version = Call::DaemonVersion {
            key: None,
            tells_user: false,
            client: None,
            lean: false,
        };
        let version: DaemonVersion = serde_json::from_value(daemon.call(version)).unwrap();
        let ((conn, _said), _stream) = pair_with(&version);
        self.live.connected(conn);
        self.says(chat, text);
        self.loses_the_line();
    }

    fn says(&mut self, chat: NodeId, text: &str) {
        let calls = self.live.model.submit_to(chat, text);
        self.live.send_all(calls);
    }
}

fn call(method: &str, params: Value) -> Call {
    serde_json::from_value(json!({"method": method, "params": params})).unwrap()
}

fn said(daemon: &mut Client, project: i64, text: &str) -> usize {
    let nodes = daemon.call(Call::NodeList {
        project_id: project,
    });
    let nodes: Vec<Node> = serde_json::from_value(nodes).unwrap();
    let is_it = |n: &&Node| n.role == Role::User && n.content.text == text;
    nodes.iter().filter(is_it).count()
}

#[test]
fn a_real_daemon_has_each_message_once_over_cuts_and_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("proj")).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let daemon = rt.block_on(start(config(dir.path()))).expect("it starts");
    let mut other = Client::connect(dir.path());
    let path = dir.path().join("proj");
    let project = other.call(call("project.add", json!({"path": path})))["id"].clone();
    let project = project.as_i64().unwrap();
    let chat = |other: &mut Client| {
        let made = other.call(call("branch.create", json!({"project_id": project})));
        made["id"].as_i64().unwrap()
    };
    let (first, second) = (chat(&mut other), chat(&mut other));

    let mut app = App::open(dir.path());
    app.says(first, "its answer is lost");
    app.loses_the_answer();
    app.says_to_a_wall(&mut other, second, "it is lost on the way");
    assert_eq!(said(&mut other, project, "its answer is lost"), 1);
    assert_eq!(said(&mut other, project, "it is lost on the way"), 0);

    drop(other);
    rt.block_on(daemon.shutdown());
    let daemon = rt.block_on(start(config(dir.path()))).expect("it starts");
    app.connects(dir.path());
    let mut other = Client::connect(dir.path());
    assert_eq!(said(&mut other, project, "its answer is lost"), 1);
    assert_eq!(said(&mut other, project, "it is lost on the way"), 1);
    assert!(app.live.model.returned.is_empty());
    drop((app, other));
    rt.block_on(daemon.shutdown());
}
