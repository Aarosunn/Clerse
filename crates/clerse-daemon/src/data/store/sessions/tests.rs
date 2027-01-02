use super::{Added, Opened, SessionEnd};
use crate::App;
use crate::data::store::{AccountRow, Along, FirstRepos, Starts, Store};
use crate::features::clear::clear_window;
use crate::features::describe::on_turn_completed;
use crate::features::session_messages::{
    SessionMessage, SessionMessages, SessionRead, SessionReply, SessionSaid, read_session_messages,
};
use crate::features::transcripts::cwd_key;
use clerse_protocol::{
    Agent, Author, Driver, EndReason, FIRST_ACCOUNT, Node, NodeContent, NodeId, NodeStatus,
    PermissionMode, ProjectId, Replayed, Role, SessionNote, ToolCall, ToolOutput,
};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const ID: &str = "11111111-1111-4111-8111-111111111111";
const PROJECT: &str = "/tmp/clerse-store-sessions-proj";
const TERMINAL: &str = "cli";
const OURS: &str = "clerse";
const PICTURE: &str = "aGVsbG8=";
const NOTHING: [NodeId; 0] = [];

struct Canvas {
    dir: tempfile::TempDir,
    app: Arc<App>,
    project: ProjectId,
    last_row: Option<String>,
    rows: usize,
}

fn time(row: usize) -> i64 {
    1_798_000_000_000 + row as i64 * 1000
}

fn uuid(row: usize) -> String {
    format!("00000000-0000-4000-8000-{row:012}")
}

impl Canvas {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(Store::open(&dir.path().join("t.db")).unwrap());
        let project = app.store.add_project(PROJECT, "p").unwrap().id;
        let canvas = Self {
            dir,
            app,
            project,
            last_row: None,
            rows: 0,
        };
        std::fs::create_dir_all(canvas.file().parent().unwrap()).unwrap();
        canvas
    }

    fn with(rows: &[(&str, &str)]) -> Self {
        let mut canvas = Self::new();
        canvas.talk(TERMINAL, rows);
        canvas
    }

    fn store(&self) -> &Store {
        &self.app.store
    }

    fn started_again(self) -> Self {
        let Self { dir, app, .. } = self;
        assert_eq!(Arc::strong_count(&app), 1);
        drop(app);
        let app = App::for_test(Store::open(&dir.path().join("t.db")).unwrap());
        Self { dir, app, ..self }
    }

    fn transcripts(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join("projects")
    }

    fn file(&self) -> PathBuf {
        let folder = self.transcripts().join(cwd_key(PROJECT));
        folder.join(format!("{ID}.jsonl"))
    }

    fn row(&mut self, by: &str, kind: &str, message: Value) -> String {
        self.rows += 1;
        let uuid = uuid(self.rows);
        let at = jiff::Timestamp::from_millisecond(time(self.rows)).unwrap();
        self.write(json!({
            "type": kind, "uuid": uuid, "parentUuid": self.last_row, "sessionId": ID,
            "timestamp": at.to_string(), "entrypoint": by, "message": message,
        }));
        self.last_row = Some(uuid.clone());
        uuid
    }

    fn write(&self, row: Value) {
        let mut options = std::fs::OpenOptions::new();
        let mut file = options.create(true).append(true).open(self.file()).unwrap();
        writeln!(file, "{row}").unwrap();
    }

    fn asks(&mut self, by: &str, content: impl Into<Value>) -> String {
        let message = json!({"role": "user", "content": content.into()});
        self.row(by, "user", message)
    }

    fn answers(&mut self, by: &str, message: &str, block: Value) -> String {
        let message = json!({
            "id": message, "role": "assistant", "model": "claude-opus-5-6", "content": [block],
            "usage": {"input_tokens": 3, "output_tokens": 5},
        });
        self.row(by, "assistant", message)
    }

    fn says(&mut self, by: &str, text: &str) -> String {
        let message = format!("msg_{}", self.rows);
        self.answers(by, &message, json!({"type": "text", "text": text}))
    }

    fn runs(&mut self, call: &str, output: &str) -> String {
        let block =
            json!({"type": "tool_use", "id": call, "name": "Bash", "input": {"command": "ls"}});
        self.answers(TERMINAL, call, block);
        let result = json!([{"type": "tool_result", "tool_use_id": call, "content": output}]);
        self.asks(TERMINAL, result)
    }

    fn talk(&mut self, by: &str, exchanges: &[(&str, &str)]) {
        for (question, answer) in exchanges {
            self.asks(by, *question);
            self.says(by, answer);
        }
    }

    fn read(&self, after: Option<&str>) -> SessionMessages {
        let read = read_session_messages(&self.transcripts(), Path::new(PROJECT), ID, after);
        let SessionRead::Messages(read) = read.unwrap() else {
            panic!("{after:?} is not in the chat");
        };
        read
    }

    fn open_as(&self, title: Option<&str>, messages: Vec<SessionMessage>) -> Opened {
        let read = SessionMessages {
            name: title.map(str::to_owned),
            ..told(vec![], messages)
        };
        (self.store())
            .open_session(self.project, FIRST_ACCOUNT, ID, None, read)
            .unwrap()
    }

    fn open(&self) -> NodeId {
        match self.open_as(None, self.read(None).new) {
            Opened::New(head) => head,
            other => panic!("{other:?}"),
        }
    }

    fn tip(&self, head: NodeId) -> NodeId {
        self.store().line_tip(head).unwrap().unwrap()
    }

    fn end(&self, reply: NodeId) -> SessionEnd {
        self.store().session_end(reply).unwrap().unwrap()
    }

    fn add(&self, end: &SessionEnd, read: SessionMessages) -> Vec<NodeId> {
        match self.store().add_to_session(end, read).unwrap() {
            Added::Written { grown, new } => [grown, new].concat(),
            Added::WentOn => panic!("{end:?} went on"),
        }
    }

    fn catch_up(&self, head: NodeId) -> Vec<NodeId> {
        let end = self.end(self.tip(head));
        self.add(&end, self.read(end.read_after.as_deref()))
    }

    fn node(&self, id: NodeId) -> Node {
        self.store().get_node(id).unwrap().unwrap()
    }

    fn line(&self, head: NodeId) -> Vec<String> {
        let line = self.store().window_line(head).unwrap();
        let shown = |node: &Node| match (node.role, node.status) {
            (Role::User, _) if node.content.woken => format!("({})", node.content.text),
            (Role::User, _) => format!("> {}", node.content.text),
            (_, NodeStatus::Error) => format!("{} [stopped]", node.content.text),
            _ => node.content.text.clone(),
        };
        line.iter().map(shown).collect()
    }

    fn insert(&self, parent: Option<NodeId>, role: Role, content: NodeContent) -> Node {
        (self.store())
            .insert_node(self.project, parent, role, NodeStatus::Done, content)
            .unwrap()
    }

    fn in_session(&self, mut reply: Node, session: &str, point: Option<&str>) -> NodeId {
        reply.claude_session_id = Some(session.into());
        self.store().save_node(&reply).unwrap();
        if let Some(point) = point {
            self.store().set_resume_point(reply.id, point).unwrap();
        }
        reply.id
    }

    fn own_turn(
        &self,
        after: Option<NodeId>,
        (question, answer): (&str, &str),
        session: &str,
        point: Option<&str>,
    ) -> NodeId {
        let epoch = match after {
            Some(after) => {
                let head = self.store().window_head(after).unwrap().unwrap();
                self.store().window_epoch(head).unwrap()
            }
            None => 0,
        };
        let content = |text: &str| NodeContent {
            text: text.into(),
            session_epoch: epoch,
            ..Default::default()
        };
        let message = self.insert(after, Role::User, content(question));
        let mut reply = self.insert(Some(message.id), Role::Assistant, content(answer));
        if point.is_none() {
            reply.status = NodeStatus::Error;
        }
        self.in_session(reply, session, point)
    }

    fn all_rows(&self) -> Vec<String> {
        let mut rows = vec![];
        let db = self.store().db();
        let tables = "SELECT name FROM sqlite_schema WHERE type = 'table'";
        let mut tables = db.prepare(tables).unwrap();
        let tables = tables.query_map([], |r| r.get::<_, String>(0)).unwrap();
        for table in tables.map(Result::unwrap) {
            let mut stmt = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = stmt.column_count();
            let read = stmt.query_map([], |r| {
                let values = (0..columns).map(|i| r.get::<_, rusqlite::types::Value>(i));
                let values: Result<Vec<_>, _> = values.collect();
                Ok(format!("{table} {:?}", values?))
            });
            rows.extend(read.unwrap().map(Result::unwrap));
        }
        rows
    }

    fn refuse_outputs(&self) {
        let trigger = "CREATE TRIGGER no_outputs BEFORE INSERT ON tool_outputs
                       BEGIN SELECT RAISE(ABORT, 'no room'); END";
        self.store().db().execute_batch(trigger).unwrap();
    }
}

