use super::clear::{later, tell};
use super::slash_wipe::{
    BREAKS, Break, answers_all, breaks_off, breaks_off_until_the_nodes_are_read,
    sections_after_undo,
};
use super::unsent::{finds, left, opens_with, select};
use super::*;
use crate::chat::slash::{SEND_FIRST, SuggestBody};
use crate::state::unsent::{Unsent, What};
use clerse_protocol::{
    CanvasLayout, ErrorCode, Node, NodeStatus, RpcError, SectionLayout, SectionTile, TileTree,
    ViewsWindow, WaitingWipe,
};
use serde_json::Value;
use std::collections::BTreeSet;

const DAY: &str = "wiped: gone for good in 24 hours";
const BUSY: &str = "A reply is running in this chat. Stop it or wait for it, then wipe the chat.";
const NONE_MATCHES: &str = "No chat matches";
const GET: Call = Call::CanvasGet { project_id: 1 };
const NODES: Call = Call::NodeList { project_id: 1 };

type View<'a> = &'a mut VisualTestContext;

fn wipe(node_id: NodeId) -> Call {
    Call::ChatWipe {
        node_id,
        keep_window: false,
        now: false,
    }
}

fn unwipe(wipe_id: i64) -> Call {
    Call::ChatUnwipe { wipe_id }
}

fn session(chat: NodeId) -> String {
    format!("0f0e0d0c-1111-4222-8333-{chat:012x}")
}

fn talk(first: NodeId, above: Option<NodeId>, at: i64, title: &str) -> [Node; 2] {
    let mut asks = said(first, above, Role::User, title);
    let mut says = said(first + 1, Some(first), Role::Assistant, "an answer");
    if above.is_some() {
        asks = heads_branch(asks);
    }
    asks.created_at = at;
    says.created_at = at + 1;
    says.claude_session_id = Some(session(first));
    [asks, says]
}

fn cut_from(mut chat: [Node; 2], head: NodeId) -> [Node; 2] {
    chat[0].content.detached_from = Some(head);
    chat
}

fn sent_again(nodes: &mut Vec<Node>, first: NodeId, text: &str) {
    let was = nodes.iter_mut().find(|n| n.id == first).unwrap();
    was.content.replaced = true;
    let (above, at) = (was.parent_id, was.created_at);
    let mut again = talk(first + 2, None, at, text);
    again[0].parent_id = above;
    again[0].content.resend_of = Some(first);
    nodes.extend(again);
}

fn draft(id: NodeId) -> Node {
    let mut n = node(id, None, Role::User);
    n.status = NodeStatus::Draft;
    n
}

#[derive(Clone)]
struct Daemon {
    nodes: Vec<Node>,
    layout: CanvasLayout,
    wiped: Vec<(i64, NodeId, NodeId, Vec<Node>)>,
    next: i64,
}

impl Daemon {
    fn heads(n: &Node) -> bool {
        n.parent_id.is_none() || n.content.branch_head
    }

    fn head_of(&self, id: NodeId) -> NodeId {
        let n = self.nodes.iter().find(|n| n.id == id).unwrap();
        match Self::heads(n) {
            true => id,
            false => self.head_of(n.parent_id.unwrap()),
        }
    }

    fn event(&self, (id, chat, heir): (i64, NodeId, NodeId), undone: bool) -> Event {
        let stands = |id: &NodeId| self.nodes.iter().any(|n| n.id == *id);
        let root = chat - chat % 10;
        Event::ChatWiped {
            wipe_id: id,
            project_id: 1,
            node_id: chat,
            heir_id: heir,
            undone,
            chats: [root].into_iter().filter(stands).collect(),
            canvases: vec![1],
        }
    }

    fn wipes(&mut self, chat: NodeId) -> (Value, Event) {
        let window: BTreeSet<NodeId> = (self.nodes.iter().map(|n| n.id))
            .filter(|&id| self.head_of(id) == chat)
            .collect();
        let hangs = |n: &Node| {
            !window.contains(&n.id) && n.parent_id.is_some_and(|p| window.contains(&p))
                || n.content.detached_from == Some(chat)
        };
        assert!(
            !self.nodes.iter().any(hangs),
            "{chat} leaves an empty window"
        );
        let gone = self.nodes.extract_if(.., |n| window.contains(&n.id));
        let gone: Vec<Node> = gone.collect();
        let (id, heir) = (self.next, 1000 + self.next);
        self.next += 1;
        self.wiped.push((id, chat, heir, gone));
        let answer = json!({"wipe_id": id, "heir_id": heir});
        (answer, self.event((id, chat, heir), false))
    }

    fn brings_back(&mut self, wipe: i64) -> Event {
        let i = self.wiped.iter().position(|w| w.0 == wipe).unwrap();
        let (id, chat, heir, nodes) = self.wiped.remove(i);
        let above = nodes[0].parent_id;
        let stands = above.is_none_or(|p| self.nodes.iter().any(|n| n.id == p));
        assert!(stands, "{chat} would come back under a wiped chat");
        self.nodes.extend(nodes);
        self.nodes.sort_by_key(|n| n.id);
        self.event((id, chat, heir), true)
    }

    fn canvas(&self) -> CanvasLayout {
        let mut layout = self.layout.clone();
        let stands = |s: &SectionLayout| self.wiped.iter().all(|(_, chat, ..)| *chat != s.root);
        layout.sections.retain(stands);
        layout
    }

    fn saves_40(
        &mut self,
        wb: &Entity<Workbench>,
        cx: View,
        section: SectionLayout,
        label: Option<&str>,
    ) {
        self.layout.sections = vec![section];
        let calls = on_model(wb, cx, |m| m.set_layout(self.layout.clone(), label));
        assert_eq!(calls.len(), 1);
        answer(wb, cx, &calls[0], Ok(json!(null)));
    }

    fn breaks_off(&self, wb: &Entity<Workbench>, cx: View, how: Break) {
        let now = (self.nodes.clone(), &self.waiting()[..], &self.canvas());
        breaks_off(wb, cx, how, now);
    }

    fn breaks_off_and_40_stays(
        &self,
        wb: &Entity<Workbench>,
        cx: View,
        how: Break,
        stood: [f32; 4],
    ) {
        let now = (self.nodes.clone(), &self.waiting()[..], &self.canvas());
        for (call, says) in breaks_off_until_the_nodes_are_read(wb, cx, how, now) {
            if !matches!(how, Break::OtherFolder) {
                assert_eq!(place_of(wb, cx, 40), stood, "{how:?}, before {call:?}");
            }
            answer(wb, cx, &call, Ok(says));
        }
        assert_eq!(place_of(wb, cx, 40), stood, "{how:?}, all is read");
    }

    fn breaks_off_and_undoes_once_the_canvas_is_read(
        &self,
        wb: &Entity<Workbench>,
        cx: View,
        how: Break,
        moved: [f32; 4],
    ) -> Vec<Vec<SectionLayout>> {
        let now = (self.nodes.clone(), &self.waiting()[..], &self.canvas());
        let mut rest = breaks_off_until_the_nodes_are_read(wb, cx, how, now);
        let canvas = rest.iter().position(|(call, _)| *call == GET).unwrap();
        let late = rest.split_off(canvas + 1);
        answers_all(wb, cx, rest);
        assert_eq!(place_of(wb, cx, 40), moved, "{how:?}, the canvas is read");
        let back = sections_after_undo(wb, cx);
        let stood = place_of(wb, cx, 40);
        answers_all(wb, cx, late);
        assert_eq!(place_of(wb, cx, 40), stood, "{how:?}, all is read");
        back
    }

