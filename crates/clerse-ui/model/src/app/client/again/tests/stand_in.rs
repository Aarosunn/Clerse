use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use clerse_protocol::*;
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use serde_json::{Value, json};

use crate::app::client::{Incoming, pair_with};
use crate::chat::live::Live;
use crate::state::unsent::What;
use crate::test_support::{node, project};

const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Known {
    Begun,
    Done(NodeId),
    Refused(ErrorCode),
    Dropped,
}

pub(super) struct StandIn {
    pub(super) once: bool,
    pub(super) heard: Vec<Request>,
    pub(super) nodes: Vec<Node>,
    pub(super) waiting: Vec<PermissionRequest>,
    pub(super) answered: Vec<(Value, Decision)>,
    pub(super) deleted: Vec<NodeId>,
    pub(super) stopped: Vec<NodeId>,
    pub(super) refuses_next: Option<ErrorCode>,
    pub(super) replies_go_on: bool,
    pub(super) wrongly_marked: Vec<String>,
    pub(super) refused: Vec<String>,
    others_ids: HashSet<u64>,
    turned_away: Vec<String>,
    takes_first_id: bool,
    known: HashMap<u64, (Call, Known)>,
    mode: PermissionMode,
    run: u64,
    n: u64,
}

impl StandIn {
    pub(super) fn new() -> StandIn {
        StandIn {
            once: true,
            heard: vec![],
            nodes: vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)],
            waiting: vec![],
            answered: vec![],
            deleted: vec![],
            stopped: vec![],
            refuses_next: None,
            replies_go_on: false,
            wrongly_marked: vec![],
            refused: vec![],
            others_ids: HashSet::new(),
            turned_away: vec![],
            takes_first_id: false,
            known: HashMap::new(),
            mode: PermissionMode::Auto,
            run: 1,
            n: 10,
        }
    }

    pub(super) fn version(&self) -> DaemonVersion {
        let can = if self.once {
            json!(["once"])
        } else {
            json!([])
        };
        let at = json!({"run": format!("{:032x}", self.run), "n": self.n});
        let version = json!({"version": "1", "protocol": PROTOCOL, "can": can, "at": at});
        serde_json::from_value(version).unwrap()
    }

    pub(super) fn starts_again(&mut self) {
        self.run += 1;
        self.n += 1;
    }

    pub(super) fn ends_in_the_middle_of(&mut self, id: u64) {
        if let Some((_, known)) = self.known.get_mut(&id) {
            *known = Known::Begun;
        }
        self.starts_again();
    }

    pub(super) fn takes_the_next_id_for_another_request(&mut self) {
        self.takes_first_id = true;
    }

    pub(super) fn texts(&self) -> Vec<&str> {
        let users = self.nodes.iter().filter(|n| n.role == Role::User);
        let texts = users.map(|n| n.content.text.as_str());
        texts.filter(|t| !t.is_empty()).collect()
    }

    pub(super) fn heard_of(&self, is: impl Fn(&Call) -> bool) -> Vec<&Request> {
        self.heard.iter().filter(|r| is(&r.call)).collect()
    }

    pub(super) fn says(&mut self, text: &str) {
        let node_id = self.nodes.last().unwrap().id;
        let send = json!({"method": "turn.send", "params": {"node_id": node_id, "prompt": text}});
        self.does(0, &serde_json::from_value(send).unwrap())
            .unwrap();
    }

    pub(super) fn ends_replies(&mut self) {
        for n in &mut self.nodes {
            n.status = NodeStatus::Done;
        }
    }

    fn answers(&mut self, line: &str) -> String {
        let request: Request = serde_json::from_str(line).unwrap();
        let counts = Request {
            once: Some(Once {
                since: self.version().at.unwrap(),
                drop: false,
            }),
            ..request.clone()
        };
        let counts = counts.needs().contains(&Can::Once);
        if request.once.is_some() != (counts && self.once) {
            self.wrongly_marked.push(format!("{:?}", request.call));
        }
        let id = request.id;
        if !counts {
            let outcome = Outcome::Result(self.reads(&request.call));
            return encode(&Response {
                id,
                outcome,
                again: false,
            });
        }
        self.heard.push(request.clone());
        let (again, outcome) = match &request.once {
            Some(once) => self.once(&request, once),
            None => (false, self.does(id, &request.call)),
        };
        let outcome = match outcome {
            Ok(made) => Outcome::Result(self.shows(&request.call, made)),
            Err(code) => Outcome::Error(RpcError::new(code, "words of the daemon")),
        };
        encode(&Response { id, outcome, again })
    }

    fn once(&mut self, request: &Request, once: &Once) -> (bool, Result<NodeId, ErrorCode>) {
        let is_new = !self.known.contains_key(&request.id);
        if is_new && std::mem::take(&mut self.takes_first_id) {
            self.others_ids.insert(request.id);
            if let Call::TurnSend { prompt, .. } = &request.call {
                match self.turned_away.contains(prompt) {
                    true => self.refused.push(prompt.clone()),
                    false => self.turned_away.push(prompt.clone()),
                }
            }
        }
        if self.others_ids.contains(&request.id) {
            return (false, Err(ErrorCode::UsedId));
        }
        if let Some((call, known)) = self.known.get(&request.id) {
            if *call != request.call {
                return (false, Err(ErrorCode::UsedId));
            }
            return match *known {
                Known::Begun => (false, Err(ErrorCode::Unsure)),
                Known::Done(made) => (true, Ok(made)),
                Known::Refused(code) => (true, Err(code)),
                Known::Dropped => (false, Err(ErrorCode::Dropped)),
            };
        }
        let done = match once.drop {
            true => Err(ErrorCode::Dropped),
            false => self.does(request.id, &request.call),
        };
        let known = match done {
            _ if once.drop => Known::Dropped,
            Ok(made) => Known::Done(made),
            Err(code) => Known::Refused(code),
        };
        self.known.insert(request.id, (request.call.clone(), known));
        (false, done)
    }

    fn does(&mut self, id: u64, call: &Call) -> Result<NodeId, ErrorCode> {
        self.n += 1;
        if let Some(code) = self.refuses_next.take() {
            if let Call::TurnSend { prompt, .. } = call {
                self.refused.push(prompt.clone());
            }
            return Err(code);
        }
        let next = self.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        match call {
            Call::TurnSend {
                node_id, prompt, ..
            } => {
                let drafts = |n: &&mut Node| n.id == *node_id && n.status == NodeStatus::Draft;
                let said = match self.nodes.iter_mut().find(drafts) {
                    Some(draft) => draft,
                    None => {
                        let last = self.nodes.iter().filter(|n| n.role == Role::Assistant);
                        let last = last.map(|n| n.id).max();
                        self.nodes.push(node(next, last, Role::User));
                        self.nodes.last_mut().unwrap()
                    }
                };
                said.status = NodeStatus::Done;
                said.content.text.clone_from(prompt);
                said.content.send_id = Some(id);
                let said = said.id;
                let mut reply = node(next + 1, Some(said), Role::Assistant);
                if self.replies_go_on {
                    reply.status = NodeStatus::Streaming;
                }
                self.nodes.push(reply);
                Ok(said)
            }
            Call::BranchCreate { .. } => {
                let mut head = node(next, None, Role::User);
                head.status = NodeStatus::Draft;
                head.content.branch_head = true;
                self.nodes.push(head);
                Ok(next)
            }
            Call::NodeDelete { node_id } => {
                self.deleted.push(*node_id);
                let mut gone = vec![*node_id];
                while let Some(at) = gone.pop() {
                    self.nodes.retain(|n| n.id != at);
                    let under = self.nodes.iter().filter(|n| n.parent_id == Some(at));
                    gone.extend(under.map(|n| n.id));
                }
                Ok(0)
            }
            Call::TurnCancel { .. } => {
                let runs = |n: &&mut Node| n.status == NodeStatus::Streaming;
                for reply in self.nodes.iter_mut().filter(runs) {
                    reply.status = NodeStatus::Done;
                    self.stopped.push(reply.id);
                }
                Ok(0)
            }
            Call::PermissionRespond {
                request_id,
                decision,
                ..
            } => {
                let i = (self.waiting.iter()).position(|r| r.request_id == *request_id);
                let request = self.waiting.remove(i.ok_or(ErrorCode::NotFound)?);
                self.answered.push((request.input, *decision));
                Ok(0)
            }
            Call::ChatUpdate { node_id, title, .. } => {
                let n = self.nodes.iter_mut().find(|n| n.id == *node_id);
                let n = n.ok_or(ErrorCode::NotFound)?;
                n.content.title.clone_from(title);
                n.content.title_by = Some(Author::Owner);
                Ok(*node_id)
            }
            Call::ChatSetMode { node_id, mode, .. } => {
                self.mode = *mode;
                Ok(*node_id)
            }
            other => panic!("the stand-in does not know {other:?}"),
        }
    }

    fn shows(&self, call: &Call, made: NodeId) -> Value {
        let node = |id| self.nodes.iter().find(|n| n.id == id);
        match call {
            Call::TurnSend { .. } => {
                let reply = self.nodes.iter().find(|n| n.parent_id == Some(made));
                json!({"user_node": node(made), "assistant_node": reply})
            }
            Call::BranchCreate { .. } | Call::ChatUpdate { .. } => json!(node(made)),
            Call::ChatSetMode { node_id, .. } => json!({"node_id": node_id, "mode": self.mode}),
            _ => Value::Null,
        }
    }

    fn reads(&self, call: &Call) -> Value {
        match call {
            Call::ProjectList {} => json!([project(1, "a")]),
            Call::NodeList { .. } => json!(self.nodes),
            Call::EventsSubscribe { .. } => json!(self.waiting),
            Call::CanvasChats { project_id } => json!({"project_id": project_id, "chats": []}),
            Call::CopyList { project_id } => {
                json!({"project_id": project_id, "read_at": 1, "copies": []})
            }
            Call::CanvasGet { .. }
            | Call::SettingsGet { .. }
            | Call::TerminalWrite { .. }
            | Call::TerminalResize { .. } => Value::Null,
            Call::ChatGetMode { node_id } => json!({"node_id": node_id, "mode": self.mode}),
            _ => json!([]),
        }
    }
}