fn person(row: usize, text: &str) -> SessionMessage {
    SessionMessage {
        uuid: Some(uuid(row)),
        at: Some(time(row)),
        entrypoint: Some(TERMINAL.into()),
        said: SessionSaid::Person {
            text: text.into(),
            attachments: vec![],
        },
    }
}

fn reply(row: usize, text: &str, calls: &[&str]) -> SessionMessage {
    let tools = calls.iter().map(|id| ToolCall {
        id: (*id).into(),
        ..Default::default()
    });
    let content = NodeContent {
        text: text.into(),
        tools: tools.collect(),
        ..Default::default()
    };
    SessionMessage {
        said: SessionSaid::Reply(Box::new(SessionReply {
            content,
            ..Default::default()
        })),
        ..person(row, "")
    }
}

fn told(grown: Vec<SessionMessage>, new: Vec<SessionMessage>) -> SessionMessages {
    SessionMessages {
        name: None,
        grown,
        new,
        left: vec![],
        something_missing: false,
        read_up_to: None,
    }
}

fn said(message: &SessionMessage) -> &SessionReply {
    match &message.said {
        SessionSaid::Reply(reply) => reply,
        SessionSaid::Person { text, .. } => panic!("the person said {text:?}"),
    }
}

fn stored(message: &SessionMessage) -> NodeContent {
    NodeContent {
        from_session_file: true,
        ..said(message).content.clone()
    }
}

fn stopped() -> NodeContent {
    NodeContent {
        end: Some(EndReason::Cancelled),
        error: Some("cancelled".into()),
        ..Default::default()
    }
}

fn long(what: &str) -> String {
    format!("{what}\n").repeat(40_000)
}

