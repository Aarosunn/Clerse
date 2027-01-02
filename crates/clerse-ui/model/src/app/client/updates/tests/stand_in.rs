use super::super::Told;
use crate::app::client::{Incoming, pair};
use crate::chat::live::Live;
use clerse_protocol::*;
use futures::StreamExt;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct Kept {
    pub(super) projects: BTreeMap<ProjectId, Project>,
    pub(super) nodes: BTreeMap<NodeId, Node>,
    pub(super) asides: BTreeMap<AsideId, Aside>,
    pub(super) views: BTreeMap<ViewId, View>,
    pub(super) collections: Vec<Collection>,
    pub(super) waiting: Vec<PermissionRequest>,
}

pub(super) struct Line {
    write: UnixStream,
    read: BufReader<UnixStream>,
    hears: Option<ProjectId>,
    open: VecDeque<Value>,
}

pub(super) struct StandIn {
    pub(super) numbers: bool,
    pub(super) machine: char,
    pub(super) kept: Kept,
    pub(super) asked: Vec<Call>,
    floor: u64,
    pub(super) n: u64,
    pub(super) bytes: usize,
    pub(super) twice: bool,
    pub(super) too_many_on: Option<ProjectId>,
    pub(super) fails: Option<Call>,
    pub(super) garbles: bool,
    run: usize,
    runs: Vec<(RunId, u64)>,
    changes: BTreeMap<String, (ProjectId, u64)>,
    line: Option<Line>,
}

fn hex(of: String) -> Value {
    json!(format!("{of:0>32}"))
}

fn run_id(i: usize) -> RunId {
    serde_json::from_value::<Place>(json!({"run": hex(format!("{i:x}")), "n": 0}))
        .unwrap()
        .run
}

fn event(event: Event, n: Option<u64>) -> Value {
    let msg = EventMsg { n, ..event.into() };
    serde_json::to_value(msg).unwrap()
}

impl StandIn {
    pub(super) fn new(numbers: bool) -> StandIn {
        let mut it = StandIn {
            numbers,
            machine: 'a',
            kept: Kept::default(),
            asked: vec![],
            floor: 0,
            n: 10,
            bytes: 0,
            twice: false,
            too_many_on: None,
            fails: None,
            garbles: false,
            run: 1,
            runs: vec![],
            changes: BTreeMap::new(),
            line: None,
        };
        for id in [1, 2, 3] {
            it.project(id, &format!("canvas {id}"));
        }
        it
    }

    pub(super) fn at(&self) -> Place {
        Place {
            run: run_id(self.run),
            n: self.n,
        }
    }

    pub(super) fn starts_again(&mut self) {
        self.runs.push((run_id(self.run), self.n));
        self.run += 1;
        self.n += 1;
    }

    pub(super) fn forgets_what_changed(&mut self) {
        self.floor = self.n;
        self.n += 1;
    }

    pub(super) fn another_database(&mut self) {
        self.runs.clear();
        self.run += 1000;
    }

    fn told(&self) -> Told {
        let version = json!({
            "version": "1", "protocol": PROTOCOL, "at": self.at(),
            "machine": {"id": hex(self.machine.into())},
            "can": if self.numbers { json!(["numbers", "once"]) } else { json!(["once"]) },
        });
        Told::by(&serde_json::from_value(version).unwrap())
    }

    fn tells(&mut self, what: String, project: ProjectId, event: Event) {
        self.n += 1;
        self.changes.insert(what, (project, self.n));
        let n = self.numbers.then_some(self.n);
        if let Some(line) = &mut self.line
            && (project == 0 || line.hears == Some(project))
        {
            let event = match self.garbles {
                true => json!({"event": "from_a_later_version", "n": n}),
                false => self::event(event, n),
            };
            if self.twice {
                line.open.push_back(event.clone());
            }
            line.open.push_back(event);
        }
    }

