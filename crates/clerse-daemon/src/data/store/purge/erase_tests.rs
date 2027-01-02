use super::super::erased_plans::messages_of_chat_sql;
use super::super::{NewAside, NewAttachment, NewMessage, NewSchedule, Starts, Store};
use super::{THE_CHAT, gather, gather_sql};
use crate::App;
use crate::features::views;
use clerse_protocol::{
    Agent, Attachment, CostReport, ErrorCode, Event, Node, NodeContent, NodeId, NodeStatus, Pause,
    PermissionMode, Role, Shell, ToolCall, ToolOutput, TurnOptions, View, ViewId, ViewItem,
    ViewKind, ViewState, When, Writer, WrittenBy,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const ERASED: [&str; 17] = [
    "agents",
    "asides",
    "attachments",
    "chat_repos",
    "events",
    "inboxes",
    "message_attachments",
    "messages",
    "nodes",
    "plans",
    "saved_prompt_attachments",
    "saved_prompts",
    "schedules",
    "settings",
    "shells",
    "tool_outputs",
    "views",
];
const WITHOUT_WORDS_OF_A_CHAT: [&str; 17] = [
    "accounts",
    "allow_rules",
    "canvas_chats",
    "collections",
    "deny_notes",
    "event_changes",
    "event_runs",
    "folder_answers",
    "projects",
    "replaced_sessions",
    "requests",
    "terminals",
    "window_epochs",
    "wipe_branches",
    "wipe_cards",
    "wiped_sessions",
    "wipes",
];

const MARK: &str = "WORDOF_";

fn marked_words(bytes: &[u8]) -> BTreeSet<String> {
    let mark = MARK.as_bytes();
    let starts = (0..bytes.len()).filter(|&at| bytes[at..].starts_with(mark));
    starts
        .map(|at| {
            let rest = &bytes[at + mark.len()..];
            let in_word = |b: &&u8| b.is_ascii_lowercase() || b.is_ascii_digit();
            let name = rest.iter().take_while(in_word).copied().collect();
            String::from_utf8(name).unwrap()
        })
        .collect()
}

fn words_in_the_files(s: &Store) -> BTreeSet<String> {
    [s.path.clone(), s.log_file()]
        .iter()
        .flat_map(|file| marked_words(&std::fs::read(file).unwrap()))
        .collect()
}

fn whole(text: &str, line: &str) -> ToolOutput {
    let hunk = json!({"old_start": 1, "new_start": 1, "lines": [format!("+{line}")]});
    from_json(json!({"text": text, "files": [{"path": "/p/a", "hunks": [hunk]}]}))
}

fn from_json<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

struct Chat {
    _dir: tempfile::TempDir,
    db: PathBuf,
    app: Arc<App>,
    project: i64,
    head: NodeId,
    old_reply: NodeId,
    last_reply: NodeId,
    unsent: NodeId,
    answered: [NodeId; 2],
    cards: Vec<ViewId>,
    planted: RefCell<BTreeSet<String>>,
    shown: RefCell<BTreeSet<String>>,
}

impl Chat {
    fn store(&self) -> &Store {
        &self.app.store
    }

    fn word(&self, place: &str) -> String {
        self.planted.borrow_mut().insert(place.to_owned());
        format!("{MARK}{place} ")
    }

    fn stays(&self, place: &str) -> String {
        self.shown.borrow_mut().insert(place.to_owned());
        self.word(place)
    }

    fn call(&self, id: &str, place: &str) -> ToolCall {
        from_json(json!({
            "id": id, "name": "Bash", "kind": "command", "is_error": false,
            "input": {"command": self.word(place)}, "result": self.word(&format!("{place}result")),
        }))
    }

    fn shown_call(&self, id: &str, place: &str) -> ToolCall {
        let call = self.call(id, place);
        let mut shown = self.shown.borrow_mut();
        shown.extend([place.to_owned(), format!("{place}result")]);
        call
    }

    fn add(&self, parent: Option<NodeId>, role: Role, content: NodeContent) -> Node {
        (self.store())
            .insert_node(self.project, parent, role, NodeStatus::Done, content)
            .unwrap()
    }

    fn session(&self, node: &mut Node, session: String, resume_at: &str) {
        node.claude_session_id = Some(session.trim().into());
        self.store().save_node(node).unwrap();
        (self.store())
            .set_resume_point(node.id, resume_at.trim())
            .unwrap();
    }

    fn attach(&self, place: &str) -> NewAttachment {
        let input = json!({
            "kind": "file", "name": self.word(&format!("{place}name")), "data": self.word(place),
        });
        NewAttachment {
            input: from_json(input),
            size: 1,
            view: None,
        }
    }

    fn card(&self, node: Option<NodeId>, item: Value) -> View {
        let item: ViewItem = from_json(item);
        (self.store())
            .insert_view(self.project, node, None, ViewState::Open, item)
            .unwrap()
    }

    fn setting(&self, scope: String, place: &str) {
        let words = json!(self.word(place));
        self.store()
            .set_setting(&scope, "some_key", &words)
            .unwrap();
    }

    fn emit(&self, event: Value) {
        self.app.emit(self.project, from_json::<Event>(event));
    }

    fn words_in_the_files(&self) -> BTreeSet<String> {
        words_in_the_files(self.store())
    }

    fn all_rows(&self) -> Vec<String> {
        let tables = tables(self.store());
        let db = self.store().db();
        let mut rows = vec![];
        for table in tables {
            let mut stmt = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = stmt.column_count();
            let read = stmt.query_map([], |r| {
                let values = (0..columns).map(|i| r.get::<_, rusqlite::types::Value>(i));
                Ok(format!(
                    "{table} {:?}",
                    values.collect::<Result<Vec<_>, _>>()?
                ))
            });
            rows.extend(read.unwrap().map(Result::unwrap));
        }
        rows
    }

    fn costs(&self) -> CostReport {
        self.store().cost_report(30, &jiff::Zoned::now()).unwrap()
    }
}

fn tables(s: &Store) -> Vec<String> {
    let db = s.db();
    let all = "SELECT name FROM sqlite_schema
               WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name";
    let mut stmt = db.prepare(all).unwrap();
    let names = stmt.query_map([], |r| r.get(0)).unwrap();
    names.map(Result::unwrap).collect()
}

fn paid(content: NodeContent, usd: f64, model: &str) -> NodeContent {
    let usage = json!({
        "input_tokens": 10, "cache_creation_input_tokens": 20,
        "cache_read_input_tokens": 30, "output_tokens": 40,
    });
    NodeContent {
        cost_usd: Some(usd),
        session_cost_usd: Some(usd),
        usage: from_json(usage),
        model: Some(model.into()),
        end: from_json(json!("completed")),
        ..content
    }
}

fn hidden_chat() -> Chat {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("canvas.db");
    let app = App::for_test(Store::open(&db).unwrap());
    let project = app.store.add_project("/p", "p").unwrap().id;
    let mut c = Chat {
        _dir: dir,
        db,
        app,
        project,
        head: 0,
        old_reply: 0,
        last_reply: 0,
        unsent: 0,
        answered: [0; 2],
        cards: vec![],
        planted: RefCell::default(),
        shown: RefCell::default(),
    };

    let shared = c.store().insert_attachment(project, c.attach("shared"));
    let own = c.store().insert_attachment(project, c.attach("ownfile"));
    c.shown
        .borrow_mut()
        .extend(["shared", "sharedname"].map(str::to_owned));
    let (shared, own) = (shared.unwrap(), own.unwrap());

    let first = NodeContent {
        text: c.word("firstattempt"),
        ..Default::default()
    };
    c.head = c.add(None, Role::User, first).id;
    let replaced = paid(
        NodeContent {
            text: c.word("replacedreply"),
            ..Default::default()
        },
        0.25,
        "small",
    );
    let mut replaced = c.add(Some(c.head), Role::Assistant, replaced);
    c.session(
        &mut replaced,
        c.word("replacedsession"),
        &c.word("replacedpoint"),
    );

    let again = NodeContent {
        text: c.word("secondattempt"),
        resend_of: Some(c.head),
        attachments: vec![shared.clone(), own],
        ..Default::default()
    };
    let again = c.add(None, Role::User, again).id;
    let mut old = c.add(Some(again), Role::Assistant, NodeContent::default());
    c.old_reply = old.id;
    for save in 0..60 {
        for piece in 0..20 {
            old.content.text += &c.word(&format!("grown{}", save * 20 + piece));
            old.content.text += "and some more of what the reply says ";
        }
        c.store().save_node(&old).unwrap();
    }
    old.content.tools = vec![
        c.call("bare", "unshowncall"),
        c.shown_call("shown", "showncall"),
    ];
    old.content.tools[1].has_more = true;
    old.content.thinking = from_json(json!([{"text": c.word("thinking"), "started_at": 1}]));
    old.content.error = Some(c.word("error"));
    old.content.display_text = Some(c.word("displayed"));
    old.content.changed_files = from_json(json!({"paths": [c.word("changedpath")]}));
    old.content = paid(old.content.clone(), 1.5, "large");
    c.session(&mut old, c.stays("keptsession"), &c.stays("keptpoint"));
    (c.store())
        .keep_output(
            old.id,
            "bare",
            &whole(&c.word("unshownoutput"), &c.word("unshownedit")),
        )
        .unwrap();
    (c.store())
        .keep_output(
            old.id,
            "shown",
            &whole(&c.stays("shownoutput"), &c.stays("shownedit")),
        )
        .unwrap();
    let task = |words| from_json(json!({"id": "1", "subject": words, "status": "pending"}));
    c.store()
        .update_plan(old.id, |tasks, note| {
            tasks.push(task(c.stays("shownplan")));
            *note = Some(c.word("plannote"));
            true
        })
        .unwrap();

    let draft = NodeContent::default();
    let auto = Starts::Branch(PermissionMode::Auto);
    let unsent = (c.store()).insert_draft(None, project, Some(old.id), draft, auto);
    c.unsent = unsent.unwrap().id;
    let asks = NodeContent {
        text: "what a branch asks".into(),
        attachments: vec![shared],
        branch_head: true,
        ..Default::default()
    };
    let asks = c.add(Some(old.id), Role::User, asks).id;
    let mode = json!("auto");
    (c.store())
        .set_setting(&format!("window:{asks}"), "permission_mode", &mode)
        .unwrap();
    let says = NodeContent {
        text: "what a branch says".into(),
        ..Default::default()
    };
    let mut says = c.add(Some(asks), Role::Assistant, says);
    c.session(&mut says, "session-of-the-branch".into(), "its-point");
    c.answered = [asks, says.id];
    (c.store())
        .clear_window(c.head, 1, &[], &[c.unsent, asks], 1)
        .unwrap();

    let repo = c.word("repo");
    c.store().add_repo(c.head, &repo).unwrap();
    let repos = json!({"chat_id": c.head, "repos": [{"path": repo, "there": true}]});
    c.emit(json!({"event": "chat_repos_updated", "chat": repos}));

    let copies = json!([{"path": format!("{MARK}neverstored"), "chats": []}]);
    c.emit(json!({
        "event": "copies_updated", "project_id": project, "read_at": 1, "copies": copies,
    }));

    let mut head = c.store().get_node(c.head).unwrap().unwrap();
    head.content.title = Some(c.word("title"));
    head.content.description = Some(c.word("description"));
    head.content.collection = Some(c.word("collection"));
    c.store().save_node(&head).unwrap();

    let epoch = NodeContent {
        session_epoch: 1,
        ..Default::default()
    };
    let after = NodeContent {
        text: c.word("afterclear"),
        repos: Some(vec![c.word("sentwith")]),
        ..epoch.clone()
    };
    let after = c.add(Some(old.id), Role::User, after).id;
    let last = NodeContent {
        text: c.word("lastreply"),
        tools: vec![c.call("later", "latercall")],
        ..epoch.clone()
    };
    let mut last = c.add(Some(after), Role::Assistant, paid(last, 2.0, "small"));
    c.last_reply = last.id;
    c.session(&mut last, c.word("lastsession"), &c.word("lastpoint"));
    c.store()
        .update_plan(last.id, |tasks, _| {
            tasks.push(task(c.word("lastplan")));
            true
        })
        .unwrap();
    let gone = NodeContent {
        text: c.word("deletedbranch"),
        ..epoch
    };
    let gone = c.add(Some(last.id), Role::User, gone).id;
    c.store().soft_delete_node(gone).unwrap();

    let agent = Agent {
        description: c.word("agentdescription"),
        agent_type: Some(c.word("agenttype")),
        recent_tools: vec![c.word("agenttool")],
        steps: vec![task(c.word("agentstep"))],
        answer: Some(c.word("agentanswer")),
        stuck: Some(c.word("agentstuck")),
        ..Agent::started(project, last.id, "starts", 1)
    };
    let asked = NodeContent {
        text: c.word("agenttask"),
        ..Default::default()
    };
    let says = NodeContent {
        tools: vec![c.shown_call("of an agent", "agentcall")],
        ..paid(NodeContent::default(), 0.5, "large")
    };
    let (agent, _, agent_reply) = c.store().insert_agent(&agent, asked, says).unwrap();
    let agent = (c.store())
        .save_agent(&agent, Some(&c.word("agentnative")))
        .unwrap();

    let shell: Shell = from_json(json!({
        "id": 0, "project_id": project, "chat_id": 0, "parent_node_id": last.id,
        "tool_call_id": "later", "command": c.word("shellcommand"),
        "title": c.word("shelltitle"), "status": "running", "started_at": 1,
    }));
    let shell = (c.store())
        .insert_shell(&shell, &c.word("shellnative"))
        .unwrap();

    let figure = |text, older| json!({"kind": "figure", "title": "f", "node_id": last.id, "text": text, "versions": [older]});
    let figure = c.card(None, figure(c.stays("figure"), c.word("olderfigure")));
    let ask = |at, question: &str, told| {
        let told = (figure.id, &[c.attach(told)][..]);
        (c.store()).insert_aside_as(
            None,
            project,
            at,
            None,
            NewAside {
                question,
                figure: Some(told),
                ..Default::default()
            },
        )
    };
    ask(None, "asked elsewhere", "figureasked").unwrap();
    let mut btw = ask(Some(last.id), &c.word("question"), "figureaskedhere").unwrap();
    btw.status = NodeStatus::Done;
    let answer = NodeContent {
        text: c.word("answer"),
        attachments: btw.content.attachments.clone(),
        ..Default::default()
    };
    btw.content = paid(answer, 0.75, "small");
    c.store().save_aside(&btw).unwrap();
    (c.store())
        .set_aside_session(btw.id, &c.word("asidesession"))
        .unwrap();
    c.store().set_aside_deny_note(btw.id, true).unwrap();
    let internal = paid(NodeContent::default(), 0.125, "small");
    (c.store())
        .record_internal_aside_cost(project, last.id, 1, None, &internal)
        .unwrap();

    c.setting(format!("window:{}", c.head), "windowsetting");
    c.setting(format!("chat:{}", c.head), "chatsetting");
    c.setting(format!("node:{}", last.id), "nodesetting");
    let attach = [c.attach("promptfile")];
    let (removed, _) = (c.store())
        .add_saved_prompt(c.head, &c.word("removedprompt"), &attach)
        .unwrap();
    (c.store())
        .set_saved_prompt_removed(c.head, removed, Some(1))
        .unwrap();
    (c.store())
        .add_saved_prompt(c.head, &c.word("savedprompt"), &[])
        .unwrap();

    for (place, attach) in [
        ("message", vec![c.attach("messagefile")]),
        ("goesalong", vec![]),
    ] {
        let new = NewMessage {
            head: c.head,
            by: WrittenBy {
                writer: Writer::Chat,
                chat: Some(c.head),
                reply: None,
            },
            about: None,
            text: &c.word(place),
            goes_along: attach.is_empty(),
            options: &TurnOptions::default(),
            attach: &attach,
            schedule: None,
        };
        c.store().add_message(&new).unwrap();
    }
    let later = NewSchedule {
        head: c.head,
        text: &c.word("schedule"),
        when: &When::Once { at: 1 },
        zone: None,
        next_at: 1,
    };
    c.store().add_schedule(&later).unwrap();
    let why = c.word("pausederror");
    crate::features::inbox::pause(&c.app, c.head, Pause::Failed, Some(&why)).unwrap();

    let note = |place| json!({"kind": "note", "title": "n", "text": c.word(place)});
    let linked = json!({"kind": "figure", "title": "f", "text": c.stays("linkedfigure"), "versions": [c.word("olderlinked")]});
    (c.store())
        .insert_view(
            project,
            None,
            Some(c.head),
            ViewState::Open,
            from_json(linked),
        )
        .unwrap();
    c.emit(json!({"event": "view_updated", "view": figure}));
    let deleted = c.card(Some(last.id), note("deletedcard"));
    let deleted_far = json!({
        "kind": "output", "title": c.word("deletedfarcard"),
        "node_id": last.id, "tool_use_id": "later",
    });
    let deleted_far = c.card(None, deleted_far);
    for id in [deleted.id, deleted_far.id] {
        c.store().soft_delete_view(id).unwrap();
    }
    c.store().soft_delete_node(c.head).unwrap();
    let output = |node: NodeId, call: &str| json!({"kind": "output", "title": "o", "node_id": node, "tool_use_id": call});
    let progress = json!({"kind": "progress", "title": "p"});
    let own_note = json!({"kind": "note", "title": "n", "text": c.stays("livingcard")});
    c.cards = [
        c.card(None, output(old.id, "shown")),
        c.card(Some(last.id), output(agent_reply.id, "of an agent")),
        c.card(Some(last.id), own_note),
        c.card(Some(c.unsent), progress),
    ]
    .map(|v| v.id)
    .to_vec();

    let node = |id| c.store().get_node(id).unwrap().unwrap();
    c.emit(json!({"event": "node_updated", "node": node(last.id)}));
    c.emit(json!({"event": "aside_updated", "aside": btw}));
    c.emit(json!({"event": "agent_updated", "agent": agent}));
    c.emit(json!({"event": "shell_updated", "shell": shell}));
    c.emit(json!({
        "event": "control_request", "request_id": format!("{}:1", last.id), "project_id": project,
        "node_id": last.id, "tool_name": "Bash", "input": {"command": c.word("askedinput")},
    }));
    c.emit(json!({
        "event": "permission_resolved", "request_id": format!("{}:1", last.id), "allowed": false,
        "reason": c.word("deniedreason"), "message": c.word("deniedmessage"),
    }));
    c.emit(json!({"event": "error", "node_id": last.id, "message": c.word("errorevent")}));
    let mut held_before = c.store().get_view(c.cards[0]).unwrap().unwrap();
    held_before.calls = node(last.id).content.tools;
    c.emit(json!({"event": "view_updated", "view": held_before}));
    c
}

#[test]
fn an_erased_chat_leaves_no_word_in_the_files_but_what_the_cards_show() {
    let c = hidden_chat();
    let before = c.words_in_the_files();
    let unseen: Vec<_> = c.planted.borrow().difference(&before).cloned().collect();
    assert_eq!(unseen, [""; 0], "planted, but not found in the files");
    assert!(c.store().erase_chat(c.head).unwrap().is_some());
    assert_eq!(c.words_in_the_files(), *c.shown.borrow());
    let log = std::fs::metadata(c.store().log_file()).unwrap();
    assert_eq!(log.len(), 0, "the log is emptied");
}

#[test]
fn the_cards_of_an_erased_chat_show_what_they_did() {
    let c = hidden_chat();
    let what_they_show = || {
        let s = c.store();
        let cards: Vec<View> = (c.cards.iter())
            .map(|id| s.get_view(*id).unwrap().unwrap())
            .collect();
        let output = s.output(c.old_reply, "shown").unwrap();
        let plan = s.plan_at(c.unsent).unwrap().unwrap().0;
        (cards, output, plan)
    };
    let before = what_they_show();
    assert_eq!(before.0.iter().filter(|v| v.calls.len() == 1).count(), 2);
    assert!(before.1.is_some());
    assert!(c.store().erase_chat(c.head).unwrap().is_some());
    assert_eq!(what_they_show(), before);
    assert_eq!(c.store().output(c.old_reply, "bare").unwrap(), None);
}

#[test]
fn a_progress_card_on_an_erased_message_keeps_its_plan_until_it_is_deleted() {
    for deleted in ["never", "before the erase", "after it"] {
        let c = hidden_chat();
        let s = c.store();
        let shows = json!({"kind": "progress", "title": "p", "node_id": c.last_reply});
        let card = c.card(Some(c.unsent), shows);
        c.emit(json!({"event": "view_updated", "view": card}));
        let plan = || json!(s.get_view(card.id).unwrap().unwrap())["plan"].take();
        let before = plan();
        assert_eq!(before[0]["subject"], c.stays("lastplan"));
        if deleted == "before the erase" {
            assert!(s.soft_delete_view(card.id).unwrap());
            c.shown.borrow_mut().remove("lastplan");
        }
        assert!(s.erase_chat(c.head).unwrap().is_some());
        assert_eq!(c.words_in_the_files(), *c.shown.borrow(), "{deleted}");
        if deleted == "after it" {
            let another = c.card(None, json!({"kind": "note", "title": "n"}));
            assert!(s.soft_delete_view(another.id).unwrap());
            assert_eq!(plan(), before);
            assert!(s.soft_delete_view(card.id).unwrap());
            c.shown.borrow_mut().remove("lastplan");
            assert_eq!(c.words_in_the_files(), *c.shown.borrow(), "{deleted}");
        }
        if deleted == "never" {
            assert_eq!(plan(), before);
        }
    }
}

#[test]
fn nothing_is_kept_of_a_progress_card_that_is_gone_for_good() {
    let kept = |f: &Family| -> i64 {
        let sql = "SELECT COUNT(*) FROM settings WHERE scope LIKE 'view:%'";
        f.s.db().query_row(sql, [], |r| r.get(0)).unwrap()
    };
    for erased in [true, false] {
        let f = chat_with_a_plan_and_a_loose_branch();
        let [gone, _] = [(); 2].map(|()| f.progress_card(f.branch));
        f.s.soft_delete_node(f.branch).unwrap();
        assert_eq!(kept(&f), 2);
        f.s.soft_delete_view(gone).unwrap();
        if erased {
            assert!(f.s.erase_chat(f.branch).unwrap().is_some());
        } else {
            let later = super::super::now_ms() + 1;
            let sql = "UPDATE nodes SET deleted_at = ?1 WHERE id = ?2";
            (f.s.db()).execute(sql, [later + 1, f.branch]).unwrap();
            f.s.purge_deleted(later).unwrap();
        }
        assert_eq!(kept(&f), 1, "of the living card");
    }
}

#[test]
fn diffs_that_words_or_calls_kept_apart_stay_apart() {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(&dir.path().join("canvas.db")).unwrap();
    let p = s.add_project("/p", "p").unwrap().id;
    let edit = |id: &str, file: &str, at: u32| {
        json!({"id": id, "name": "Edit", "kind": "edit", "result": "ok", "is_error": false,
               "input": {"file_path": file, "old_string": id}, "text_offset": at})
    };
    let read = json!({"id": "read", "name": "Read", "kind": "read", "input": {}, "text_offset": 0});
    let content = json!({"text": "now more", "tools": [
        edit("a1", "a", 0), edit("b1", "b", 0), edit("a2", "a", 0),
        read,
        edit("a3", "a", 0),
        edit("a4", "a", 8),
    ]});
    let done = NodeStatus::Done;
    let head = s.insert_node(p, None, Role::User, done, Default::default());
    let head = head.unwrap().id;
    let reply = s.insert_node(p, Some(head), Role::Assistant, done, from_json(content));
    let reply = reply.unwrap().id;
    s.soft_delete_node(head).unwrap();
    let card = |call: &str| {
        let item = json!({"kind": "diff", "title": "d", "node_id": reply, "tool_use_id": call});
        s.insert_view(p, None, None, ViewState::Open, from_json(item))
            .unwrap()
    };
    let cards = ["a1", "b1", "a3", "a4"].map(card);
    let calls = cards.each_ref().map(|v| v.calls.len());
    assert_eq!(calls, [2, 1, 1, 1]);
    for time in ["once", "twice"] {
        assert!(s.erase_chat(head).unwrap().is_some());
        let now = cards.each_ref().map(|v| s.get_view(v.id).unwrap().unwrap());
        assert_eq!(now, cards, "erased {time}");
    }
}

#[test]
fn the_branches_cut_loose_from_an_erased_chat_go_on() {
    let c = hidden_chat();
    let s = c.store();
    let nodes = || s.list_visible_nodes(c.project).unwrap();
    let before = nodes();
    let ids: Vec<NodeId> = before.iter().map(|n| n.id).collect();
    assert_eq!(ids, [c.unsent, c.answered[0], c.answered[1]]);
    let shared = before[1].content.attachments[0].id;
    let file: Attachment = s.get_attachment(shared).unwrap().unwrap();
    let sessions = s.current_window_sessions().unwrap();

    assert!(s.erase_chat(c.head).unwrap().is_some());
    assert_eq!(nodes(), before);
    assert_eq!(s.get_attachment(shared).unwrap().unwrap(), file);
    assert_eq!(s.current_window_sessions().unwrap(), sessions);
    let line = s.context(c.unsent).unwrap();
    assert_eq!(line[line.len() - 2].id, c.old_reply);
    let from = s.get_node(c.old_reply).unwrap().unwrap();
    let session = format!("{MARK}keptsession");
    assert_eq!(from.claude_session_id, Some(session.clone()));
    let point = format!("{MARK}keptpoint");
    assert_eq!(s.resume_point(from.id).unwrap(), Some(point));
    assert_eq!(s.session_cost_base(&session).unwrap(), Some(1.5));
}

#[test]
fn a_branch_keeps_the_old_session_until_it_has_a_finished_reply() {
    let (done, failed) = (NodeStatus::Done, NodeStatus::Error);
    for (reply, session_stays) in [(None, true), (Some(failed), true), (Some(done), false)] {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("canvas.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        let add = |parent, role, status, session: Option<&str>| {
            let node = s.insert_node(p, parent, role, status, NodeContent::default());
            let mut node = node.unwrap();
            node.claude_session_id = session.map(str::to_owned);
            s.save_node(&node).unwrap();
            node.id
        };
        let head = add(None, Role::User, done, None);
        let old = add(Some(head), Role::Assistant, done, Some("old"));
        s.set_resume_point(old, "point").unwrap();
        let branch = add(Some(old), Role::User, done, None);
        if let Some(status) = reply {
            add(Some(branch), Role::Assistant, status, Some("own"));
        }
        s.clear_window(head, 1, &[], &[branch], 1).unwrap();
        s.soft_delete_node(head).unwrap();
        assert!(s.erase_chat(head).unwrap().is_some());
        let session = s.get_node(old).unwrap().unwrap().claude_session_id;
        assert_eq!(session.is_some(), session_stays, "{reply:?}");
        assert_eq!(s.resume_point(old).unwrap().is_some(), session_stays);
    }
}

#[test]
fn an_erased_chat_costs_what_it_did() {
    let c = hidden_chat();
    let names_aside = |mut r: CostReport| {
        for chat in &mut r.by_chat {
            chat.name.clear();
        }
        r
    };
    let before = names_aside(c.costs());
    assert_eq!(before.total_usd, 5.125);
    assert_eq!(before.by_model.len(), 2);
    assert!(before.tokens.is_some());
    assert!(c.store().erase_chat(c.head).unwrap().is_some());
    assert_eq!(names_aside(c.costs()), before);
}

#[test]
fn an_erased_message_keeps_its_place_and_how_it_ended() {
    let c = hidden_chat();
    let read = |id| c.store().get_node(id).unwrap().unwrap();
    let before = read(c.last_reply);
    assert!(c.store().erase_chat(c.head).unwrap().is_some());
    let kept = Node {
        content: NodeContent {
            session_epoch: 1,
            ..paid(NodeContent::default(), 2.0, "small")
        },
        claude_session_id: None,
        ..before
    };
    assert_eq!(read(c.last_reply), kept);
}

#[test]
fn a_failure_on_the_way_erases_nothing() {
    let c = hidden_chat();
    let run = |sql: String| c.store().db().execute_batch(&sql).unwrap();
    let before = c.all_rows();
    for table in ERASED {
        run(format!(
            "CREATE TRIGGER no_update BEFORE UPDATE ON {table} BEGIN SELECT RAISE(ABORT, 'full'); END;
             CREATE TRIGGER no_delete BEFORE DELETE ON {table} BEGIN SELECT RAISE(ABORT, 'full'); END;"
        ));
        assert!(c.store().erase_chat(c.head).is_err(), "{table} is erased");
        assert!(c.all_rows() == before, "{table} failed, others changed");
        run("DROP TRIGGER no_update; DROP TRIGGER no_delete".into());
    }
    assert!(c.store().erase_chat(c.head).unwrap().is_some());
}

#[test]
fn only_the_head_of_a_hidden_chat_can_be_erased() {
    let c = hidden_chat();
    let s = c.store();
    let deleted_reply = c.last_reply;
    s.soft_delete_node(deleted_reply).unwrap();
    let before = c.all_rows();
    for (id, what) in [
        (c.answered[0], "a chat that is not hidden"),
        (deleted_reply, "a deleted message that heads no chat"),
        (9_999, "no message at all"),
    ] {
        assert!(s.erase_chat(id).unwrap().is_none(), "{what}");
    }
    assert!(c.all_rows() == before, "a refused call changed something");
    s.restore_node(c.head).unwrap();
    let before = c.all_rows();
    assert!(s.erase_chat(c.head).unwrap().is_none(), "restored");
    assert!(c.all_rows() == before, "a refused call changed something");
}

fn chat_with_branches_at_its_first_message() -> (tempfile::TempDir, Store, NodeId, NodeId) {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(&dir.path().join("canvas.db")).unwrap();
    let p = s.add_project("/p", "p").unwrap().id;
    let turn = |place: &str, content: Value| {
        let asks = NodeContent {
            text: format!("{MARK}{place} "),
            ..from_json(content)
        };
        let says = NodeContent {
            text: format!("{MARK}{place}reply "),
            ..Default::default()
        };
        let done = NodeStatus::Done;
        let asks = s.insert_node(p, None, Role::User, done, asks).unwrap().id;
        let says = s.insert_node(p, Some(asks), Role::Assistant, done, says);
        let output = format!("{MARK}{place}output ");
        s.keep_output(says.unwrap().id, "call", &whole(&output, ""))
            .unwrap();
        asks
    };
    let branch_at = |message: NodeId| json!({"branch_head": true, "branch_of": message});
    let head = turn("head", json!({}));
    let deleted = turn("deleted", branch_at(head));
    turn("retried", json!({"resend_of": deleted}));
    let nested = turn("nested", branch_at(deleted));
    turn("living", branch_at(head));
    for id in [nested, deleted, head] {
        assert!(s.soft_delete_node(id).unwrap());
    }
    (dir, s, head, deleted)
}

#[test]
fn deleted_branches_at_the_first_message_are_erased_and_a_living_one_stays() {
    let (_dir, s, head, _) = chat_with_branches_at_its_first_message();
    assert_eq!(words_in_the_files(&s).len(), 5 * 3);
    assert!(s.erase_chat(head).unwrap().is_some());
    let left = ["living", "livingoutput", "livingreply"].map(str::to_owned);
    assert_eq!(words_in_the_files(&s), left.into());
}

#[test]
fn a_living_branch_at_the_first_message_of_an_erased_chat_keeps_the_repos() {
    let (_dir, s, head, _) = chat_with_branches_at_its_first_message();
    s.add_repo(head, "/repo").unwrap();
    assert!(s.erase_chat(head).unwrap().is_some());
    let living = "SELECT id FROM nodes WHERE parent_id IS NULL AND deleted_at IS NULL";
    let living = (s.db()).query_row(living, [], |r| r.get(0)).unwrap();
    assert_eq!(s.repos(living).unwrap(), (head, vec!["/repo".to_owned()]));
}

#[test]
fn a_deleted_branch_at_the_first_message_is_no_chat_to_erase() {
    let (_dir, s, _, deleted) = chat_with_branches_at_its_first_message();
    let before = words_in_the_files(&s);
    assert!(s.erase_chat(deleted).unwrap().is_none());
    assert_eq!(words_in_the_files(&s), before);
}

#[test]
fn an_erased_plan_stays_only_while_a_card_shows_it() {
    for (newer_plan_is_deleted, stays) in [(false, "newplan"), (true, "oldplan")] {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("canvas.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        let add = |parent, role| {
            let node = s.insert_node(p, parent, role, NodeStatus::Done, Default::default());
            node.unwrap().id
        };
        let plan = |node: NodeId, place: &str| {
            let task =
                json!({"id": "1", "subject": format!("{MARK}{place} "), "status": "pending"});
            s.update_plan(node, |tasks, _| {
                *tasks = vec![from_json(task)];
                true
            })
            .unwrap();
        };
        let head = add(None, Role::User);
        let reply = add(Some(head), Role::Assistant);
        plan(reply, "oldplan");
        let branch = add(Some(reply), Role::User);
        let first = add(Some(branch), Role::Assistant);
        let asks = add(Some(first), Role::User);
        let newest = add(Some(asks), Role::Assistant);
        plan(newest, "newplan");
        let progress = from_json(json!({"kind": "progress", "title": "p"}));
        s.insert_view(p, Some(branch), None, ViewState::Open, progress)
            .unwrap();
        s.clear_window(head, 1, &[], &[branch], 1).unwrap();
        if newer_plan_is_deleted {
            s.soft_delete_node(asks).unwrap();
        }
        s.soft_delete_node(head).unwrap();

        assert!(s.erase_chat(head).unwrap().is_some());
        let shown = if newer_plan_is_deleted { first } else { newest };
        let (tasks, _) = s.plan_at(shown).unwrap().unwrap();
        assert_eq!(tasks[0].subject, format!("{MARK}{stays} "));
        assert_eq!(
            words_in_the_files(&s).contains("oldplan"),
            stays == "oldplan"
        );
    }
}

struct Family {
    _dir: tempfile::TempDir,
    s: Store,
    project: i64,
    head: NodeId,
    branch: NodeId,
    branch_reply: NodeId,
}

impl Family {
    fn add(&self, parent: Option<NodeId>, role: Role, content: Value) -> NodeId {
        let done = NodeStatus::Done;
        (self.s)
            .insert_node(self.project, parent, role, done, from_json(content))
            .unwrap()
            .id
    }

    fn turn(&self, parent: Option<NodeId>, content: Value) -> [NodeId; 2] {
        let asks = self.add(parent, Role::User, content);
        [asks, self.add(Some(asks), Role::Assistant, json!({}))]
    }

    fn plan(&self, node: NodeId, place: &str) {
        let subject = format!("{MARK}{place} ");
        let task = json!({"id": "1", "subject": subject, "status": "pending"});
        let set = self.s.update_plan(node, |tasks, _| {
            *tasks = vec![from_json(task)];
            true
        });
        set.unwrap();
    }

    fn progress_card(&self, node: NodeId) -> ViewId {
        let item = from_json(json!({"kind": "progress", "title": "p"}));
        (self.s)
            .insert_view(self.project, Some(node), None, ViewState::Open, item)
            .unwrap()
            .id
    }

    fn delete_the_card_that_keeps_the_old_plan(&self, card: ViewId) {
        let view = json!(self.s.get_view(card).unwrap().unwrap());
        assert_eq!(view["plan"][0]["subject"], format!("{MARK}oldplan "));
        assert!(words_in_the_files(&self.s).contains("oldplan"));
        assert!(self.s.soft_delete_view(card).unwrap());
        assert!(!words_in_the_files(&self.s).contains("oldplan"));
        self.wipe(self.head);
    }

    fn progress_card_linked_to_another_chat(&self) {
        let [other, _] = self.turn(None, json!({}));
        let item = from_json(json!({"kind": "progress", "title": "p"}));
        let (on, open) = (Some(self.branch), ViewState::Open);
        (self.s)
            .insert_view(self.project, on, Some(other), open, item)
            .unwrap();
    }

    fn linked_card_sends_the_old_plan(&self) -> bool {
        self.shows_the_old_plan(self.s.newest_reply_in_chat(self.branch).unwrap())
    }

    fn cut_loose(&self, chat: NodeId, branch: NodeId) {
        (self.s).clear_window(chat, 1, &[], &[branch], 1).unwrap();
    }

    fn wipe(&self, chat: NodeId) {
        self.s.soft_delete_node(chat).unwrap();
        assert!(self.s.erase_chat(chat).unwrap().is_some());
    }

    fn shows_the_old_plan(&self, node: NodeId) -> bool {
        let plan = self.s.plan_at(node).unwrap();
        plan.is_some_and(|(tasks, _)| tasks[0].subject == format!("{MARK}oldplan "))
    }
}

fn chat_with_a_plan_and_a_loose_branch() -> Family {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(&dir.path().join("canvas.db")).unwrap();
    let project = s.add_project("/p", "p").unwrap().id;
    let mut f = Family {
        _dir: dir,
        s,
        project,
        head: 0,
        branch: 0,
        branch_reply: 0,
    };
    let [head, reply] = f.turn(None, json!({}));
    f.plan(reply, "oldplan");
    let mut old = f.s.get_node(reply).unwrap().unwrap();
    old.claude_session_id = Some(format!("{MARK}oldsession"));
    f.s.save_node(&old).unwrap();
    let [branch, branch_reply] = f.turn(Some(reply), json!({"branch_head": true}));
    f.cut_loose(head, branch);
    (f.head, f.branch, f.branch_reply) = (head, branch, branch_reply);
    f
}

#[test]
fn an_erased_plan_stays_for_a_card_that_an_undo_brings_back() {
    let f = chat_with_a_plan_and_a_loose_branch();
    f.progress_card(f.branch);
    f.s.soft_delete_node(f.branch).unwrap();
    f.wipe(f.head);
    f.s.restore_node(f.branch).unwrap();
    assert!(f.shows_the_old_plan(f.branch_reply), "its chat was hidden");

    let f = chat_with_a_plan_and_a_loose_branch();
    let [inner, inner_reply] = f.turn(Some(f.branch_reply), json!({"branch_head": true}));
    f.progress_card(inner);
    f.s.soft_delete_node(inner).unwrap();
    f.wipe(f.head);
    f.s.restore_node(inner).unwrap();
    assert!(f.shows_the_old_plan(inner_reply), "its branch was deleted");
}

#[test]
fn an_erased_plan_stays_when_undoing_a_deleted_branch_shows_it_again() {
    let f = chat_with_a_plan_and_a_loose_branch();
    f.progress_card(f.branch);
    let [_, goes_on] = f.turn(Some(f.branch_reply), json!({}));
    f.plan(goes_on, "newplan");
    let [deleted, newest] = f.turn(Some(f.branch_reply), json!({"branch_head": true}));
    f.s.soft_delete_node(deleted).unwrap();
    f.wipe(f.head);
    f.s.restore_node(deleted).unwrap();
    assert!(f.shows_the_old_plan(newest));
}

#[test]
fn a_linked_progress_card_sends_the_same_plan_after_an_erase() {
    for branch_is_at_the_first_message in [true, false] {
        let f = chat_with_a_plan_and_a_loose_branch();
        f.progress_card_linked_to_another_chat();
        if branch_is_at_the_first_message {
            f.turn(None, json!({"branch_head": true, "branch_of": f.branch}));
        } else {
            let [inner, reply] = f.turn(Some(f.branch_reply), json!({"branch_head": true}));
            let mode = json!("auto");
            (f.s)
                .set_setting(&format!("window:{inner}"), "permission_mode", &mode)
                .unwrap();
            f.plan(reply, "newplan");
        }
        f.turn(Some(f.branch_reply), json!({}));
        assert!(f.linked_card_sends_the_old_plan());
        f.wipe(f.head);
        assert!(
            f.linked_card_sends_the_old_plan(),
            "{branch_is_at_the_first_message}"
        );
    }
}

#[test]
fn a_linked_progress_card_sends_the_same_plan_when_an_undo_follows_an_erase() {
    let f = chat_with_a_plan_and_a_loose_branch();
    f.progress_card_linked_to_another_chat();
    let [_, goes_on] = f.turn(Some(f.branch_reply), json!({}));
    f.plan(goes_on, "newplan");
    let [deleted, _] = f.turn(Some(f.branch_reply), json!({}));
    f.s.soft_delete_node(deleted).unwrap();
    assert!(!f.linked_card_sends_the_old_plan());
    f.wipe(f.head);
    f.s.restore_node(deleted).unwrap();
    assert!(f.linked_card_sends_the_old_plan(), "a deletion undone");

    let f = chat_with_a_plan_and_a_loose_branch();
    f.progress_card_linked_to_another_chat();
    let [first, _] = f.turn(Some(f.branch_reply), json!({}));
    let [_, newer] = f.turn(Some(f.branch_reply), json!({"resend_of": first}));
    f.plan(newer, "newplan");
    assert!(!f.linked_card_sends_the_old_plan());
    f.wipe(f.head);
    f.s.stand(first).unwrap();
    assert!(!f.linked_card_sends_the_old_plan(), "a retry undone");
}

#[test]
fn an_erased_plan_stays_while_the_newest_reply_of_a_cards_chat_has_it() {
    let f = chat_with_a_plan_and_a_loose_branch();
    let card = f.progress_card(f.branch);
    let [_, goes_on] = f.turn(Some(f.branch_reply), json!({}));
    f.plan(goes_on, "newplan");
    let [_, newest] = f.turn(Some(f.branch_reply), json!({"branch_head": true}));
    let (user, draft) = (Role::User, NodeStatus::Draft);
    let empty = from_json(json!({"branch_head": true}));
    (f.s)
        .insert_node(f.project, Some(goes_on), user, draft, empty)
        .unwrap();
    f.wipe(f.head);
    assert!(f.shows_the_old_plan(newest), "after the erase");

    let another = f.progress_card(f.branch);
    assert!(f.s.soft_delete_view(another).unwrap());
    assert!(f.shows_the_old_plan(newest), "after another card went");
    assert!(f.s.soft_delete_view(card).unwrap());
    assert!(!words_in_the_files(&f.s).contains("oldplan"));
}

#[test]
fn an_erase_leaves_no_plan_that_only_an_older_reply_of_a_cards_chat_has() {
    let f = chat_with_a_plan_and_a_loose_branch();
    f.progress_card(f.branch);
    let [inner, newest] = f.turn(Some(f.branch_reply), json!({"branch_head": true}));
    let mode = json!("auto");
    (f.s)
        .set_setting(&format!("window:{inner}"), "permission_mode", &mode)
        .unwrap();
    f.plan(newest, "newplan");
    f.wipe(f.head);
    let left = ["newplan", "oldsession"].map(str::to_owned);
    assert_eq!(words_in_the_files(&f.s), left.into());
}

#[test]
fn a_chat_with_many_retries_does_not_hold_up_an_erase() {
    let f = chat_with_a_plan_and_a_loose_branch();
    f.progress_card(f.branch);
    f.plan(f.branch_reply, "newplan");
    let mut newest = f.branch_reply;
    for _ in 0..40 {
        let [first, _] = f.turn(Some(newest), json!({}));
        [_, newest] = f.turn(Some(newest), json!({"resend_of": first}));
    }
    f.wipe(f.head);
    let left = ["newplan", "oldsession"].map(str::to_owned);
    assert_eq!(words_in_the_files(&f.s), left.into());
}

#[test]
fn a_branch_made_at_a_deleted_one_does_not_hide_the_plan_a_card_shows() {
    let f = chat_with_a_plan_and_a_loose_branch();
    f.progress_card(f.branch);
    let branch_at = |message: NodeId| json!({"branch_head": true, "branch_of": message});
    let [deleted, _] = f.turn(None, branch_at(f.branch));
    f.turn(None, branch_at(deleted));
    f.s.soft_delete_node(deleted).unwrap();
    f.wipe(f.head);
    assert!(f.shows_the_old_plan(f.branch_reply));
}

#[test]
fn an_erase_does_not_read_chats_that_have_nothing_to_do_with_it() {
    let f = chat_with_a_plan_and_a_loose_branch();
    f.progress_card(f.branch);
    let [newer, _] = f.turn(None, json!({}));
    let elsewhere = f.s.add_project("/other", "other").unwrap().id;
    let far = Family {
        project: elsewhere,
        ..f
    };
    let [other, _] = far.turn(None, json!({}));
    far.progress_card(other);
    for id in [newer, other] {
        let unreadable = "UPDATE nodes SET content_json = '1' WHERE id = ?1";
        far.s.db().execute(unreadable, [id]).unwrap();
        assert!(far.s.get_node(id).is_err());
    }
    far.wipe(far.head);
    assert!(far.shows_the_old_plan(far.branch_reply));
}

#[test]
fn an_erased_branch_holds_nothing_of_the_chat_it_came_from() {
    let f = chat_with_a_plan_and_a_loose_branch();
    let card = f.progress_card(f.branch);
    f.wipe(f.branch);
    f.wipe(f.head);
    f.delete_the_card_that_keeps_the_old_plan(card);
    assert_eq!(words_in_the_files(&f.s), BTreeSet::new());

    let f = chat_with_a_plan_and_a_loose_branch();
    let [inner, inner_reply] = f.turn(Some(f.branch_reply), json!({"branch_head": true}));
    let card = f.progress_card(inner);
    f.cut_loose(f.branch, inner);
    f.wipe(f.branch);
    f.wipe(f.head);
    assert!(f.shows_the_old_plan(inner_reply), "through the erased one");
    for chat in [inner, f.branch, f.head] {
        f.wipe(chat);
    }
    f.delete_the_card_that_keeps_the_old_plan(card);
    assert_eq!(words_in_the_files(&f.s), BTreeSet::new());
}

fn wiped_between_an_older_chat_and_a_living_branch(order: &[&str]) -> (Family, NodeId) {
    let f = chat_with_a_plan_and_a_loose_branch();
    f.progress_card(f.branch);
    let [living, reply] = f.turn(Some(f.branch_reply), json!({"branch_head": true}));
    let mut own = f.s.get_node(reply).unwrap().unwrap();
    own.claude_session_id = Some("own".into());
    f.s.save_node(&own).unwrap();
    f.cut_loose(f.branch, living);
    for chat in order {
        f.wipe(if *chat == "older" { f.head } else { f.branch });
    }
    (f, reply)
}

const ORDERS: [&[&str]; 3] = [
    &["branch", "older"],
    &["branch", "older", "older"],
    &["older", "branch", "older"],
];

#[test]
fn a_card_of_an_erased_branch_keeps_no_plan_while_a_branch_of_it_lives() {
    for order in ORDERS {
        let (f, living) = wiped_between_an_older_chat_and_a_living_branch(order);
        let card = f.s.list_views(f.project).unwrap()[0].id;
        f.delete_the_card_that_keeps_the_old_plan(card);
        let left = words_in_the_files(&f.s);
        assert!(!left.contains("oldplan"), "{order:?}: {left:?}");
        let goes_on_from = f.s.context(living).unwrap()[0].id;
        assert_eq!(goes_on_from, f.head, "its task list is named after it");
    }
}

#[test]
fn an_erased_branch_keeps_no_session_while_a_branch_of_it_lives() {
    for order in ORDERS {
        let (f, _) = wiped_between_an_older_chat_and_a_living_branch(order);
        let left = words_in_the_files(&f.s);
        assert!(!left.contains("oldsession"), "{order:?}: {left:?}");
    }
}

#[test]
fn words_that_wait_in_memory_are_erased_too() {
    let c = hidden_chat();
    let s = c.store();
    let btw = s.insert_aside(c.project, Some(c.last_reply), None, "q");
    let btw = btw.unwrap().id;
    let words = c.word("waits");
    s.append_live_text(c.last_reply, &words, &words);
    s.append_live_aside(btw, &words, &words);
    s.set_coming(c.last_reply, Some(Box::new(c.call("coming", "coming"))));
    assert!(s.erase_chat(c.head).unwrap().is_some());
    s.save_live_text().unwrap();
    s.flush_live_text().unwrap();
    assert_eq!(c.words_in_the_files(), *c.shown.borrow());
    let reply = s.get_node(c.last_reply).unwrap().unwrap();
    assert_eq!(
        (reply.content.text, reply.content.coming),
        ("".into(), None)
    );
}

#[test]
fn an_erased_fix_has_no_source() {
    let c = hidden_chat();
    let s = c.store();
    let on = Some(c.last_reply);
    let mut btw = s.insert_aside(c.project, on, None, "correct it").unwrap();
    let source = c.word("brokenformula");
    btw.content = from_json(json!({"text": "", "formula": source}));
    s.save_aside(&btw).unwrap();
    s.flush_live_text().unwrap();
    let before = words_in_the_files(s);
    assert!(before.contains("brokenformula"), "it was stored");
    assert!(s.erase_chat(c.head).unwrap().is_some());
    s.flush_live_text().unwrap();
    assert_eq!(c.words_in_the_files(), *c.shown.borrow());
}

#[test]
fn a_session_told_after_the_erase_is_not_kept() {
    let c = hidden_chat();
    let s = c.store();
    let on = Some(c.last_reply);
    let btw = s.insert_aside(c.project, on, None, "bluer").unwrap();
    assert!(s.erase_chat(c.head).unwrap().is_some());
    s.set_aside_session(btw.id, &c.word("latesession")).unwrap();
    s.flush_live_text().unwrap();
    assert_eq!(c.words_in_the_files(), *c.shown.borrow());
}

#[test]
fn an_erase_leaves_the_figures_of_other_chats_and_counts_as_a_change_of_its_own() {
    let c = hidden_chat();
    let s = c.store();
    let other = s
        .insert_node(
            c.project,
            None,
            Role::User,
            NodeStatus::Done,
            NodeContent::default(),
        )
        .unwrap()
        .id;
    let figure = |node: Option<NodeId>, linked: Option<NodeId>, made_from: Option<NodeId>| {
        let mut item = json!({"kind": "figure", "title": "f", "text": "new", "versions": ["old"]});
        if let Some(n) = made_from {
            item["node_id"] = json!(n);
        }
        (s.insert_view(c.project, node, linked, ViewState::Open, from_json(item)))
            .unwrap()
            .id
    };
    let (here, there) = (Some(c.last_reply), Some(other));
    let own = [
        figure(here, None, None),
        figure(there, there, here),
        figure(None, here, None),
    ];
    let others = [
        figure(there, None, None),
        figure(here, here, there),
        figure(there, here, None),
    ];
    for id in others {
        s.insert_aside_as(
            None,
            c.project,
            here,
            None,
            NewAside {
                question: "bluer",
                figure: Some((id, &[])),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let deleted = [figure(there, here, there), figure(here, None, None)];
    for id in deleted {
        s.soft_delete_view(id).unwrap();
    }
    assert!(s.erase_chat(c.head).unwrap().is_some());
    let back = deleted.map(|id| s.restore_view(id).unwrap());
    assert_eq!(back, [true, false], "only its own deleted card is gone");
    assert_eq!(
        s.view_changes().get(&deleted[1]),
        None,
        "a card that is gone has no changes"
    );
    let versions = |id| s.get_view(id).unwrap().unwrap().item.versions;
    let changes = |id| s.view_changes().get(&id).copied();
    for id in own {
        assert_eq!((versions(id), changes(id)), (vec![], Some(1)));
    }
    for id in others {
        assert_eq!((versions(id), changes(id)), (vec!["old".into()], None));
    }
}

#[test]
fn a_purged_reply_leaves_its_figures_to_the_chats_they_are_linked_to() {
    let c = hidden_chat();
    let s = c.store();
    let node = |role| {
        let made = s.insert_node(c.project, None, role, NodeStatus::Done, Default::default());
        made.unwrap().id
    };
    let delete = |id: NodeId| {
        s.db()
            .execute("UPDATE nodes SET deleted_at = 1 WHERE id = ?1", [id])
            .unwrap();
    };
    let [other, gone] = [Role::User, Role::Assistant].map(node);
    let figure = |linked| {
        let item = json!({"kind": "figure", "title": "f", "text": "new", "versions": ["old"],
            "node_id": gone});
        let made = s.insert_view(c.project, None, linked, ViewState::Open, from_json(item));
        made.unwrap().id
    };
    let [here, there] = [figure(Some(c.last_reply)), figure(Some(other))];
    let item = |id| s.get_view(id).unwrap().unwrap().item;
    let changes = |id| s.view_changes().get(&id).copied();
    delete(gone);
    s.purge_deleted(2).unwrap();
    assert_eq!([here, there].map(|id| item(id).node_id), [None, None]);
    assert_eq!([here, there].map(changes), [Some(1), Some(1)]);

    let stranger = node(Role::User);
    assert_ne!(stranger, gone, "a purged id is not given again");
    delete(stranger);
    assert!(s.erase_chat(stranger).unwrap().is_some());
    assert_eq!([here, there].map(|id| item(id).versions.len()), [1, 1]);
    assert!(s.erase_chat(c.head).unwrap().is_some());
    assert_eq!([here, there].map(|id| item(id).versions.len()), [0, 1]);
}

#[test]
fn an_erase_says_when_the_log_could_not_be_emptied() {
    let c = hidden_chat();
    let reader = rusqlite::Connection::open(&c.db as &Path).unwrap();
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM nodes")
        .unwrap();
    c.store()
        .db()
        .busy_timeout(std::time::Duration::ZERO)
        .unwrap();
    let e = c.store().erase_chat(c.head).unwrap_err().to_string();
    assert!(e.contains("another program"), "{e}");
    drop(reader);
    let mut views = c.store().list_views(c.project).unwrap();
    views.retain(|v| v.item.kind == ViewKind::Figure);
    let figures: Vec<_> = views.iter().map(|v| v.id).collect();
    assert_eq!(figures.len(), 2);
    let asked_again = c.store().erase_chat(c.head).unwrap().unwrap();
    assert_eq!(sorted(asked_again.rewritten_cards), figures);
    assert_eq!(c.words_in_the_files(), *c.shown.borrow());
}

fn sorted(mut cards: Vec<ViewId>) -> Vec<ViewId> {
    cards.sort_unstable();
    cards
}

fn finds_attempts_without_reading_every_message(db: &rusqlite::Connection, sql: &str) {
    let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    let steps = plan.query_map([1], |r| r.get::<_, String>(3)).unwrap();
    let steps: Vec<_> = steps.map(Result::unwrap).collect();
    let by_attempt =
        |s: &String| s.starts_with("SEARCH n ") && s.contains("nodes_by_first_attempt (");
    assert!(steps.iter().any(by_attempt), "{steps:#?}");
    let reads_all = |s: &&String| s.starts_with("SCAN n");
    assert_eq!(steps.iter().find(reads_all), None, "{steps:#?}");
}

#[test]
fn an_erase_gathers_a_chat_without_reading_every_message_for_each_one() {
    let c = hidden_chat();
    let db = c.store().db();
    gather(&db, THE_CHAT, c.head).unwrap();
    finds_attempts_without_reading_every_message(&db, &gather_sql(THE_CHAT));
}

#[test]
fn the_messages_around_a_progress_card_are_found_without_reading_every_message() {
    let c = hidden_chat();
    finds_attempts_without_reading_every_message(&c.store().db(), &messages_of_chat_sql());
}

#[test]
fn a_figure_cannot_hide_its_older_texts_from_an_erase_as_a_note() {
    let c = hidden_chat();
    let s = c.store();
    let node = |role, parent| c.add(parent, role, NodeContent::default()).id;
    let chat = node(Role::User, None);
    let reply = node(Role::Assistant, Some(chat));
    let elsewhere = node(Role::User, None);
    let figure = c.card(
        Some(reply),
        json!({"kind": "figure", "title": "f", "text": "new", "versions": [c.word("before")]}),
    );
    let about = NewAside {
        question: "bluer",
        figure: Some((figure.id, &[c.attach("askedabout")])),
        ..Default::default()
    };
    s.insert_aside_as(None, c.project, Some(elsewhere), None, about)
        .unwrap();
    let older = ["askedabout", "askedaboutname", "before"].map(str::to_owned);
    let older = BTreeSet::from(older);
    assert!(c.words_in_the_files().is_superset(&older));

    let mut seen = views::Seen::new();
    views::list(&c.app, c.project, &mut seen).unwrap();
    let note = views::Patch {
        item: Some(from_json(
            json!({"kind": "note", "title": "f", "text": "new"}),
        )),
        ..Default::default()
    };
    let changed = views::update(&c.app, figure.id, note, &mut seen);
    s.soft_delete_node(chat).unwrap();
    assert!(s.erase_chat(chat).unwrap().is_some());
    let left = c.words_in_the_files();
    assert_eq!(left.intersection(&older).count(), 0, "{left:?}");
    assert_eq!(changed.unwrap_err().code, ErrorCode::BadRequest);
}

#[test]
fn an_erase_and_a_purge_name_the_cards_they_changed() {
    let c = hidden_chat();
    let s = c.store();
    let add = |role, parent| c.add(parent, role, NodeContent::default()).id;
    let chat = add(Role::User, None);
    let reply = add(Role::Assistant, Some(chat));
    let figure = |of: NodeId| {
        let item = json!({"kind": "figure", "title": "f", "text": "new", "versions": ["old"],
            "node_id": of});
        c.card(None, item).id
    };
    let [first, second, gone] = [reply; 3].map(figure);
    figure(add(Role::User, None));
    c.card(Some(reply), json!({"kind": "note", "title": "n"}));
    s.soft_delete_view(gone).unwrap();
    s.soft_delete_node(chat).unwrap();

    let erased = s.erase_chat(chat).unwrap().unwrap();
    assert_eq!(sorted(erased.rewritten_cards), [first, second]);
    assert!(s.get_view(gone).unwrap().is_none());

    let gone = figure(reply);
    s.soft_delete_view(gone).unwrap();
    (s.db())
        .execute("UPDATE nodes SET deleted_at = 1 WHERE id = ?1", [chat])
        .unwrap();
    (s.db())
        .execute("UPDATE views SET deleted_at = 1 WHERE id = ?1", [gone])
        .unwrap();
    let purged = s.purge_deleted(2).unwrap();
    assert_eq!(purged.rows, 2);
    assert_eq!(sorted(purged.rewritten_cards), [first, second]);
}

struct WipedChat {
    c: Chat,
    other: NodeId,
    its_figure: ViewId,
    drawn_by_it: ViewId,
    linked_to_it: ViewId,
    note: ViewId,
    progress: ViewId,
}

impl WipedChat {
    fn new() -> WipedChat {
        let c = hidden_chat();
        let s = c.store();
        assert!(s.restore_node(c.head).unwrap());
        let other = c.add(None, Role::User, NodeContent::default()).id;
        let figure = |text: String, older: String| json!({"kind": "figure", "title": "f", "text": text, "versions": [older]});
        let its_figure = figure(c.stays("itsfigure"), c.word("olderits"));
        let its_figure = c.card(Some(c.last_reply), its_figure).id;
        let linked = figure(c.stays("othersfigure"), c.stays("olderothers"));
        let linked = s.insert_view(
            c.project,
            Some(other),
            Some(c.head),
            ViewState::Open,
            from_json(linked),
        );
        linked.unwrap();
        let about = NewAside {
            question: "bluer",
            figure: Some((its_figure, &[c.attach("askedofits")])),
            ..Default::default()
        };
        s.insert_aside_as(None, c.project, Some(other), None, about)
            .unwrap();
        let progress = json!({"kind": "progress", "title": "p"});
        let progress = c.card(Some(c.last_reply), progress).id;
        let the_card = |text: &str| {
            let views = s.list_views(c.project).unwrap();
            let text = format!("{MARK}{text} ");
            let mut there = views.iter().filter(|v| v.item.text.as_ref() == Some(&text));
            there.next().unwrap().id
        };
        let [drawn_by_it, linked_to_it, note] =
            ["figure", "linkedfigure", "livingcard"].map(the_card);
        for goes_to_the_heir in ["collection", "repo", "windowsetting", "lastplan"] {
            c.stays(goes_to_the_heir);
        }
        assert!(s.wipe(c.head, 1).unwrap().is_some());
        WipedChat {
            other,
            its_figure,
            drawn_by_it,
            linked_to_it,
            note,
            progress,
            c,
        }
    }

    fn figures(&self) -> [ViewId; 3] {
        [self.drawn_by_it, self.linked_to_it, self.its_figure]
    }

    fn change(&self, id: ViewId, change: impl Fn(&mut View)) -> View {
        let mut card = self.c.store().get_view(id).unwrap().unwrap();
        change(&mut card);
        self.c.store().save_view(&mut card).unwrap();
        card
    }

    fn assert_erase_leaves_what_is_shown(&self, what: &str) {
        let c = &self.c;
        let before = c.words_in_the_files();
        let unseen: Vec<_> = c.planted.borrow().difference(&before).cloned().collect();
        assert_eq!(unseen, [""; 0], "{what}: planted, but not in the files");
        assert!(c.store().erase_chat(c.head).unwrap().is_some());
        assert_eq!(c.words_in_the_files(), *c.shown.borrow(), "{what}");
    }
}

#[test]
fn a_wiped_chat_leaves_only_what_its_cards_show() {
    WipedChat::new().assert_erase_leaves_what_is_shown("as the wipe left it");

    let w = WipedChat::new();
    for id in w.figures() {
        w.change(id, |card| card.linked_id = Some(w.other));
    }
    w.assert_erase_leaves_what_is_shown("linked to another chat since");

    let w = WipedChat::new();
    let shown = w.c.stays("edited");
    let edited = w.change(w.its_figure, |card| {
        let before = card.item.text.replace(shown.clone());
        card.item.versions.insert(0, before.unwrap());
    });
    w.c.shown.borrow_mut().remove("itsfigure");
    let edited = json!({"event": "view_updated", "view": edited}).to_string();
    (w.c.store())
        .insert_event(None, "view_updated", &edited)
        .unwrap();
    w.assert_erase_leaves_what_is_shown("edited since");

    let w = WipedChat::new();
    for id in w.figures().into_iter().chain([w.note, w.progress]) {
        assert!(w.c.store().soft_delete_view(id).unwrap());
    }
    for word in [
        "figure",
        "linkedfigure",
        "itsfigure",
        "livingcard",
        "lastplan",
    ] {
        w.c.shown.borrow_mut().remove(word);
    }
    w.assert_erase_leaves_what_is_shown("deleted since");
    for id in w.figures().into_iter().chain([w.note, w.progress]) {
        assert!(!w.c.store().restore_view(id).unwrap(), "{id} is gone");
    }
}

#[test]
fn an_erased_wipe_names_its_cards() {
    let w = WipedChat::new();
    let s = w.c.store();
    w.change(w.linked_to_it, |card| card.linked_id = Some(w.other));
    for time in ["once", "twice"] {
        let erased = s.erase_chat(w.c.head).unwrap().unwrap();
        assert_eq!(
            sorted(erased.rewritten_cards),
            sorted(w.figures().into()),
            "{time}"
        );
    }
    assert!(s.soft_delete_view(w.its_figure).unwrap());
    let erased = s.erase_chat(w.c.head).unwrap().unwrap();
    let left = sorted(vec![w.drawn_by_it, w.linked_to_it]);
    assert_eq!(sorted(erased.rewritten_cards), left, "one is deleted");
}

#[test]
fn a_living_branch_at_the_first_message_of_an_erased_chat_keeps_its_shells() {
    let (_dir, s, head, _) = chat_with_branches_at_its_first_message();
    let living = "SELECT r.id FROM nodes b JOIN nodes r ON r.parent_id = b.id
                  WHERE b.deleted_at IS NULL AND b.parent_id IS NULL";
    let living: NodeId = (s.db()).query_row(living, [], |r| r.get(0)).unwrap();
    let reply = s.get_node(living).unwrap().unwrap();
    let shell: Shell = from_json(json!({
        "id": 0, "project_id": reply.project_id, "chat_id": 0, "parent_node_id": living,
        "tool_call_id": "sh", "command": "sleep 9", "title": "waits", "status": "running",
        "started_at": 1,
    }));
    let shell = s.insert_shell(&shell, "native").unwrap();
    assert_eq!(shell.chat_id, head);
    assert!(s.erase_chat(head).unwrap().is_some());
    assert_eq!(s.shell(shell.id).unwrap(), Some(shell));
    assert!(s.purge_deleted(i64::MAX).unwrap().rows > 0);
    assert_eq!(
        s.shells(head).unwrap(),
        [],
        "with the message it is filed at"
    );
}

#[test]
fn every_table_is_erased_or_known_to_hold_no_words_of_a_chat() {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(&dir.path().join("canvas.db")).unwrap();
    let known =
        |t: &String| ERASED.contains(&t.as_str()) || WITHOUT_WORDS_OF_A_CHAT.contains(&t.as_str());
    let mut new = tables(&s);
    let all = new.len();
    new.retain(|t| !known(t));
    assert!(
        new.is_empty(),
        "{new:?}: does a row hold what was said in a chat? Then erase it in `Store::erase_chat`, plant \
         a word in `hidden_chat` and add the table to ERASED. If not, add it to \
         WITHOUT_WORDS_OF_A_CHAT."
    );
    let listed = ERASED.len() + WITHOUT_WORDS_OF_A_CHAT.len();
    assert_eq!(all, listed, "a list names a table that is gone, or twice");
}