#[test]
fn opening_gives_messages_whole_outputs_a_picture_and_the_times_of_the_file() {
    let mut c = Canvas::new();
    let source = json!({"type": "base64", "media_type": "image/png", "data": PICTURE});
    c.asks(
        TERMINAL,
        json!([{"type": "text", "text": "look"}, {"type": "image", "source": source}]),
    );
    c.runs("call", &long("all of it"));
    c.says(TERMINAL, "seen");
    c.talk(OURS, &[("and ours", "too")]);
    let second = AccountRow {
        id: 0,
        driver: Driver::Claude,
        name: "b".into(),
        bin: None,
        config_dir: None,
    };
    let account = c.store().add_account(&second).unwrap();
    let read = c.read(None);
    let opened = (c.store())
        .open_session(c.project, account, ID, None, read.clone())
        .unwrap();
    let Opened::New(head) = opened else {
        panic!("{opened:?}");
    };

    assert_eq!(c.line(head), ["> look", "seen", "> and ours", "too"]);
    let ids = c.store().window_line_ids(head).unwrap();
    let mut parent = None;
    for (id, (row, last_row)) in ids
        .iter()
        .zip([(1, None), (2, Some(4)), (5, None), (6, Some(6))])
    {
        let node = c.node(*id);
        let role = last_row.map_or(Role::User, |_| Role::Assistant);
        assert_eq!((node.parent_id, node.role), (parent, role));
        assert_eq!((node.project_id, node.account_id), (c.project, account));
        assert_eq!(
            (node.status, node.created_at),
            (NodeStatus::Done, time(row))
        );
        assert_eq!(node.claude_session_id.as_deref(), last_row.map(|_| ID));
        assert_eq!(c.store().resume_point(*id).unwrap(), last_row.map(uuid));
        parent = Some(*id);
    }

    let answer = said(&read.new[1]);
    assert_eq!(c.node(ids[1]).content, stored(&read.new[1]));
    assert_eq!(answer.whole_outputs["call"].text, long("all of it"));
    let whole = c.store().output(ids[1], "call").unwrap();
    assert_eq!(whole.as_ref(), answer.whole_outputs.get("call"));
    let content = c.node(ids[1]).content;
    assert_eq!((content.cost_usd, content.session_cost_usd), (None, None));

    let [picture] = &c.node(head).content.attachments[..] else {
        panic!("one picture");
    };
    assert_eq!((picture.name.as_str(), picture.size), ("Image 1", 5));
    let stored = c.store().get_attachment(picture.id).unwrap().unwrap();
    assert_eq!(
        (&stored.attachment, stored.data.as_str()),
        (picture, PICTURE)
    );
}

#[test]
fn the_repo_of_an_opened_session_is_the_folder_of_its_project() {
    for (home, repos) in [(None, &[PROJECT][..]), (Some(PROJECT), &[])] {
        let c = Canvas::with(&[("one", "1")]);
        let project = (c.store()).update_project(c.project, None, None, None, home);
        project.unwrap().unwrap();
        assert_eq!(c.store().repos(c.open()).unwrap().1, repos);
    }
}

#[test]
fn a_session_that_is_opened_is_not_the_chat_sent_in_last() {
    let c = Canvas::with(&[("one", "1")]);
    let draft = |repos| {
        let (empty, starts) = (NodeContent::default(), Starts::Chat(repos));
        let chat = (c.store()).insert_draft(None, c.project, None, empty, starts);
        chat.unwrap().id
    };
    let sent_in = draft(FirstRepos::These(vec!["/repo".into()]));
    let sent = |n: &mut Node| {
        n.status = NodeStatus::Done;
        n.content.permission_mode = Some(PermissionMode::Auto);
    };
    (c.store())
        .send_draft(sent_in, sent, NodeContent::default(), Along::default())
        .unwrap();
    assert!(c.open() > sent_in);
    let new = draft(FirstRepos::LastUsed);
    assert_eq!(c.store().repos(new).unwrap().1, ["/repo"]);
}

#[test]
fn a_session_opened_twice_is_one_chat() {
    let c = Canvas::with(&[("one", "1"), ("two", "2")]);
    let head = c.open();
    let before = c.all_rows();
    let again = c.open_as(Some("a title"), c.read(None).new);
    assert_eq!(again, Opened::Known(head));
    assert_eq!(c.all_rows(), before);
}

#[test]
fn eight_openings_at_once_make_one_chat() {
    let c = Canvas::with(&[("one", "1"), ("two", "2")]);
    let gate = std::sync::Barrier::new(8);
    let opened: Vec<Opened> = std::thread::scope(|scope| {
        let open = || {
            let read = c.read(None).new;
            gate.wait();
            c.open_as(None, read)
        };
        let all: Vec<_> = (0..8).map(|_| scope.spawn(open)).collect();
        all.into_iter().map(|one| one.join().unwrap()).collect()
    });
    let new: Vec<_> = (opened.iter())
        .filter_map(|opened| match opened {
            Opened::New(head) => Some(*head),
            _ => None,
        })
        .collect();
    let [head] = new[..] else {
        panic!("{opened:?}");
    };
    let known = opened.iter().filter(|o| **o == Opened::Known(head));
    assert_eq!(known.count(), 7);
    assert_eq!(c.store().list_visible_nodes(c.project).unwrap().len(), 4);
}

#[test]
fn a_session_known_only_from_hidden_rows_is_not_opened() {
    let opens = |c: &Canvas| {
        let before = c.all_rows();
        let opened = c.open_as(None, vec![person(1, "one"), reply(2, "1", &[])]);
        assert_eq!(c.all_rows(), before);
        opened
    };

    let deleted = Canvas::new();
    let first = deleted.own_turn(None, ("one", "1"), ID, None);
    let second = deleted.own_turn(Some(first), ("two", "2"), ID, None);
    let message = |reply| deleted.node(reply).parent_id.unwrap();
    deleted.store().soft_delete_node(message(second)).unwrap();
    assert_eq!(opens(&deleted), Opened::Known(message(first)));
    deleted.store().soft_delete_node(message(first)).unwrap();
    assert_eq!(opens(&deleted), Opened::Hidden);

    let cleared = Canvas::new();
    let reply = cleared.own_turn(None, ("one", "1"), ID, None);
    clear_window(&cleared.app, reply).unwrap();
    assert_eq!(opens(&cleared), Opened::Hidden);

    let replaced = Canvas::new();
    (replaced.store())
        .record_replaced_session(FIRST_ACCOUNT, ID, PROJECT, 1)
        .unwrap();
    assert_eq!(opens(&replaced), Opened::Hidden);

    let asked_nowhere = Canvas::new();
    let asked = (asked_nowhere.store())
        .insert_aside(asked_nowhere.project, None, None, "why?")
        .unwrap();
    (asked_nowhere.store())
        .set_aside_session(asked.id, ID)
        .unwrap();
    assert_eq!(opens(&asked_nowhere), Opened::Hidden);

    let aside = Canvas::new();
    let asked_at = aside.own_turn(None, ("one", "1"), "another", None);
    let asked = (aside.store())
        .insert_aside(aside.project, Some(asked_at), None, "why?")
        .unwrap();
    aside.store().set_aside_session(asked.id, ID).unwrap();
    let chat = aside.node(asked_at).parent_id.unwrap();
    assert_eq!(opens(&aside), Opened::Known(chat));
    aside.store().soft_delete_aside(asked.id).unwrap();
    assert_eq!(opens(&aside), Opened::Hidden);
    aside.store().restore_aside(asked.id).unwrap();
    clear_window(&aside.app, chat).unwrap();
    assert_eq!(opens(&aside), Opened::Hidden);
}

