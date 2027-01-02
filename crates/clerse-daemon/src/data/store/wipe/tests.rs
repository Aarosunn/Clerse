use super::super::{
    AccountRow, Along, FirstRepos, NewMessage, NewSchedule, Starts, attempts, clear, nodes, path,
    views,
};
use super::*;
use clerse_protocol::{
    Agent, CanvasChat, CanvasLayout, Driver, ItemState, Node, PermissionMode, PlanTask, ProjectId,
    Shell, ShellName, ToolCall, TurnOptions, View, ViewKind, ViewPlace, ViewState, When, Writer,
    WrittenBy,
};
use proptest::prelude::*;
use rusqlite::types::Value as Sql;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

mod due;

const AT: i64 = 1_000;

fn from_json<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

#[derive(Debug, Clone, PartialEq)]
enum Cell {
    Json(Value),
    Plain(Sql),
    IsSet(bool),
}

type Rows = Vec<BTreeMap<String, Cell>>;
type Tables = BTreeMap<String, Rows>;

#[derive(Clone, Copy, PartialEq)]
enum Times {
    Exact,
    OnlyWhetherSet,
}

fn all_tables(s: &Store, times: Times) -> Tables {
    let db = s.db();
    let names = "SELECT name FROM sqlite_schema
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%'";
    let mut names = db.prepare(names).unwrap();
    let names = names.query_map([], |r| r.get::<_, String>(0)).unwrap();
    let mut tables = Tables::new();
    for table in names.map(Result::unwrap) {
        let mut stmt = db
            .prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2"))
            .unwrap();
        let columns: Vec<String> = stmt.column_names().map(Into::into).collect();
        let rows = stmt.query_map([], |r| {
            let cell = |(i, column): (usize, &String)| {
                let is_time = column.ends_with("_at") || column == "deleted_seq";
                let cell = match r.get(i)? {
                    Sql::Text(text) if column.ends_with("_json") => {
                        Cell::Json(serde_json::from_str(&text).unwrap())
                    }
                    value if is_time && times == Times::OnlyWhetherSet => {
                        Cell::IsSet(value != Sql::Null)
                    }
                    value => Cell::Plain(value),
                };
                Ok((column.clone(), cell))
            };
            columns.iter().enumerate().map(cell).collect()
        });
        tables.insert(table, rows.unwrap().map(Result::unwrap).collect());
    }
    tables
}

fn assert_same(now: &Tables, before: &Tables, what: &str) {
    let mut differs = vec![];
    for (table, was) in before {
        let is = &now[table];
        differs
            .extend((was.iter().filter(|r| !is.contains(r))).map(|r| format!("- {table} {r:?}")));
        differs
            .extend((is.iter().filter(|r| !was.contains(r))).map(|r| format!("+ {table} {r:?}")));
    }
    assert!(differs.is_empty(), "{what}:\n{}", differs.join("\n"));
    assert!(now == before, "{what}: a row is there twice");
}

fn node(s: &Store, id: NodeId) -> Node {
    s.get_node(id).unwrap().unwrap()
}

fn add(s: &Store, p: ProjectId, parent: Option<NodeId>, role: Role, content: Value) -> NodeId {
    let added = s.insert_node(p, parent, role, NodeStatus::Done, from_json(content));
    added.unwrap().id
}

fn reply(s: &Store, message: NodeId, text: &str) -> NodeId {
    let p = node(s, message).project_id;
    add(s, p, Some(message), Role::Assistant, json!({"text": text}))
}

fn mark(s: &Store, head: NodeId, mode: &str) {
    (s.set_setting(&format!("window:{head}"), "permission_mode", &json!(mode))).unwrap();
}

fn setting(s: &Store, head: NodeId, key: &str) -> Option<Value> {
    s.get_setting(&format!("window:{head}"), key).unwrap()
}

fn task(subject: &str) -> PlanTask {
    from_json(json!({"id": "1", "subject": subject, "status": "pending"}))
}

fn plan(s: &Store, reply: NodeId, subject: &str) {
    s.update_plan(reply, |tasks, _| {
        *tasks = vec![task(subject)];
        true
    })
    .unwrap();
}

fn card(s: &Store, owner: NodeId, linked: Option<NodeId>, item: Value) -> ViewId {
    let p = node(s, owner).project_id;
    let made = s.insert_view(p, Some(owner), linked, ViewState::Open, from_json(item));
    made.unwrap().id
}

fn view(s: &Store, id: ViewId) -> View {
    s.get_view(id).unwrap().unwrap()
}

fn steps(s: &Store, id: ViewId) -> Vec<PlanTask> {
    let card = view(s, id);
    let follows = card.node_id.filter(|_| card.item.node_id.is_none());
    let Some(owner) = follows else {
        return card.plan;
    };
    let newest = s.newest_reply_in_chat(owner).unwrap();
    s.plan_at(newest)
        .unwrap()
        .map_or(vec![], |(tasks, _)| tasks)
}

fn starts_agent_and_shell(s: &Store, reply: NodeId) {
    let p = node(s, reply).project_id;
    let agent = Agent::started(p, reply, "helps", 1);
    s.save_agent(&agent, Some("native")).unwrap();
    let shell = json!({
        "id": 0, "project_id": p, "chat_id": 0, "parent_node_id": reply, "tool_call_id": "sh",
        "command": "sleep 9", "title": "waits", "status": "running", "started_at": 1,
    });
    s.insert_shell(&from_json::<Shell>(shell), "native")
        .unwrap();
}

fn started_in(s: &Store, reply: NodeId) -> [NodeId; 2] {
    ["agents", "shells"].map(|table| {
        let sql = format!("SELECT chat_id FROM {table} WHERE parent_node_id = ?1");
        s.db().query_row(&sql, [reply], |r| r.get(0)).unwrap()
    })
}

struct World {
    _dir: tempfile::TempDir,
    db: PathBuf,
    s: Store,
    p: ProjectId,
    codex: i64,
    chat: NodeId,
    again: NodeId,
    first_reply: NodeId,
    asks_on: NodeId,
    last_reply: NodeId,
    branch: NodeId,
    branch_reply: NodeId,
    inner: NodeId,
    docked: NodeId,
    at_first: NodeId,
    earlier: NodeId,
    second: NodeId,
    second_reply: NodeId,
    output: ViewId,
    note: ViewId,
    progress: ViewId,
    figure: ViewId,
    of_branch: ViewId,
    of_second: ViewId,
    of_branches: [ViewId; 3],
    deleted: ViewId,
    waiting: i64,
    prompt: i64,
}

impl World {
    fn window(&self) -> [NodeId; 6] {
        let first = self.s.attempts(self.chat).unwrap()[0];
        assert_eq!(first, self.chat);
        [
            self.chat,
            self.chat + 1,
            self.again,
            self.first_reply,
            self.asks_on,
            self.last_reply,
        ]
    }

    fn branches(&self) -> [NodeId; 3] {
        [self.branch, self.docked, self.at_first]
    }

    fn reopen(self) -> World {
        let World { s, db, .. } = self;
        drop(s);
        let s = Store::open(&db).unwrap();
        World { s, db, ..self }
    }

    fn layout(&self, chat: NodeId, branch: NodeId) -> Value {
        let leaf = |tile: Value| json!({"leaf": tile});
        let split =
            |a: Value, b: Value| json!({"split": {"dir": "row", "share": 0.5, "a": a, "b": b}});
        let of = |id: NodeId| {
            let (a, b) = (leaf(json!({"agents": id})), leaf(json!({"shells": id})));
            split(leaf(json!({"branch": id})), split(a, b))
        };
        let section = |root: NodeId, tree: Value| {
            json!({
                "root": root, "x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0, "chat_w": 5.0,
                "col": split(leaf(json!("chat")), of(chat)),
                "tree": tree,
                "widths": [
                    {"tile": {"agents": chat}, "w": 7.0}, {"tile": {"branch": branch}, "w": 8.0},
                    {"tile": {"shells": chat}, "w": 9.0}, {"tile": {"views": self.chat}, "w": 9.0},
                ],
                "away": [
                    {"tile": {"shells": chat}, "beside": [{"agents": chat}, {"branch": branch}],
                     "side": "left", "share": 0.25},
                    {"tile": {"branch": branch}, "beside": [], "side": "top", "share": 0.75},
                ],
                "windows": [{"id": self.chat, "number": 1, "cards": [self.note, self.output],
                             "tree": {"leaf": self.note}}],
                "stacks": [{"tabs": [self.chat], "shown": self.chat}],
            })
        };
        let layout = json!({
            "camera": {"x": 10.0, "y": 20.0, "zoom": 0.5},
            "selected": chat,
            "sections": [section(chat, of(branch)), section(self.second, of(self.docked))],
        });
        json!(from_json::<CanvasLayout>(layout))
    }

    fn stored_layout(&self) -> Value {
        let scope = format!("project:{}", self.p);
        self.s
            .get_setting(&scope, "canvas_layout")
            .unwrap()
            .unwrap()
    }

    fn wipe(&self, id: NodeId) -> Wipe {
        self.s.wipe(id, AT).unwrap().expect("a chat to wipe").wipe
    }

    fn undo(&self, wipe: &Wipe) -> Result<NodeId, Used> {
        let undone = self.s.unwipe(wipe.id).unwrap();
        let undone = undone.expect("a wipe that waits");
        undone.map(|moved| moved.wipe.chat)
    }

    fn cards(&self, wipe: &Wipe) -> Vec<ViewId> {
        let db = self.s.db();
        let of = "SELECT view_id FROM wipe_cards WHERE wipe_id = ?1 ORDER BY view_id";
        let mut of = db.prepare(of).unwrap();
        let cards = of.query_map([wipe.id], |r| r.get(0)).unwrap();
        cards.collect::<DbResult<_>>().unwrap()
    }

    fn visible(&self) -> BTreeSet<NodeId> {
        let nodes = self.s.list_visible_nodes(self.p).unwrap();
        nodes.iter().map(|n| n.id).collect()
    }