    fn waiting(&self) -> Vec<WaitingWipe> {
        let waits = |(id, chat, heir, _): &(i64, NodeId, NodeId, Vec<Node>)| WaitingWipe {
            wipe_id: *id,
            node_id: *chat,
            heir_id: *heir,
            project_id: 1,
            title: None,
            wiped_at: 0,
            erase_at: 1,
        };
        self.wiped.iter().map(waits).collect()
    }

    fn reads(&self, wb: &Entity<Workbench>, cx: View) {
        let calls: Vec<Call> = wb.update(cx, |t, _| {
            let out = &mut t.live_mut().unwrap().outbox;
            let read = |c: &mut Call| matches!(c, Call::CanvasGet { .. } | Call::ChatNodes { .. });
            out.extract_if(.., read).collect()
        });
        for call in calls {
            let says = match &call {
                Call::ChatNodes { node_id } => {
                    let of = |n: &&Node| n.id - n.id % 10 == *node_id;
                    let nodes: Vec<&Node> = self.nodes.iter().filter(of).collect();
                    if nodes.is_empty() {
                        self.has_no(*node_id, wb, cx);
                        continue;
                    }
                    json!({"chat_id": node_id, "nodes": nodes})
                }
                _ => json!(self.canvas()),
            };
            answer(wb, cx, &call, Ok(says));
        }
    }

    fn has_no(&self, node_id: NodeId, wb: &Entity<Workbench>, cx: View) {
        let gone = RpcError::new(ErrorCode::NotFound, "no such chat");
        answer(wb, cx, &Call::ChatNodes { node_id }, Err(gone));
        let list = Call::WipeList {};
        wb.update(cx, |t, _| {
            t.live_mut().unwrap().outbox.retain(|c| *c != list);
        });
        answer(wb, cx, &list, Ok(json!(self.waiting())));
    }

    fn does(&mut self, wb: &Entity<Workbench>, cx: View, call: &Call) {
        let (says, event) = match call {
            Call::ChatWipe { node_id, .. } => self.wipes(*node_id),
            Call::ChatUnwipe { wipe_id } => (json!(null), self.brings_back(*wipe_id)),
            other => panic!("{other:?}"),
        };
        answer(wb, cx, call, Ok(says));
        tell(wb, cx, event);
        self.reads(wb, cx);
    }

    fn does_all(&mut self, wb: &Entity<Workbench>, cx: View) -> Vec<Call> {
        let mut done = vec![];
        for _ in 0..20 {
            let calls = asked(wb, cx);
            if calls.is_empty() {
                return done;
            }
            for call in calls {
                self.does(wb, cx, &call);
                done.push(call);
            }
        }
        panic!("it never ends: {done:?}");
    }
}

fn answer(wb: &Entity<Workbench>, cx: View, call: &Call, says: Result<Value, RpcError>) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, says);
            l.send_all(next);
        });
    });
    draw(cx);
}

fn busy(wb: &Entity<Workbench>, cx: View, call: &Call) {
    answer(wb, cx, call, Err(RpcError::new(ErrorCode::Busy, BUSY)));
}

fn asked(wb: &Entity<Workbench>, cx: View) -> Vec<Call> {
    wb.update(cx, |t, _| {
        let out = &mut t.live_mut().unwrap().outbox;
        let tells = |c: &mut Call| {
            matches!(
                c,
                Call::ChatWipe { .. }
                    | Call::ChatUnwipe { .. }
                    | Call::TurnSend { .. }
                    | Call::BranchCreate { .. }
            )
        };
        out.extract_if(.., tells).collect()
    })
}

fn on_model<R>(wb: &Entity<Workbench>, cx: View, f: impl FnOnce(&mut Model) -> R) -> R {
    wb.update(cx, |t, _| f(&mut t.live_mut().unwrap().model))
}

fn status(wb: &Entity<Workbench>, cx: View) -> String {
    on_model(wb, cx, |m| m.status.clone())
}

fn above_the_box(wb: &Entity<Workbench>, cx: View) -> Vec<String> {
    wb.read_with(cx, |t, _| match t.slash.view().map(|v| v.body) {
        Some(SuggestBody::Rows { rows, .. }) => rows.iter().map(|r| r.label.to_string()).collect(),
        Some(SuggestBody::Message(m)) => vec![format!("says: {m}")],
        None => vec![],
    })
}

fn drawn(wb: &Entity<Workbench>, cx: View) -> BTreeSet<WinId> {
    wb.read_with(cx, |t, _| t.scene.windows.iter().map(|w| w.id).collect())
}

fn types(cx: View, text: &str) {
    cx.simulate_input(text);
    draw(cx);
}

fn press(cx: View, keys: &str) {
    cx.simulate_keystrokes(keys);
    draw(cx);
}

fn says(text: &str) -> Vec<String> {
    vec![format!("says: {text}")]
}

fn chats() -> Vec<Node> {
    let mut agents = talk(70, None, 900, "Of an agent");
    agents.iter_mut().for_each(|n| n.content.agent_id = Some(4));
    let mut closed = talk(30, None, 500, "Closed long ago");
    closed[0].content.off_canvas = true;
    let mut named = talk(20, None, 300, "its first words");
    named[0].content.title = Some("Tidy the tree".into());
    [
        &talk(10, None, 100, "Where I type")[..],
        &talk(12, Some(11), 200, "Try another parser"),
        &named,
        &closed,
        &talk(40, None, 400, "Fix the parser"),
        &[draft(60)],
        &agents,
    ]
    .concat()
}

fn opened_with(nodes: Vec<Node>, cx: &mut TestAppContext) -> (Entity<Workbench>, View<'_>, Daemon) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.on_response(&NODES, Ok(json!(nodes)));
    m.select(Some(11));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(2300.), px(1000.)));
    cx.update(|w, _| w.activate_window());
    draw(cx);
    answer(&wb, cx, &Call::WipeList {}, Ok(json!([])));
    later(cx, 2000);
    sent_all(&wb, cx);
    let daemon = Daemon {
        nodes,
        layout: CanvasLayout::default(),
        wiped: vec![],
        next: 1,
    };
    (wb, cx, daemon)
}

fn listed(cx: &mut TestAppContext) -> (Entity<Workbench>, View<'_>, Daemon) {
    let (wb, cx, daemon) = opened_with(chats(), cx);
    press(cx, "enter");
    types(cx, "/wipe ");
    (wb, cx, daemon)
}

fn undoes(wb: &Entity<Workbench>, cx: View, daemon: &mut Daemon) -> Vec<Call> {
    press(cx, "escape");
    press(cx, "escape");
    press(cx, "u");
    daemon.does_all(wb, cx)
}

const ALL: [&str; 4] = [
    "Closed long ago",
    "Fix the parser",
    "Tidy the tree",
    "Try another parser",
];