#[test]
fn a_session_of_a_branch_or_an_agent_is_in_the_window_that_shows_it() {
    let c = Canvas::new();
    let main = c.own_turn(None, ("one", "1"), "main", None);
    let head = c.node(main).parent_id.unwrap();
    let branch = NodeContent {
        branch_head: true,
        ..Default::default()
    };
    let auto = Starts::Branch(PermissionMode::Auto);
    let branch = (c.store())
        .insert_draft(None, c.project, Some(main), branch, auto)
        .unwrap();
    let answer = c.insert(Some(branch.id), Role::Assistant, Default::default());
    c.in_session(answer, ID, None);
    assert_eq!(c.open_as(None, vec![]), Opened::Known(branch.id));

    let agent = Agent::started(c.project, main, "call", 1);
    let content = NodeContent::default;
    let (_, _, reply) = (c.store())
        .insert_agent(&agent, content(), content())
        .unwrap();
    c.in_session(reply, "agent", None);
    let opened = |c: &Canvas| {
        (c.store())
            .open_session(
                c.project,
                FIRST_ACCOUNT,
                "agent",
                None,
                told(vec![], vec![]),
            )
            .unwrap()
    };
    assert_eq!(opened(&c), Opened::Known(head));
    c.store().soft_delete_node(head).unwrap();
    assert_eq!(opened(&c), Opened::Hidden);
}

#[test]
fn a_session_without_a_message_makes_no_chat() {
    let c = Canvas::new();
    let without_uuid = SessionMessage {
        uuid: None,
        ..person(1, "half written")
    };
    let before = c.all_rows();
    assert_eq!(c.open_as(Some("a title"), vec![]), Opened::Empty);
    assert_eq!(c.open_as(None, vec![without_uuid]), Opened::Empty);
    assert_eq!(c.all_rows(), before);
}

#[test]
fn every_message_has_one_reply_and_every_reply_a_message() {
    let c = Canvas::new();
    let mut stopped_there = reply(7, "half", &[]);
    if let SessionSaid::Reply(reply) = &mut stopped_there.said {
        reply.content.end = Some(EndReason::Cancelled);
        reply.content.error = Some("cancelled".into());
    }
    let messages = vec![
        reply(1, "by itself", &[]),
        person(2, "one"),
        person(3, "two"),
        reply(4, "2", &[]),
        reply(5, "by itself again", &[]),
        person(6, "three"),
        stopped_there,
        person(8, "four"),
    ];
    let Opened::New(head) = c.open_as(None, messages) else {
        panic!("new");
    };
    let line = [
        "(Claude went on by itself)",
        "by itself",
        "> one",
        " [stopped]",
        "> two",
        "2",
        "(Claude went on by itself)",
        "by itself again",
        "> three",
        "half [stopped]",
        "> four",
        " [stopped]",
    ];
    assert_eq!(c.line(head), line);
    let nodes = c.store().window_line(head).unwrap();
    let times: Vec<i64> = nodes.iter().map(|n| n.created_at).collect();
    assert_eq!(times, [1, 1, 2, 2, 3, 4, 5, 5, 6, 7, 8, 8].map(time));
    let points = nodes.iter().map(|n| c.store().resume_point(n.id).unwrap());
    let rows = [0, 1, 0, 2, 0, 4, 0, 5, 0, 7, 0, 8];
    let expected = rows.map(|row| (row > 0).then(|| uuid(row)));
    assert_eq!(points.collect::<Vec<_>>(), expected);
    for reply in nodes.iter().filter(|n| n.role == Role::Assistant) {
        assert_eq!(reply.claude_session_id.as_deref(), Some(ID));
    }
    let without_an_answer = NodeContent {
        from_session_file: true,
        ..stopped()
    };
    for reply in [3, 11] {
        assert_eq!(nodes[reply].content, without_an_answer);
    }
    let woken = NodeContent {
        text: "Claude went on by itself".into(),
        woken: true,
        ..Default::default()
    };
    assert_eq!((&nodes[0].content, &nodes[6].content), (&woken, &woken));
}

#[test]
fn a_message_without_a_time_has_that_of_its_neighbour() {
    let c = Canvas::new();
    let timeless = |message| SessionMessage {
        at: None,
        ..message
    };
    let messages = vec![
        timeless(person(1, "one")),
        reply(2, "1", &[]),
        timeless(person(3, "two")),
        timeless(reply(4, "2", &[])),
    ];
    let Opened::New(head) = c.open_as(None, messages) else {
        panic!("new");
    };
    c.add(
        &c.end(c.tip(head)),
        told(vec![], vec![timeless(person(5, "three"))]),
    );
    let nodes = c.store().window_line(head).unwrap();
    assert!(nodes.len() == 6 && nodes.iter().all(|n| n.created_at == time(2)));
}

