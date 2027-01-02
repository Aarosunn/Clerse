use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use clerse_daemon::{Config, Handle, start};
use clerse_protocol::{
    Aside, Call, Driver, ErrorCode, Event, FolderAnswered, FolderChoice, Node, NodeId, NodeStatus,
    Outcome, PermissionMode, ProjectId, Role, RpcError, ServerMsg, View, ViewId, ViewItem,
    ViewKind, ViewState,
};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::app::client::{Finder, Incoming};
use crate::app::workbench::Workbench;
use crate::chat::live::Live;
use crate::section_restart_tests::{Client, config};
use crate::state::Model;
use crate::viewer::{find_tool, open_tool};

const READS_TWICE: &str = "read it";

fn claude(dir: &std::path::Path) -> PathBuf {
    let file = dir.join("proj/a.md");
    let call = |id: &str| {
        let input = json!({"file_path": file});
        json!({"type": "assistant", "message": {"role": "assistant", "content":
            [{"type": "tool_use", "id": id, "name": "Read", "input": input}]}})
    };
    let heard = |id: &str| {
        json!({"type": "user", "message": {"role": "user", "content":
            [{"type": "tool_result", "tool_use_id": id, "content": "1\told"}]}})
    };
    let said = json!({"type": "assistant", "message": {"role": "assistant", "content":
        [{"type": "text", "text": "ok"}]}});
    let result = json!({"type": "result", "subtype": "success", "is_error": false,
        "result": "ok", "session_id": "SESSION", "total_cost_usd": 0.0});
    let init = json!({"type": "system", "subtype": "init", "session_id": "SESSION",
        "model": "claude-haiku-5-5"});
    let lines = |all: &[&serde_json::Value]| -> String {
        let quoted = all.iter().map(|v| format!("say '{v}'\n"));
        quoted.collect()
    };
    let script = format!(
        r#"#!/bin/sh
say() {{ printf '%s\n' "$1" | sed "s/SESSION/00000000-0000-4000-8000-$(printf %012d $$)/"; }}
while read -r line; do
case "$line" in
*'"subtype":"initialize"'*)
id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"'"$id"'","response":{{}}}}}}' ;;
*'{READS_TWICE}'*)
{}{}{}{}{}{}{};;
*'"type":"user"'*)
{}{}{};;
esac
done
"#,
        lines(&[&init]),
        lines(&[&call("first")]),
        lines(&[&heard("first")]),
        lines(&[&call("second")]),
        lines(&[&heard("second")]),
        lines(&[&said]),
        lines(&[&result]),
        lines(&[&init]),
        lines(&[&said]),
        lines(&[&result]),
    );
    let path = dir.join("claude");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

const SECOND: Duration = Duration::from_secs(1);

struct Window {
    wb: Entity<Workbench>,
    cx: VisualTestContext,
    heard: UnboundedReceiver<Incoming>,
}

impl Window {
    fn model<T>(&mut self, f: impl FnOnce(&mut Model) -> T) -> T {
        (self.wb).update(&mut self.cx, |t, _| f(&mut t.live_mut().unwrap().model))
    }

    fn with_live(&mut self, f: impl FnOnce(&mut Live)) {
        let wb = self.wb.clone();
        wb.update_in(&mut self.cx, |t, window, cx| t.with_live(window, cx, f));
        self.cx.run_until_parked();
    }

    fn send_all(&mut self, calls: Vec<Call>) {
        self.with_live(|l| l.send_all(calls));
    }

    fn hear(&mut self, said: Incoming) {
        let wb = self.wb.clone();
        wb.update_in(&mut self.cx, |t, window, cx| t.hear(window, cx, [said]));
        self.cx.run_until_parked();
    }

    fn wait(&mut self, by: Duration) {
        self.cx.executor().advance_clock(by);
        self.cx.run_until_parked();
    }

    fn off_the_wire(&mut self) {
        self.with_live(|l| l.conn = None);
        self.out();
    }

    fn out(&mut self) -> Vec<Call> {
        let mut calls = self.wb.update(&mut self.cx, |t, _| {
            std::mem::take(&mut t.live_mut().unwrap().outbox)
        });
        calls.retain(|c| !matches!(c, Call::CanvasSet { .. }));
        calls
    }