#[gpui::test]
fn the_other_chats_stand_newest_first_and_a_word_filters(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = listed(cx);
    assert_eq!(above_the_box(&wb, cx), ALL);
    let notes: Vec<String> = wb.read_with(cx, |t, _| {
        let Some(SuggestBody::Rows { rows, .. }) = t.slash.view().map(|v| v.body) else {
            panic!("no rows");
        };
        rows.iter().map(|r| format!("{:?}", r.kind)).collect()
    });
    assert!(notes.iter().all(|n| n.contains("2 messages")), "{notes:?}");
    types(cx, "PARSER");
    let found = ["Fix the parser", "Try another parser"];
    assert_eq!(above_the_box(&wb, cx), found);
    let (_, gone) = daemon.wipes(40);
    tell(&wb, cx, gone);
    daemon.reads(&wb, cx);
    assert_eq!(
        above_the_box(&wb, cx),
        ["Try another parser"],
        "wiped elsewhere"
    );
    select(&wb, cx, 13);
    press(cx, "enter");
    types(cx, "/wipe ");
    let in_branch = [ALL[0], ALL[2], "Where I type"];
    assert_eq!(above_the_box(&wb, cx), in_branch);
}

#[gpui::test]
fn enter_after_a_pick_wipes_nothing(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = listed(cx);
    types(cx, "fix");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [wipe(40)]);
    assert_eq!(box_text(&wb, cx), "/wipe ");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [], "while the call is out");
    daemon.does(&wb, cx, &wipe(40));
    assert_eq!(above_the_box(&wb, cx), [ALL[0], ALL[2], ALL[3]]);
    press(cx, "enter enter");
    assert_eq!(asked(&wb, cx), []);
    select(&wb, cx, 21);
    select(&wb, cx, 11);
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [], "after changing chats");
    let kept = left(&wb, cx);
    let bare = |u: &Unsent| matches!(&u.what, What::Draft { message, .. } if message.text.contains("/wipe"));
    assert!(!kept.iter().any(bare), "a restart: {kept:?}");
    press(cx, "escape");
    assert_eq!(
        status(&wb, cx),
        format!("\"Fix the parser\" {DAY} (u undoes)")
    );
    opened(cx);
    assert!(cx.debug_bounds("composer-status").is_some(), "it is drawn");
    assert!(!drawn(&wb, cx).contains(&40));
    press(cx, "enter");
    press(cx, "ctrl-a delete");
    types(cx, "/wipe ");
    press(cx, "enter");
    assert_eq!(
        asked(&wb, cx),
        [own(10)],
        "typed anew it is the own chat again"
    );
}

fn own(chat: NodeId) -> Call {
    Call::ChatWipe {
        node_id: chat,
        keep_window: true,
        now: false,
    }
}

fn keeps_a_bare_wipe(wb: &Entity<Workbench>, cx: View) -> Vec<String> {
    let kept = left(wb, cx).into_iter().filter_map(|u| match u.what {
        What::Draft { message, .. } => Some(message.text),
        _ => None,
    });
    kept.filter(|text| text.trim() == "/wipe").collect()
}

fn picks_in_the_empty_chat(cx: &mut TestAppContext) -> (Entity<Workbench>, View<'_>, Daemon) {
    let mut nodes = [
        talk(30, None, 500, "Closed long ago"),
        talk(40, None, 400, "Fix the parser"),
    ]
    .concat();
    for n in nodes.iter_mut().filter(|n| n.parent_id.is_none()) {
        n.content.off_canvas = true;
    }
    let (wb, cx, mut daemon) = opened_with(nodes, cx);
    assert_eq!(drawn(&wb, cx), [crate::derive::EMPTY_WIN].into());
    press(cx, "enter");
    types(cx, "/wipe fix");
    press(cx, "enter");
    assert_eq!(daemon.does_all(&wb, cx), [wipe(40)]);
    assert_eq!(box_text(&wb, cx), "/wipe ");
    (wb, cx, daemon)
}

fn opens_folder_2(wb: &Entity<Workbench>, cx: View) {
    let mut there = said(200, None, Role::User, "elsewhere");
    there.project_id = 2;
    opens_with(wb, cx, 2, vec![there]);
}

fn back_in_folder_1(wb: &Entity<Workbench>, cx: View, daemon: &Daemon) {
    opens_with(wb, cx, 1, daemon.nodes.clone());
    answer(wb, cx, &GET, Ok(json!(daemon.layout)));
}

fn opens_30(wb: &Entity<Workbench>, cx: View, daemon: &mut Daemon) {
    let node = daemon.nodes.iter_mut().find(|n| n.id == 30).unwrap();
    node.content.off_canvas = false;
    let node = node.clone();
    tell(wb, cx, Event::NodeUpdated { node });
    select(wb, cx, 31);
    assert_eq!(wb.read_with(cx, |t, _| t.composer_win), Some(30));
}

#[gpui::test]
fn enter_in_a_chat_opened_after_a_pick_wipes_nothing(cx: &mut TestAppContext) {
    for (words, by_another_folder) in [("", false), ("cl", false), ("", true), ("cl", true)] {
        let case = format!("{words:?}, by another folder: {by_another_folder}");
        let (wb, cx, mut daemon) = picks_in_the_empty_chat(cx);
        types(cx, words);
        if by_another_folder {
            opens_folder_2(&wb, cx);
            assert_eq!(keeps_a_bare_wipe(&wb, cx), [] as [String; 0], "{case}");
            back_in_folder_1(&wb, cx, &daemon);
        }
        opens_30(&wb, cx, &mut daemon);
        assert_eq!(box_text(&wb, cx), format!("/wipe {words}"), "{case}");
        for _ in words.chars() {
            press(cx, "backspace");
        }
        press(cx, "enter");
        press(cx, "enter");
        assert_eq!(asked(&wb, cx), [], "{case}");
        press(cx, "ctrl-a delete");
        types(cx, "/wipe ");
        press(cx, "enter");
        assert_eq!(asked(&wb, cx), [own(30)], "{case}: typed by hand");
    }
}

#[gpui::test]
fn enter_after_a_pick_wipes_nothing_when_a_new_chat_was_refused(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = picks_in_the_empty_chat(cx);
    let mut new = vec![];
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| new = l.model.new_root_chat());
    });
    let new = new.remove(0);
    draw(cx);
    let typing = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.coming.typing());
    assert!(typing.is_some());
    assert_eq!(wb.read_with(cx, |t, _| t.composer_win), typing);
    opens_folder_2(&wb, cx);
    answer(
        &wb,
        cx,
        &new,
        Err(RpcError::new(ErrorCode::BadRequest, "the disk is full")),
    );
    assert_eq!(keeps_a_bare_wipe(&wb, cx), [] as [String; 0]);
    back_in_folder_1(&wb, cx, &daemon);
    opens_30(&wb, cx, &mut daemon);
    assert_eq!(box_text(&wb, cx), "/wipe ");
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), []);
}

fn wipes_40_by_name(cx: &mut TestAppContext) -> (Entity<Workbench>, View<'_>, Daemon) {
    let (wb, cx, mut daemon) = listed(cx);
    types(cx, "fix");
    press(cx, "enter");
    assert_eq!(daemon.does_all(&wb, cx), [wipe(40)]);
    assert_eq!(box_text(&wb, cx), "/wipe ");
    (wb, cx, daemon)
}

fn enter_wipes_nothing_until_typed_anew(wb: &Entity<Workbench>, cx: View, case: &str) {
    assert_eq!(box_text(wb, cx), "/wipe ", "{case}");
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(asked(wb, cx), [], "{case}");
    press(cx, "ctrl-a delete");
    types(cx, "/wipe ");
    press(cx, "enter");
    assert_eq!(asked(wb, cx), [own(10)], "{case}: typed by hand");
}