    pub(super) fn project(&mut self, id: ProjectId, name: &str) {
        let project = crate::test_support::project(id, name);
        self.kept.projects.insert(id, project.clone());
        self.tells(
            format!("project:{id}"),
            0,
            Event::ProjectUpdated { project },
        );
    }

    pub(super) fn collection(&mut self, id: CollectionId, name: &str) {
        let name = name.into();
        let position = self.kept.collections.len() as u32;
        self.kept
            .collections
            .push(Collection { id, name, position });
        let collections = self.kept.collections.clone();
        let told = Event::CollectionsUpdated { collections };
        self.tells("collections".into(), 0, told);
    }

    pub(super) fn node(&mut self, node: Node) {
        let (id, project) = (node.id, node.project_id);
        let told = match self.kept.nodes.insert(id, node.clone()) {
            Some(_) => Event::NodeUpdated { node },
            None => Event::NodeCreated { node },
        };
        self.tells(format!("node:{id}"), project, told);
    }

    pub(super) fn says(
        &mut self,
        project: ProjectId,
        id: NodeId,
        parent: Option<NodeId>,
        text: &str,
    ) {
        let role = match parent.and_then(|p| self.kept.nodes.get(&p)) {
            Some(Node {
                role: Role::User, ..
            }) => Role::Assistant,
            _ => Role::User,
        };
        let mut node = crate::test_support::node(id, parent, role);
        node.project_id = project;
        node.content.text = text.into();
        self.node(node);
    }

    pub(super) fn writes(&mut self, id: NodeId, text: &str) {
        let Some(node) = self.kept.nodes.get_mut(&id) else {
            return;
        };
        let offset = Some(node.content.text.len() as u32);
        node.content.text += text;
        node.status = NodeStatus::Streaming;
        let (project, text) = (node.project_id, text.to_owned());
        let told = Event::AssistantDelta {
            node_id: id,
            text,
            offset,
        };
        self.tells(format!("node:{id}"), project, told);
    }

    pub(super) fn drops(&mut self, id: NodeId) {
        let Some(project) = self.kept.nodes.get(&id).map(|n| n.project_id) else {
            return;
        };
        let mut gone = vec![id];
        while let Some(at) = gone.pop() {
            self.kept.nodes.remove(&at);
            let under = self.kept.nodes.values();
            let under = under.filter(|n| n.parent_id == Some(at));
            gone.extend(under.map(|n| n.id));
        }
        let told = Event::NodeDeleted { node_id: id };
        self.tells(format!("node:{id}"), project, told);
    }

    pub(super) fn aside(&mut self, project: ProjectId, id: AsideId, text: &str) {
        let aside: Aside = serde_json::from_value(json!({
            "id": id, "project_id": project, "question": "why", "status": "done",
            "content": {"text": text}, "created_at": 0
        }))
        .unwrap();
        self.kept.asides.insert(id, aside.clone());
        self.tells(
            format!("aside:{id}"),
            project,
            Event::AsideUpdated { aside },
        );
    }

    pub(super) fn view(&mut self, project: ProjectId, id: ViewId, text: &str) {
        let view: View = serde_json::from_value(json!({
            "id": id, "project_id": project, "state": "open", "created_at": 1, "updated_at": 1,
            "item": {"kind": "note", "title": "note", "text": text}
        }))
        .unwrap();
        self.kept.views.insert(id, view.clone());
        self.tells(format!("view:{id}"), project, Event::ViewUpdated { view });
    }

    pub(super) fn drops_view(&mut self, id: ViewId) {
        if let Some(view) = self.kept.views.remove(&id) {
            let told = Event::ViewDeleted { view_id: id };
            self.tells(format!("view:{id}"), view.project_id, told);
        }
    }

    pub(super) fn waits_to_go_out(&self) -> usize {
        self.line.as_ref().map_or(0, |l| l.open.len())
    }

    pub(super) fn last_goes_first(&mut self) {
        let open = &mut self.line.as_mut().unwrap().open;
        open.rotate_right(1);
    }