#[test]
fn what_the_terminal_said_hangs_below_our_own_turn_in_order_and_once() {
    let mut c = Canvas::with(&[("one", "1")]);
    let head = c.open();
    c.talk(OURS, &[("ours", "2")]);
    let ours = c.own_turn(Some(c.tip(head)), ("ours", "2"), ID, c.last_row.as_deref());
    assert_eq!(c.catch_up(head), NOTHING);

    c.talk(TERMINAL, &[("three", "3")]);
    c.asks(TERMINAL, "four");
    c.runs("call", &long("of the terminal"));
    let last = c.says(TERMINAL, "4");
    let mut c = c.started_again();
    let added = c.catch_up(head);
    let whole = ["> one", "1", "> ours", "2", "> three", "3", "> four", "4"];
    assert_eq!(c.line(head), whole);
    assert_eq!(c.store().window_line_ids(head).unwrap()[4..], added);
    assert_eq!(c.node(added[0]).parent_id, Some(ours));
    let times = added.iter().map(|id| c.node(*id).created_at);
    assert_eq!(times.collect::<Vec<_>>(), [5, 6, 7, 8].map(time));
    let output = c.store().output(added[3], "call").unwrap().unwrap();
    assert_eq!(output.text, long("of the terminal"));
    let end = SessionEnd {
        reply: added[3],
        session: ID.into(),
        read_after: Some(last),
    };
    assert_eq!(c.end(added[3]), end);

    let of_a_run =
        |row: &String| row.starts_with("event_runs ") || row.contains("\"events_floor\"");
    let (runs, before): (Vec<_>, Vec<_>) = c.all_rows().into_iter().partition(of_a_run);
    assert_eq!(c.catch_up(head), NOTHING);
    c = c.started_again();
    assert_eq!(c.catch_up(head), NOTHING);
    let (now, after): (Vec<_>, Vec<_>) = c.all_rows().into_iter().partition(of_a_run);
    assert_eq!(after, before);
    assert_eq!(now.len(), runs.len() + 1, "one more start");
}

#[test]
fn a_turn_of_ours_without_a_resume_point_does_not_come_in_again() {
    let mut c = Canvas::with(&[("one", "1")]);
    let head = c.open();
    let known = c.last_row.clone();
    c.talk(OURS, &[("ours", "half")]);
    let ours = c.own_turn(Some(c.tip(head)), ("ours", "half"), ID, None);
    assert_eq!(c.end(ours).read_after, known);
    assert_eq!(c.catch_up(head), NOTHING);
    c.talk(TERMINAL, &[("three", "3")]);
    assert_eq!(c.catch_up(head).len(), 2);
    let whole = ["> one", "1", "> ours", "half [stopped]", "> three", "3"];
    assert_eq!(c.line(head), whole);
    assert_eq!(c.catch_up(head), NOTHING);
}

#[test]
fn opening_takes_our_own_rows_too() {
    let mut c = Canvas::with(&[("one", "1")]);
    c.talk(OURS, &[("ours", "2")]);
    let head = c.open();
    assert_eq!(c.line(head), ["> one", "1", "> ours", "2"]);
}

#[test]
fn an_end_that_moved_is_not_written_to() {
    let went_on = |c: &Canvas, end: &SessionEnd, read: SessionMessages| {
        let before = c.all_rows();
        assert_eq!(c.store().add_to_session(end, read), Ok(Added::WentOn));
        assert_eq!(c.all_rows(), before);
    };
    let news = || told(vec![], vec![person(8, "new"), reply(9, "n", &[])]);
    let opened = |messages| {
        let c = Canvas::new();
        let Opened::New(head) = c.open_as(None, messages) else {
            panic!("new");
        };
        let end = c.end(c.tip(head));
        (c, end)
    };
    let answered = || opened(vec![person(1, "one"), reply(2, "1", &[])]);

    let (c, end) = answered();
    assert_eq!(c.add(&end, news()).len(), 2);
    went_on(&c, &end, news());

    let (c, end) = opened(vec![person(1, "one")]);
    let answer = || told(vec![], vec![reply(2, "1", &[])]);
    assert_eq!(c.add(&end, answer()), [end.reply]);
    went_on(&c, &end, answer());

    let (c, end) = answered();
    let mut grown = reply(2, "1 and more", &[]);
    grown.uuid = Some(uuid(3));
    let grown = || told(vec![grown.clone()], vec![]);
    assert_eq!(c.add(&end, grown()), [end.reply]);
    went_on(&c, &end, grown());

    let (c, end) = answered();
    c.own_turn(Some(end.reply), ("ours", "2"), ID, Some("ours"));
    went_on(&c, &end, news());

    let (c, end) = answered();
    clear_window(&c.app, end.reply).unwrap();
    went_on(&c, &end, news());
}

#[test]
fn a_reply_ends_its_session_only_where_the_window_goes_on() {
    let c = Canvas::new();
    let end = |reply| c.store().session_end(reply).unwrap();
    assert_eq!(end(1), None);
    let message = c.insert(None, Role::User, Default::default());
    assert_eq!(end(message.id), None);
    let unnamed = c.insert(Some(message.id), Role::Assistant, Default::default());
    assert_eq!(end(unnamed.id), None);
    let mut first = unnamed;
    first.status = NodeStatus::Streaming;
    let first = c.in_session(first, ID, None);
    assert_eq!(end(first), None, "it still runs");
    let done = |node: &mut Node| {
        node.status = NodeStatus::Done;
        Ok::<(), ()>(())
    };
    c.store().patch_node(first, done).unwrap();
    let ends = |reply, read_after: Option<&str>| {
        Some(SessionEnd {
            reply,
            session: ID.into(),
            read_after: read_after.map(str::to_owned),
        })
    };
    assert_eq!(end(first), ends(first, None));

    let other = c.own_turn(Some(first), ("two", "2"), "other", None);
    assert_eq!(end(first), None, "the window goes on in another session");
    let second = c.own_turn(Some(other), ("three", "3"), ID, Some("p"));
    assert_eq!(end(second), ends(second, Some("p")));
    let aside = (c.store())
        .insert_aside(c.project, None, None, "why?")
        .unwrap();
    c.store().set_aside_session(aside.id, ID).unwrap();
    assert_eq!(end(second), None, "a side question went on in it");
    c.store().set_aside_session(aside.id, "its own").unwrap();
    assert_eq!(end(second), ends(second, Some("p")));
    c.store().soft_delete_node(message.id).unwrap();
    assert_eq!(end(second), None, "deleted");
}