fn recalls(wb: &Entity<Workbench>, cx: View) {
    press(cx, "up");
    let shown = box_text(wb, cx);
    assert!(!shown.is_empty() && shown != "/wipe ", "{shown:?}");
    assert_eq!(keeps_a_bare_wipe(wb, cx), [] as [String; 0]);
}

#[gpui::test]
fn after_a_pick_a_look_at_sent_messages_leaves_enter_harmless(cx: &mut TestAppContext) {
    for back in ["down", "up down down", "another chat", "another folder"] {
        let (wb, cx, daemon) = wipes_40_by_name(cx);
        press(cx, "escape");
        recalls(&wb, cx);
        match back {
            "another chat" => {
                select(&wb, cx, 21);
                select(&wb, cx, 11);
            }
            "another folder" => {
                opens_folder_2(&wb, cx);
                back_in_folder_1(&wb, cx, &daemon);
                select(&wb, cx, 11);
            }
            keys => press(cx, keys),
        }
        press(cx, "enter");
        enter_wipes_nothing_until_typed_anew(&wb, cx, back);
    }
}

#[gpui::test]
fn a_changed_message_comes_back_without_the_words_of_the_pick(cx: &mut TestAppContext) {
    let (wb, cx, _) = wipes_40_by_name(cx);
    press(cx, "escape");
    recalls(&wb, cx);
    types(cx, " changed");
    let changed = box_text(&wb, cx);
    select(&wb, cx, 21);
    select(&wb, cx, 11);
    assert_eq!(box_text(&wb, cx), changed);
}

#[gpui::test]
fn after_the_last_other_chat_a_look_at_sent_messages_leaves_enter_harmless(
    cx: &mut TestAppContext,
) {
    let nodes = [
        talk(10, None, 100, "Where I type"),
        talk(40, None, 400, "Fix the parser"),
    ];
    let (wb, cx, mut daemon) = opened_with(nodes.concat(), cx);
    press(cx, "enter");
    types(cx, "/wipe fix");
    press(cx, "enter");
    assert_eq!(daemon.does_all(&wb, cx), [wipe(40)]);
    recalls(&wb, cx);
    press(cx, "down");
    enter_wipes_nothing_until_typed_anew(&wb, cx, "the last one");
}

#[gpui::test]
fn sent_messages_seen_in_the_empty_chat_leave_enter_harmless(cx: &mut TestAppContext) {
    for way in ["its window goes first", "another folder", "at once"] {
        let (wb, cx, mut daemon) = picks_in_the_empty_chat(cx);
        wb.update(cx, |t, _| t.sent_history(None).push("sent before"));
        press(cx, "escape");
        recalls(&wb, cx);
        if way == "another folder" {
            opens_folder_2(&wb, cx);
            assert_eq!(keeps_a_bare_wipe(&wb, cx), [] as [String; 0]);
            back_in_folder_1(&wb, cx, &daemon);
        }
        if way == "at once" {
            let mut node = daemon.nodes.iter().find(|n| n.id == 30).unwrap().clone();
            node.content.off_canvas = false;
            wb.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    l.model.apply(Event::NodeUpdated { node });
                    l.model.select(Some(31));
                    l.dirty = true;
                });
            });
            draw(cx);
            assert_eq!(wb.read_with(cx, |t, _| t.composer_win), Some(30));
        } else {
            opens_30(&wb, cx, &mut daemon);
        }
        assert_eq!(box_text(&wb, cx), "/wipe ", "{way}");
        press(cx, "enter");
        press(cx, "enter");
        assert_eq!(asked(&wb, cx), [], "{way}");
    }
}

#[gpui::test]
fn a_command_typed_over_a_recalled_message_means_its_own_chat(cx: &mut TestAppContext) {
    for the_words_of_the_pick_come_back in [false, true] {
        let (wb, cx, _) = wipes_40_by_name(cx);
        press(cx, "escape");
        recalls(&wb, cx);
        types(cx, " changed");
        press(cx, "ctrl-a delete");
        types(cx, "/wipe ");
        press(cx, "escape");
        if the_words_of_the_pick_come_back {
            press(cx, "down");
            enter_wipes_nothing_until_typed_anew(&wb, cx, "the words of the pick");
        } else {
            press(cx, "enter");
            assert_eq!(asked(&wb, cx), [own(10)]);
        }
    }
}

#[gpui::test]
fn a_command_typed_by_hand_after_a_look_at_sent_messages_means_its_own_chat(
    cx: &mut TestAppContext,
) {
    let (wb, cx, _) = wipes_40_by_name(cx);
    press(cx, "escape");
    recalls(&wb, cx);
    for typed_anew in [false, true] {
        if typed_anew {
            press(cx, "ctrl-a delete");
            types(cx, "/wipe ");
        }
        select(&wb, cx, 21);
        select(&wb, cx, 11);
        assert_eq!(box_text(&wb, cx), "/wipe ");
    }
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [own(10)]);
}

#[gpui::test]
fn a_pick_over_a_recalled_message_leaves_enter_harmless(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = opened_with(chats(), cx);
    press(cx, "enter");
    recalls(&wb, cx);
    press(cx, "ctrl-a delete");
    types(cx, "/wipe fix");
    press(cx, "enter");
    assert_eq!(daemon.does_all(&wb, cx), [wipe(40)]);
    select(&wb, cx, 21);
    select(&wb, cx, 11);
    press(cx, "enter");
    enter_wipes_nothing_until_typed_anew(&wb, cx, "picked in a recalled message");
}

#[gpui::test]
fn after_a_pick_a_description_leaves_enter_harmless(cx: &mut TestAppContext) {
    for (typed, ends) in [
        ("", "escape"),
        ("", "enter"),
        ("what it is", "enter"),
        ("half", "escape"),
    ] {
        let case = format!("{typed:?}, {ends}");
        let (wb, cx, _) = wipes_40_by_name(cx);
        press(cx, "escape");
        press(cx, "escape");
        press(cx, "shift-e");
        let described = wb.read_with(cx, |t, _| t.describing.chat_in_box());
        assert!(described.is_some(), "{case}");
        assert_ne!(box_text(&wb, cx), "/wipe ", "{case}");
        types(cx, typed);
        assert_eq!(keeps_a_bare_wipe(&wb, cx), [] as [String; 0], "{case}");
        press(cx, ends);
        let described = wb.read_with(cx, |t, _| t.describing.chat_in_box());
        assert_eq!(described, None, "{case}");
        sent_all(&wb, cx);
        press(cx, "enter");
        enter_wipes_nothing_until_typed_anew(&wb, cx, &case);
    }
}

#[gpui::test]
fn a_command_typed_by_hand_still_means_its_chat_after_a_pick_in_another(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = listed(cx);
    select(&wb, cx, 21);
    press(cx, "enter");
    types(cx, "/wipe fix");
    press(cx, "enter");
    assert_eq!(daemon.does_all(&wb, cx), [wipe(40)]);
    select(&wb, cx, 11);
    assert_eq!(box_text(&wb, cx), "/wipe ");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [own(10)]);
}

#[gpui::test]
fn an_arrow_lights_a_row_and_tab_wipes_nothing(cx: &mut TestAppContext) {
    let (wb, cx, _) = listed(cx);
    press(cx, "down down tab");
    assert_eq!(asked(&wb, cx), []);
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [wipe(40)]);
    let (wb, cx, _) = listed(cx);
    press(cx, "up enter");
    assert_eq!(asked(&wb, cx), [wipe(12)]);
}