    fn rows(&self) -> Tables {
        all_tables(&self.s, Times::Exact)
    }
}

fn schedule(s: &Store, head: NodeId) {
    let new = NewSchedule {
        head,
        text: "later",
        when: &When::Once { at: AT },
        zone: None,
        next_at: AT,
    };
    s.add_schedule(&new).unwrap();
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("canvas.db");
    let s = Store::open(&db).unwrap();
    let p = s.add_project("/p", "p").unwrap().id;
    let codex = AccountRow {
        id: 0,
        driver: Driver::Codex,
        name: "b".into(),
        bin: None,
        config_dir: None,
    };
    let codex = s.add_account(&codex).unwrap();
    let new_chat = |text: &str, repos: &[&str]| {
        let repos = FirstRepos::These(repos.iter().map(|r| (*r).to_owned()).collect());
        let content = json!({"text": text, "title": text, "collection": "a folder"});
        let draft = s.insert_draft(None, p, None, from_json(content), Starts::Chat(repos));
        let mut sent = draft.unwrap();
        sent.status = NodeStatus::Done;
        s.save_node(&sent).unwrap();
        sent.id
    };
    let user = |parent: Option<NodeId>, content: Value| add(&s, p, parent, Role::User, content);

    let chat = new_chat("the chat", &["/r1", "/r2"]);
    reply(&s, chat, "to the first attempt");
    let again = user(None, json!({"text": "again", "resend_of": chat}));
    let call: ToolCall = from_json(json!({
        "id": "t1", "name": "Bash", "kind": "command", "is_error": false,
        "input": {"command": "ls"}, "result": "a b",
    }));
    let first_reply = {
        let content = json!({"text": "first reply", "tools": [call]});
        add(&s, p, Some(again), Role::Assistant, content)
    };
    let mut with_session = node(&s, first_reply);
    with_session.claude_session_id = Some("s1".into());
    s.save_node(&with_session).unwrap();
    s.set_resume_point(first_reply, "point").unwrap();
    plan(&s, first_reply, "a step");
    let asks_on = user(Some(first_reply), json!({"text": "goes on"}));

    let of_the_message = json!({"text": "b", "branch_head": true, "branch_of": asks_on});
    let branch = user(Some(first_reply), of_the_message);
    let branch_reply = reply(&s, branch, "in the branch");
    let inner = user(
        Some(branch_reply),
        json!({"text": "inner", "branch_head": true}),
    );
    reply(&s, inner, "in the inner branch");
    let content = json!({"text": "", "branch_head": true, "docked": true});
    let auto = Starts::Branch(PermissionMode::Auto);
    let docked = s.insert_draft(None, p, Some(first_reply), from_json(content), auto);
    let docked = docked.unwrap().id;
    let at_first = json!({"text": "at the first", "branch_head": true, "branch_of": chat});
    let at_first = user(None, at_first);
    reply(&s, at_first, "in the branch at the first");
    let earlier = json!({"text": "cut", "branch_head": true, "detached_from": chat});
    let earlier = user(None, earlier);
    for head in [branch, inner, at_first, earlier] {
        mark(&s, head, "auto");
    }
    starts_agent_and_shell(&s, branch_reply);
    starts_agent_and_shell(&s, first_reply);

    let second = new_chat("the second chat", &["/r3"]);
    let second_reply = reply(&s, second, "in the second");
    let last_reply = reply(&s, asks_on, "the newest reply");
    let mut last = node(&s, last_reply);
    last.account_id = codex;
    s.save_node(&last).unwrap();

    let output =
        json!({"kind": "output", "title": "o", "node_id": first_reply, "tool_use_id": "t1"});
    let figure = json!({"kind": "figure", "title": "f", "node_id": first_reply, "text": "now",
                        "versions": ["older", "oldest"]});
    let note = |text: &str| json!({"kind": "note", "title": "n", "text": text});
    let output = card(&s, first_reply, Some(chat), output);
    let progress = json!({"kind": "progress", "title": "progress"});
    let progress = card(&s, asks_on, None, progress);
    let figure = card(&s, first_reply, Some(second), figure);
    let of_second = card(&s, second_reply, Some(chat), note("the second chat's"));
    let deleted = card(&s, last_reply, Some(chat), note("deleted"));
    s.soft_delete_view(deleted).unwrap();
    let of_branch = card(&s, branch_reply, Some(branch), note("the branch's"));
    let note = card(&s, last_reply, Some(last_reply), note("mine"));

    let of_branches = [branch, docked, at_first].map(|head| {
        let progress = json!({"kind": "progress", "title": "progress"});
        card(&s, head, None, progress)
    });

    let (owner, options) = (Writer::Owner, TurnOptions::default());
    let message = |head, writer, chat, reply| NewMessage {
        head,
        by: WrittenBy {
            writer,
            chat,
            reply,
        },
        about: None,
        text: "waits",
        goes_along: false,
        options: &options,
        attach: &[],
        schedule: None,
    };
    let waiting = s.add_message(&message(chat, owner, None, None)).unwrap();
    schedule(&s, chat);
    let from_chat = message(second, Writer::Chat, Some(chat), Some(last_reply));
    s.add_message(&from_chat).unwrap();
    s.set_inbox_receives(chat, false).unwrap();
    let prompt = s.add_saved_prompt(chat, "a prompt", &[]).unwrap().0;
    let aside = s.insert_aside(p, Some(last_reply), Some(last_reply), "why?");
    s.set_aside_branch(aside.unwrap().id, branch).unwrap();
    mark(&s, chat, "bypass");
    for scope in ["chat", "node"] {
        (s.set_setting(&format!("{scope}:{chat}"), "a_key", &json!("a value"))).unwrap();
    }
    for on_canvas in [chat, earlier, second] {
        s.use_on_canvas(on_canvas, p).unwrap();
    }
    s.pin_on_canvas(chat, true).unwrap();

    let w = World {
        _dir: dir,
        db,
        s,
        p,
        codex,
        chat,
        again,
        first_reply,
        asks_on,
        last_reply,
        branch,
        branch_reply,
        inner,
        docked,
        at_first,
        earlier,
        second,
        second_reply,
        output,
        note,
        progress,
        figure,
        of_branch,
        of_second,
        of_branches,
        deleted,
        waiting,
        prompt,
    };
    let scope = format!("project:{p}");
    (w.s.set_setting(&scope, "canvas_layout", &w.layout(chat, branch))).unwrap();
    w
}

fn detached(s: &Store, id: NodeId) -> (Option<NodeId>, Option<NodeId>, bool, bool) {
    let content = node(s, id).content;
    let made_from = "SELECT made_from FROM nodes WHERE id = ?1";
    let made_from = s.db().query_row(made_from, [id], |r| r.get(0)).unwrap();
    (
        content.detached_from,
        made_from,
        content.docked,
        content.off_canvas,
    )
}

#[test]
fn the_heir_has_the_whole_window() {
    let w = world();
    let s = &w.s;
    let (before, visible) = (w.rows(), w.visible());
    let on_canvas = s.canvas_chats(w.p).unwrap().chats;
    let was_there = on_canvas.iter().find(|c| c.chat_id == w.chat).unwrap();
    assert_eq!(s.canvas_chats(w.p).unwrap().chats.len(), 3);

    let wipe = w.wipe(w.last_reply);
    let heir = wipe.heir;
    let cards = [
        w.output,
        w.progress,
        w.figure,
        w.of_second,
        w.deleted,
        w.note,
        w.of_branches[2],
    ];
    let waits = Wipe {
        id: wipe.id,
        chat: w.chat,
        heir,
        leaves: Leaves::Heir,
        wiped_at: AT,
    };
    assert_eq!(w.cards(&wipe), cards);
    assert_eq!(wipe, waits);
    assert_eq!(s.wipes().unwrap(), [waits]);

    let new = node(s, heir);
    let content = NodeContent {
        collection: Some("a folder".into()),
        session_epoch: 1,
        ..Default::default()
    };
    assert_eq!((new.parent_id, new.status), (None, NodeStatus::Draft));
    assert_eq!((new.content, new.account_id), (content, w.codex));
    assert_eq!(s.window_epoch(heir).unwrap(), 1);
    assert_eq!(setting(s, heir, "permission_mode"), Some(json!("bypass")));
    assert!(!s.chat_inbox(heir).unwrap().receives);
    assert_eq!(s.repos(heir).unwrap().1, ["/r1", "/r2"]);
    assert_eq!(w.stored_layout(), w.layout(heir, w.branch));

    let mut now = visible;
    now.retain(|id| !w.window().contains(id));
    now.insert(heir);
    assert_eq!(w.visible(), now, "all branches are there, the chat is not");
    let chats = s.canvas_chats(w.p).unwrap().chats;
    let of_heir = chats.iter().find(|c| c.chat_id == heir).unwrap();
    assert!(of_heir.pinned && of_heir.used_at >= was_there.used_at);
    let there: BTreeSet<NodeId> = chats.iter().map(|c: &CanvasChat| c.chat_id).collect();
    let expected = [heir, w.earlier, w.second, w.branch, w.at_first];
    assert_eq!(there, expected.into());
    let rows = "SELECT count(*) FROM canvas_chats WHERE chat_id = ?1";
    let rows: i64 = s.db().query_row(rows, [w.chat], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0);

    let from = Some(w.first_reply);
    assert_eq!(detached(s, w.branch), (Some(heir), from, false, false));
    assert_eq!(detached(s, w.docked), (Some(heir), from, false, true));
    assert_eq!(detached(s, w.at_first), (Some(heir), None, false, false));
    assert_eq!(detached(s, w.earlier), (Some(heir), None, false, false));
    for branch in w.branches() {
        assert!(node(s, branch).is_chat());
        assert_eq!(s.repos(branch).unwrap().1, ["/r1", "/r2"]);
    }
    assert_eq!(node(s, w.inner).parent_id, Some(w.branch_reply));
    assert_eq!(started_in(s, w.branch_reply), [w.branch; 2]);
    assert_eq!(started_in(s, w.first_reply), [w.chat; 2]);

    let stands = |id| (view(s, id).node_id.unwrap(), view(s, id).linked_id);
    assert_eq!(stands(w.output), (heir, Some(heir)));
    assert_eq!(stands(w.note), (heir, Some(heir)));
    assert_eq!(stands(w.figure), (heir, Some(w.second)));
    assert_eq!(stands(w.of_second), (w.second_reply, Some(heir)));
    assert_eq!(stands(w.of_branch), (w.branch_reply, Some(w.branch)));
    assert_eq!(view(s, w.figure).item.versions, ["older", "oldest"]);
    assert_eq!(view(s, w.output).calls[0].id, "t1");
    assert_eq!(view(s, w.progress).item.node_id, Some(w.first_reply));
    assert_eq!(view(s, w.progress).plan, [task("a step")]);

    assert_eq!(s.windows_with_messages().unwrap(), [w.second]);
    assert_eq!(s.chat_inbox(w.chat).unwrap().waiting[0].id, w.waiting);
    assert_eq!(s.saved_prompts(w.chat).unwrap()[0].id, w.prompt);
    let ids_of = |id: &Cell| match id {
        Cell::Plain(Sql::Integer(id)) => *id,
        other => panic!("{other:?}"),
    };
    let untouched = |tables: &Tables| -> Rows {
        let stays = [w.second, w.second_reply].into_iter().chain(w.window());
        let stays: BTreeSet<NodeId> = stays.collect();
        let mut rows = tables["nodes"].clone();
        rows.retain(|row| stays.contains(&ids_of(&row["id"])));
        for row in &mut rows {
            row.retain(|column, _| !column.starts_with("deleted_"));
        }
        rows
    };
    assert_eq!(untouched(&w.rows()), untouched(&before));
}