#[test]
fn a_session_is_read_after_the_last_known_row_of_its_own() {
    let c = Canvas::new();
    let old = c.own_turn(None, ("one", "1"), "old", Some("of the old"));
    let stopped = c.own_turn(Some(old), ("two", ""), "old", None);
    let read_after = |reply| c.end(reply).read_after;
    assert_eq!(read_after(stopped).as_deref(), Some("of the old"));

    let begun = c.own_turn(Some(stopped), ("three", ""), ID, None);
    let replayed = |node: &mut Node| {
        node.content.replayed = Some(Replayed::default());
        Ok::<(), ()>(())
    };
    c.store().patch_node(begun, replayed).unwrap();
    assert_eq!(read_after(begun), None);
    let next = c.own_turn(Some(begun), ("four", ""), ID, None);
    assert_eq!(read_after(next), None);
    c.store().set_resume_point(begun, "of its first").unwrap();
    assert_eq!(read_after(next).as_deref(), Some("of its first"));

    clear_window(&c.app, next).unwrap();
    let fresh = c.own_turn(Some(next), ("five", ""), "fresh", None);
    assert_eq!(read_after(fresh), None);
}

#[test]
fn a_late_answer_fills_the_empty_reply_and_then_grows_whole() {
    let mut c = Canvas::with(&[("one", "1")]);
    let asked = c.asks(TERMINAL, "two");
    let head = c.open();
    let empty = c.tip(head);
    assert_eq!(c.node(empty).status, NodeStatus::Error);
    assert_eq!(c.end(empty).read_after, Some(asked));
    assert_eq!(c.catch_up(head), NOTHING);

    let half = c.runs("call", &long("first"));
    assert_eq!(c.catch_up(head), [empty]);
    let late = c.node(empty);
    assert_eq!(late.content, stored(&c.read(None).new[3]));
    assert_eq!((late.status, late.created_at), (NodeStatus::Done, time(4)));
    assert_eq!(c.end(empty).read_after, Some(half));
    let output = |call| c.store().output(empty, call).unwrap().map(|o| o.text);
    assert_eq!(output("call").unwrap(), long("first"));

    let edited = |node: &mut Node| {
        node.content.hidden = true;
        node.content.display_text = Some("as the user wrote it".into());
        Ok::<(), ()>(())
    };
    c.store().patch_node(empty, edited).unwrap();
    c.runs("later", &long("second"));
    let last = c.says(TERMINAL, "2");
    c.talk(TERMINAL, &[("three", "3")]);
    let written = c.catch_up(head);
    assert_eq!((written.len(), written[0]), (3, empty));
    let whole = NodeContent {
        hidden: true,
        display_text: Some("as the user wrote it".into()),
        ..stored(&c.read(None).new[3])
    };
    let grown = c.node(empty);
    assert_eq!(grown.content, whole);
    assert_eq!(grown.claude_session_id.as_deref(), Some(ID));
    assert_eq!(
        (grown.status, grown.created_at),
        (NodeStatus::Done, time(4))
    );
    assert_eq!(c.store().resume_point(empty).unwrap(), Some(last));
    let output = |call| c.store().output(empty, call).unwrap().map(|o| o.text);
    assert_eq!(output("call").unwrap(), long("first"));
    assert_eq!(output("later").unwrap(), long("second"));
    assert_eq!(c.line(head), ["> one", "1", "> two", "2", "> three", "3"]);
    assert_eq!(c.catch_up(head), NOTHING);
}

#[test]
fn a_reply_that_says_unread_keeps_it_when_it_grows() {
    let mut c = Canvas::new();
    c.asks(TERMINAL, "one");
    c.runs("call", "first");
    let read = SessionMessages {
        something_missing: true,
        ..c.read(None)
    };
    let opened = (c.store()).open_session(c.project, FIRST_ACCOUNT, ID, None, read);
    let Opened::New(head) = opened.unwrap() else {
        panic!("new");
    };
    let reply = c.tip(head);
    c.says(TERMINAL, "1");
    assert_eq!(c.catch_up(head), [reply]);
    let grown = NodeContent {
        session_note: Some(SessionNote::Unread),
        ..stored(&c.read(None).new[1])
    };
    assert_eq!(c.node(reply).content, grown);
    assert_eq!(c.line(head), ["> one", "1"]);
}

#[test]
fn an_answer_that_was_stopped_fills_the_empty_reply_as_a_stopped_one() {
    let mut c = Canvas::new();
    c.asks(TERMINAL, "one");
    let head = c.open();
    c.says(TERMINAL, "half");
    c.asks(TERMINAL, "[Request interrupted by user]");
    c.catch_up(head);
    assert_eq!(c.line(head), ["> one", "half [stopped]"]);
    assert_eq!(c.node(c.tip(head)).content.end, Some(EndReason::Cancelled));
}