#[gpui::test]
fn the_mouse_lights_the_row_it_moves_over(cx: &mut TestAppContext) {
    let (wb, cx, _) = listed(cx);
    opened(cx);
    let at = cx
        .debug_bounds("suggest-row-2")
        .expect("three rows")
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [wipe(20)]);
}

#[gpui::test]
fn a_lit_row_that_goes_leaves_none_lit(cx: &mut TestAppContext) {
    for typed in ["", "parser"] {
        let (wb, cx, mut daemon) = listed(cx);
        types(cx, typed);
        if typed.is_empty() {
            press(cx, "down down");
        }
        let (_, gone) = daemon.wipes(40);
        tell(&wb, cx, gone);
        daemon.reads(&wb, cx);
        press(cx, "enter");
        assert_eq!(asked(&wb, cx), [], "{typed:?}");
        assert_eq!(box_text(&wb, cx), format!("/wipe {typed}"));
    }
}

#[gpui::test]
fn after_a_click_without_a_move_no_other_row_is_lit(cx: &mut TestAppContext) {
    for typed in ["", "parser"] {
        let (wb, cx, mut daemon) = listed(cx);
        types(cx, typed);
        if typed.is_empty() {
            press(cx, "down down");
        }
        opened(cx);
        let last = above_the_box(&wb, cx).len() - 1;
        let row = if last == 1 {
            "suggest-row-1"
        } else {
            "suggest-row-3"
        };
        let at = cx.debug_bounds(row).expect("the last row").center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        draw(cx);
        assert_eq!(asked(&wb, cx), [wipe(12)], "{typed:?}");
        press(cx, "enter");
        assert_eq!(asked(&wb, cx), [], "{typed:?}: 40 was lit, not chosen");
        daemon.does(&wb, cx, &wipe(12));
        press(cx, "enter");
        assert_eq!(asked(&wb, cx), [], "{typed:?}: once 12 is gone");
    }
}

#[gpui::test]
fn deleting_the_words_leaves_no_row_lit(cx: &mut TestAppContext) {
    let (wb, cx, _) = listed(cx);
    types(cx, "fix");
    press(cx, "backspace backspace backspace");
    assert_eq!(box_text(&wb, cx), "/wipe ");
    assert_eq!(above_the_box(&wb, cx), ALL);
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [own(10)]);
}

#[gpui::test]
fn a_chosen_row_stays_lit_when_another_chat_goes(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = listed(cx);
    press(cx, "down down down");
    let (_, gone) = daemon.wipes(40);
    tell(&wb, cx, gone);
    daemon.reads(&wb, cx);
    assert_eq!(above_the_box(&wb, cx), [ALL[0], ALL[2], ALL[3]]);
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [wipe(20)]);
}

#[gpui::test]
fn undo_brings_back_one_after_the_other(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = listed(cx);
    let before = drawn(&wb, cx);
    for word in ["fix", "tidy"] {
        types(cx, word);
        press(cx, "enter");
        daemon.does_all(&wb, cx);
    }
    let without: BTreeSet<WinId> = [20, 40].into();
    assert_eq!(drawn(&wb, cx), &before - &without);
    assert_eq!(undoes(&wb, cx, &mut daemon), [unwipe(2)]);
    assert_eq!(drawn(&wb, cx), &before - &[40].into());
    assert_eq!(undoes(&wb, cx, &mut daemon), [unwipe(1)]);
    assert_eq!(drawn(&wb, cx), before);
    press(cx, "ctrl-r");
    assert_eq!(daemon.does_all(&wb, cx), [wipe(40)]);
    assert_eq!(drawn(&wb, cx), &before - &[40].into());
    assert_eq!(
        status(&wb, cx),
        format!("\"Fix the parser\" {DAY} (u undoes)")
    );
}

#[gpui::test]
fn undo_and_redo_name_what_was_wiped(cx: &mut TestAppContext) {
    for (typed, step) in [
        ("another".to_string(), "wipe branch"),
        ("fix".into(), "wipe chat"),
        ([40, 12].map(session).join(" "), "wipe 2 chats"),
    ] {
        let (wb, cx, mut daemon) = listed(cx);
        paste(cx, &typed);
        draw(cx);
        press(cx, "enter");
        daemon.does_all(&wb, cx);
        for (key, word) in [("u", "undid"), ("ctrl-r", "redid"), ("u", "undid")] {
            press(cx, "escape");
            press(cx, "escape");
            press(cx, key);
            assert_eq!(status(&wb, cx), format!("{word} {step}"));
            daemon.does_all(&wb, cx);
        }
    }
}

#[gpui::test]
fn ids_leave_no_empty_window(cx: &mut TestAppContext) {
    let mut nodes = chats();
    nodes.extend(talk(42, Some(41), 410, "A branch"));
    nodes.extend(cut_from(talk(50, None, 420, "Cut loose"), 40));
    let (wb, cx, mut daemon) = opened_with(nodes, cx);
    let before = drawn(&wb, cx);
    press(cx, "enter");
    let ids = [40, 50, 42].map(session).join("  ").to_uppercase();
    paste(cx, &format!("/wipe {ids}"));
    draw(cx);
    press(cx, "enter");
    let first = asked(&wb, cx);
    assert_eq!(first.len(), 1, "one call at a time: {first:?}");
    assert_eq!(box_text(&wb, cx), "/wipe ");
    daemon.does(&wb, cx, &first[0]);
    press(cx, "escape");
    press(cx, "escape");
    press(cx, "u");
    let mut done = first;
    done.extend(daemon.does_all(&wb, cx));
    assert_eq!(done.last(), Some(&wipe(40)), "{done:?}");
    assert_eq!(done.len(), 3, "u waits for the end: {done:?}");
    assert_eq!(status(&wb, cx), format!("3 chats {DAY} (u undoes)"));
    assert_eq!(drawn(&wb, cx), &before - &[40, 42, 50].into());
    assert_eq!(
        undoes(&wb, cx, &mut daemon),
        [unwipe(3), unwipe(2), unwipe(1)]
    );
    assert_eq!(drawn(&wb, cx), before);
    press(cx, "ctrl-r");
    let again = asked(&wb, cx);
    assert_eq!(again, done[..1], "one call at a time");
    daemon.does(&wb, cx, &again[0]);
    assert_eq!(daemon.does_all(&wb, cx), done[1..]);
    let back = [unwipe(6), unwipe(5), unwipe(4)];
    assert_eq!(undoes(&wb, cx, &mut daemon), back);
    assert_eq!(undoes(&wb, cx, &mut daemon), []);
}