#[test]
fn bypass_stays_with_its_cli() {
    let w = world();
    let heir = w.wipe(w.chat).heir;
    let cli = setting(&w.s, heir, "bypass_cli");
    assert_eq!(cli, Some(json!("claude")), "the first message's");

    let w = world();
    let picked = json!("codex");
    (w.s.set_setting(&format!("window:{}", w.chat), "bypass_cli", &picked)).unwrap();
    let heir = w.wipe(w.chat).heir;
    assert_eq!(setting(&w.s, heir, "bypass_cli"), Some(picked));

    let heir = w.wipe(w.branch).heir;
    let mode = ["permission_mode", "bypass_cli"].map(|key| setting(&w.s, heir, key));
    assert_eq!(mode, [Some(json!("auto")), None]);
}

fn heads(w: &World) -> [NodeId; 7] {
    [
        w.chat, w.branch, w.inner, w.docked, w.at_first, w.earlier, w.second,
    ]
}

#[test]
fn undo_brings_back_all_of_it_also_after_a_restart() {
    for which in 0..7 {
        for restart in [false, true] {
            let mut w = world();
            let head = heads(&w)[which];
            let before = w.rows();
            let wipe = w.wipe(head);
            assert!(w.s.is_hidden(head).unwrap());
            if restart {
                w = w.reopen();
                assert_eq!(w.s.wipes().unwrap(), std::slice::from_ref(&wipe));
            }
            assert_eq!(w.undo(&wipe), Ok(head));
            assert_same(&w.rows(), &before, &format!("window {which}, {restart}"));
            assert_eq!(w.s.wipes().unwrap(), []);
            assert_eq!(w.s.unwipe(wipe.id).unwrap(), None, "undone already");
        }
    }
}

fn clears(w: &World, head: NodeId) {
    let s = &w.s;
    let window: BTreeSet<NodeId> = s.window_nodes(head).unwrap().iter().map(|n| n.id).collect();
    let mut branches = s.made_at(&Vec::from_iter(window.clone())).unwrap();
    branches.retain(|id| !window.contains(id) && !s.is_hidden(*id).unwrap());
    let epoch = s.window_epoch(head).unwrap() + 1;
    s.clear_window(head, epoch, &[], &branches, AT).unwrap();
}

#[test]
fn a_chat_that_was_cleared_comes_back_in_two_parts() {
    let w = world();
    clears(&w, w.chat);
    let after = json!({"text": "after the clear", "session_epoch": 1});
    let after = add(&w.s, w.p, Some(w.last_reply), Role::User, after);
    let content = json!({"text": "in the new session", "session_epoch": 1});
    let last = add(&w.s, w.p, Some(after), Role::Assistant, content);
    let branch = json!({"branch_head": true, "session_epoch": 1});
    let branch = add(&w.s, w.p, Some(last), Role::User, branch);
    mark(&w.s, branch, "auto");
    let old = json!({"branch_head": true, "text": "above the divider"});
    let old = add(&w.s, w.p, Some(w.first_reply), Role::User, old);
    mark(&w.s, old, "auto");
    let before = w.rows();
    let wipe = w.wipe(w.chat);
    assert_eq!(w.s.window_epoch(wipe.heir).unwrap(), 2);
    for branch in [w.branch, branch, old] {
        assert_eq!(node(&w.s, branch).content.detached_from, Some(wipe.heir));
    }
    let w = w.reopen();
    assert_eq!(w.undo(&wipe), Ok(w.chat));
    assert_same(&w.rows(), &before, "a cleared chat");
}

fn same_as_after_the_undo(which: usize, what: &str, act: impl Fn(&World, NodeId)) {
    let [meanwhile, afterwards] = [true, false].map(|meanwhile| {
        let w = world();
        let head = heads(&w)[which];
        let wipe = w.wipe(head);
        let undo = || assert_eq!(w.undo(&wipe), Ok(head), "{what}");
        if meanwhile {
            act(&w, wipe.heir);
            undo();
        } else {
            undo();
            let before = w.rows();
            act(&w, head);
            assert!(w.rows() != before, "{what} changes nothing");
        }
        all_tables(&w.s, Times::OnlyWhetherSet)
    });
    assert_same(&meanwhile, &afterwards, what);
}

fn save_card(w: &World, id: ViewId, change: impl Fn(&mut View)) {
    let mut card = view(&w.s, id);
    change(&mut card);
    w.s.save_view(&mut card).unwrap();
}

fn patch(w: &World, id: NodeId, change: impl Fn(&mut NodeContent)) {
    let patched = w.s.patch_node(id, |n| {
        change(&mut n.content);
        Ok::<(), ()>(())
    });
    patched.unwrap().unwrap().unwrap();
}

#[test]
fn undo_keeps_what_changed_since() {
    let same = |what: &str, act: &dyn Fn(&World, NodeId)| {
        same_as_after_the_undo(0, what, |w, head| act(w, head));
    };
    same("a message in a branch", &|w, _| {
        let asks = json!({"text": "since then"});
        let asks = add(&w.s, w.p, Some(w.branch_reply), Role::User, asks);
        let says = reply(&w.s, asks, "and its reply");
        starts_agent_and_shell(&w.s, says);
        plan(&w.s, says, "a new step");
        card(&w.s, says, None, json!({"kind": "note", "title": "new"}));
    });
    same("a branch's first message is sent again", &|w, _| {
        for branch in [w.branch, w.at_first] {
            let parent = node(&w.s, branch).parent_id;
            let again = json!({"text": "again", "resend_of": branch});
            let again = add(&w.s, w.p, parent, Role::User, again);
            reply(&w.s, again, "to the second attempt");
        }
    });
    same("a card is moved and written in", &|w, _| {
        let place = ViewPlace {
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 4.0,
        };
        save_card(w, w.note, |card| {
            card.place = Some(place);
            card.item.text = Some("more".into());
        });
        save_card(w, w.figure, |card| {
            card.item.versions.insert(0, "new".into());
        });
        save_card(w, w.progress, |card| {
            card.item.text = Some("- [ ] mine".into());
        });
    });
    same("cards are deleted, and one comes back", &|w, _| {
        for card in [w.output, w.progress, w.of_second] {
            assert!(w.s.soft_delete_view(card).unwrap());
        }
        assert!(w.s.restore_view(w.deleted).unwrap());
    });
    same(
        "cards are linked elsewhere, loosed and linked",
        &|w, head| {
            save_card(w, w.output, |card| card.linked_id = Some(w.second));
            save_card(w, w.of_second, |card| card.linked_id = None);
            save_card(w, w.of_branch, |card| card.linked_id = Some(head));
            save_card(w, w.figure, |card| card.linked_id = Some(head));
        },
    );
    same("a Progress card shows another plan", &|w, _| {
        save_card(w, w.progress, |card| {
            card.item.node_id = Some(w.branch_reply);
        });
    });
    same(
        "the window is closed, archived, filed and unpinned",
        &|w, head| {
            patch(w, head, |c| {
                c.off_canvas = true;
                c.state = ItemState::Archived;
                c.collection = None;
            });
            w.s.pin_on_canvas(head, false).unwrap();
            w.s.set_inbox_receives(head, true).unwrap();
            w.s.add_repo(head, "/r4").unwrap();
            w.s.remove_repo(head, "/r1").unwrap();
        },
    );
    same("the canvas is arranged anew", &|w, head| {
        let layout = w.layout(w.second, head);
        let scope = format!("project:{}", w.p);
        w.s.set_setting(&scope, "canvas_layout", &layout).unwrap();
    });
    same("the unsent branch is opened and sent", &|w, _| {
        patch(w, w.docked, |c| (c.docked, c.off_canvas) = (false, false));
        let sent = |n: &mut Node| n.status = NodeStatus::Done;
        let (answer, along) = (NodeContent::default(), Along::default());
        let sent = w.s.send_draft(w.docked, sent, answer, along);
        sent.unwrap().unwrap();
    });
}