pub(super) struct Line {
    write: UnixStream,
    read: BufReader<UnixStream>,
    said: UnboundedReceiver<Incoming>,
}

pub(super) struct App {
    pub(super) live: Live,
    pub(super) told: Vec<String>,
    line: Option<Line>,
}

impl App {
    pub(super) fn open(daemon: &mut StandIn) -> App {
        let mut app = App {
            live: Live::new("/w"),
            told: vec![],
            line: None,
        };
        app.connects(daemon);
        app.settles(daemon);
        app
    }

    pub(super) fn is_connected(&self) -> bool {
        self.line.is_some()
    }

    pub(super) fn connects(&mut self, daemon: &StandIn) {
        let ((conn, said), stream) = pair_with(&daemon.version());
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        self.line = Some(Line {
            read: BufReader::new(stream.try_clone().unwrap()),
            write: stream,
            said,
        });
        self.live.connected(conn);
    }

    pub(super) fn says(&mut self, text: &str) {
        let last = (self.live.model.nodes.iter()).filter(|n| n.role == Role::Assistant);
        let last = last.map(|n| n.id).max().unwrap();
        self.says_at(last, text);
    }

    pub(super) fn says_at(&mut self, node: NodeId, text: &str) {
        let calls = self.live.model.submit_to(node, text);
        self.live.send_all(calls);
    }