#[test]
fn an_answer_to_another_message_does_not_fill_the_empty_reply() {
    let mut c = Canvas::new();
    c.asks(TERMINAL, "one");
    let head = c.open();
    c.talk(TERMINAL, &[("two", "2")]);
    c.catch_up(head);
    assert_eq!(c.line(head), ["> one", " [stopped]", "> two", "2"]);

    let mut c = Canvas::new();
    c.asks(TERMINAL, "one");
    let head = c.open();
    c.says(OURS, "by us");
    c.talk(TERMINAL, &[("two", "2")]);
    c.catch_up(head);
    assert_eq!(c.line(head), ["> one", " [stopped]", "> two", "2"]);

    let mut c = Canvas::new();
    c.asks(TERMINAL, "one");
    let head = c.open();
    c.asks(OURS, "not stored here");
    c.says(TERMINAL, "its answer");
    c.catch_up(head);
    let woken = "(Claude went on by itself)";
    assert_eq!(c.line(head), ["> one", " [stopped]", woken, "its answer"]);
}

#[test]
fn a_reply_of_ours_that_was_stopped_empty_stays() {
    let c = Canvas::new();
    let ours = c.own_turn(None, ("ours", ""), ID, None);
    let as_a_stand_in = |node: &mut Node| {
        node.content = stopped();
        Ok::<(), ()>(())
    };
    c.store().patch_node(ours, as_a_stand_in).unwrap();
    let before = c.node(ours);
    let added = c.add(&c.end(ours), told(vec![], vec![reply(5, "late", &[])]));
    assert_eq!(c.node(ours), before);
    assert_eq!(
        (added.len(), c.node(added[1]).content.text),
        (2, "late".into())
    );
}

#[test]
fn only_the_reply_that_grew_is_changed() {
    let c = Canvas::new();
    let same_time = |message| SessionMessage {
        at: Some(time(2)),
        ..message
    };
    let messages = vec![
        person(1, "one"),
        reply(2, "text", &["a", "b"]),
        person(3, "two"),
        reply(4, "twin", &[]),
        person(5, "three"),
        SessionMessage {
            at: Some(time(4)),
            ..reply(6, "twi", &[])
        },
        person(7, "four"),
        reply(8, "4", &[]),
    ];
    let Opened::New(head) = c.open_as(None, messages) else {
        panic!("new");
    };
    let ours = c.own_turn(Some(c.tip(head)), ("ours", ""), ID, None);
    let at = "UPDATE nodes SET created_at = ?1 WHERE id = ?2";
    c.store().db().execute(at, [time(2), ours]).unwrap();
    let end = c.end(ours);
    let grows = |message: SessionMessage| {
        let before = c.all_rows();
        let written = c.add(&end, told(vec![message], vec![]));
        assert_eq!(written.is_empty(), c.all_rows() == before);
        written
    };

    let by_ours = SessionMessage {
        entrypoint: Some(OURS.into()),
        ..same_time(reply(9, "text more", &["a", "b"]))
    };
    let without_uuid = SessionMessage {
        uuid: None,
        ..same_time(reply(9, "text more", &["a", "b"]))
    };
    let without_time = SessionMessage {
        at: None,
        ..reply(9, "text more", &["a", "b"])
    };
    for (unclear, message) in [
        ("another text", same_time(reply(9, "tex", &["a", "b"]))),
        ("other calls", same_time(reply(9, "text more", &["a", "c"]))),
        ("fewer calls", same_time(reply(9, "text more", &["a"]))),
        ("another time", reply(9, "text more", &["a", "b"])),
        (
            "begins both",
            SessionMessage {
                at: Some(time(4)),
                ..reply(9, "twins", &[])
            },
        ),
        ("a message", same_time(person(9, "text more"))),
        ("ours", by_ours),
        ("no uuid", without_uuid),
        ("no time", without_time),
    ] {
        assert_eq!(grows(message), NOTHING, "{unclear}");
    }

    let grown = same_time(reply(9, "text more", &["a", "b", "c"]));
    let first = c.store().window_line_ids(head).unwrap()[1];
    assert_eq!(grows(grown.clone()), [first]);
    assert_eq!(c.node(first).content, stored(&grown));
    assert_eq!(c.store().resume_point(first).unwrap(), Some(uuid(9)));
    assert_eq!(grows(grown), NOTHING, "told a second time");
    assert_eq!(c.store().resume_point(ours).unwrap(), None);
}

#[test]
fn a_message_without_a_uuid_waits_until_one_with_a_uuid_comes_after_it() {
    let c = Canvas::with(&[("one", "1")]);
    let head = c.open();
    c.write(json!({
        "type": "user", "parentUuid": c.last_row, "sessionId": ID, "entrypoint": TERMINAL,
        "message": {"role": "user", "content": "two"},
    }));
    assert_eq!(c.read(None).new.len(), 3);
    assert_eq!(c.catch_up(head), NOTHING);
    let other = Canvas::new();
    let opened = other.open_as(None, c.read(None).new);
    let Opened::New(opened) = opened else {
        panic!("{opened:?}");
    };
    assert_eq!(other.line(opened), ["> one", "1"]);

    let without_uuid = |message| SessionMessage {
        uuid: None,
        ..message
    };
    let by_ours = SessionMessage {
        entrypoint: Some(OURS.into()),
        ..person(5, "ours")
    };
    let waits = told(vec![], vec![without_uuid(person(4, "two")), by_ours]);
    assert_eq!(c.add(&c.end(c.tip(head)), waits), NOTHING);
    let comes = vec![without_uuid(person(4, "two")), reply(6, "2", &[])];
    assert_eq!(c.add(&c.end(c.tip(head)), told(vec![], comes)).len(), 2);
    assert_eq!(c.line(head), ["> one", "1", "> two", "2"]);
}