    pub(super) fn answers_one(&mut self) {
        let line = self.line.as_mut().expect("a line to read from");
        let mut text = String::new();
        let read = line.read.read_line(&mut text).expect("a request in time");
        assert!(
            read > 0,
            "the app closed the line with a request unanswered"
        );
        self.bytes += read;
        let Request { id, call, .. } = serde_json::from_str(&text).unwrap();
        self.asked.push(call.clone());
        let (answer, behind) = match self.fails.as_ref() == Some(&call) {
            true => (Err("internal"), vec![]),
            false => self.does(&call),
        };
        let answer = match answer {
            Ok(result) => json!({"id": id, "result": result}),
            Err(code) => json!({"id": id, "error": {"code": code, "message": "no"}}),
        };
        let line = self.line.as_mut().unwrap();
        line.open.push_back(answer);
        line.open.extend(behind);
    }

    fn of<T: Clone>(all: &BTreeMap<i64, T>, its: impl Fn(&T) -> bool) -> Vec<T> {
        all.values().filter(|t| its(t)).cloned().collect()
    }

    fn does(&mut self, call: &Call) -> (Result<Value, &'static str>, Vec<Value>) {
        let kept = &self.kept;
        let answer = match call {
            Call::ProjectList {} => json!(Self::of(&kept.projects, |_| true)),
            Call::CollectionList {} => json!(kept.collections),
            Call::NodeList { project_id } => {
                let all = Self::of(&kept.nodes, |n| n.project_id == *project_id);
                let order = preorder(&all).into_iter().map(|(i, _)| &all[i]);
                json!(order.collect::<Vec<_>>())
            }
            Call::AsideList { project_id } => {
                let mut all = Self::of(&kept.asides, |a| a.project_id == *project_id);
                all.reverse();
                json!(all)
            }
            Call::ViewList { project_id } => {
                json!(Self::of(&kept.views, |v| v.project_id == *project_id))
            }
            Call::CanvasChats { project_id } => json!({"project_id": project_id, "chats": []}),
            Call::EventsSubscribe { project_id } => {
                let waiting = json!(kept.waiting);
                self.line.as_mut().unwrap().hears = Some(*project_id);
                waiting
            }
            Call::EventsResume {
                project_id,
                common,
                projects,
            } => {
                assert!(
                    self.numbers,
                    "events.resume to a daemon that does not know it"
                );
                if project_id.is_some_and(|id| !kept.projects.contains_key(&id)) {
                    return (Err("not_found"), vec![]);
                }
                return self.resumes(*project_id, common.as_ref(), projects);
            }
            Call::CopyList { project_id } => {
                json!({"project_id": project_id, "read_at": 1, "copies": []})
            }
            Call::CanvasGet { .. } | Call::SettingsGet { .. } => Value::Null,
            Call::ChatGetMode { node_id } => json!({"node_id": node_id, "mode": "auto"}),
            Call::AccountList {}
            | Call::ScheduleList {}
            | Call::AllowRuleList {}
            | Call::FolderList {}
            | Call::UsageLimits {}
            | Call::AgentWaiting {}
            | Call::AgentList { .. }
            | Call::MessageWaiting {}
            | Call::WipeList {}
            | Call::RepoList { .. }
            | Call::PlanGet { .. }
            | Call::ChatCommands { .. } => json!([]),
            Call::ChatUpdate {
                node_id,
                title: Some(title),
                by,
                ..
            } => {
                let Some(mut node) = self.kept.nodes.get(node_id).cloned() else {
                    return (Err("not_found"), vec![]);
                };
                node.content.title = Some(title.clone());
                node.content.title_by = Some(*by);
                self.node(node.clone());
                json!(node)
            }
            Call::ViewUpdate {
                view_id,
                item,
                state,
                ..
            } => {
                let Some(mut view) = self.kept.views.get(view_id).cloned() else {
                    return (Err("not_found"), vec![]);
                };
                view.item = item.clone().unwrap_or(view.item);
                view.state = state.unwrap_or(view.state);
                self.kept.views.insert(*view_id, view.clone());
                let (told, project) = (json!(view), view.project_id);
                self.tells(
                    format!("view:{view_id}"),
                    project,
                    Event::ViewUpdated { view },
                );
                told
            }
            _ => return (Err("not_found"), vec![]),
        };
        (Ok(answer), vec![])
    }