#[gpui::test]
fn a_wrong_id_wipes_nothing(cx: &mut TestAppContext) {
    let unknown = session(99);
    let own = session(10);
    let good = session(40);
    for (ids, named) in [
        (vec![&good, &unknown], &unknown),
        (vec![&good, &own], &own),
        (vec![&good, &good], &good),
    ] {
        let (wb, cx, _) = opened_with(chats(), cx);
        press(cx, "enter");
        let ids = ids.into_iter().cloned().collect::<Vec<_>>().join(" ");
        paste(cx, &format!("/wipe {ids}"));
        draw(cx);
        press(cx, "enter");
        assert_eq!(asked(&wb, cx), [], "{ids}");
        assert_eq!(box_text(&wb, cx), format!("/wipe {ids}"));
        let said = above_the_box(&wb, cx).join(" ");
        assert!(said.starts_with("says: ") && said.contains(named), "{said}");
    }
    let (wb, cx, _) = listed(cx);
    types(cx, &good[..20]);
    press(cx, "enter");
    assert_eq!(
        above_the_box(&wb, cx),
        says(NONE_MATCHES),
        "a part of an id"
    );
    press(cx, "ctrl-a delete");
    types(cx, "/wipe 40");
    press(cx, "enter");
    assert_eq!(above_the_box(&wb, cx), says(NONE_MATCHES), "our own number");
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn of_two_chats_with_one_title_only_the_lit_one_goes(cx: &mut TestAppContext) {
    let mut nodes = chats();
    nodes.extend(talk(50, None, 350, "Fix the parser"));
    let (wb, cx, mut daemon) = opened_with(nodes, cx);
    press(cx, "enter");
    types(cx, "/wipe fix the parser");
    assert_eq!(above_the_box(&wb, cx), ["Fix the parser"; 2]);
    press(cx, "down enter");
    assert_eq!(daemon.does_all(&wb, cx), [wipe(50)]);
    assert!(drawn(&wb, cx).contains(&40));
}

#[gpui::test]
fn a_chat_sent_again_keeps_the_name_on_its_window(cx: &mut TestAppContext) {
    let mut nodes = chats();
    for n in &mut nodes {
        match n.id {
            40 => n.content.title = Some("Release plan".into()),
            12 => n.content.title = Some("Faster tokens".into()),
            20 => (n.content.title, n.content.window_session_epoch) = (None, Some(1)),
            _ => {}
        }
    }
    sent_again(&mut nodes, 40, "Ship it on Friday");
    sent_again(&mut nodes, 12, "Read it by lines");
    sent_again(&mut nodes, 20, "Said before the clear");
    let mut later = talk(24, None, 302, "Said after the clear");
    later[0].parent_id = Some(23);
    later.iter_mut().for_each(|n| n.content.session_epoch = 1);
    nodes.extend(later);
    let (wb, cx, _) = opened_with(nodes, cx);
    press(cx, "enter");
    types(cx, "/wipe ");
    let names = [
        "Closed long ago",
        "Release plan",
        "Said after the clear",
        "Faster tokens",
    ];
    assert_eq!(above_the_box(&wb, cx), names);
    let on_window = wb.read_with(cx, |t, _| {
        let title = |id| t.scene.windows.iter().find(|w| w.id == id).unwrap();
        [40, 20].map(|id| title(id).title.clone())
    });
    assert_eq!(on_window, [names[1], names[2]]);
    types(cx, "release");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [wipe(40)]);
    busy(&wb, cx, &wipe(40));
    let refused = format!("\"Release plan\": {BUSY}");
    assert_eq!(above_the_box(&wb, cx), says(&refused));
}

#[gpui::test]
fn words_never_reach_the_agent(cx: &mut TestAppContext) {
    for typed in ["/wipe nothing like it", "/wipe it\nor not"] {
        for closed in [false, true] {
            let (wb, cx, _) = opened_with(chats(), cx);
            press(cx, "enter");
            paste(cx, typed);
            draw(cx);
            assert_eq!(above_the_box(&wb, cx), says(NONE_MATCHES), "{typed:?}");
            if closed {
                press(cx, "escape enter");
                assert_eq!(above_the_box(&wb, cx), [""; 0]);
            }
            press(cx, "enter");
            assert_eq!(asked(&wb, cx), [], "{typed:?}");
            assert_eq!(box_text(&wb, cx), typed);
            assert_eq!(above_the_box(&wb, cx), says(NONE_MATCHES), "{typed:?}");
        }
    }
    let (wb, cx, _) = opened_with(chats(), cx);
    wb.update_in(cx, |t, w, cx| t.on_submit("/wipe fix".into(), w, cx));
    draw(cx);
    assert_eq!(asked(&wb, cx), [], "a new chat that is still being made");
    let (wb, cx, _) = opened_with(vec![draft(60)], cx);
    select(&wb, cx, 60);
    press(cx, "enter");
    types(cx, "/wipe");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(above_the_box(&wb, cx), says(SEND_FIRST), "as before");
}

#[gpui::test]
fn a_refusal_stands_above_the_box_that_asked(cx: &mut TestAppContext) {
    let (wb, cx, _) = listed(cx);
    types(cx, "fix");
    press(cx, "enter");
    asked(&wb, cx);
    busy(&wb, cx, &wipe(40));
    let why = format!("\"Fix the parser\": {BUSY}");
    assert_eq!(above_the_box(&wb, cx), says(&why));
    assert_eq!(box_text(&wb, cx), "/wipe ");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), []);
    types(cx, "fix");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [wipe(40)], "it can be tried again");
    select(&wb, cx, 21);
    assert_eq!(box_text(&wb, cx), "", "its own box stays as it was");
    busy(&wb, cx, &wipe(40));
    assert_eq!(status(&wb, cx), why, "the box that asked is not there");
    press(cx, "escape");
    press(cx, "u");
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn of_two_refusals_each_goes_when_its_reply_ends(cx: &mut TestAppContext) {
    let (wb, cx, _) = listed(cx);
    let reply_of = |chat: NodeId, status| {
        let mut node = talk(chat, None, 300, "a reply")[1].clone();
        node.status = status;
        Event::NodeUpdated { node }
    };
    paste(cx, &[20, 40].map(session).join(" "));
    draw(cx);
    press(cx, "enter");
    for chat in [20, 40] {
        tell(&wb, cx, reply_of(chat, NodeStatus::Streaming));
        assert_eq!(asked(&wb, cx), [wipe(chat)]);
        busy(&wb, cx, &wipe(chat));
    }
    let [tidy, fix] = ["Tidy the tree", "Fix the parser"].map(|t| format!("\"{t}\": {BUSY}"));
    assert_eq!(above_the_box(&wb, cx), says(&format!("{tidy} {fix}")));
    tell(&wb, cx, reply_of(20, NodeStatus::Done));
    assert_eq!(above_the_box(&wb, cx), says(&fix));
    tell(&wb, cx, reply_of(40, NodeStatus::Done));
    assert_eq!(above_the_box(&wb, cx), [""; 0], "and no row is lit");
    assert_eq!(box_text(&wb, cx), "/wipe ");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn the_others_keep_their_undo(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = listed(cx);
    paste(cx, &[20, 30, 40].map(session).join(" "));
    draw(cx);
    press(cx, "enter");
    let refuses_30 = |daemon: &mut Daemon, cx: View| {
        for chat in [20, 30, 40] {
            assert_eq!(asked(&wb, cx), [wipe(chat)]);
            match chat {
                30 => busy(&wb, cx, &wipe(chat)),
                _ => daemon.does(&wb, cx, &wipe(chat)),
            }
        }
    };
    refuses_30(&mut daemon, cx);
    let why = format!("\"Closed long ago\": {BUSY}");
    assert_eq!(above_the_box(&wb, cx), says(&why));
    assert_eq!(status(&wb, cx), format!("2 chats {DAY} (u undoes)"));
    assert_eq!(undoes(&wb, cx, &mut daemon), [unwipe(2), unwipe(1)]);
    press(cx, "ctrl-r");
    let twenty = asked(&wb, cx);
    assert_eq!(twenty, [wipe(20)]);
    busy(&wb, cx, &wipe(20));
    assert_eq!(daemon.does_all(&wb, cx), [wipe(40)]);
    let said = status(&wb, cx);
    assert!(
        said.contains("\"Tidy the tree\"") && said.contains(BUSY),
        "{said}"
    );
    assert!(
        said.starts_with(&format!("1 chat {DAY} (u undoes)")),
        "{said}"
    );
    assert_eq!(undoes(&wb, cx, &mut daemon), [unwipe(3)]);
    press(cx, "ctrl-r");
    assert_eq!(asked(&wb, cx), [wipe(40)], "what was refused is not in it");
}

#[gpui::test]
fn a_click_means_the_pressed_chat(cx: &mut TestAppContext) {
    let at = |cx: View, row: &'static str| {
        opened(cx);
        cx.debug_bounds(row).expect("a row").center()
    };
    let m = Modifiers::default();
    let (wb, cx, mut daemon) = listed(cx);
    let row = at(cx, "suggest-row-1");
    cx.simulate_mouse_down(row, MouseButton::Left, m);
    let (_, gone) = daemon.wipes(40);
    tell(&wb, cx, gone);
    daemon.reads(&wb, cx);
    assert_eq!(above_the_box(&wb, cx), [ALL[0], ALL[2], ALL[3]]);
    cx.simulate_mouse_up(row, MouseButton::Left, m);
    draw(cx);
    assert_eq!(asked(&wb, cx), [], "another chat stands there now");
    let tidy = at(cx, "suggest-row-1");
    click(cx, tidy);
    assert_eq!(asked(&wb, cx), [wipe(20)]);
    assert_eq!(box_text(&wb, cx), "/wipe ");
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn the_second_half_of_a_double_click_wipes_no_other_chat(cx: &mut TestAppContext) {
    let (wb, cx, _) = listed(cx);
    opened(cx);
    let position = cx.debug_bounds("suggest-row-2").expect("a row").center();
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(position, None, modifiers);
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button,
            position,
            modifiers,
            click_count,
        });
        draw(cx);
    }
    assert_eq!(above_the_box(&wb, cx), [ALL[0], ALL[1], ALL[3]]);
}