    fn answer(&mut self, call: &Call, result: Result<Value, RpcError>) -> Vec<Call> {
        self.with_live(|l| {
            let next = l.model.on_response(call, result);
            l.send_all(next);
        });
        self.out()
    }

    fn stored(&mut self, update: &Call) -> Vec<Call> {
        let now = self.model(|m| as_stored(&m.views, update));
        self.answer(update, Ok(now))
    }
}

fn as_stored(views: &[View], update: &Call) -> Value {
    let Call::ViewUpdate { view_id, item, .. } = update else {
        panic!("{update:?}")
    };
    let mut view = views.iter().find(|v| v.id == *view_id).unwrap().clone();
    view.item = item.clone().unwrap();
    json!(view)
}

fn text_of(update: &Call) -> &str {
    match update {
        Call::ViewUpdate {
            item: Some(item), ..
        } => item.text.as_deref().unwrap(),
        other => panic!("{other:?}"),
    }
}

struct Desk {
    dir: tempfile::TempDir,
    rt: tokio::runtime::Runtime,
    daemon: Option<Handle>,
}

impl Desk {
    fn new() -> Desk {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["proj", "second"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        let config = Config {
            claude_bin: claude(dir.path()),
            ..config(dir.path())
        };
        let daemon = Some(rt.block_on(start(config)).expect("the daemon starts"));
        let desk = Desk { dir, rt, daemon };
        desk.write("old");
        desk
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("proj/a.md")
    }

    fn write(&self, text: &str) {
        std::fs::write(self.file(), text).unwrap();
    }

    fn window(&self, cx: &mut TestAppContext) -> Window {
        let socket = self.dir.path().join("run/clerse.sock");
        let found = Finder::default().find(&socket, None);
        let (conn, heard) = found.unwrap_or_else(|e| panic!("{e:?}"));
        let mut model = Model::new("/w");
        let folder = self.dir.path().join("proj");
        model.start_in_folder(folder.display().to_string());
        cx.update(crate::app::bind_keys);
        let window = cx.add_window(|w, cx| Workbench::with_model(model, w, cx));
        let wb = window.root(cx).unwrap();
        let cx = VisualTestContext::from_window(window.into(), cx);
        let mut w = Window { wb, cx, heard };
        w.with_live(|l| {
            l.conn = Some(conn);
            let calls = l.model.on_connected();
            l.send_all(calls);
        });
        self.until(&mut w, |l| l.model.ready() && l.model.views_read());
        w
    }

    fn until(&self, w: &mut Window, there: impl Fn(&Live) -> bool) {
        while !(w.wb).update(&mut w.cx, |t, _| there(t.live_mut().unwrap())) {
            let next =
                async { tokio::time::timeout(Duration::from_secs(20), w.heard.next()).await };
            let msg = self.rt.block_on(next).expect("the daemon goes on");
            w.hear(msg.expect("the daemon is there"));
        }
    }

    fn answered(&self, w: &mut Window) {
        self.until(w, |l| l.conn.as_ref().unwrap().unanswered().count() == 0);
    }

    fn ask(&self, w: &mut Window, call: Call) {
        w.send_all(vec![call]);
        self.answered(w);
    }

    fn new_chat(&self, w: &mut Window) -> NodeId {
        self.new_under(w, None)
    }

    fn new_under(&self, w: &mut Window, parent_id: Option<NodeId>) -> NodeId {
        let project_id = w.model(|m| m.project.unwrap());
        self.ask(
            w,
            Call::BranchCreate {
                project_id,
                parent_id,
                message_id: None,
                options: Default::default(),
                repos: None,
            },
        );
        w.model(|m| m.nodes.iter().map(|n| n.id).max().unwrap())
    }

    fn dock(&self, w: &mut Window, view_id: ViewId, chat: Option<NodeId>) {
        let call = json!({"method": "view.update", "params":
            {"view_id": view_id, "linked_id": chat, "unlink": chat.is_none()}});
        self.ask(w, serde_json::from_value(call).unwrap());
    }

    fn send(&self, w: &mut Window, from: NodeId, text: &str) -> (NodeId, Vec<String>) {
        w.wait(SECOND);
        let newest = w.model(|m| m.nodes.iter().map(|n| n.id).max().unwrap());
        w.with_live(|l| {
            let calls = l.model.submit_to(from, text);
            l.send_all(calls);
        });
        let reply = |l: &Live| {
            let mut new = l.model.nodes.iter().filter(|n| n.id > newest);
            let ended =
                new.find(|n| n.role == Role::Assistant && n.status != NodeStatus::Streaming)?;
            assert_eq!(ended.status, NodeStatus::Done, "{:?}", ended.content.error);
            Some((ended.id, ended.parent_id.unwrap()))
        };
        self.until(w, |l| reply(l).is_some());
        self.answered(w);
        let (reply, asked) = (w.wb).update(&mut w.cx, |t, _| reply(t.live_mut().unwrap()).unwrap());
        let asked = w.model(|m| m.message(asked).unwrap().clone());
        let mut c = Client::connect(self.dir.path());
        let texts = (asked.content.attachments.iter())
            .map(|a| c.call(Call::AttachmentGet { id: a.id }))
            .map(|a| a["data"].as_str().unwrap().to_string());
        (reply, texts.collect())
    }

    fn card_of_a_read(&self, w: &mut Window) -> (NodeId, ViewId) {
        let chat = self.new_chat(w);
        self.card_read_in(w, chat)
    }

    fn card_read_in(&self, w: &mut Window, chat: NodeId) -> (NodeId, ViewId) {
        let (reply, sent) = self.send(w, chat, READS_TWICE);
        assert_eq!(sent, [""; 0]);
        w.with_live(|l| {
            let calls = open_tool(&l.model, reply, 0);
            l.send_all(calls);
        });
        self.answered(w);
        let card = w.model(|m| find_tool(m, reply, 0).expect("the row has its card"));
        (reply, card)
    }

    fn heard_reply(&self, w: &mut Window, at: NodeId) {
        self.until(w, |l| {
            let there = l.model.message(at);
            there.is_some_and(|n| n.status == NodeStatus::Done)
        });
    }

    fn stored_views(&self, project_id: ProjectId) -> Vec<View> {
        let list = Client::connect(self.dir.path()).call(Call::ViewList { project_id });
        serde_json::from_value(list).unwrap()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        if let Some(daemon) = self.daemon.take() {
            self.rt.block_on(daemon.shutdown());
        }
    }
}

#[gpui::test]
fn a_docked_md_card_brings_the_text_it_shows_once_and_its_rows_still_open_it(
    cx: &mut TestAppContext,
) {
    let desk = Desk::new();
    let w = &mut desk.window(cx);
    let (reply, card) = desk.card_of_a_read(w);
    let other = desk.new_chat(w);

    desk.write("new\n");
    let (at, sent) = desk.send(w, other, "not docked");
    assert_eq!(sent, [""; 0], "it is not docked");
    desk.dock(w, card, Some(other));
    let (at, sent) = desk.send(w, at, "docked");
    assert_eq!(sent, ["new\n"]);
    let (at, sent) = desk.send(w, at, "as it was");
    assert_eq!(sent, [""; 0], "nothing changed");

    for row in [0, 1] {
        let (found, calls) = w.model(|m| (find_tool(m, reply, row), open_tool(m, reply, row)));
        assert_eq!((found, calls), (Some(card), vec![]), "{row}: it is open");
    }

    desk.write("newer");
    let (at, sent) = desk.send(w, at, "changed");
    assert_eq!(sent, ["newer"]);

    desk.write("newest");
    desk.dock(w, card, None);
    let (_, sent) = desk.send(w, at, "taken out");
    assert_eq!(sent, [""; 0], "it is not docked any more");

    let own = w.model(|m| m.root_of(reply));
    desk.dock(w, card, own);
    let (_, sent) = desk.send(w, reply, "to its own chat");
    assert_eq!(sent, ["newest"], "the chat that made it read another text");
}

#[gpui::test]
fn a_md_card_docked_in_the_chat_that_read_it_brings_its_text_once_after_each_change(
    cx: &mut TestAppContext,
) {
    let desk = Desk::new();
    let w = &mut desk.window(cx);
    let (at, card) = desk.card_of_a_read(w);
    let own = w.model(|m| m.root_of(at));
    desk.dock(w, card, own);
    let (at, sent) = desk.send(w, at, "as it was read");
    assert_eq!(sent, [""; 0], "Claude read it");

    desk.write("old\nand my words\n");
    let (at, sent) = desk.send(w, at, "look at my edit");
    assert_eq!(sent, ["old\nand my words\n"]);
    let (at, sent) = desk.send(w, at, "and now");
    assert_eq!(sent, [""; 0], "it was sent");

    desk.write("old");
    let (_, sent) = desk.send(w, at, "changed back");
    assert_eq!(sent, ["old"]);
}

#[gpui::test]
fn a_md_card_docked_in_the_chat_that_read_it_brings_its_text_after_a_wipe(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let w = &mut desk.window(cx);
    let (at, card) = desk.card_of_a_read(w);
    let own = w.model(|m| m.root_of(at)).unwrap();
    desk.dock(w, card, Some(own));
    desk.write("my words");
    let (_, sent) = desk.send(w, at, "look at my edit");
    assert_eq!(sent, ["my words"]);

    let wipe = Call::ChatWipe {
        node_id: own,
        keep_window: true,
        now: false,
    };
    desk.ask(w, wipe);
    let docked_in = |l: &Live| l.model.views.iter().find(|v| v.id == card)?.linked_id;
    desk.until(w, |l| docked_in(l).is_some_and(|chat| chat != own));
    let new = w.model(|m| m.views.iter().find(|v| v.id == card).unwrap().linked_id);
    let (at, sent) = desk.send(w, new.unwrap(), "what do you see");
    assert_eq!(sent, ["my words"], "the new chat has read nothing");
    let (_, sent) = desk.send(w, at, "and now");
    assert_eq!(sent, [""; 0], "it was sent");
}

#[gpui::test]
fn a_docked_md_card_brings_what_it_held_when_its_file_is_gone_and_nothing_of_an_empty_one(
    cx: &mut TestAppContext,
) {
    let desk = Desk::new();
    let w = &mut desk.window(cx);
    let (_, card) = desk.card_of_a_read(w);
    let other = desk.new_chat(w);
    desk.dock(w, card, Some(other));

    desk.write("last");
    let (at, sent) = desk.send(w, other, "there");
    assert_eq!(sent, ["last"]);
    std::fs::remove_file(desk.file()).unwrap();
    let (at, sent) = desk.send(w, at, "gone");
    assert_eq!(sent, [""; 0], "the card shows what it held");
    let another = desk.new_chat(w);
    desk.dock(w, card, Some(another));
    let (another, sent) = desk.send(w, another, "gone, and new here");
    assert_eq!(sent, ["last"]);

    desk.write("");
    let (_, sent) = desk.send(w, another, "empty");
    assert_eq!(sent, [""; 0]);
    desk.write("back");
    desk.dock(w, card, Some(other));
    let (_, sent) = desk.send(w, at, "back");
    assert_eq!(sent, ["back"]);
}

#[gpui::test]
fn a_docked_md_file_that_is_too_long_is_cut_between_two_letters_and_says_so(
    cx: &mut TestAppContext,
) {
    let desk = Desk::new();
    let w = &mut desk.window(cx);
    let (_, card) = desk.card_of_a_read(w);
    let other = desk.new_chat(w);
    desk.dock(w, card, Some(other));
    let most = clerse_protocol::MAX_TEXT_BYTES as usize;
    let fits = "é".repeat(most / 2);
    desk.write(&fits);
    let (at, sent) = desk.send(w, other, "it fits");
    assert!(sent == [fits.clone()], "{} bytes", sent[0].len());

    desk.write(&format!("{fits}é"));
    let (at, sent) = desk.send(w, at, "too long");
    let mark = format!("\n{}", clerse_protocol::CUT_MARK);
    let room = (most - mark.len()) / 2;
    assert!(sent == [format!("{}{mark}", "é".repeat(room))]);
    let (_, sent) = desk.send(w, at, "as it was");
    assert_eq!(sent.len(), 0);
}

#[gpui::test]
fn each_of_two_windows_sends_the_newest_text_and_neither_overwrites_the_others_figure(
    cx: &mut TestAppContext,
) {
    let desk = Desk::new();
    let one = &mut desk.window(cx);
    let (_, card) = desk.card_of_a_read(one);
    let other = desk.new_chat(one);
    desk.dock(one, card, Some(other));
    let project_id = one.model(|m| m.project.unwrap());
    let figure = |text: &str| ViewItem {
        kind: ViewKind::Figure,
        title: "a figure".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(text.into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let made = json!({"method": "view.create", "params":
        {"project_id": project_id, "item": figure("<p>first</p>")}});
    desk.ask(one, serde_json::from_value(made).unwrap());
    let drawing = one.model(|m| m.views.iter().map(|v| v.id).max().unwrap());
    let change = |text: &str| crate::viewer::item_call(drawing, figure(text));
    let two = &mut desk.window(cx);

    desk.write("first");
    let (at, sent) = desk.send(one, other, "from one");
    assert_eq!(sent, ["first"]);
    desk.heard_reply(two, at);
    desk.ask(two, change("<p>of two</p>"));
    desk.write("second");
    two.model(|m| m.status.clear());
    let (at, sent) = desk.send(two, at, "from two");
    assert_eq!(sent, ["second"]);
    assert_eq!(two.model(|m| m.status.clone()), "", "nothing went wrong");

    desk.heard_reply(one, at);
    desk.write("third");
    one.model(|m| m.status.clear());
    let (_, sent) = desk.send(one, at, "from one again");
    assert_eq!(sent, ["third"]);
    assert_eq!(one.model(|m| m.status.clone()), "", "nothing went wrong");
    desk.ask(one, change("<p>made from the first</p>"));
    let stored = desk.stored_views(project_id);
    let stored = stored.iter().find(|v| v.id == drawing).unwrap();
    assert_eq!(stored.item.text.as_deref(), Some("<p>of two</p>"));
}

#[gpui::test]
fn a_docked_md_card_brings_its_file_when_the_branch_that_read_it_was_deleted(
    cx: &mut TestAppContext,
) {
    let desk = Desk::new();
    let w = &mut desk.window(cx);
    let chat = desk.new_chat(w);
    let (at, _) = desk.send(w, chat, "hello");
    let branch = desk.new_under(w, Some(at));
    let (reply, card) = desk.card_read_in(w, branch);
    let other = desk.new_chat(w);
    desk.dock(w, card, Some(other));
    desk.ask(w, Call::NodeDelete { node_id: branch });
    desk.until(w, |l| l.model.message(reply).is_none());
    desk.write("shown");
    let (_, sent) = desk.send(w, other, "go");
    assert_eq!(sent, ["shown"], "the card still shows the file");
}

#[gpui::test]
fn a_docked_md_card_that_another_window_changed_and_deleted_stays_deleted(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let w = &mut desk.window(cx);
    let (_, card) = desk.card_of_a_read(w);
    let other = desk.new_chat(w);
    desk.dock(w, card, Some(other));
    let project_id = w.model(|m| m.project.unwrap());

    let theirs = desk.stored_views(project_id).remove(0);
    let item = ViewItem {
        text: Some("theirs".into()),
        tool_use_id: None,
        ..theirs.item
    };
    let mut two = Client::connect(desk.dir.path());
    two.call(crate::viewer::item_call(card, item));
    desk.write("new");
    w.wait(SECOND);
    w.send_all(vec![message(other)]);
    let mut before_it_is_heard = vec![];
    loop {
        let next = async { tokio::time::timeout(Duration::from_secs(20), w.heard.next()).await };
        let msg = desk.rt.block_on(next).expect("the store is refused");
        let msg = msg.expect("the daemon is there");
        let refused = matches!(&msg, Incoming::Msg(m) if matches!(&**m,
            ServerMsg::Response(r) if matches!(r.outcome, Outcome::Error(_))));
        before_it_is_heard.push(msg);
        if refused {
            break;
        }
    }
    two.call(Call::ViewDelete { view_id: card });
    for msg in before_it_is_heard {
        w.hear(msg);
    }
    desk.until(w, |l| {
        let done = |n: &Node| n.role == Role::Assistant && n.status == NodeStatus::Done;
        let of_the_chat = |n: &Node| l.model.root_of(n.id) == Some(other);
        l.model.nodes.iter().any(|n| done(n) && of_the_chat(n))
    });
    let attached = w.model(|m| {
        let asked = m.nodes.iter().filter(|n| m.root_of(n.id) == Some(other));
        asked.map(|n| n.content.attachments.len()).sum::<usize>()
    });
    assert_eq!(attached, 0, "it is gone");
    assert_eq!(desk.stored_views(project_id), [], "and stays so");
}

fn message(node_id: NodeId) -> Call {
    Call::TurnSend {
        node_id,
        prompt: "go".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    }
}

fn names(calls: &[Call]) -> Vec<String> {
    let name = |c: &Call| json!(c)["method"].as_str().unwrap().to_string();
    calls.iter().map(name).collect()
}

fn docked_and_changed(desk: &Desk, cx: &mut TestAppContext) -> (Window, NodeId) {
    let mut w = desk.window(cx);
    let (_, card) = desk.card_of_a_read(&mut w);
    let other = desk.new_chat(&mut w);
    desk.dock(&mut w, card, Some(other));
    desk.write("new");
    w.wait(SECOND);
    w.off_the_wire();
    (w, other)
}

fn asked_to_store(w: &mut Window, call: Call) -> Call {
    w.send_all(vec![call]);
    let calls = w.out();
    assert_eq!(names(&calls), ["view.update"], "nothing goes before it");
    calls.into_iter().next().unwrap()
}

#[gpui::test]
fn the_text_is_stored_before_a_side_question_becomes_a_branch(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let (mut w, other) = docked_and_changed(&desk, cx);
    w.model(|m| {
        m.asides = vec![Aside {
            id: 9,
            project_id: m.project.unwrap(),
            node_id: Some(other),
            question: "why".into(),
            account_id: 1,
            status: NodeStatus::Done,
            content: Default::default(),
            created_at: 0,
            branch_node_id: None,
            view_id: None,
        }];
    });
    let branch = Call::AsideBranch { aside_id: 9 };
    let update = asked_to_store(&mut w, branch.clone());
    assert_eq!(text_of(&update), "new");
    assert_eq!(w.stored(&update), [branch]);
}

#[gpui::test]
fn a_message_waits_until_its_text_is_stored_and_what_follows_stays_behind_it(
    cx: &mut TestAppContext,
) {
    let desk = Desk::new();
    let (mut w, other) = docked_and_changed(&desk, cx);
    let update = asked_to_store(&mut w, message(other));
    let mode = Call::ChatSetMode {
        node_id: other,
        mode: PermissionMode::Bypass,
        account_id: None,
    };
    w.send_all(vec![mode.clone()]);
    assert_eq!(w.out(), [], "the message was sent in the mode before");
    assert_eq!(text_of(&update), "new");
    assert_eq!(w.stored(&update), [message(other), mode]);
}

#[gpui::test]
fn a_message_goes_without_a_card_whose_deletion_is_heard_before_the_refusal(
    cx: &mut TestAppContext,
) {
    let desk = Desk::new();
    let (mut w, other) = docked_and_changed(&desk, cx);
    let update = asked_to_store(&mut w, message(other));
    let view_id = w.model(|m| m.views[0].id);
    w.hear(Incoming::msg(ServerMsg::event(Event::ViewDeleted {
        view_id,
    })));
    let conflict = Err(RpcError::new(ErrorCode::Conflict, ""));
    assert_eq!(w.answer(&update, conflict), [message(other)]);
}

fn typed(w: &mut Window) -> String {
    w.model(|m| m.never_sent().len().to_string()) + &box_text(w)
}

fn box_text(w: &mut Window) -> String {
    w.wb.update(&mut w.cx, |t, cx| t.input.read(cx).text().to_string())
}

#[gpui::test]
fn a_message_whose_text_cannot_be_stored_is_back_in_the_text_box(cx: &mut TestAppContext) {
    let desk = Desk::new();
    for refused in [true, false] {
        let (mut w, other) = docked_and_changed(&desk, cx);
        w.with_live(|l| l.model.select(Some(other)));
        let update = asked_to_store(&mut w, message(other));
        assert_eq!(typed(&mut w), "1", "it is on its way");
        if refused {
            let full = Err(RpcError::new(ErrorCode::Internal, "the disk is full"));
            assert_eq!(names(&w.answer(&update, full)), [""; 0]);
            let status = w.model(|m| m.status.clone());
            assert!(status.contains("disk is full"), "{status}");
        } else {
            w.hear(Incoming::Closed("gone".into()));
        }
        assert_eq!(typed(&mut w), "0go", "refused: {refused}");
        desk.write("old");
    }
}

#[gpui::test]
fn a_message_the_folder_question_held_brings_the_newest_text_from_another_workspace(
    cx: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut w = desk.window(cx);
    let (_, card) = desk.card_of_a_read(&mut w);
    let other = desk.new_chat(&mut w);
    desk.dock(&mut w, card, Some(other));
    let first = w.model(|m| m.project.unwrap());
    let path = desk.dir.path().join("second").display().to_string();
    let add = json!({"method": "project.add", "params": {"path": path}});
    let second = Client::connect(desk.dir.path()).call(serde_json::from_value(add).unwrap());
    desk.until(&mut w, |l| l.model.projects.len() == 2);
    desk.answered(&mut w);
    w.off_the_wire();
    let folder = desk.dir.path().join("proj").display().to_string();
    let refused = Err(RpcError::folder_question(Driver::Claude, folder, "ask"));
    w.answer(&message(other), refused);

    let second = second["id"].as_i64().unwrap();
    w.with_live(|l| {
        l.model.open_project(second);
    });
    desk.write("newest");
    w.out();
    w.hear(Incoming::msg(ServerMsg::event(Event::FolderAnswered(
        FolderAnswered {
            project_id: first,
            path: None,
            driver: Driver::Claude,
            answer: FolderChoice::Yes,
        },
    ))));
    let calls = w.out();
    assert_eq!(names(&calls), ["view.update"]);
    assert_eq!(text_of(&calls[0]), "newest");
    let mut stored = desk.stored_views(first);
    stored.retain(|v| v.id == card);
    let stored = as_stored(&stored, &calls[0]);
    assert_eq!(w.answer(&calls[0], Ok(stored)), [message(other)]);
}

#[gpui::test]
fn a_file_of_a_card_that_is_not_drawn_is_read_after_the_click(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let (mut w, other) = docked_and_changed(&desk, cx);
    w.model(|m| m.views[0].state = ViewState::Minimised);
    w.with_live(|l| l.dirty = true);
    let wb = w.wb.clone();
    wb.update_in(&mut w.cx, |t, window, cx| {
        t.with_live(window, cx, |l| l.send_all(vec![message(other)]));
        desk.write("later");
    });
    w.cx.run_until_parked();
    let calls = w.out();
    assert_eq!(names(&calls), ["view.update"]);
    assert_eq!(text_of(&calls[0]), "later", "the click itself read nothing");
}

#[gpui::test]
fn a_card_that_is_closed_or_docked_in_another_chat_is_left_alone(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let (mut w, other) = docked_and_changed(&desk, cx);
    let first_chat = w.model(|m| m.views[0].node_id.unwrap());
    w.send_all(vec![message(first_chat)]);
    assert_eq!(names(&w.out()), ["turn.send"], "it is docked elsewhere");
    w.model(|m| m.views[0].state = ViewState::Closed);
    w.send_all(vec![message(other)]);
    assert_eq!(names(&w.out()), ["turn.send"], "it is closed");
    w.model(|m| m.views[0].state = ViewState::Minimised);
    asked_to_store(&mut w, message(other));
}