    fn is(&self, place: &Place) -> &'static str {
        let here = (run_id(self.run), self.n);
        let run = self.runs.iter().chain([&here]).find(|r| r.0 == place.run);
        match run {
            Some((_, last)) if place.n <= *last => match place.n > self.floor {
                true => "missed",
                false => "old",
            },
            _ => "other",
        }
    }

    fn resumes(
        &mut self,
        open: Option<ProjectId>,
        common: Option<&Place>,
        projects: &[ReadUpTo],
    ) -> (Result<Value, &'static str>, Vec<Value>) {
        let whole = common.map(|place| (0, place, self.is(place)));
        let each =
            (projects.iter()).map(|p| match self.kept.projects.contains_key(&p.project_id) {
                _ if self.too_many_on == Some(p.project_id) => (p.project_id, &p.after, "old"),
                true => (p.project_id, &p.after, self.is(&p.after)),
                false => (p.project_id, &p.after, "gone"),
            });
        let each: Vec<_> = each.collect();
        let mut missed = vec![];
        for (project, after, is) in whole.iter().chain(&each) {
            let its = (self.changes.iter()).filter(|(_, (of, n))| of == project && *n > after.n);
            if *is == "missed" {
                missed.extend(its.filter_map(|(what, (_, n))| self.as_it_is(what, *n)));
            }
        }
        missed.sort_by_key(|(order, ..)| *order);
        let mut missed: Vec<_> = (missed.into_iter())
            .map(|(_, told, n)| event(told, Some(n)))
            .collect();
        if let Some(first) = missed.first_mut().filter(|_| self.garbles) {
            *first = json!({"event": "from_a_later_version", "n": first["n"]});
        }
        let mut answer = json!({
            "at": self.at(), "missed": missed.len(), "permissions": self.kept.waiting,
            "projects": each.iter().map(|(id, _, is)| json!({"project_id": id, "is": is}))
                .collect::<Vec<_>>(),
        });
        if let Some((_, _, is)) = whole {
            answer["common"] = json!(is);
        }
        if open.is_some() {
            self.line.as_mut().unwrap().hears = open;
        }
        (Ok(answer), missed)
    }

    fn as_it_is(&self, what: &str, n: u64) -> Option<((u8, usize, i64), Event, u64)> {
        let (kind, id) = what.split_once(':').unwrap_or((what, "0"));
        let id: i64 = id.parse().unwrap();
        let kept = &self.kept;
        let (order, told) = match kind {
            "project" => (
                (0, 0, id),
                kept.projects
                    .get(&id)
                    .map(|p| Event::ProjectUpdated { project: p.clone() })?,
            ),
            "collections" => {
                let collections = kept.collections.clone();
                ((0, 1, id), Event::CollectionsUpdated { collections })
            }
            "node" => match kept.nodes.get(&id) {
                Some(node) => {
                    let up = |n: &&Node| kept.nodes.get(&n.parent_id?);
                    let deep = std::iter::successors(Some(node), up).count();
                    ((1, deep, id), Event::NodeUpdated { node: node.clone() })
                }
                None => ((9, 0, id), Event::NodeDeleted { node_id: id }),
            },
            "aside" => {
                let aside = kept.asides.get(&id)?.clone();
                ((3, 0, id), Event::AsideUpdated { aside })
            }
            "view" => match kept.views.get(&id) {
                Some(view) => ((3, 1, id), Event::ViewUpdated { view: view.clone() }),
                None => ((9, 1, id), Event::ViewDeleted { view_id: id }),
            },
            _ => unreachable!("{what}"),
        };
        Some((order, told, n))
    }
}