fn has_a_draft_and_a_queue(wb: &Entity<Workbench>, cx: View) {
    let at = |status| {
        let mut n = talk(40, None, 400, "Fix the parser")[1].clone();
        n.status = status;
        Event::NodeUpdated { node: n }
    };
    tell(wb, cx, at(NodeStatus::Streaming));
    select(wb, cx, 41);
    press(cx, "enter");
    types(cx, "queued");
    press(cx, "enter");
    wb.read_with(cx, |t, _| assert_eq!(t.queue.paragraphs(40), ["queued"]));
    types(cx, "half typed");
    select(wb, cx, 11);
    on_model(wb, cx, |m| m.apply(at(NodeStatus::Done)));
}

#[gpui::test]
fn typed_words_come_back(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = opened_with(chats(), cx);
    has_a_draft_and_a_queue(&wb, cx);
    left(&wb, cx);
    let (_, gone) = daemon.wipes(40);
    tell(&wb, cx, gone);
    daemon.reads(&wb, cx);
    later(cx, 2000);
    assert_eq!(asked(&wb, cx), [], "queued words are not sent");
    assert!(!drawn(&wb, cx).contains(&40));
    let kept = left(&wb, cx);
    let back = daemon.clone().brings_back(1);
    let mut there = daemon.clone();
    there.brings_back(1);
    tell(&wb, cx, back.clone());
    there.reads(&wb, cx);
    select(&wb, cx, 41);
    assert_eq!(box_text(&wb, cx), "queued\n\nhalf typed");

    let (wb, cx, _) = opened_with(daemon.nodes.clone(), cx);
    on_model(&wb, cx, |m| {
        m.on_closed("restart");
        m.on_connected();
    });
    answer(&wb, cx, &NODES, Ok(json!(daemon.nodes)));
    finds(&wb, cx, kept.clone());
    answer(&wb, cx, &Call::WipeList {}, Ok(json!(daemon.waiting())));
    assert_eq!(left(&wb, cx), kept, "they wait with the chat");
    sent_all(&wb, cx);
    tell(&wb, cx, back);
    there.reads(&wb, cx);
    select(&wb, cx, 41);
    let words = box_text(&wb, cx);
    assert!(
        words.contains("queued") && words.contains("half typed"),
        "{words}"
    );
}

#[gpui::test]
fn who_stands_in_a_chat_wiped_elsewhere_goes_on_in_another(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = opened_with(chats(), cx);
    select(&wb, cx, 41);
    press(cx, "enter");
    types(cx, "half typed");
    let (_, gone) = daemon.wipes(40);
    tell(&wb, cx, gone);
    daemon.reads(&wb, cx);
    assert!(!drawn(&wb, cx).contains(&40));
    assert_eq!(box_text(&wb, cx), "");
    assert_eq!(status(&wb, cx), format!("\"Fix the parser\" {DAY}"));
    let back = daemon.brings_back(1);
    tell(&wb, cx, back);
    daemon.reads(&wb, cx);
    select(&wb, cx, 41);
    assert_eq!(box_text(&wb, cx), "half typed");
}

#[gpui::test]
fn any_order_gives_one_step_for_others(cx: &mut TestAppContext) {
    let orders = [
        ["answer", "event", "list"],
        ["answer", "list", "event"],
        ["event", "answer", "list"],
        ["event", "list", "answer"],
        ["list", "answer", "event"],
        ["list", "event", "answer"],
    ];
    for order in orders {
        let (wb, cx, mut daemon) = listed(cx);
        types(cx, "fix");
        press(cx, "enter");
        assert_eq!(asked(&wb, cx), [wipe(40)]);
        let (says, event) = daemon.wipes(40);
        for what in order {
            match what {
                "answer" => answer(&wb, cx, &wipe(40), Ok(says.clone())),
                "list" => answer(&wb, cx, &Call::WipeList {}, Ok(json!(daemon.waiting()))),
                _ => {
                    tell(&wb, cx, event.clone());
                    daemon.reads(&wb, cx);
                }
            }
        }
        let said = format!("\"Fix the parser\" {DAY} (u undoes)");
        assert_eq!(status(&wb, cx), said, "{order:?}");
        assert!(!drawn(&wb, cx).contains(&40), "{order:?}");
        assert_eq!(undoes(&wb, cx, &mut daemon), [unwipe(1)], "{order:?}");
        assert!(drawn(&wb, cx).contains(&40), "{order:?}");
        assert_eq!(undoes(&wb, cx, &mut daemon), [], "{order:?}");
        assert_eq!(status(&wb, cx), "nothing to undo", "{order:?}");
    }
}

#[gpui::test]
fn a_lost_connection_leaves_each_wipe_its_own_step(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = listed(cx);
    paste(cx, &[20, 30, 40].map(session).join(" "));
    draw(cx);
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), [wipe(20)]);
    daemon.does(&wb, cx, &wipe(20));
    assert_eq!(asked(&wb, cx), [wipe(30)]);
    daemon.wipes(30);
    on_model(&wb, cx, |m| m.on_lost(1, &wipe(30)));
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    super::reconnect::back(&wb, cx, &[]);
    answer(&wb, cx, &NODES, Ok(json!(daemon.nodes)));
    answer(&wb, cx, &GET, Ok(json!(CanvasLayout::default())));
    assert_eq!(asked(&wb, cx), [], "nothing is sent again by itself");
    answer(&wb, cx, &Call::WipeList {}, Ok(json!(daemon.waiting())));
    let not = "connection lost — not done: wipe a chat";
    assert_eq!(status(&wb, cx), not, "the third one");
    assert!(drawn(&wb, cx).contains(&40));
    assert_eq!(undoes(&wb, cx, &mut daemon), [unwipe(2)]);
    assert_eq!(undoes(&wb, cx, &mut daemon), [unwipe(1)]);
    press(cx, "ctrl-r");
    assert_eq!(
        daemon.does_all(&wb, cx),
        [wipe(20)],
        "again without a window"
    );
    assert_eq!(undoes(&wb, cx, &mut daemon), [unwipe(3)]);
}