#[test]
fn a_branch_closed_or_given_repos_meanwhile_is_one_of_its_chat_again() {
    let w = world();
    let before = all_tables(&w.s, Times::OnlyWhetherSet);
    let wipe = w.wipe(w.chat);
    patch(&w, w.branch, |c| c.off_canvas = true);
    w.s.add_repo(w.branch, "/r4").unwrap();
    assert_eq!(w.undo(&wipe), Ok(w.chat));
    let now = all_tables(&w.s, Times::OnlyWhetherSet);
    assert_same(&now, &before, "nobody could open a closed branch");
}

#[test]
fn a_branch_with_unusual_marks_gets_them_back() {
    let w = world();
    let marks = "UPDATE nodes SET made_from = ?2, content_json = json_set(content_json,
                     '$.detached_from', ?3, '$.off_canvas', json('true')) WHERE id = ?1";
    let odd = [w.branch, w.second_reply, w.second];
    assert_eq!(w.s.db().execute(marks, odd).unwrap(), 1);
    w.s.use_on_canvas(w.branch, w.p).unwrap();
    let before = all_tables(&w.s, Times::OnlyWhetherSet);
    let wipe = w.wipe(w.chat);
    assert_eq!(w.undo(&wipe), Ok(w.chat));
    let now = all_tables(&w.s, Times::OnlyWhetherSet);
    assert_same(&now, &before, "marks no branch has today");
}

#[test]
fn a_parent_cleared_in_between() {
    for (which, what) in [(1, "a branch"), (3, "a docked one"), (4, "at the first")] {
        same_as_after_the_undo(which, what, |w, _| clears(w, w.chat));
    }
    let w = world();
    let wipe = w.wipe(w.branch);
    clears(&w, w.chat);
    assert_eq!(w.undo(&wipe), Ok(w.branch));
    assert!(node(&w.s, w.branch).is_chat());
    assert_eq!(started_in(&w.s, w.branch_reply), [w.branch; 2]);
    let sent_on = w.s.repos(w.branch).unwrap();
    assert_eq!(
        sent_on,
        (w.branch, vec!["/r1".to_owned(), "/r2".to_owned()])
    );
}

#[test]
fn a_wiped_branch_leaves_its_parents_line_whole() {
    let w = world();
    let s = &w.s;
    let fork = add(s, w.p, Some(w.first_reply), Role::User, json!({}));
    reply(s, fork, "in a window nobody marked");
    assert_eq!(setting(s, fork, "permission_mode"), None);
    for head in [w.branch, w.docked, fork] {
        let line = s.window_line_ids(w.chat).unwrap();
        let last = [w.asks_on, w.last_reply];
        assert_eq!(line, [&[w.again, w.first_reply], &last[..]].concat());
        let heir = w.wipe(head).heir;
        assert_eq!(s.window_line_ids(w.chat).unwrap(), line);
        assert_eq!(s.window_head(heir).unwrap(), Some(heir));
        let (new, old) = (node(s, heir), node(s, head));
        assert_eq!(new.parent_id, Some(w.first_reply));
        assert_eq!(new.content.branch_head, old.content.branch_head);
        assert_eq!(new.content.branch_of, old.content.branch_of);
        assert_eq!(new.content.docked, old.content.docked);
        assert_eq!(setting(s, heir, "permission_mode"), Some(json!("auto")));
        s.soft_delete_node(w.asks_on).unwrap();
        assert_eq!(s.window_head(heir).unwrap(), Some(heir));
        s.restore_node(w.asks_on).unwrap();
    }
    let heir = w.wipe(w.at_first).heir;
    assert_eq!(s.agents_chat(heir).unwrap(), w.chat, "still its branch");
}

#[test]
fn a_wiped_branch_starts_without_the_talk_above() {
    let w = world();
    let told = |tip: NodeId| {
        let head = w.s.window_head(tip).unwrap().unwrap();
        let epoch = w.s.window_epoch(head).unwrap();
        let steps = w.s.context(tip).unwrap();
        let told = crate::features::clear::epoch_suffix(&steps, epoch);
        told.iter().map(|step| step.id).collect::<Vec<_>>()
    };
    let above = [w.again, w.first_reply];
    assert_eq!(told(w.docked), [&above[..], &[w.docked]].concat());
    for head in [w.branch, w.docked, w.at_first] {
        let heir = w.wipe(head).heir;
        assert_eq!(told(heir), [heir]);
    }
    let heir = w.wipe(w.chat).heir;
    assert_eq!(told(heir), [heir]);
    assert_eq!(w.s.plan_at(heir).unwrap(), None);
}

#[test]
fn a_card_of_a_living_chat_keeps_following_its_plan() {
    let progress = json!({"kind": "progress", "title": "progress"});
    let w = world();
    let of_branch = card(&w.s, w.branch, None, progress.clone());
    let wipe = w.wipe(w.branch);
    let card_now = view(&w.s, of_branch);
    assert_eq!(card_now.node_id, Some(wipe.heir));
    assert_eq!(card_now.item.node_id, None, "the chat's plan is the same");
    assert_eq!(
        view(&w.s, w.progress).item.node_id,
        None,
        "not of the branch"
    );

    let w = world();
    let of_branch = card(&w.s, w.branch, None, progress);
    let asks = add(&w.s, w.p, Some(w.branch_reply), Role::User, json!({}));
    let newest = reply(&w.s, asks, "the newest of the chat");
    plan(&w.s, newest, "the branch's step");
    w.wipe(w.branch);
    assert_eq!(view(&w.s, of_branch).item.node_id, Some(newest));
    assert_eq!(view(&w.s, of_branch).plan, [task("the branch's step")]);
    assert_eq!(view(&w.s, w.progress).item.node_id, None);
}

#[test]
fn a_wiped_branchs_card_keeps_its_steps_when_its_chat_goes_too() {
    let the_step = [task("a step")];
    for (which, twice) in (0..3).flat_map(|which| [(which, false), (which, true)]) {
        let what = format!("branch {which}, wiped twice: {twice}");
        let wiped = |w: &World| {
            assert_eq!(steps(&w.s, w.of_branches[which]), the_step, "{what}");
            let mut wipes = vec![w.wipe(w.branches()[which])];
            if twice {
                wipes.push(w.wipe(wipes[0].heir));
            }
            wipes
        };

        for chat_first in [true, false] {
            let w = world();
            let before = w.rows();
            let mut undos = wiped(&w);
            let of_chat = w.wipe(w.chat);
            assert!(w.cards(&of_chat).contains(&w.of_branches[which]), "{what}");
            undos.insert(if chat_first { undos.len() } else { 0 }, of_chat);
            while let Some(wipe) = undos.pop() {
                assert_eq!(steps(&w.s, w.of_branches[which]), the_step, "{what}");
                assert_eq!(w.undo(&wipe), Ok(wipe.chat), "{what}");
            }
            assert_same(&w.rows(), &before, &what);
        }

        let w = world();
        let mut undos = wiped(&w);
        clears(&w, w.chat);
        while let Some(wipe) = undos.pop() {
            assert_eq!(
                steps(&w.s, w.of_branches[which]),
                the_step,
                "{what}, /clear"
            );
            assert_eq!(w.undo(&wipe), Ok(wipe.chat), "{what}");
        }
        assert_eq!(
            view(&w.s, w.of_branches[which]).item.node_id,
            None,
            "{what}"
        );
    }
}

#[test]
fn a_branch_cut_loose_goes_on_with_its_own_plan() {
    let w = world();
    let [of_branch, _, at_first] = w.of_branches;
    plan(&w.s, w.last_reply, "the chat's newest");
    let newest = [task("the chat's newest")];
    assert_eq!(steps(&w.s, of_branch), newest);
    let wipe = w.wipe(w.chat);
    assert_eq!(steps(&w.s, of_branch), [task("a step")]);
    plan(&w.s, w.branch_reply, "the branch's own");
    assert_eq!(steps(&w.s, of_branch), [task("the branch's own")]);
    assert_eq!(steps(&w.s, at_first), newest, "it has no plan of its own");
    assert_eq!(view(&w.s, at_first).item.node_id, Some(w.last_reply));
    assert_eq!(w.undo(&wipe), Ok(w.chat));
    assert_eq!(view(&w.s, at_first).item.node_id, None);
}

#[test]
fn a_branch_back_before_its_chat_follows_its_own_plan_again() {
    for twice in [false, true] {
        let w = world();
        let mut wipes = vec![w.wipe(w.branch)];
        if twice {
            wipes.push(w.wipe(wipes[0].heir));
        }
        w.wipe(w.chat);
        while let Some(wipe) = wipes.pop() {
            assert_eq!(steps(&w.s, w.of_branches[0]), [task("a step")]);
            assert_eq!(w.undo(&wipe), Ok(wipe.chat));
        }
        assert_eq!(steps(&w.s, w.of_branches[0]), [task("a step")]);
        plan(&w.s, w.branch_reply, "the next step");
        assert_eq!(steps(&w.s, w.of_branches[0]), [task("the next step")]);
    }
}

#[test]
fn a_clear_binds_no_card_of_a_branch_that_was_not_wiped() {
    let w = world();
    let before = w.rows()["views"].clone();
    clears(&w, w.chat);
    assert_eq!(w.rows()["views"], before);
}