#[test]
fn a_branch_at_the_old_end_stays_where_it_was_made() {
    let mut c = Canvas::with(&[("one", "1")]);
    let head = c.open();
    let old = c.tip(head);
    let auto = Starts::Branch(PermissionMode::Auto);
    let content = NodeContent {
        text: "branch".into(),
        branch_head: true,
        ..Default::default()
    };
    let branch = (c.store())
        .insert_draft(None, c.project, Some(old), content, auto)
        .unwrap();
    let answer = c.insert(Some(branch.id), Role::Assistant, Default::default());
    let answer = c.in_session(answer, "a copy", Some("copied"));
    let before = [c.node(branch.id), c.node(answer)];
    c.talk(TERMINAL, &[("two", "2")]);
    let added = c.catch_up(head);
    assert_eq!(c.node(added[0]).parent_id, Some(old));
    assert_eq!(c.line(head), ["> one", "1", "> two", "2"]);
    assert_eq!([c.node(branch.id), c.node(answer)], before);
    let its_line = c.store().window_line_ids(branch.id).unwrap();
    assert_eq!(its_line, [branch.id, answer]);
}

#[test]
fn after_a_clear_what_is_added_belongs_to_the_new_session() {
    let mut c = Canvas::with(&[("one", "1")]);
    let old = c.own_turn(None, ("before", "0"), "cleared", Some("cleared"));
    let head = c.node(old).parent_id.unwrap();
    clear_window(&c.app, old).unwrap();
    assert_eq!(c.store().session_end(old).unwrap(), None);
    let ours = c.own_turn(Some(old), ("one", "1"), ID, c.last_row.as_deref());
    c.talk(TERMINAL, &[("two", "2")]);
    c.asks(TERMINAL, "three");
    let added = c.catch_up(head);
    assert_eq!(added.len(), 4);
    assert_eq!(c.node(added[0]).parent_id, Some(ours));
    for id in &added {
        assert_eq!(c.node(*id).content.session_epoch, 1);
    }
    c.says(TERMINAL, "3");
    assert_eq!(c.catch_up(head), [added[3]]);
    assert_eq!(c.node(added[3]).content.session_epoch, 1);
    let line = ["> before", "0", "> one", "1", "> two", "2", "> three", "3"];
    assert_eq!(c.line(head), line);
    assert_eq!(c.open_as(None, vec![]), Opened::Known(head));
}

#[test]
fn the_title_of_a_session_stays_and_without_one_the_first_message_names_the_chat() {
    for (title, named) in [
        (Some("Named there"), ("Named there", Author::Owner)),
        (None, ("Fix the parser", Author::Agent)),
    ] {
        let c = Canvas::with(&[("fix the parser. Then rest", "1")]);
        let Opened::New(head) = c.open_as(title, c.read(None).new) else {
            panic!("new");
        };
        let opened = c.node(head).content;
        assert_eq!(opened.title.as_deref(), title);
        assert_eq!(opened.title_by, title.map(|_| Author::Owner));
        on_turn_completed(&c.app, head);
        let content = c.node(head).content;
        assert_eq!(
            (content.title.as_deref().unwrap(), content.title_by.unwrap()),
            named
        );
    }
}

#[test]
fn an_error_in_the_middle_leaves_nothing_behind() {
    let mut c = Canvas::new();
    let source = json!({"type": "base64", "media_type": "image/png", "data": PICTURE});
    let picture = json!([{"type": "image", "source": source}]);
    c.asks(TERMINAL, picture.clone());
    let head = c.open();
    c.runs("first", &long("first"));
    c.asks(TERMINAL, picture);
    c.runs("second", &long("second"));
    c.refuse_outputs();
    let before = c.all_rows();
    let end = c.end(c.tip(head));
    let read = c.read(end.read_after.as_deref());
    assert!(c.store().add_to_session(&end, read).is_err());
    assert_eq!(c.all_rows(), before);
    let other = "22222222-2222-4222-8222-222222222222";
    let read = c.read(None);
    let opened = (c.store()).open_session(c.project, FIRST_ACCOUNT, other, None, read);
    assert!(opened.is_err());
    assert_eq!(c.all_rows(), before);
}

#[test]
fn a_whole_output_with_an_edit_keeps_its_files() {
    let c = Canvas::new();
    let files = json!([{"path": "/p/a", "hunks": [
        {"old_start": 1, "new_start": 1, "lines": ["+a"]}
    ]}]);
    let whole = ToolOutput {
        text: "whole".into(),
        files: serde_json::from_value(files).unwrap(),
    };
    let mut answer = reply(2, "1", &["edit"]);
    if let SessionSaid::Reply(reply) = &mut answer.said {
        reply.whole_outputs.insert("edit".into(), whole.clone());
    }
    let opened = c.open_as(None, vec![person(1, "one"), answer]);
    let Opened::New(head) = opened else {
        panic!("{opened:?}");
    };
    assert_eq!(c.store().output(c.tip(head), "edit").unwrap(), Some(whole));
}

#[test]
fn nothing_of_an_opened_session_is_left_when_its_chat_is_erased() {
    let mut c = Canvas::new();
    let source = json!({"type": "base64", "media_type": "image/png", "data": PICTURE});
    let picture = json!({"type": "image", "source": source});
    c.asks(
        TERMINAL,
        json!([{"type": "text", "text": "zanzibar"}, picture]),
    );
    c.runs("call", &long("zanzibar"));
    c.says(TERMINAL, "zanzibar");
    c.asks(TERMINAL, "zanzibar");
    let Opened::New(head) = c.open_as(Some("zanzibar"), c.read(None).new) else {
        panic!("new");
    };
    let words = [ID, PICTURE, "zanzibar"];
    let left = || {
        let rows = c.all_rows();
        words.map(|word| rows.iter().filter(|row| row.contains(word)).count())
    };
    assert_eq!(left(), [2, 1, 4], "{:#?}", c.all_rows());
    c.store().wipe(head, 1).unwrap().unwrap();
    assert!(c.store().erase_chat(head).unwrap().is_some());
    assert_eq!(left(), [0, 0, 0], "{:#?}", c.all_rows());
}