pub(super) struct App {
    pub(super) live: Live,
    pub(super) daemon: StandIn,
    comes: Option<Receiver<Incoming>>,
}

impl App {
    pub(super) fn on(daemon: StandIn) -> App {
        let mut app = App {
            live: Live::new("/home/me"),
            daemon,
            comes: None,
        };
        app.connects();
        app
    }

    pub(super) fn connects(&mut self) {
        let ((mut conn, mut said), write) = pair();
        write.set_read_timeout(Some(PATIENCE)).unwrap();
        write.set_write_timeout(Some(PATIENCE)).unwrap();
        conn.told = self.daemon.told();
        let (tell, comes) = channel();
        std::thread::spawn(move || {
            while let Some(msg) = futures::executor::block_on(said.next()) {
                if tell.send(msg).is_err() {
                    break;
                }
            }
        });
        self.comes = Some(comes);
        self.daemon.line = Some(Line {
            read: BufReader::new(write.try_clone().unwrap()),
            write,
            hears: None,
            open: VecDeque::new(),
        });
        self.live.outbox.clear();
        self.live.connected(conn);
    }

    pub(super) fn is_connected(&self) -> bool {
        self.live.conn.is_some()
    }

    fn takes(&mut self) -> bool {
        let comes = self.comes.as_ref().expect("a line");
        let msg = comes.recv_timeout(PATIENCE).expect("the line in time");
        let goes_on = !matches!(msg, Incoming::Closed(_));
        self.live.on_incoming(msg);
        goes_on
    }

    pub(super) fn takes_one(&mut self) {
        let line = self.daemon.line.as_mut().unwrap();
        let text = format!("{}\n", line.open.pop_front().expect("something to send"));
        self.daemon.bytes += text.len();
        line.write.write_all(text.as_bytes()).unwrap();
        assert!(self.takes(), "closed too early");
    }

    pub(super) fn is_cut(&mut self) {
        let line = self.daemon.line.take().unwrap();
        line.write.shutdown(Shutdown::Both).unwrap();
        while self.takes() {}
        self.comes = None;
    }

    pub(super) fn unanswered(&self) -> usize {
        self.live.conn.as_ref().unwrap().unanswered().count()
    }

    pub(super) fn can_answer(&self) -> bool {
        let answers = self.daemon.line.as_ref().map_or(0, |l| {
            l.open.iter().filter(|v| v.get("id").is_some()).count()
        });
        self.is_connected() && self.unanswered() > answers
    }

    pub(super) fn settles(&mut self) -> usize {
        let mut rounds = 0;
        while self.can_answer() || self.daemon.waits_to_go_out() > 0 {
            rounds += usize::from(self.can_answer());
            while self.can_answer() {
                self.daemon.answers_one();
            }
            for _ in 0..self.daemon.waits_to_go_out() {
                self.takes_one();
            }
            assert!(rounds < 200, "no end of requests: {:?}", self.daemon.asked);
        }
        rounds
    }

    pub(super) fn opens(&mut self, project: ProjectId) {
        let calls = self.live.model.open_project(project);
        self.live.send_all(calls);
    }

    pub(super) fn asked(&mut self) -> Vec<Call> {
        std::mem::take(&mut self.daemon.asked)
    }

    pub(super) fn text(&self, id: NodeId) -> Option<&str> {
        let model = &self.live.model;
        Some(&model.nodes[model.index_of(id)?].content.text)
    }

    pub(super) fn shows(&self) -> Value {
        let m = &self.live.model;
        let mut projects = m.projects.clone();
        projects.sort_by_key(|p| p.id);
        json!({
            "open": m.project, "projects": projects, "collections": m.collections,
            "nodes": m.nodes, "asides": m.asides, "views": m.views,
            "waiting": m.permissions, "listed": m.has_read_nodes_of(m.project.unwrap_or(0)),
        })
    }
}