#[test]
fn a_used_heir_refuses_and_changes_nothing() {
    type Use = fn(&World, NodeId);
    let uses: [(Used, &str, Use); 14] = [
        (Used::WipedAgain, "wiped again", |w, heir| {
            w.wipe(heir);
        }),
        (Used::Message, "sent in", |w, heir| {
            let sent = |n: &mut Node| n.status = NodeStatus::Done;
            let (answer, along) = (NodeContent::default(), Along::default());
            (w.s.send_draft(heir, sent, answer, along).unwrap()).unwrap();
        }),
        (Used::WaitingMessage, "a waiting message", |w, heir| {
            let by = WrittenBy {
                writer: Writer::Chat,
                chat: Some(w.second),
                reply: None,
            };
            let options = TurnOptions::default();
            let new = NewMessage {
                head: heir,
                by,
                about: None,
                text: "waits",
                goes_along: true,
                options: &options,
                attach: &[],
                schedule: None,
            };
            w.s.add_message(&new).unwrap();
        }),
        (Used::Schedule, "a message with a time", |w, heir| {
            schedule(&w.s, heir);
        }),
        (Used::Cleared, "cleared", |w, heir| {
            w.s.clear_window(heir, 2, &[], &[], AT).unwrap();
        }),
        (Used::Title, "a title", |w, heir| {
            patch(w, heir, |c| c.title = Some("mine".into()));
        }),
        (Used::Description, "a description", |w, heir| {
            patch(w, heir, |c| c.description = Some("mine".into()));
        }),
        (Used::SavedPrompt, "a prompt", |w, heir| {
            w.s.add_saved_prompt(heir, "later", &[]).unwrap();
        }),
        (Used::SavedPrompt, "a removed prompt", |w, heir| {
            let (id, _) = w.s.add_saved_prompt(heir, "later", &[]).unwrap();
            w.s.set_saved_prompt_removed(heir, id, Some(AT)).unwrap();
        }),
        (Used::Card, "a card", |w, heir| {
            card(&w.s, heir, None, json!({"kind": "note", "title": "new"}));
        }),
        (Used::Card, "a deleted card", |w, heir| {
            let id = card(&w.s, heir, None, json!({"kind": "note", "title": "new"}));
            w.s.soft_delete_view(id).unwrap();
        }),
        (Used::SideQuestion, "a side question", |w, heir| {
            w.s.insert_aside(w.p, Some(heir), None, "why?").unwrap();
        }),
        (Used::SideQuestion, "a deleted one", |w, heir| {
            let aside = w.s.insert_aside(w.p, Some(heir), None, "why?").unwrap();
            w.s.soft_delete_aside(aside.id).unwrap();
        }),
        (Used::InADeletedChat, "below a deleted message", |w, _| {
            w.s.soft_delete_node(w.branch).unwrap();
        }),
    ];
    for (used, what, act) in uses {
        let w = world();
        let head = match used {
            Used::InADeletedChat => w.inner,
            _ => w.chat,
        };
        let wipe = w.wipe(head);
        act(&w, wipe.heir);
        let before = w.rows();
        assert_eq!(w.undo(&wipe), Err(used), "{what}");
        assert_same(&w.rows(), &before, what);
    }
}

#[test]
fn undo_works_when_what_kept_it_from_that_is_undone() {
    let w = world();
    let before = w.rows();
    let first = w.wipe(w.chat);
    let second = w.wipe(first.heir);
    let mut of_the_window = w.cards(&first);
    of_the_window.retain(|card| !w.of_branches.contains(card));
    assert_eq!(w.cards(&second), of_the_window);
    assert_eq!(w.undo(&first), Err(Used::WipedAgain));
    assert_eq!(w.undo(&second), Ok(first.heir));
    assert_eq!(w.undo(&first), Ok(w.chat));
    assert_same(&w.rows(), &before, "wiped twice");

    assert!(w.s.soft_delete_node(w.branch).unwrap());
    assert!(w.s.restore_node(w.branch).unwrap());
    let before = w.rows();
    let wipe = w.wipe(w.inner);
    assert!(w.s.soft_delete_node(w.branch).unwrap());
    assert_eq!(w.undo(&wipe), Err(Used::InADeletedChat));
    assert!(w.s.restore_node(w.branch).unwrap());
    assert!(w.s.soft_delete_node(wipe.heir).unwrap());
    assert_eq!(
        w.undo(&wipe),
        Ok(w.inner),
        "though the empty one is deleted"
    );
    assert_same(&w.rows(), &before, "a deleted heir");
}

#[test]
fn two_wipes_come_back_in_both_orders() {
    for [first, then] in [
        [0, 1],
        [1, 0],
        [0, 3],
        [3, 0],
        [0, 4],
        [4, 0],
        [0, 5],
        [5, 0],
        [1, 2],
    ] {
        for undo_first in [true, false] {
            let w = world();
            let to_branch = |card: &mut View| card.linked_id = Some(w.branch);
            save_card(&w, w.output, to_branch);
            let before = w.rows();
            let wipes = [first, then].map(|which| w.wipe(heads(&w)[which]));
            let w = w.reopen();
            let order = match undo_first {
                true => [0, 1],
                false => [1, 0],
            };
            for i in order {
                assert_eq!(w.undo(&wipes[i]), Ok(wipes[i].chat));
            }
            let what = format!("{first} then {then}, {order:?}");
            assert_same(&w.rows(), &before, &what);
        }
    }
}

#[test]
fn a_chat_can_be_wiped_again_after_undo() {
    let w = world();
    let before = w.rows();
    for _ in 0..2 {
        let wipe = w.wipe(w.chat);
        assert_eq!(w.undo(&wipe), Ok(w.chat));
    }
    assert_same(&w.rows(), &before, "wiped and undone twice");
}

#[test]
fn only_undo_brings_a_wiped_chat_back() {
    let w = world();
    for head in [w.branch, w.chat] {
        w.wipe(head);
        let before = w.rows();
        assert!(!w.s.restore_node(head).unwrap());
        assert!(w.s.wipe(head, AT).unwrap().is_none(), "it is wiped");
        assert_same(&w.rows(), &before, "node.restore and a second wipe");
    }
    let before = w.rows();
    assert!(!w.s.restore_node(w.again).unwrap(), "by its second attempt");
    assert!(w.s.wipe(9_999, AT).unwrap().is_none());
    assert_same(&w.rows(), &before, "no chat");
    assert!(w.s.soft_delete_node(w.second).unwrap());
    assert!(w.s.restore_node(w.second).unwrap(), "a deleted one");
}

#[test]
fn an_agents_own_chat_is_not_wiped() {
    let w = world();
    let agent = Agent::started(w.p, w.second_reply, "with a chat", 1);
    let own = |text| from_json(json!({"text": text}));
    let (_, task, _) =
        w.s.insert_agent(&agent, own("task"), own("answer"))
            .unwrap();
    let before = w.rows();
    assert_eq!(w.s.wipe(task.id, AT).unwrap(), None);
    assert_same(&w.rows(), &before, "an agent's chat");
}

#[test]
fn a_layout_that_does_not_read_is_left_as_it_is() {
    let w = world();
    let scope = format!("project:{}", w.p);
    let unread = json!({"sections": "none"});
    w.s.set_setting(&scope, "canvas_layout", &unread).unwrap();
    let before = w.rows();
    let wipe = w.wipe(w.chat);
    assert_eq!(w.stored_layout(), unread);
    assert_eq!(w.undo(&wipe), Ok(w.chat));
    assert_same(&w.rows(), &before, "an unread layout");
}

#[test]
fn a_branch_without_a_window_is_cut_loose_only_while_it_waits() {
    for is_erased in [false, true] {
        let w = world();
        let branch = json!({"text": "alone", "branch_head": true});
        let branch = add(&w.s, w.p, Some(w.first_reply), Role::User, branch);
        mark(&w.s, branch, "auto");
        let wiped = w.s.wipe_with_window(branch, AT).unwrap().unwrap().wipe;
        assert_eq!(wiped.leaves, Leaves::Nothing);
        if is_erased {
            erase(&w, branch);
        }
        let heir = w.wipe(w.chat).heir;
        let now = node(&w.s, branch);
        let (above, cut_from) = match is_erased {
            true => (Some(w.first_reply), None),
            false => (None, Some(heir)),
        };
        assert_eq!(
            (now.parent_id, now.content.detached_from),
            (above, cut_from)
        );
        assert!(w.s.is_hidden(branch).unwrap());
    }
}