#[gpui::test]
fn who_opens_another_canvas_meanwhile_finds_the_step_on_the_first(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = listed(cx);
    paste(cx, &[20, 40].map(session).join(" "));
    draw(cx);
    press(cx, "enter");
    let first = asked(&wb, cx);
    let mut there = said(200, None, Role::User, "elsewhere");
    there.project_id = 2;
    opens_with(&wb, cx, 2, vec![there]);
    daemon.does(&wb, cx, &first[0]);
    assert_eq!(daemon.does_all(&wb, cx), [wipe(40)]);
    assert!(!status(&wb, cx).contains("wiped"), "{}", status(&wb, cx));
    assert_eq!(undoes(&wb, cx, &mut daemon), []);
    opens_with(&wb, cx, 1, daemon.nodes.clone());
    answer(&wb, cx, &GET, Ok(json!(CanvasLayout::default())));
    assert_eq!(undoes(&wb, cx, &mut daemon), [unwipe(2), unwipe(1)]);
}

fn moves_40(wb: &Entity<Workbench>, cx: View, daemon: &mut Daemon) -> Vec<SectionLayout> {
    let item = json!({"kind": "note", "title": "note", "text": "n"});
    let of_a_deleted_chat = clerse_protocol::View {
        node_id: Some(91),
        ..a_view(5, serde_json::from_value(item).unwrap())
    };
    tell(
        wb,
        cx,
        Event::ViewUpdated {
            view: of_a_deleted_chat,
        },
    );
    let mut with_card = section_40(wb, cx);
    with_card.windows = vec![ViewsWindow {
        id: 1,
        cards: vec![clerse_protocol::Card::View(5)],
        ..Default::default()
    }];
    daemon.saves_40(wb, cx, with_card, None);
    let before = section_40(wb, cx);
    let tile = TileTree::Leaf(SectionTile::Views(1));
    assert_eq!(before.tree, Some(tile), "the card stands beside the chat");
    let mut moved = before.clone();
    moved.x += 500.;
    daemon.saves_40(wb, cx, moved, Some("move"));
    vec![before]
}

fn section_40(wb: &Entity<Workbench>, cx: View) -> SectionLayout {
    wb.update(cx, |t, _| {
        let mut all = t.live_mut().unwrap().sections.iter();
        all.find(|s| s.layout.root == 40).unwrap().layout.clone()
    })
}

fn undo_of_40_is_heard_but_not_read(wb: &Entity<Workbench>, cx: View, daemon: &mut Daemon) {
    types(cx, "fix");
    press(cx, "enter");
    assert_eq!(daemon.does_all(wb, cx), [wipe(40)]);
    press(cx, "escape");
    press(cx, "escape");
    press(cx, "u");
    assert_eq!(asked(wb, cx), [unwipe(1)]);
    let back = daemon.brings_back(1);
    answer(wb, cx, &unwipe(1), Ok(json!(null)));
    tell(wb, cx, back);
}

fn place_of(wb: &Entity<Workbench>, cx: View, id: WinId) -> [f32; 4] {
    wb.read_with(cx, |t, _| {
        let win = t.scene.windows.iter().find(|w| w.id == id).unwrap();
        [win.rect.x, win.rect.y, win.rect.w, win.rect.h]
    })
}

#[gpui::test]
fn a_connection_lost_during_undo_leaves_the_chat_its_number(cx: &mut TestAppContext) {
    for how in [Break::WipesFirst, Break::NodesFirst, Break::WipesLast] {
        an_undo_is_broken_off(cx, how);
    }
}

#[gpui::test]
fn another_canvas_opened_during_undo_leaves_the_chat_its_number(cx: &mut TestAppContext) {
    an_undo_is_broken_off(cx, Break::OtherFolder);
}

fn an_undo_is_broken_off(cx: &mut TestAppContext, how: Break) {
    let (wb, cx, mut daemon) = listed(cx);
    let before = moves_40(&wb, cx, &mut daemon);
    let moved = place_of(&wb, cx, 40);
    undo_of_40_is_heard_but_not_read(&wb, cx, &mut daemon);
    let back = daemon.breaks_off_and_undoes_once_the_canvas_is_read(&wb, cx, how, moved);
    assert_eq!(back, [before], "{how:?}");
}

#[gpui::test]
fn an_undo_of_a_wipe_during_a_lost_connection_leaves_the_chat_its_number(cx: &mut TestAppContext) {
    for how in BREAKS {
        let (wb, cx, mut daemon) = opened_with(chats(), cx);
        let before = moves_40(&wb, cx, &mut daemon);
        let moved = place_of(&wb, cx, 40);
        daemon.wipes(40);
        daemon.breaks_off(&wb, cx, Break::NodesFirst);
        let back = daemon.brings_back(1);
        tell(&wb, cx, back);
        let back = daemon.breaks_off_and_undoes_once_the_canvas_is_read(&wb, cx, how, moved);
        assert_eq!(back, [before], "{how:?}");
    }
}

#[gpui::test]
fn a_wipe_and_its_undo_broken_off_leave_the_chat_its_number(cx: &mut TestAppContext) {
    for how in BREAKS {
        let (wb, cx, mut daemon) = opened_with(chats(), cx);
        let before = moves_40(&wb, cx, &mut daemon);
        let moved = place_of(&wb, cx, 40);
        let (_, wiped) = daemon.wipes(40);
        tell(&wb, cx, wiped);
        let back = daemon.brings_back(1);
        tell(&wb, cx, back);
        daemon.breaks_off_and_40_stays(&wb, cx, how, moved);
        let back = sections_after_undo(&wb, cx);
        assert_eq!(back, [before], "{how:?}");
    }
}

#[gpui::test]
fn an_undo_and_redo_broken_off_leave_the_chat_its_number(cx: &mut TestAppContext) {
    for how in BREAKS {
        let (wb, cx, mut daemon) = opened_with(chats(), cx);
        let before = moves_40(&wb, cx, &mut daemon);
        let (_, wiped) = daemon.wipes(40);
        tell(&wb, cx, wiped);
        daemon.reads(&wb, cx);
        let back = daemon.brings_back(1);
        tell(&wb, cx, back);
        let (_, again) = daemon.wipes(40);
        tell(&wb, cx, again);
        daemon.breaks_off(&wb, cx, how);
        let back = daemon.brings_back(2);
        tell(&wb, cx, back);
        daemon.reads(&wb, cx);
        let back = sections_after_undo(&wb, cx);
        assert_eq!(back, [before], "{how:?}");
    }
}

#[gpui::test]
fn without_a_daemon_nothing_is_wiped_and_the_words_stay(cx: &mut TestAppContext) {
    let (wb, cx, _) = listed(cx);
    types(cx, "fix");
    on_model(&wb, cx, |m| m.connected = false);
    press(cx, "enter");
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(box_text(&wb, cx), "/wipe fix");
    assert_eq!(above_the_box(&wb, cx), says("not connected"));
}