    pub(super) fn is_waiting(&self) -> usize {
        let conn = self.live.conn.as_ref();
        conn.map_or(0, |c| c.unanswered().count())
    }

    pub(super) fn arrives(&mut self, daemon: &mut StandIn) -> String {
        let line = self.line.as_mut().expect("it is connected");
        let mut text = String::new();
        let read = line.read.read_line(&mut text).expect("a request in time");
        assert!(read > 0, "the app hung up");
        daemon.answers(&text)
    }

    pub(super) fn hears(&mut self, answer: &str) {
        let line = self.line.as_mut().expect("it is connected");
        line.write.write_all(answer.as_bytes()).unwrap();
        let msg = futures::executor::block_on(line.said.next()).unwrap();
        self.live.on_incoming(msg);
        self.told.push(self.live.model.status.clone());
    }

    pub(super) fn settles(&mut self, daemon: &mut StandIn) {
        while self.is_waiting() > 0 {
            let answer = self.arrives(daemon);
            self.hears(&answer);
        }
    }

    pub(super) fn loses_the_line(&mut self) {
        let Line {
            write,
            read,
            mut said,
        } = self.line.take().expect("it is connected");
        drop((write, read));
        loop {
            let msg = futures::executor::block_on(said.next()).expect("the end is told");
            let over = matches!(msg, Incoming::Closed(_));
            self.live.on_incoming(msg);
            if over {
                return;
            }
        }
    }

    pub(super) fn cut_before_it_arrives(&mut self) {
        self.loses_the_line();
    }

    pub(super) fn cut_before_the_answer(&mut self, daemon: &mut StandIn) {
        for _ in 0..self.is_waiting() {
            self.arrives(daemon);
        }
        self.loses_the_line();
    }

    pub(super) fn comes_back(&mut self, daemon: &mut StandIn) {
        self.connects(daemon);
        self.settles(daemon);
    }

    pub(super) fn starts_again(self, daemon: &mut StandIn) -> App {
        let m = &self.live.model;
        let sent = json!(self.live.sent_unanswered());
        let returned = m.returned.clone();
        let told = self.told;
        drop(self.live);
        let mut app = App::open(daemon);
        app.told.splice(0..0, told);
        let sent: Vec<(NodeId, What)> = serde_json::from_value(sent).unwrap();
        for (_, what) in sent {
            app.live.sent_before(what);
        }
        app.live.model.returned.extend(returned);
        app
    }

    pub(super) fn back_in_the_box(&self) -> Vec<&str> {
        let back = &self.live.model.returned;
        back.iter().map(|(_, m)| m.text.as_str()).collect()
    }
}