#[test]
fn the_section_of_a_chat_that_waits_takes_no_room_from_a_full_layout() {
    let w = world();
    let chat = add(&w.s, w.p, None, Role::User, json!({"text": "alone"}));
    let section =
        |root| json!({"root": root, "x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0, "chat_w": 5.0});
    let sections = |roots: std::ops::Range<NodeId>| -> CanvasLayout {
        let sections: Vec<Value> = roots.map(section).collect();
        from_json(json!({ "sections": sections }))
    };
    w.s.set_canvas_layout(w.p, sections(chat..chat + 1))
        .unwrap();
    let wipe = w.s.wipe_with_window(chat, AT).unwrap().unwrap().wipe;
    assert_eq!(wipe.leaves, Leaves::Nothing);
    let full = sections(10_000..10_000 + NodeId::try_from(MAX_SECTIONS).unwrap());
    let one_less = sections(10_001..10_000 + NodeId::try_from(MAX_SECTIONS).unwrap());
    for (sent, comes_back) in [(one_less, true), (full, false)] {
        w.s.set_canvas_layout(w.p, sent.clone()).unwrap();
        assert_eq!(w.s.canvas_layout(w.p).unwrap(), Some(sent));
        let stored: CanvasLayout = from_json(w.stored_layout());
        assert_eq!(stored.sections.len(), MAX_SECTIONS);
        assert_eq!(stored.sections.iter().any(|s| s.root == chat), comes_back);
    }
}

#[test]
fn an_open_terminal_keeps_an_heir_and_a_closed_one_does_not() {
    enum Of {
        ItsSection,
        AnotherSection,
        NoPlace,
    }
    let a_view_of_the_same_number = |id| json!(id);
    let a_terminal = |id| json!({"terminal": id});
    let cases: [(&str, bool, Of, fn(i64) -> Value, Leaves); 5] = [
        ("open", false, Of::ItsSection, a_terminal, Leaves::Heir),
        ("closed", true, Of::ItsSection, a_terminal, Leaves::Nothing),
        (
            "another chat's",
            false,
            Of::AnotherSection,
            a_terminal,
            Leaves::Nothing,
        ),
        ("free", false, Of::NoPlace, a_terminal, Leaves::Nothing),
        (
            "a View",
            false,
            Of::ItsSection,
            a_view_of_the_same_number,
            Leaves::Nothing,
        ),
    ];
    for (case, is_closed, place, card, leaves) in cases {
        let w = world();
        let chat = add(&w.s, w.p, None, Role::User, json!({"text": "alone"}));
        let shell = ShellName("1".into());
        let terminal = w.s.add_terminal(w.p, "/p", &shell).unwrap();
        if is_closed {
            w.s.close_terminal(&shell).unwrap();
        }
        let before = w.s.terminal(terminal.id).unwrap();
        let layout = |root: NodeId, other: NodeId| -> CanvasLayout {
            let section = |root, cards: Vec<Value>| {
                json!({"root": root, "x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0, "chat_w": 5.0,
                    "windows": [{"id": 1, "number": 1, "cards": cards}]})
            };
            let cards = |is_here: bool| is_here.then(|| card(terminal.id)).into_iter().collect();
            let its = section(root, cards(matches!(place, Of::ItsSection)));
            let others = section(other, cards(matches!(place, Of::AnotherSection)));
            from_json(json!({"sections": [its, others]}))
        };
        w.s.set_canvas_layout(w.p, layout(chat, w.second)).unwrap();
        let wipe = w.s.wipe_with_window(chat, AT).unwrap().unwrap().wipe;
        assert_eq!(wipe.leaves, leaves, "{case}");
        assert_eq!(w.s.terminal(terminal.id).unwrap(), before, "{case}");
        if leaves == Leaves::Heir {
            let its = w.s.canvas_layout(w.p).unwrap();
            assert_eq!(its, Some(layout(wipe.heir, w.second)), "{case}");
        }
        assert_eq!(w.undo(&wipe), Ok(chat), "{case}");
        let back = w.s.canvas_layout(w.p).unwrap();
        assert_eq!(back, Some(layout(chat, w.second)), "{case}");
    }
}

#[test]
fn purge_deleted_passes_a_wipe() {
    let w = world();
    let of_branch = w.wipe(w.inner);
    let wipe = w.wipe(w.chat);
    assert!(w.s.purge_deleted(AT + 1).unwrap().rows > 0);
    assert_eq!(w.s.wipes().unwrap(), []);
    let left = "SELECT (SELECT count(*) FROM wipe_branches) + (SELECT count(*) FROM wipe_cards)";
    let left: i64 = w.s.db().query_row(left, [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
    for id in [w.chat, w.inner] {
        assert_eq!(w.s.get_node(id).unwrap(), None);
    }
    for id in [wipe.heir, of_branch.heir, w.branch] {
        assert!(!w.s.is_hidden(id).unwrap());
    }
}

const NAMES_A_MESSAGE: [&str; 4] = ["node_id", "window_head", "parent_node_id", "scope"];

fn is_of(messages: &[NodeId], table: &str, row: &BTreeMap<String, Cell>) -> bool {
    let names = |cell: &Cell| match cell {
        Cell::Plain(Sql::Integer(id)) => messages.contains(id),
        Cell::Plain(Sql::Text(scope)) => (messages.iter()).any(|m| {
            ["window", "chat", "node"]
                .iter()
                .any(|kind| *scope == format!("{kind}:{m}"))
        }),
        _ => false,
    };
    let column = |name: &str| row.get(name).is_some_and(names);
    (table == "nodes" && column("id")) || NAMES_A_MESSAGE.iter().any(|name| column(name))
}

fn rows_of(messages: &[NodeId], mut tables: Tables) -> Tables {
    for (table, rows) in &mut tables {
        rows.retain(|row| is_of(messages, table, row));
    }
    tables
}

fn rows_but_of(messages: &[NodeId], mut tables: Tables) -> Tables {
    for (table, rows) in &mut tables {
        rows.retain(|row| !is_of(messages, table, row));
    }
    tables
}

fn is_in_the_files(s: &Store, words: &str) -> bool {
    [s.path.clone(), s.log_file()].iter().any(|file| {
        let bytes = std::fs::read(file).unwrap();
        bytes.windows(words.len()).any(|at| at == words.as_bytes())
    })
}

fn erase(w: &World, chat: NodeId) {
    assert!(w.s.erase_chat(chat).unwrap().is_some(), "{chat} is wiped");
}

#[test]
fn an_erased_wipe_spares_cards_of_others() {
    let w = world();
    let s = &w.s;
    let mut figure = json!({"kind": "figure", "title": "f", "text": "now", "versions": ["older"]});
    let linked = card(s, w.second_reply, Some(w.chat), figure.clone());
    figure["node_id"] = json!(w.second_reply);
    let drawn_elsewhere = card(s, w.last_reply, None, figure);
    w.wipe(w.chat);
    let [_, follows, deleted] = w.of_branches;
    assert_eq!(view(s, deleted).item.node_id, Some(w.first_reply));
    assert!(s.soft_delete_view(deleted).unwrap());
    let of_others = [linked, w.of_second, w.of_branch, follows];
    let before = of_others.map(|id| view(s, id));
    erase(&w, w.chat);
    assert_eq!(of_others.map(|id| view(s, id)), before);
    assert_eq!(view(s, drawn_elsewhere).item.versions, ["older"]);
    assert_eq!(steps(s, follows), [task("a step")]);
    assert!(s.restore_view(deleted).unwrap(), "the branch lives");
}

#[test]
fn a_wiped_branch_is_erased_alone() {
    let w = world();
    let s = &w.s;
    let says = |words: &str| json!({"text": words, "resend_of": w.branch});
    let again = add(s, w.p, Some(w.first_reply), Role::User, says("sent twice"));
    let answer = reply(s, again, "answered twice");
    patch(&w, w.branch, |c| c.title = Some("named so".into()));
    patch(&w, w.branch_reply, |c| c.text = "answered once".into());
    plan(s, answer, "step of the branch");
    s.add_saved_prompt(w.branch, "kept for the branch", &[])
        .unwrap();
    s.insert_aside(w.p, Some(answer), None, "asked beside it")
        .unwrap();
    let words = [
        "sent twice",
        "answered twice",
        "named so",
        "answered once",
        "step of the branch",
        "kept for the branch",
        "asked beside it",
        "sleep 9",
    ];
    let shells = "DELETE FROM shells WHERE parent_node_id <> ?1";
    s.db().execute(shells, [w.branch_reply]).unwrap();
    w.wipe(w.branch);
    let there = words.map(|words| is_in_the_files(s, words));
    assert_eq!(there, [true; 8]);

    let its_own = [w.branch, w.branch_reply, again, answer];
    let before = rows_but_of(&its_own, w.rows());
    erase(&w, w.branch);
    assert_same(&rows_but_of(&its_own, w.rows()), &before, "all others");
    let left = || words.map(|words| is_in_the_files(s, words).then_some(words));
    let step = "step of the branch";
    assert_eq!(steps(s, w.of_branches[0]), [task(step)]);
    assert_eq!(left().into_iter().flatten().collect::<Vec<_>>(), [step]);
    assert!(s.soft_delete_view(w.of_branches[0]).unwrap());
    assert_eq!(left(), [None; 8], "no card shows the step");
}

#[test]
fn another_wipe_survives_an_erase() {
    let undone = |first: NodeId, then: NodeId, erased: usize, erases: bool| {
        let w = world();
        let again = json!({"text": "sent again", "resend_of": w.branch});
        let again = add(&w.s, w.p, Some(w.first_reply), Role::User, again);
        let again = reply(&w.s, again, "answered again");
        let figure = json!({"kind": "figure", "title": "f", "text": "now", "versions": ["older"]});
        card(&w.s, again, None, figure);
        let note = card(&w.s, again, None, json!({"kind": "note", "title": "n"}));
        w.s.soft_delete_view(note).unwrap();
        let first = w.wipe(first);
        let then = w.wipe(if then == 0 { first.heir } else { then });
        let mut wipes = [first, then];
        wipes.swap(0, erased);
        let [goes, waits] = wipes;
        let went = w.cards(&goes);
        if erases {
            erase(&w, goes.chat);
            let still: Vec<WipeId> = w.s.wipes().unwrap().iter().map(|w| w.id).collect();
            assert_eq!(still, [waits.id]);
        }
        assert_eq!(w.undo(&waits), Ok(waits.chat));
        let of_it = w.s.window_nodes(waits.chat).unwrap();
        let of_it: Vec<NodeId> = of_it.iter().map(|n| n.id).collect();
        let mut rows = rows_of(&of_it, all_tables(&w.s, Times::OnlyWhetherSet));
        let of_the_erased =
            |id: &Cell| matches!(id, Cell::Plain(Sql::Integer(id)) if went.contains(id));
        let views = rows.get_mut("views").unwrap();
        views.retain(|card| !of_the_erased(&card["id"]));
        rows
    };
    let of = world();
    for (first, then, erased, what) in [
        (of.branch, of.chat, 1, "a branch wiped before its chat"),
        (of.docked, of.chat, 1, "an unsent one"),
        (of.at_first, of.chat, 1, "one at the first message"),
        (of.branch, of.chat, 0, "a chat whose branch is erased"),
        (of.chat, 0, 0, "a window wiped twice"),
    ] {
        let [erased, not_erased] = [true, false].map(|erases| undone(first, then, erased, erases));
        assert!(!not_erased["nodes"].is_empty());
        assert_same(&erased, &not_erased, what);
    }
}

#[test]
fn undo_refuses_after_the_erase() {
    for which in 0..7 {
        let mut w = world();
        let wipe = w.wipe(heads(&w)[which]);
        erase(&w, wipe.chat);
        let before = w.rows();
        for restarted in [false, true] {
            if restarted {
                w = w.reopen();
            }
            let what = format!("window {which}, restarted: {restarted}");
            assert_eq!(w.undo(&wipe), Err(Used::Erased), "{what}");
            assert_same(&w.rows(), &before, &what);
            assert_eq!(w.s.wipes().unwrap(), [], "{what}");
        }
        patch(&w, wipe.heir, |c| c.title = Some("mine".into()));
        assert_eq!(w.undo(&wipe), Err(Used::Erased), "though the heir is used");
    }
}

#[test]
fn a_refused_undo_says_why_in_one_sentence() {
    for (used, why) in [
        (Used::Erased, "it was erased for good"),
        (Used::WipedAgain, "the new chat in its window was wiped too"),
        (Used::Message, "the new chat in its window has a message"),
        (
            Used::WaitingMessage,
            "a message waits in the new chat in its window",
        ),
        (
            Used::Schedule,
            "the new chat in its window has a message with a time",
        ),
        (Used::Cleared, "the new chat in its window was cleared"),
        (Used::Title, "the new chat in its window has a title"),
        (
            Used::Description,
            "the new chat in its window has a description",
        ),
        (
            Used::SavedPrompt,
            "the new chat in its window has a saved prompt",
        ),
        (
            Used::Card,
            "the new chat in its window has a card of its own",
        ),
        (
            Used::SideQuestion,
            "a side question was asked in the new chat in its window",
        ),
        (Used::InADeletedChat, "the chat above it is deleted"),
    ] {
        let sentence = format!("The wiped chat cannot come back: {why}.");
        assert_eq!(used.to_string(), sentence);
    }
}

#[test]
fn purge_deleted_passes_an_erased_wipe() {
    let w = world();
    let wipes = [w.inner, w.branch, w.chat].map(|chat| w.wipe(chat));
    for wipe in &wipes {
        erase(&w, wipe.chat);
    }
    let undone = wipes.each_ref().map(|wipe| w.undo(wipe));
    assert_eq!(undone, [Err(Used::Erased); 3]);
    assert!(w.s.purge_deleted(AT + 1).unwrap().rows > 0);
    for wipe in wipes {
        assert_eq!(w.s.get_node(wipe.chat).unwrap(), None);
        assert_eq!(w.s.unwipe(wipe.id).unwrap(), None);
        assert!(!w.s.is_hidden(wipe.heir).unwrap());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AtAWipe {
    GoesToTheHeir,
    IsCopiedToTheHeir,
    StaysWithTheOldChat,
    IsCutLoose,
    IsOfTheWipe,
}

use AtAWipe::*;

const COLUMNS: [(&str, AtAWipe); 35] = [
    ("agents.chat_id", IsCutLoose),
    ("agents.child_node_id", StaysWithTheOldChat),
    ("agents.parent_node_id", StaysWithTheOldChat),
    ("asides.branch_node_id", StaysWithTheOldChat),
    ("asides.node_id", StaysWithTheOldChat),
    ("canvas_chats.chat_id", GoesToTheHeir),
    ("chat_repos.chat_id", GoesToTheHeir),
    ("deny_notes.taken_by", StaysWithTheOldChat),
    ("inboxes.window_head", IsCopiedToTheHeir),
    ("messages.node_id", StaysWithTheOldChat),
    ("messages.window_head", StaysWithTheOldChat),
    ("nodes.made_from", IsCopiedToTheHeir),
    ("nodes.parent_id", IsCutLoose),
    ("nodes.resend_of", StaysWithTheOldChat),
    ("plans.node_id", StaysWithTheOldChat),
    ("saved_prompts.window_head", StaysWithTheOldChat),
    ("schedules.window_head", StaysWithTheOldChat),
    ("shells.chat_id", IsCutLoose),
    ("shells.parent_node_id", StaysWithTheOldChat),
    ("tool_outputs.node_id", StaysWithTheOldChat),
    ("views.linked_id", GoesToTheHeir),
    ("views.node_id", GoesToTheHeir),
    ("window_epochs.window_head", StaysWithTheOldChat),
    ("wipe_branches.branch_id", IsOfTheWipe),
    ("wipe_branches.made_from", IsOfTheWipe),
    ("wipe_branches.parent_id", IsOfTheWipe),
    ("wipe_cards.linked_id", IsOfTheWipe),
    ("wipe_cards.node_id", IsOfTheWipe),
    ("wipe_cards.pinned_to", IsOfTheWipe),
    ("wipes.chat_id", IsOfTheWipe),
    ("wipes.heir_id", IsOfTheWipe),
    ("asides.fork_node_id", StaysWithTheOldChat),
    ("inboxes.opened_after", StaysWithTheOldChat),
    ("messages.from_chat", StaysWithTheOldChat),
    ("messages.from_reply", StaysWithTheOldChat),
];

const REFERENCES: usize = 31;

const OTHER_PLACES: [(&str, AtAWipe, &str); 10] = [
    (
        "branch_of in a message",
        IsCopiedToTheHeir,
        "SELECT content_json ->> '$.branch_of' FROM nodes",
    ),
    (
        "detached_from in a message",
        GoesToTheHeir,
        "SELECT content_json ->> '$.detached_from' FROM nodes",
    ),
    (
        "written_by.chat in a message",
        StaysWithTheOldChat,
        "SELECT content_json ->> '$.written_by.chat' FROM nodes",
    ),
    (
        "written_by.reply in a message",
        StaysWithTheOldChat,
        "SELECT content_json ->> '$.written_by.reply' FROM nodes",
    ),
    (
        "node_id in a card's item",
        StaysWithTheOldChat,
        "SELECT item_json ->> '$.node_id' FROM views",
    ),
    (
        "settings of window:",
        IsCopiedToTheHeir,
        "SELECT CAST(substr(scope, 8) AS INTEGER) FROM settings WHERE scope LIKE 'window:%'",
    ),
    (
        "settings of chat:",
        StaysWithTheOldChat,
        "SELECT CAST(substr(scope, 6) AS INTEGER) FROM settings WHERE scope LIKE 'chat:%'",
    ),
    (
        "settings of node:",
        StaysWithTheOldChat,
        "SELECT CAST(substr(scope, 6) AS INTEGER) FROM settings WHERE scope LIKE 'node:%'",
    ),
    (
        "the canvas's layout",
        GoesToTheHeir,
        "SELECT place.value FROM settings, json_tree(value_json) place
         WHERE settings.key = 'canvas_layout'
           AND place.key IN ('root', 'selected', 'branch', 'agents', 'shells')",
    ),
    (
        "the event log",
        StaysWithTheOldChat,
        "SELECT node_id FROM events",
    ),
];

#[test]
fn every_column_that_names_a_message_is_decided() {
    let w = world();
    let written_by = json!({"writer": "chat", "chat": w.chat, "reply": w.last_reply});
    let told = json!({"text": "from the chat", "written_by": written_by});
    add(&w.s, w.p, Some(w.second_reply), Role::User, told);
    let columns = {
        let db = w.s.db();
        let all = "SELECT t.name || '.' || f.\"from\"
                   FROM sqlite_schema t, pragma_foreign_key_list(t.name) f
                   WHERE t.type = 'table' AND f.\"table\" = 'nodes' ORDER BY 1";
        let mut all = db.prepare(all).unwrap();
        let all = all.query_map([], |r| r.get::<_, String>(0)).unwrap();
        all.map(Result::unwrap).collect::<Vec<_>>()
    };
    let decided = COLUMNS[..REFERENCES].iter().map(|(name, _)| *name);
    let decided: Vec<&str> = decided.collect();
    let new: Vec<_> = (columns.iter())
        .filter(|c| !decided.contains(&c.as_str()))
        .collect();
    assert!(
        new.is_empty(),
        "{new:?}: decide what a wipe does with it: it goes to the heir, stays with the old chat, or \
         is cut loose with a branch. Do it in `Store::wipe` and `Store::unwipe`, then add it to COLUMNS."
    );
    assert_eq!(columns, decided, "COLUMNS names a column that is gone");

    let places: Vec<(&str, AtAWipe, String)> = COLUMNS
        .iter()
        .map(|(name, decision)| {
            let (table, column) = name.split_once('.').unwrap();
            (*name, *decision, format!("SELECT {column} FROM {table}"))
        })
        .chain(OTHER_PLACES.map(|(name, decision, sql)| (name, decision, sql.to_owned())))
        .collect();
    let ids = |sql: &str| -> Vec<NodeId> {
        let db = w.s.db();
        let mut stmt = db.prepare(sql).unwrap();
        let ids = stmt.query_map([], |r| r.get::<_, Option<NodeId>>(0));
        ids.unwrap().filter_map(Result::unwrap).collect()
    };
    let before: Vec<_> = places.iter().map(|(.., sql)| ids(sql)).collect();
    let heir = w.wipe(w.chat).heir;
    for ((name, decision, sql), before) in places.iter().zip(before) {
        let mut now = ids(sql);
        let mut lost = before.clone();
        lost.retain(|id| match now.iter().position(|n| n == id) {
            Some(at) => {
                now.swap_remove(at);
                false
            }
            None => true,
        });
        let names_heir = now.contains(&heir);
        let as_decided = match decision {
            GoesToTheHeir => !lost.is_empty() && names_heir,
            IsCutLoose => !lost.is_empty() && !names_heir,
            IsCopiedToTheHeir | StaysWithTheOldChat => lost.is_empty(),
            IsOfTheWipe => before.is_empty(),
        };
        let what = format!("{name} {decision:?}: lost {lost:?}, new {now:?}");
        assert!(as_decided, "{what}");
        assert!(*decision != StaysWithTheOldChat || !names_heir, "{what}");
    }
}

#[test]
fn the_walks_of_a_wipe_use_an_index() {
    let w = world();
    let db = w.s.db();
    let plan = |sql: &str| -> Vec<String> {
        let mut stmt = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        for i in 1..=stmt.parameter_count() {
            stmt.raw_bind_parameter(i, 1).unwrap();
        }
        let mut rows = stmt.raw_query();
        let mut steps = vec![];
        while let Some(row) = rows.next().unwrap() {
            steps.push(row.get(3).unwrap());
        }
        steps
    };
    let newest = path::newest_reply_sql();
    let by_attempt = |step: &String| step.contains("nodes_by_first_attempt ");
    let steps = plan(&newest);
    assert!(steps.iter().any(by_attempt), "{steps:#?}");

    let own = [
        newest,
        nodes::made_at_sql(),
        views::following_cards_sql(),
        nodes::HIDE.to_owned(),
        nodes::RESTORE.to_owned(),
        attempts::ATTEMPTS.to_owned(),
        clear::WINDOW_CHILDREN.to_owned(),
        clear::WINDOW_UP.to_owned(),
        clear::WINDOW_DOWN.to_owned(),
    ];
    let consts = [KEEP_BRANCH, HANG_UNDER, REJOIN, KEEP_CARDS];
    let uses = USES.map(|(_, sql)| sql);
    let consts = (consts.iter().chain(&TAKE_WINDOW).chain(&COPY_SETTINGS))
        .chain(&TAKE_CARDS)
        .chain(&uses);
    for sql in own.iter().map(String::as_str).chain(consts.copied()) {
        let whole = |step: &&String| {
            let names_nodes = ["nodes", "n", "f", "m", "b"];
            let table = step.strip_prefix("SCAN ");
            table.is_some_and(|t| names_nodes.contains(&t.split(' ').next().unwrap()))
        };
        let steps = plan(sql);
        assert_eq!(steps.iter().find(whole), None, "{steps:#?}\n{sql}");
    }
}

#[derive(Debug, Clone, Copy)]
enum Grow {
    Chat,
    Turn(usize),
    Branch {
        at: usize,
        marked: bool,
        docked: bool,
    },
    AtFirst(usize),
    Again(usize),
    Delete(usize),
    Clear(usize),
    Plan(usize),
    Starts(usize),
    Card {
        at: usize,
        to: usize,
        progress: bool,
    },
}

fn grows() -> impl Strategy<Value = Grow> {
    let at = || 0..64_usize;
    prop_oneof![
        1 => Just(Grow::Chat),
        4 => at().prop_map(Grow::Turn),
        4 => (at(), any::<bool>(), any::<bool>())
            .prop_map(|(at, marked, docked)| Grow::Branch { at, marked, docked }),
        1 => at().prop_map(Grow::AtFirst),
        2 => at().prop_map(Grow::Again),
        1 => at().prop_map(Grow::Delete),
        1 => at().prop_map(Grow::Clear),
        2 => at().prop_map(Grow::Plan),
        1 => at().prop_map(Grow::Starts),
        3 => (at(), at(), any::<bool>())
            .prop_map(|(at, to, progress)| Grow::Card { at, to, progress }),
    ]
}

fn grow(s: &Store, p: ProjectId, how: Grow) {
    let all: Vec<Node> = s.list_visible_nodes(p).unwrap();
    let pick = |at: usize, role: Role| {
        let of: Vec<&Node> = all.iter().filter(|n| n.role == role).collect();
        (!of.is_empty()).then(|| of[at % of.len()])
    };
    let user = |parent, content| add(s, p, parent, Role::User, content);
    match how {
        Grow::Chat => {
            let (none, repos) = (NodeContent::default(), FirstRepos::These(vec!["/r".into()]));
            let chat = s.insert_draft(None, p, None, none, Starts::Chat(repos));
            let chat = chat.unwrap().id;
            s.use_on_canvas(chat, p).unwrap();
            reply(s, chat, "");
        }
        Grow::Turn(at) => {
            if let Some(after) = pick(at, Role::Assistant) {
                let epoch = after.content.session_epoch;
                let asks = user(Some(after.id), json!({"session_epoch": epoch}));
                reply(s, asks, "");
            }
        }
        Grow::Branch { at, marked, docked } => {
            if let Some(after) = pick(at, Role::Assistant) {
                let docked = docked && marked;
                let head = user(
                    Some(after.id),
                    json!({"branch_head": true, "docked": docked}),
                );
                if marked {
                    mark(s, head, "bypass");
                }
                if !docked {
                    reply(s, head, "");
                }
            }
        }
        Grow::AtFirst(at) => {
            if let Some(first) = pick(at, Role::User).filter(|n| n.is_chat()) {
                let of = first.content.resend_of.unwrap_or(first.id);
                let head = user(None, json!({"branch_head": true, "branch_of": of}));
                mark(s, head, "auto");
                reply(s, head, "");
            }
        }
        Grow::Again(at) => {
            if let Some(of) = pick(at, Role::User) {
                let content =
                    json!({"resend_of": of.id, "session_epoch": of.content.session_epoch});
                reply(s, user(of.parent_id, content), "");
            }
        }
        Grow::Delete(at) => {
            if let Some(n) = pick(at, Role::User).filter(|n| !n.is_chat()) {
                s.soft_delete_node(n.id).unwrap();
            }
        }
        Grow::Clear(at) => {
            if let Some(n) = pick(at, Role::User) {
                let head = s.window_head(n.id).unwrap().unwrap();
                let window = s.window_nodes(head).unwrap();
                let window: Vec<NodeId> = window.iter().map(|n| n.id).collect();
                let mut branches = s.made_at(&window).unwrap();
                branches.retain(|id| !window.contains(id) && !s.is_hidden(*id).unwrap());
                let epoch = s.window_epoch(head).unwrap() + 1;
                s.clear_window(head, epoch, &[], &branches, AT).unwrap();
            }
        }
        Grow::Plan(at) => {
            if let Some(n) = pick(at, Role::Assistant) {
                plan(s, n.id, "a step");
            }
        }
        Grow::Starts(at) => {
            if let Some(n) = pick(at, Role::Assistant) {
                let there = s.agents(s.agents_chat(n.id).unwrap()).unwrap();
                if there.iter().all(|a| a.parent_node_id != n.id) {
                    starts_agent_and_shell(s, n.id);
                }
            }
        }
        Grow::Card { at, to, progress } => {
            let kind = if progress { "progress" } else { "note" };
            if let (Some(n), Some(to)) = (pick(at, Role::Assistant), pick(to, Role::User)) {
                card(s, n.id, Some(to.id), json!({"kind": kind, "title": "c"}));
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn all_chats_together_are_the_list(how in proptest::collection::vec(grows(), 4..24)) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("canvas.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        grow(&s, p, Grow::Chat);
        for how in how {
            grow(&s, p, how);
        }
        let mut list = vec![];
        s.each_visible_node(p, |n| list.push(n)).unwrap();
        let running = list.last().unwrap().id;
        s.append_live_text(running, "so far", "so far");
        list.last_mut().unwrap().content.text = "so far".into();

        let mut chats: BTreeMap<NodeId, Vec<Node>> = BTreeMap::new();
        for n in &list {
            let chat = s.chat_nodes(n.id).unwrap().expect("a visible message has a chat");
            prop_assert_eq!(chat.chat_id, s.agents_chat(n.id).unwrap());
            let nodes = chats.entry(chat.chat_id).or_insert_with(|| chat.nodes.clone());
            prop_assert_eq!(&*nodes, &chat.nodes, "asked by {}", n.id);
            prop_assert!(nodes.contains(n));
        }
        let chat_of = |n: &Node| s.agents_chat(n.id).unwrap();
        for (chat, nodes) in &chats {
            let own: Vec<_> = list.iter().filter(|n| chat_of(n) == *chat).cloned().collect();
            prop_assert_eq!(nodes, &own);
        }
    }

    #[test]
    fn wipe_reopen_undo_is_the_same(
        how in proptest::collection::vec(grows(), 4..24),
        wiped in proptest::collection::vec((0..64_usize, any::<bool>()), 1..5),
        order in Just([0, 1, 2, 3]).prop_shuffle(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("canvas.db");
        let s = Store::open(&db).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        grow(&s, p, Grow::Chat);
        for how in how {
            grow(&s, p, how);
        }
        let before = all_tables(&s, Times::Exact);
        let mut waits: Vec<Wipe> = vec![];
        for (at, keep_window) in wiped {
            let there = s.list_visible_nodes(p).unwrap();
            let mut cards = s.list_views(p).unwrap();
            cards.retain(|card| !s.is_hidden(card.node_id.unwrap()).unwrap());
            cards.retain(|card| card.item.kind == ViewKind::Progress);
            cards.retain(|card| !steps(&s, card.id).is_empty());
            let Some(node) = there.get(at % there.len().max(1)) else {
                break;
            };
            let wipe = match keep_window {
                true => s.wipe(node.id, AT),
                false => s.wipe_with_window(node.id, AT),
            };
            let wipe = wipe.unwrap().expect("a visible message has a window").wipe;
            let is_there = !s.is_hidden(wipe.heir).unwrap();
            prop_assert_eq!(is_there, wipe.leaves == Leaves::Heir);
            prop_assert!(is_there || !keep_window);
            let still_in = s.agents_chat(wipe.in_the_window()).unwrap();
            for card in cards {
                let owner = view(&s, card.id).node_id.unwrap();
                let lives_on = owner != wipe.heir && s.agents_chat(owner).unwrap() == still_in;
                prop_assert!(lives_on || !steps(&s, card.id).is_empty(), "{card:?}");
            }
            waits.push(wipe);
        }
        drop(s);

        let s = Store::open(&db).unwrap();
        waits.sort_by_key(|wipe| order[usize::try_from(wipe.id).unwrap() - 1]);
        while !waits.is_empty() {
            let waited = waits.len();
            waits.retain(|wipe| match s.unwipe(wipe.id).unwrap().unwrap() {
                Ok(moved) => {
                    assert_eq!(moved.wipe, *wipe);
                    false
                }
                Err(used) => {
                    assert!(matches!(used, Used::WipedAgain | Used::InADeletedChat));
                    true
                }
            });
            prop_assert!(waits.len() < waited, "one of them can come back");
        }
        assert_same(&all_tables(&s, Times::Exact), &before, "after the last undo");
    }
}
