use super::clear::{later, open_family, tell};
use super::unsent::{finds, left, opens_with, select};
use super::*;
use crate::canvas::scene::Rect;
use crate::chat::side::side_win;
use crate::chat::slash::{SEND_FIRST, SuggestBody};
use crate::state::side_windows::{SideKey, SideKind};
use clerse_model::test_support::agent;
use clerse_model::test_support::shell;
use clerse_protocol::{
    AgentStatus, CanvasLayout, ErrorCode, Node, NodeStatus, RpcError, SectionLayout, SectionTile,
    ShellStatus, TileWidth, WaitingWipe,
};
use clerse_theme::components::Tone;
use std::cell::RefCell;
use std::collections::BTreeMap;

pub(super) const GET: Call = Call::CanvasGet { project_id: 1 };
const WIPED: &str = "chat wiped: gone for good in 24 hours (u undoes)";
pub(super) const BUSY: &str =
    "A reply is running in this chat. Stop it or wait for it, then wipe the chat.";

pub(super) fn wipe(node_id: NodeId) -> Call {
    Call::ChatWipe {
        node_id,
        keep_window: true,
        now: false,
    }
}

pub(super) fn unwipe(wipe_id: i64) -> Call {
    Call::ChatUnwipe { wipe_id }
}

pub(super) fn chat(node_id: NodeId) -> Call {
    Call::ChatNodes { node_id }
}

pub(super) fn say(id: NodeId, parent: Option<NodeId>, role: Role) -> Node {
    said(id, parent, role, &format!("text {id}"))
}

pub(super) fn branch(id: NodeId, docked: bool) -> Node {
    let mut n = heads_branch(say(id, Some(2), Role::User));
    n.content.docked = docked;
    n
}

pub(super) fn cut(id: NodeId, from: NodeId, closed: bool) -> Node {
    let mut n = branch(id, false);
    n.parent_id = None;
    n.content.detached_from = Some(from);
    n.content.off_canvas = closed;
    n
}

pub(super) fn heir(id: NodeId, of_branch: bool) -> Node {
    let mut n = node(id, of_branch.then_some(2), Role::User);
    n.status = NodeStatus::Draft;
    if of_branch { heads_branch(n) } else { n }
}

pub(super) fn reply(id: NodeId, parent: NodeId) -> Node {
    say(id, Some(parent), Role::Assistant)
}

#[derive(Clone, Default)]
pub(super) struct Daemon {
    pub(super) chats: BTreeMap<NodeId, Vec<Node>>,
    pub(super) layout: CanvasLayout,
    pub(super) wiped: RefCell<Vec<WaitingWipe>>,
}

impl Daemon {
    fn family(second_docked: bool) -> Self {
        let first = [say(1, None, Role::User), reply(2, 1)];
        let branches = [
            branch(3, false),
            reply(4, 3),
            branch(5, second_docked),
            reply(6, 5),
        ];
        Daemon {
            chats: [(1, first.into_iter().chain(branches).collect())].into(),
            ..Daemon::default()
        }
    }

    pub(super) fn chat_1_wiped(&self, to: NodeId) -> Self {
        let mut layout = self.layout.clone();
        layout.swap(1, to);
        let chats = [
            (to, vec![heir(to, false)]),
            (3, vec![cut(3, to, false), reply(4, 3)]),
            (5, vec![cut(5, to, true), reply(6, 5)]),
        ];
        Daemon {
            chats: chats.into(),
            layout,
            wiped: self.wiped.clone(),
        }
    }

    pub(super) fn branch_wiped(&self, head: NodeId, to: NodeId) -> Self {
        let mut next = self.clone();
        next.layout.swap(head, to);
        let nodes = next.chats.get_mut(&1).unwrap();
        nodes.retain(|n| n.id != head && n.parent_id != Some(head));
        nodes.push(heir(to, true));
        next
    }

    pub(super) fn nodes(&self) -> Vec<Node> {
        self.chats.values().flatten().cloned().collect()
    }

    pub(super) fn event(
        &self,
        wipe_id: i64,
        (node_id, heir_id): (NodeId, NodeId),
        undone: bool,
    ) -> Event {
        let mut wiped = self.wiped.borrow_mut();
        wiped.retain(|w| w.wipe_id != wipe_id);
        if !undone {
            wiped.push(waiting(wipe_id, node_id, heir_id));
        }
        Event::ChatWiped {
            wipe_id,
            project_id: 1,
            node_id,
            heir_id,
            undone,
            chats: self.chats.keys().copied().collect(),
            canvases: vec![1],
        }
    }

    pub(super) fn says(&self, call: &Call) -> Result<serde_json::Value, RpcError> {
        match call {
            Call::CanvasGet { .. } => Ok(json!(self.layout)),
            Call::ChatNodes { node_id } => match self.chats.get(node_id) {
                Some(nodes) => Ok(json!({"chat_id": node_id, "nodes": nodes})),
                None => Err(RpcError::new(ErrorCode::NotFound, "no such chat")),
            },
            Call::WipeList {} => Ok(json!(*self.wiped.borrow())),
            other => panic!("{other:?}"),
        }
    }

    pub(super) fn answers(&self, wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
        for call in reads(wb, cx) {
            self.answers_one(wb, cx, &call, self.says(&call));
        }
    }

    fn answers_one(
        &self,
        wb: &Entity<Workbench>,
        cx: &mut VisualTestContext,
        call: &Call,
        said: Result<serde_json::Value, RpcError>,
    ) {
        let looks_for_it = matches!(call, Call::ChatNodes { .. }) && said.is_err();
        answer(wb, cx, call, said);
        if looks_for_it {
            let list = Call::WipeList {};
            wb.update(cx, |t, _| {
                t.live_mut().unwrap().outbox.retain(|c| *c != list);
            });
            answer(wb, cx, &list, self.says(&list));
        }
    }
}

pub(super) fn reads(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    wb.update(cx, |t, _| {
        let out = &mut t.live_mut().unwrap().outbox;
        let read = |c: &mut Call| matches!(c, Call::CanvasGet { .. } | Call::ChatNodes { .. });
        out.extract_if(.., read).collect()
    })
}

pub(super) fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    result: Result<serde_json::Value, RpcError>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, result);
            l.send_all(next);
        });
    });
    draw(cx);
}

pub(super) fn on_model<R>(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Model) -> R,
) -> R {
    wb.update(cx, |t, _| f(&mut t.live_mut().unwrap().model))
}

pub(super) fn asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent(wb, cx);
    calls.retain(|c| {
        matches!(
            c,
            Call::ChatWipe { .. }
                | Call::ChatUnwipe { .. }
                | Call::ChatClear { .. }
                | Call::TurnSend { .. }
        )
    });
    calls
}

pub(super) fn enter(cx: &mut VisualTestContext, typed: &str) {
    cx.simulate_keystrokes("enter");
    cx.simulate_input(typed);
    cx.simulate_keystrokes("enter");
    draw(cx);
}

pub(super) fn wiped_as(wipe_id: i64, heir_id: NodeId) -> serde_json::Value {
    json!({"wipe_id": wipe_id, "heir_id": heir_id})
}

pub(super) fn waiting(wipe_id: i64, node_id: NodeId, heir_id: NodeId) -> WaitingWipe {
    WaitingWipe {
        wipe_id,
        node_id,
        heir_id,
        project_id: 1,
        title: None,
        wiped_at: 0,
        erase_at: 1,
    }
}

pub(super) fn list(wb: &Entity<Workbench>, cx: &mut VisualTestContext, all: &[WaitingWipe]) {
    answer(wb, cx, &Call::WipeList {}, Ok(json!(all)));
}

pub(super) type Stand = (BTreeMap<WinId, [f32; 4]>, Vec<[f32; 4]>, (f32, f32, f32));

pub(super) fn stand(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    (now, was): (WinId, WinId),
) -> Stand {
    let at = |r: Rect| [r.x, r.y, r.w, r.h];
    wb.read_with(cx, |t, _| {
        let name = |id| if id == now { was } else { id };
        let wins = t.scene.windows.iter().map(|w| (name(w.id), at(w.rect)));
        let c = t.target_camera();
        (
            wins.collect(),
            t.scene.sections.iter().map(|s| at(s.rect)).collect(),
            (c.pan.x, c.pan.y, c.zoom),
        )
    })
}

pub(super) fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    on_model(wb, cx, |m| m.status.clone())
}

pub(super) fn line_in(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    win: WinId,
) -> Option<String> {
    wb.read_with(cx, |t, cx| {
        let status = t.windows.get(&win)?.read(cx).status.clone();
        let (words, tone) = status?;
        assert_eq!(tone, Tone::News, "an empty chat draws no other line");
        Some(words)
    })
}

pub(super) fn above_the_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    wb.read_with(cx, |t, cx| {
        (t.windows.values()).find_map(|w| {
            match &w.read(cx).composer_ui.as_ref()?.suggest.as_ref()?.body {
                SuggestBody::Message(m) => Some(m.to_string()),
                SuggestBody::Rows { .. } => None,
            }
        })
    })
}

pub(super) fn drawn(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<WinId> {
    let mut ids: Vec<WinId> = wb.read_with(cx, |t, _| {
        let chats = (t.scene.windows.iter()).filter(|w| crate::viewer::view_of_win(w.id).is_none());
        chats.map(|w| w.id).collect()
    });
    ids.sort_unstable();
    ids
}

fn moves_section(wb: &Entity<Workbench>, cx: &mut VisualTestContext, by: f64) -> CanvasLayout {
    let root = wb.update(cx, |t, _| t.live_mut().unwrap().sections[0].layout.root);
    moves_section_of(wb, cx, root, by)
}

fn moves_section_of(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    root: NodeId,
    by: f64,
) -> CanvasLayout {
    let calls = wb.update_in(cx, |t, w, cx| {
        let mut calls = vec![];
        t.with_live(w, cx, |l| {
            let of_root = l.sections.iter().find(|s| s.layout.root == root);
            let was = of_root.unwrap().layout.clone();
            let mut now = was.clone();
            now.x += by;
            calls = l.model.arrange(&[was], &[now], Some("move section"));
            l.dirty = true;
        });
        calls
    });
    draw(cx);
    let [Call::CanvasSet { layout, .. }] = &calls[..] else {
        panic!("{calls:?}");
    };
    layout.clone()
}

fn set(layout: &CanvasLayout) -> Call {
    Call::CanvasSet {
        project_id: 1,
        layout: layout.clone(),
        seen: None,
    }
}

pub(super) fn family(
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext, Daemon) {
    let (wb, cx) = open_family(cx);
    let mut daemon = Daemon::family(true);
    daemon.layout = moves_section(&wb, cx, 60.);
    answer(&wb, cx, &set(&daemon.layout), Ok(json!(null)));
    on_model(&wb, cx, |m| m.undo = Default::default());
    list(&wb, cx, &[]);
    later(cx, 2000);
    sent_all(&wb, cx);
    (wb, cx, daemon)
}

fn wipes_chat_1(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &Daemon,
    (id, to): (i64, NodeId),
) -> Daemon {
    enter(cx, "/wipe");
    answer(wb, cx, &wipe(1), Ok(wiped_as(id, to)));
    let after = daemon.chat_1_wiped(to);
    tell(wb, cx, after.event(id, (1, to), false));
    after.answers(wb, cx);
    asked(wb, cx);
    after
}

fn undoes(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &Daemon,
    (id, heir): (i64, NodeId),
) {
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(wb, cx), [unwipe(id)]);
    answer(wb, cx, &unwipe(id), Ok(json!(null)));
    tell(wb, cx, daemon.event(id, (1, heir), true));
    daemon.answers(wb, cx);
}

#[gpui::test]
fn wipe_goes_out_once_for_the_window_of_the_box(cx: &mut TestAppContext) {
    for (at, head) in [(2, 1), (4, 3)] {
        let (wb, cx, _) = family(cx);
        select(&wb, cx, at);
        enter(cx, "/wipe");
        assert_eq!(asked(&wb, cx), [wipe(head)]);
        assert_eq!(box_text(&wb, cx), "");
        later(cx, 2000);
        assert_eq!(asked(&wb, cx), []);
    }
}

#[gpui::test]
fn wipe_stands_behind_clear_and_is_picked_there(cx: &mut TestAppContext) {
    let (wb, cx, _) = family(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/");
    draw(cx);
    let rows: Vec<(String, String)> = wb.read_with(cx, |t, cx| {
        let suggest = t.windows[&1].read(cx).composer_ui.as_ref();
        match &suggest.unwrap().suggest.as_ref().unwrap().body {
            SuggestBody::Rows { rows, .. } => (rows.iter().take(4))
                .map(|r| (r.label.to_string(), r.note.clone().unwrap().to_string()))
                .collect(),
            SuggestBody::Message(m) => panic!("{m}"),
        }
    });
    let names: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(names, ["/clear", "/wipe", "/wipe-now", "/compact"]);
    assert_eq!(rows[1].1, "moves this chat to the trash, fresh session");
    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(asked(&wb, cx), [wipe(1)]);
}

#[gpui::test]
fn the_empty_chat_stands_where_the_wiped_one_stood(cx: &mut TestAppContext) {
    for event_first in [false, true] {
        let (wb, cx, daemon) = family(cx);
        cx.simulate_keystrokes("a");
        draw(cx);
        assert!(on_model(&wb, cx, |m| m.views_open()));
        cx.simulate_keystrokes("escape");
        let before = stand(&wb, cx, (1, 1));
        assert_eq!(before.0.len(), 4, "chat, branch and two cards");
        enter(cx, "/wipe");
        let after = daemon.chat_1_wiped(9);
        let event = after.event(3, (1, 9), false);
        if event_first {
            tell(&wb, cx, event);
            after.answers(&wb, cx);
            answer(&wb, cx, &wipe(1), Ok(wiped_as(3, 9)));
        } else {
            answer(&wb, cx, &wipe(1), Ok(wiped_as(3, 9)));
            tell(&wb, cx, event);
            after.answers(&wb, cx);
        }
        for ms in [0, 2000] {
            later(cx, ms);
            assert_eq!(stand(&wb, cx, (9, 1)), before);
            assert_eq!(drawn(&wb, cx), [3, 9]);
            assert_eq!(line_in(&wb, cx, 9).as_deref(), Some(WIPED));
        }
        wb.read_with(cx, |t, _| {
            assert_eq!((t.scene.selected, t.composer_win), (Some(9), Some(9)));
            let w = t.scene.windows.iter().find(|w| w.id == 9).unwrap();
            assert_eq!(w.title, "New chat");
            assert!(!t.live_ref().unwrap().model.views_open());
        });
        cx.simulate_input("go on");
        assert_eq!(box_text(&wb, cx), "go on", "the caret is in its box");
        cx.simulate_keystrokes("enter");
        let to: Vec<NodeId> = (asked(&wb, cx).iter())
            .filter_map(|c| match c {
                Call::TurnSend { node_id, .. } => Some(*node_id),
                _ => None,
            })
            .collect();
        assert_eq!(to, [9]);
    }
}

#[gpui::test]
fn the_repos_stay_in_the_boxes_until_the_new_list_comes(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let list = Call::RepoList { project_id: 1 };
    let repos = json!([{"path": "/r", "there": true, "not_linked": null}]);
    let of = |chat: NodeId| json!([{"chat_id": chat, "repos": repos}]);
    answer(&wb, cx, &list, Ok(of(1)));
    let shown = |cx: &mut VisualTestContext, chats: [NodeId; 2]| {
        on_model(&wb, cx, |m| {
            chats.map(|chat| m.repos_of(chat).map(<[_]>::len))
        })
    };
    assert_eq!(shown(cx, [1, 3]), [Some(1); 2]);
    enter(cx, "/wipe");
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    sent(&wb, cx);
    for read in [chat(3), chat(5), chat(9)] {
        answer(&wb, cx, &read, after.says(&read));
    }
    answer(&wb, cx, &GET, after.says(&GET));
    assert_eq!(drawn(&wb, cx), [3, 9]);
    assert_eq!(shown(cx, [9, 3]), [Some(1); 2]);
    assert!(sent(&wb, cx).contains(&list), "the daemon knows better");
    answer(&wb, cx, &list, Ok(json!([])));
    assert_eq!(shown(cx, [9, 3]), [None; 2]);
}

fn started_by_branch(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    kind: SideKind,
) -> Vec<i64> {
    let key = SideKey { kind, owner: 3 };
    wb.read_with(cx, |t, _| {
        let list = t.live_ref().unwrap().sides.get(&key);
        list.into_iter().flatten().map(|e| e.id).collect()
    })
}

#[gpui::test]
fn a_branch_keeps_its_commands_through_a_wipe_and_its_undo(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let list = |node_id| Call::ShellList { node_id };
    let runs = |chat: NodeId| {
        json!([{"id": 7, "project_id": 1, "chat_id": chat, "parent_node_id": 4,
            "tool_call_id": "t", "command": "npm run dev", "status": "running",
            "started_at": 0}])
    };
    let kind = SideKind::Shells;
    let shown = |cx: &mut VisualTestContext| {
        let window = wb.read_with(cx, |t, _| {
            let mut all = t.scene.windows.iter();
            all.any(|w| w.id == side_win(kind, 7))
        });
        (started_by_branch(&wb, cx, kind), window)
    };
    answer(&wb, cx, &list(1), Ok(runs(1)));
    wb.update(cx, |t, cx| {
        t.open_side(SideKey { kind, owner: 3 }, 7, cx);
    });
    draw(cx);
    assert_eq!(shown(cx), (vec![7], true));
    select(&wb, cx, 2);
    enter(cx, "/wipe");
    assert_eq!(asked(&wb, cx), [wipe(1)]);
    let after = daemon.chat_1_wiped(9);
    answer(&wb, cx, &wipe(1), Ok(wiped_as(3, 9)));
    tell(&wb, cx, after.event(3, (1, 9), false));
    after.answers(&wb, cx);
    assert_eq!(shown(cx), (vec![7], true), "in the same step");
    answer(&wb, cx, &list(3), Ok(runs(3)));
    assert_eq!(shown(cx), (vec![7], true));

    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(&wb, cx), [unwipe(3)]);
    tell(&wb, cx, daemon.event(3, (1, 9), true));
    daemon.answers(&wb, cx);
    assert_eq!(shown(cx), (vec![7], true), "in the same step");
    answer(&wb, cx, &list(3), Ok(runs(3)));
    assert!(sent_all(&wb, cx).contains(&list(1)), "it is read again");
    answer(&wb, cx, &list(1), Ok(runs(1)));
    assert_eq!(
        shown(cx),
        (vec![7], true),
        "a late answer takes nothing away"
    );
}

#[gpui::test]
fn an_agent_started_in_a_branch_during_a_wipe_is_there_after_undo(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    wipes_chat_1(&wb, cx, &daemon, (3, 9));
    let mut made = agent("a", AgentStatus::Running, 1);
    (made.chat_id, made.parent_node_id) = (3, 4);
    let id = made.id;
    tell(&wb, cx, Event::AgentUpdated { agent: made });
    let shown = |cx: &mut VisualTestContext| started_by_branch(&wb, cx, SideKind::Agents);
    assert_eq!(shown(cx), [id]);
    undoes(&wb, cx, &daemon, (3, 9));
    assert_eq!(shown(cx), [id]);
    let list = Call::AgentList { node_id: 1 };
    assert!(sent_all(&wb, cx).contains(&list), "it is read again");
}

#[gpui::test]
fn a_wiped_branch_says_so_and_keeps_its_place(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    select(&wb, cx, 4);
    let before = stand(&wb, cx, (3, 3));
    enter(cx, "/wipe");
    answer(&wb, cx, &wipe(3), Ok(wiped_as(3, 9)));
    let after = daemon.branch_wiped(3, 9);
    tell(&wb, cx, after.event(3, (3, 9), false));
    after.answers(&wb, cx);
    later(cx, 2000);
    assert_eq!(drawn(&wb, cx), [1, 9]);
    let (wins, sections, _) = stand(&wb, cx, (9, 3));
    assert_eq!((wins, sections), (before.0, before.1));
    let said = "branch wiped: gone for good in 24 hours (u undoes)";
    assert_eq!(line_in(&wb, cx, 9).as_deref(), Some(said));
}

pub(super) const BRANCH_LEFT: &str =
    "\"text 3\" left the canvas. It is under Closed, behind the chat's name.";

pub(super) fn branch_3_leaves(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    after: &mut Daemon,
) {
    after.chats.get_mut(&3).unwrap()[0].content.off_canvas = true;
    let node = cut(3, 9, true);
    tell(wb, cx, Event::NodeUpdated { node });
    super::plus::stand(wb, cx, &[(9, 0)]);
}

fn wipes_chat_1_and_branch_3_leaves(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &Daemon,
) -> Daemon {
    super::plus::stand(wb, cx, &[(1, 0)]);
    enter(cx, "/wipe");
    answer(wb, cx, &wipe(1), Ok(wiped_as(3, 9)));
    let mut after = daemon.chat_1_wiped(9);
    tell(wb, cx, after.event(3, (1, 9), false));
    branch_3_leaves(wb, cx, &mut after);
    after.answers(wb, cx);
    asked(wb, cx);
    after
}

#[gpui::test]
fn a_wipe_that_sends_a_branch_off_the_canvas_says_both(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    wipes_chat_1_and_branch_3_leaves(&wb, cx, &daemon);
    assert_eq!(line_in(&wb, cx, 9), Some(format!("{WIPED}\n{BRANCH_LEFT}")));
}

#[gpui::test]
fn the_branch_that_left_is_said_no_more_once_a_chat_comes(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    wipes_chat_1_and_branch_3_leaves(&wb, cx, &daemon);
    assert_eq!(line_in(&wb, cx, 9), Some(format!("{WIPED}\n{BRANCH_LEFT}")));
    let node = cut(3, 9, false);
    tell(&wb, cx, Event::NodeUpdated { node });
    super::plus::stand(&wb, cx, &[(9, 0), (3, 1)]);
    assert_eq!(line_in(&wb, cx, 9).as_deref(), Some(WIPED));
}

#[gpui::test]
fn a_wipe_says_nothing_of_a_chat_that_left_before_it(cx: &mut TestAppContext) {
    let both = format!("{WIPED}\n{BRANCH_LEFT}");
    for (another_line_came, a_branch_leaves, said) in [
        (true, false, WIPED),
        (false, false, WIPED),
        (true, true, &both),
        (false, true, &both),
    ] {
        let (wb, cx, daemon) = family(cx);
        super::plus::stand(&wb, cx, &[(1, 0), (20, 1)]);
        let mut left = say(20, None, Role::User);
        left.content.off_canvas = true;
        tell(&wb, cx, Event::NodeUpdated { node: left });
        tell(
            &wb,
            cx,
            Event::NodeCreated {
                node: say(21, None, Role::User),
            },
        );
        super::plus::stand(&wb, cx, &[(1, 0), (21, 1)]);
        assert_eq!(status(&wb, cx), BRANCH_LEFT.replace('3', "20"));
        if another_line_came {
            on_model(&wb, cx, |m| m.status = "message copied".into());
        }
        select(&wb, cx, 2);
        match a_branch_leaves {
            true => wipes_chat_1_and_branch_3_leaves(&wb, cx, &daemon),
            false => wipes_chat_1(&wb, cx, &daemon, (3, 9)),
        };
        let line = line_in(&wb, cx, 9);
        assert_eq!(line.as_deref(), Some(said), "{another_line_came}");
    }
}

#[gpui::test]
fn a_wiped_chat_keeps_its_place_in_the_plus_until_the_list_is_told_again(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    super::plus::stand(&wb, cx, &[(1, 3)]);
    later(cx, 2000);
    let before = stand(&wb, cx, (1, 1));
    let [x, y, ..] = before.0[&1];
    assert!(y > 0., "it stands under the empty middle");
    wipes_chat_1(&wb, cx, &daemon, (3, 9));
    let after = stand(&wb, cx, (9, 1));
    assert_eq!((after.0[&1][0], after.0[&1][1]), (x, y));
    assert_eq!(after.2, before.2, "the view stays");
    undoes(&wb, cx, &daemon, (3, 9));
    later(cx, 2000);
    assert_eq!(stand(&wb, cx, (1, 1)), before);
}

#[gpui::test]
fn the_line_names_a_copy_clerse_does_not_know(cx: &mut TestAppContext) {
    for (account, who) in [(2, "Codex"), (3, "Antigravity")] {
        let (wb, cx, mut daemon) = family(cx);
        let driver = on_model(&wb, cx, |m| {
            m.accounts.retain(|a| a.id == 1);
            let mut other = m.accounts[0].clone();
            other.id = account;
            other.driver = match account {
                2 => clerse_protocol::Driver::Codex,
                _ => clerse_protocol::Driver::Antigravity,
            };
            m.accounts.push(other);
            for n in m.nodes.iter_mut().filter(|n| n.id == 2) {
                n.account_id = account;
            }
            m.agent_of(2).to_string()
        });
        assert_eq!(driver, who);
        daemon = wipes_chat_1(&wb, cx, &daemon, (3, 9));
        assert!(daemon.chats.contains_key(&9));
        assert_eq!(
            status(&wb, cx),
            format!("{WIPED}. {who} keeps its own copy")
        );
    }
}

#[gpui::test]
fn undo_brings_the_chat_back_with_what_was_typed_since(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let before = stand(&wb, cx, (1, 1));
    wipes_chat_1(&wb, cx, &daemon, (3, 9));
    cx.simulate_input("typed since");
    undoes(&wb, cx, &daemon, (3, 9));
    later(cx, 2000);
    assert_eq!(stand(&wb, cx, (1, 1)), before);
    assert_eq!(drawn(&wb, cx), [1, 3]);
    assert_eq!(box_text(&wb, cx), "typed since");
    wb.read_with(cx, |t, _| {
        assert_eq!((t.scene.selected, t.composer_win), (Some(1), Some(1)));
    });
    cx.simulate_keystrokes("ctrl-r");
    draw(cx);
    assert_eq!(asked(&wb, cx), [wipe(1)]);
}

#[gpui::test]
fn undo_brings_the_plan_of_a_chat_with_branches_back(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = family(cx);
    let reply = &mut daemon.chats.get_mut(&1).unwrap()[1];
    reply.content.tools = vec![clerse_protocol::ToolCall {
        name: "TaskCreate".into(),
        ..Default::default()
    }];
    let tasks = json!([{"id": "1", "subject": "step", "status": "completed"}]);
    let has_plan = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
            let Body::Thread { items, .. } = &chat.body else {
                panic!()
            };
            items.iter().any(|i| i.plan_note() == Some((1, 1)))
        })
    };
    wipes_chat_1(&wb, cx, &daemon, (3, 9));
    undoes(&wb, cx, &daemon, (3, 9));
    assert!(!has_plan(&wb, cx), "not told yet");

    let mut plans = sent_all(&wb, cx);
    plans.retain(|c| matches!(c, Call::PlanGet { .. }));
    assert_eq!(plans, [2, 4, 6].map(|node_id| Call::PlanGet { node_id }));
    answer(&wb, cx, &plans[0], Ok(tasks));
    assert!(has_plan(&wb, cx));
}

#[gpui::test]
fn redo_moves_the_new_heir(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let before = stand(&wb, cx, (1, 1));
    wipes_chat_1(&wb, cx, &daemon, (3, 9));
    undoes(&wb, cx, &daemon, (3, 9));
    cx.simulate_keystrokes("ctrl-r");
    draw(cx);
    let again = daemon.chat_1_wiped(10);
    tell(&wb, cx, again.event(4, (1, 10), false));
    again.answers(&wb, cx);
    answer(&wb, cx, &wipe(1), Ok(wiped_as(4, 10)));
    later(cx, 2000);
    assert_eq!(stand(&wb, cx, (10, 1)), before);
    assert_eq!(status(&wb, cx), WIPED);
    asked(&wb, cx);
    undoes(&wb, cx, &daemon, (4, 10));
    assert_eq!(drawn(&wb, cx), [1, 3]);
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn undo_leaves_the_user_in_the_chat_they_went_to(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    wipes_chat_1(&wb, cx, &daemon, (3, 9));
    cx.simulate_keystrokes("escape");
    select(&wb, cx, 4);
    let camera = stand(&wb, cx, (9, 1)).2;
    undoes(&wb, cx, &daemon, (3, 9));
    later(cx, 2000);
    assert_eq!(drawn(&wb, cx), [1, 3]);
    assert_eq!(stand(&wb, cx, (1, 1)).2, camera);
    assert_eq!(on_model(&wb, cx, |m| m.selected), Some(4));
}

#[gpui::test]
fn a_waiting_wipe_is_one_step_after_a_restart(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let after = daemon.chat_1_wiped(9);
    let nodes = Call::NodeList { project_id: 1 };
    answer(&wb, cx, &nodes, Ok(json!(after.nodes())));
    on_model(&wb, cx, |m| {
        m.on_closed("restart");
        m.on_connected();
        m.on_response(
            &Call::ProjectList {},
            Ok(json!([Project {
                id: 1,
                path: "/w".into(),
                name: "w".into(),
                ..Default::default()
            }])),
        );
    });
    sent_all(&wb, cx);
    answer(&wb, cx, &nodes, Ok(json!(after.nodes())));
    answer(&wb, cx, &GET, Ok(json!(after.layout)));
    draw(cx);
    let lists = |calls: &[Call]| calls.iter().filter(|c| **c == Call::WipeList {}).count();
    assert_eq!(lists(&sent_all(&wb, cx)), 1);
    let mut foreign = waiting(7, 70, 71);
    foreign.project_id = 2;
    let all = [waiting(2, 100, 101), foreign, waiting(3, 1, 9)];
    let act = |cx: &mut VisualTestContext| {
        on_model(&wb, cx, |m| {
            let hide = Call::ReplyUpdate {
                node_id: 4,
                hidden: Some(true),
                display_text: None,
            };
            m.act("hide reply", vec![hide.clone()], vec![hide]);
        });
    };
    act(cx);
    list(&wb, cx, &all);
    list(&wb, cx, &all);
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(&wb, cx), [], "what was done since goes first");
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(&wb, cx), [unwipe(3)]);
    answer(&wb, cx, &unwipe(3), Ok(json!(null)));
    tell(&wb, cx, daemon.event(3, (1, 9), true));
    daemon.answers(&wb, cx);
    assert_eq!(drawn(&wb, cx), [1, 3]);
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(&wb, cx), [unwipe(2)]);
    let refused = RpcError::new(ErrorCode::BadRequest, "gone");
    answer(&wb, cx, &unwipe(2), Err(refused));
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn a_refused_wipe_says_why_above_the_box_and_changes_nothing(cx: &mut TestAppContext) {
    let (wb, cx, _) = family(cx);
    let before = stand(&wb, cx, (1, 1));
    enter(cx, "/wipe");
    asked(&wb, cx);
    let refused = || Err(RpcError::new(ErrorCode::Busy, BUSY));
    answer(&wb, cx, &wipe(1), refused());
    assert_eq!(above_the_box(&wb, cx).as_deref(), Some(BUSY));
    assert_eq!(box_text(&wb, cx), "/wipe");
    assert_eq!(stand(&wb, cx, (1, 1)), before);
    cx.simulate_keystrokes("ctrl-a delete");
    enter(cx, "/wipe");
    asked(&wb, cx);
    cx.simulate_input("typed since");
    answer(&wb, cx, &wipe(1), refused());
    assert_eq!(box_text(&wb, cx), "typed since");
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(status(&wb, cx), "nothing to undo");
}

pub(super) fn reply_is(id: NodeId, status: NodeStatus) -> Event {
    let mut node = reply(id, id - 1);
    node.status = status;
    Event::NodeUpdated { node }
}

pub(super) fn refuses(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    code: ErrorCode,
    why: &str,
) {
    answer(wb, cx, call, Err(RpcError::new(code, why)));
    assert_eq!(box_text(wb, cx).trim(), "/wipe");
}

fn stays_when_the_reply_ends(cx: &mut TestAppContext, code: ErrorCode, why: &str) {
    let ends_first = code == ErrorCode::Busy;
    let (wb, cx, _) = family(cx);
    tell(&wb, cx, reply_is(2, NodeStatus::Streaming));
    enter(cx, "/wipe");
    if ends_first {
        tell(&wb, cx, reply_is(2, NodeStatus::Done));
    }
    refuses(&wb, cx, &wipe(1), code, why);
    if !ends_first {
        tell(&wb, cx, reply_is(2, NodeStatus::Done));
    }
    assert_eq!(above_the_box(&wb, cx).as_deref(), Some(why));
}

#[gpui::test]
fn a_refusal_goes_when_the_reply_ends(cx: &mut TestAppContext) {
    for while_away in [false, true] {
        let (wb, cx, daemon) = family(cx);
        tell(&wb, cx, reply_is(2, NodeStatus::Streaming));
        tell(&wb, cx, reply_is(4, NodeStatus::Streaming));
        enter(cx, "/wipe");
        assert_eq!(asked(&wb, cx), [wipe(1)]);
        refuses(&wb, cx, &wipe(1), ErrorCode::Busy, BUSY);
        tell(&wb, cx, reply_is(4, NodeStatus::Done));
        assert_eq!(above_the_box(&wb, cx).as_deref(), Some(BUSY), "a branch");
        if while_away {
            incoming(&wb, cx, Incoming::Closed("socket closed".into()));
            draw(cx);
            assert_eq!(above_the_box(&wb, cx).as_deref(), Some(BUSY), "not known");
            reconnects(&wb, cx, &daemon);
        } else {
            tell(&wb, cx, reply_is(2, NodeStatus::Done));
        }
        assert_eq!(above_the_box(&wb, cx), None, "while away: {while_away}");
        assert_eq!(box_text(&wb, cx), "/wipe");
        assert_eq!(asked(&wb, cx), [], "no wipe starts by itself");
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(asked(&wb, cx), [wipe(1)]);
    }
    stays_when_the_reply_ends(cx, ErrorCode::Internal, "The disk is full");
    let terminal = "This chat is open in a terminal. Close it there, then wipe it.";
    stays_when_the_reply_ends(cx, ErrorCode::Busy, terminal);
}

#[gpui::test]
fn a_refusal_goes_when_the_last_agent_of_the_window_ends(cx: &mut TestAppContext) {
    const WORKS: &str =
        "An agent of this chat still works. Stop it or wait for it, then wipe the chat.";
    let (wb, cx, _) = family(cx);
    let is = |id: &str, status, on: &dyn Fn(&mut clerse_protocol::Agent)| {
        let mut agent = agent(id, status, 20);
        on(&mut agent);
        Event::AgentUpdated { agent }
    };
    let id_of = |id: &str| agent(id, AgentStatus::Done, 0).id;
    let own = |_: &mut clerse_protocol::Agent| {};
    let inner = |a: &mut clerse_protocol::Agent| {
        (a.parent_node_id, a.parent_agent_id) = (91, Some(id_of("o")));
    };
    let in_branch = |a: &mut clerse_protocol::Agent| a.parent_node_id = 4;
    let helper = |a: &mut clerse_protocol::Agent| a.account_id = Some(1);
    let of_helper = |a: &mut clerse_protocol::Agent| {
        (a.parent_node_id, a.parent_agent_id) = (92, Some(id_of("h")));
    };
    let runs = AgentStatus::Running;
    tell(&wb, cx, is("b", runs, &in_branch));
    tell(&wb, cx, is("h", runs, &helper));
    tell(&wb, cx, is("s", runs, &of_helper));
    tell(&wb, cx, is("o", runs, &own));
    tell(&wb, cx, is("i", runs, &inner));
    enter(cx, "/wipe");
    refuses(&wb, cx, &wipe(1), ErrorCode::Busy, WORKS);
    tell(&wb, cx, is("o", AgentStatus::Done, &own));
    assert_eq!(above_the_box(&wb, cx).as_deref(), Some(WORKS), "its agent");
    tell(&wb, cx, is("i", AgentStatus::Done, &inner));
    assert_eq!(above_the_box(&wb, cx), None);
    assert_eq!(box_text(&wb, cx), "/wipe");
}

const COMMAND_RUNS: &str =
    "A background command of this chat still runs. Stop it or wait for it, then wipe the chat.";

fn command_is(id: i64, parent_node_id: NodeId, status: ShellStatus) -> Event {
    let shell = clerse_protocol::Shell {
        parent_node_id,
        ..shell(id, status)
    };
    Event::ShellUpdated { shell }
}

#[gpui::test]
fn a_refusal_goes_when_the_command_ends(cx: &mut TestAppContext) {
    let (wb, cx, _) = family(cx);
    tell(&wb, cx, reply_is(2, NodeStatus::Streaming));
    tell(&wb, cx, command_is(3, 2, ShellStatus::Running));
    tell(&wb, cx, command_is(4, 4, ShellStatus::Running));
    enter(cx, "/wipe");
    tell(&wb, cx, reply_is(2, NodeStatus::Done));
    refuses(&wb, cx, &wipe(1), ErrorCode::Busy, COMMAND_RUNS);
    let says = above_the_box(&wb, cx);
    assert_eq!(says.as_deref(), Some(COMMAND_RUNS), "it still runs");
    tell(&wb, cx, command_is(3, 2, ShellStatus::Done));
    assert_eq!(above_the_box(&wb, cx), None);
    assert_eq!(box_text(&wb, cx), "/wipe");
}

#[gpui::test]
fn a_refused_undo_says_why_in_the_status_line_and_is_gone(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    wipes_chat_1(&wb, cx, &daemon, (3, 9));
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("u");
    let why = "The wiped chat cannot come back: its window was used since";
    let refused = RpcError::new(ErrorCode::BadRequest, why);
    answer(&wb, cx, &unwipe(3), Err(refused));
    assert_eq!(status(&wb, cx), why);
    assert_eq!(drawn(&wb, cx), [3, 9]);
    asked(&wb, cx);
    cx.simulate_keystrokes("u");
    cx.simulate_keystrokes("ctrl-r");
    draw(cx);
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn a_refused_redo_says_why_in_the_status_line(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    wipes_chat_1(&wb, cx, &daemon, (3, 9));
    undoes(&wb, cx, &daemon, (3, 9));
    cx.simulate_keystrokes("ctrl-r");
    draw(cx);
    let refused = RpcError::new(ErrorCode::Busy, BUSY);
    answer(&wb, cx, &wipe(1), Err(refused));
    assert_eq!(status(&wb, cx), BUSY);
    assert_eq!(box_text(&wb, cx), "");
    assert_eq!(above_the_box(&wb, cx), None);
}

pub(super) fn queued(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    tell(wb, cx, reply_is(2, NodeStatus::Streaming));
    enter(cx, "for the old chat");
    wb.read_with(cx, |t, _| {
        assert_eq!(t.queue.paragraphs(1), ["for the old chat"]);
    });
    on_model(wb, cx, |m| m.apply(reply_is(2, NodeStatus::Done)));
}

#[gpui::test]
fn queued_words_wait_with_the_wiped_chat(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    queued(&wb, cx);
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    after.answers(&wb, cx);
    later(cx, 2000);
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(box_text(&wb, cx), "");
    wb.read_with(cx, |t, _| assert_eq!(t.queue.all().count(), 0));
    cx.simulate_input("typed since");
    tell(&wb, cx, daemon.event(3, (1, 9), true));
    daemon.answers(&wb, cx);
    assert_eq!(box_text(&wb, cx), "for the old chat\n\ntyped since");
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn queued_words_come_back_after_a_restart(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    queued(&wb, cx);
    assert_eq!(left(&wb, cx).len(), 1, "kept when it was queued");
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    after.answers(&wb, cx);
    let kept = left(&wb, cx);
    assert_eq!(kept.len(), 1, "{kept:?}");
    for listed in [true, false] {
        let mut m = live_model();
        let nodes = Call::NodeList { project_id: 1 };
        m.on_response(&nodes, Ok(json!(after.nodes())));
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
        draw(cx);
        finds(&wb, cx, kept.clone());
        assert_eq!(left(&wb, cx), kept, "nobody knows yet");
        let all = if listed {
            vec![waiting(3, 1, 9)]
        } else {
            vec![]
        };
        list(&wb, cx, &all);
        assert_eq!(left(&wb, cx).len(), usize::from(listed));
        if listed {
            asked(&wb, cx);
            tell(&wb, cx, daemon.event(3, (1, 9), true));
            daemon.answers(&wb, cx);
            select(&wb, cx, 2);
            assert_eq!(box_text(&wb, cx), "for the old chat");
        }
    }
}

#[gpui::test]
fn an_empty_chat_and_words_behind_the_command_wipe_nothing(cx: &mut TestAppContext) {
    let (wb, cx, _) = family(cx);
    enter(cx, "/wipe NAME");
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(box_text(&wb, cx), "/wipe NAME");
    assert_eq!(above_the_box(&wb, cx).as_deref(), Some("No chat matches"));
    let mut m = live_model();
    let nodes = Call::NodeList { project_id: 1 };
    m.on_response(&nodes, Ok(json!([heir(9, false)])));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.update(|w, _| w.activate_window());
    draw(cx);
    enter(cx, "/wipe");
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(above_the_box(&wb, cx).as_deref(), Some(SEND_FIRST));
}

#[gpui::test]
fn nothing_moves_until_all_is_read(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let before = stand(&wb, cx, (1, 1));
    enter(cx, "/wipe");
    answer(&wb, cx, &wipe(1), Ok(wiped_as(3, 9)));
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    let calls = reads(&wb, cx);
    assert_eq!(calls, [GET, chat(3), chat(5), chat(9)]);
    for call in &calls {
        assert_eq!(stand(&wb, cx, (1, 1)), before, "before {call:?}");
        assert_eq!(drawn(&wb, cx), [1, 3]);
        answer(&wb, cx, call, after.says(call));
    }
    assert_eq!(drawn(&wb, cx), [3, 9]);
    assert_eq!(reads(&wb, cx), []);
}

#[gpui::test]
fn a_chat_that_cannot_be_read_does_not_hold_the_canvas(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    for call in reads(&wb, cx) {
        let gone = RpcError::new(ErrorCode::NotFound, "no node");
        let says = match call == chat(3) {
            true => Err(gone),
            false => after.says(&call),
        };
        after.answers_one(&wb, cx, &call, says);
    }
    assert_eq!(drawn(&wb, cx), [9]);
}

#[gpui::test]
fn an_unsaved_move_survives_a_wipe(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let mine = moves_section(&wb, cx, 200.);
    let before = stand(&wb, cx, (1, 1));
    sent_all(&wb, cx);
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    let conflict = RpcError::new(ErrorCode::Conflict, "stored by another");
    answer(&wb, cx, &set(&mine), Err(conflict));
    after.answers(&wb, cx);
    let saved = sections_saved(&sent_all(&wb, cx));
    let last = saved.last().expect("it is saved again");
    let at: Vec<(NodeId, f64)> = last.iter().map(|s| (s.root, s.x)).collect();
    assert_eq!(at, [(9, mine.sections[0].x)]);
    later(cx, 2000);
    assert_eq!(stand(&wb, cx, (9, 1)), before);
}

#[gpui::test]
fn a_move_before_the_wipe_is_undone_after_its_undo(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = family(cx);
    let before = stand(&wb, cx, (1, 1)).0;
    daemon.layout = moves_section(&wb, cx, 200.);
    answer(&wb, cx, &set(&daemon.layout), Ok(json!(null)));
    sent_all(&wb, cx);
    let after = wipes_chat_1(&wb, cx, &daemon, (3, 9));
    let own = |tile: &TileWidth| matches!(tile.tile, SectionTile::Branch(3));
    assert_eq!(after.layout.sections[0].root, 9);
    assert!(after.layout.sections[0].widths.iter().any(own));
    undoes(&wb, cx, &daemon, (3, 9));
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(stand(&wb, cx, (1, 1)).0, before);
}

#[gpui::test]
fn a_branch_goes_on_writing_during_a_wipe(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let writes = |text: &str| {
        let mut n = reply(4, 3);
        n.status = NodeStatus::Streaming;
        n.content.text = text.into();
        n
    };
    let delta = |offset, text: &str| Event::AssistantDelta {
        node_id: 4,
        text: text.into(),
        offset: Some(offset),
    };
    tell(
        &wb,
        cx,
        Event::NodeUpdated {
            node: writes("one "),
        },
    );
    let mut after = daemon.chat_1_wiped(9);
    after.chats.get_mut(&3).unwrap()[1] = writes("one ");
    tell(&wb, cx, after.event(3, (1, 9), false));
    tell(&wb, cx, delta(4, "two "));
    after.answers(&wb, cx);
    tell(&wb, cx, delta(8, "three"));
    let text = on_model(&wb, cx, |m| m.message(4).unwrap().content.text.clone());
    assert_eq!(text, "one two three");
    assert_eq!(drawn(&wb, cx), [3, 9]);
}

#[gpui::test]
fn two_branches_wiped_at_once(cx: &mut TestAppContext) {
    let (wb, cx, _) = family(cx);
    let mut daemon = Daemon::family(false);
    let nodes = Call::NodeList { project_id: 1 };
    answer(&wb, cx, &nodes, Ok(json!(daemon.nodes())));
    later(cx, 2000);
    daemon.layout = moves_section(&wb, cx, 40.);
    answer(&wb, cx, &set(&daemon.layout), Ok(json!(null)));
    sent_all(&wb, cx);
    let before = stand(&wb, cx, (1, 1)).0;
    assert_eq!(drawn(&wb, cx), [1, 3, 5]);
    let first = daemon.branch_wiped(3, 9);
    let both = first.branch_wiped(5, 10);
    tell(&wb, cx, first.event(3, (3, 9), false));
    let early = reads(&wb, cx);
    tell(&wb, cx, both.event(4, (5, 10), false));
    for call in early {
        answer(&wb, cx, &call, first.says(&call));
        assert_eq!(drawn(&wb, cx), [1, 3, 5], "the second is still read");
    }
    both.answers(&wb, cx);
    later(cx, 2000);
    assert_eq!(drawn(&wb, cx), [1, 9, 10]);
    let now = stand(&wb, cx, (9, 3)).0;
    let now: BTreeMap<WinId, [f32; 4]> = (now.into_iter())
        .map(|(id, r)| (if id == 10 { 5 } else { id }, r))
        .collect();
    assert_eq!(now, before);
}

#[gpui::test]
fn a_wipe_and_its_undo_before_either_is_read_change_nothing(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let before = stand(&wb, cx, (1, 1));
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    let early = reads(&wb, cx);
    tell(&wb, cx, daemon.event(3, (1, 9), true));
    for call in early {
        answer(&wb, cx, &call, after.says(&call));
    }
    daemon.answers(&wb, cx);
    later(cx, 2000);
    assert_eq!(drawn(&wb, cx), [1, 3]);
    assert_eq!(stand(&wb, cx, (1, 1)), before);
    assert_eq!(on_model(&wb, cx, |m| m.selected), Some(2));
}

#[gpui::test]
fn another_canvas_opened_during_a_wipe(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half typed");
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    let late = reads(&wb, cx);
    let there = node(20, None, Role::User);
    let mut there = Node {
        project_id: 2,
        ..there
    };
    there.content.text = "elsewhere".into();
    open_workspace(&wb, cx, 2, &[there]);
    draw(cx);
    for call in late {
        answer(&wb, cx, &call, after.says(&call));
    }
    assert_eq!(drawn(&wb, cx), [20]);
    open_workspace(&wb, cx, 1, &after.nodes());
    answer(&wb, cx, &GET, Ok(json!(after.layout)));
    select(&wb, cx, 9);
    assert_eq!(drawn(&wb, cx), [3, 9]);
    assert_eq!(box_text(&wb, cx), "half typed");
}

#[gpui::test]
fn enter_during_wipe_or_undo_sends_nothing(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    enter(cx, "/wipe");
    asked(&wb, cx);
    let tries = |cx: &mut VisualTestContext, when: &str| {
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(asked(&wb, cx), [], "{when}");
        assert_eq!(box_text(&wb, cx), "early", "{when}");
    };
    cx.simulate_input("early");
    tries(cx, "the wipe is on its way");
    answer(&wb, cx, &wipe(1), Ok(wiped_as(3, 9)));
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    let new = reads(&wb, cx);
    tries(cx, "the new chat is read");
    for call in new {
        answer(&wb, cx, &call, after.says(&call));
    }
    assert_eq!(box_text(&wb, cx), "early");
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("u");
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(&wb, cx), [unwipe(3)], "the second u waits");
    cx.simulate_keystrokes("enter");
    tries(cx, "the undo is on its way");
    tell(&wb, cx, daemon.event(3, (1, 9), true));
    let old = reads(&wb, cx);
    tries(cx, "the old chat is read");
    answer(&wb, cx, &unwipe(3), Ok(json!(null)));
    for call in old {
        answer(&wb, cx, &call, daemon.says(&call));
    }
    cx.simulate_keystrokes("enter");
    draw(cx);
    let calls = asked(&wb, cx);
    let goes = matches!(&calls[..], [Call::TurnSend { node_id: 2, .. }]);
    assert!(goes, "{calls:?}");
}

#[gpui::test]
fn any_order_gives_one_step(cx: &mut TestAppContext) {
    let orders = [
        ["answer", "event", "list"],
        ["answer", "list", "event"],
        ["event", "answer", "list"],
        ["event", "list", "answer"],
        ["list", "answer", "event"],
        ["list", "event", "answer"],
    ];
    for order in orders {
        let (wb, cx, daemon) = family(cx);
        let after = daemon.chat_1_wiped(9);
        enter(cx, "/wipe");
        for what in order {
            match what {
                "answer" => answer(&wb, cx, &wipe(1), Ok(wiped_as(3, 9))),
                "list" => list(&wb, cx, &[waiting(3, 1, 9)]),
                _ => {
                    tell(&wb, cx, after.event(3, (1, 9), false));
                    after.answers(&wb, cx);
                }
            }
        }
        assert_eq!(drawn(&wb, cx), [3, 9], "{order:?}");
        asked(&wb, cx);
        undoes(&wb, cx, &daemon, (3, 9));
        cx.simulate_keystrokes("u");
        draw(cx);
        assert_eq!(asked(&wb, cx), [], "{order:?}");
        assert_eq!(status(&wb, cx), "nothing to undo", "{order:?}");
    }
}

#[gpui::test]
fn another_window_of_the_app_changes_too_and_gets_no_step(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let after = daemon.chat_1_wiped(9);
    tell(&wb, cx, after.event(3, (1, 9), false));
    after.answers(&wb, cx);
    assert_eq!(drawn(&wb, cx), [3, 9]);
    let said = status(&wb, cx);
    assert_eq!(said, "chat wiped: gone for good in 24 hours");
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(asked(&wb, cx), []);
}

pub(super) fn reconnects(wb: &Entity<Workbench>, cx: &mut VisualTestContext, now: &Daemon) {
    super::reconnect::back(wb, cx, &[]);
    let nodes = Call::NodeList { project_id: 1 };
    answer(wb, cx, &nodes, Ok(json!(now.nodes())));
    answer(wb, cx, &GET, Ok(json!(now.layout)));
}

pub(super) fn breaks(wb: &Entity<Workbench>, cx: &mut VisualTestContext, lost: &Call) {
    on_model(wb, cx, |m| m.on_lost(1, lost));
    incoming(wb, cx, Incoming::Closed("socket closed".into()));
    draw(cx);
}

#[gpui::test]
fn a_lost_wipe_or_undo_is_settled_by_the_list(cx: &mut TestAppContext) {
    for done in [true, false] {
        let (wb, cx, daemon) = family(cx);
        let after = daemon.chat_1_wiped(9);
        enter(cx, "/wipe");
        cx.simulate_input("half typed");
        breaks(&wb, cx, &wipe(1));
        sent_all(&wb, cx);
        let now = if done { &after } else { &daemon };
        reconnects(&wb, cx, now);
        let calls = sent_all(&wb, cx);
        assert!(calls.contains(&Call::WipeList {}), "{calls:?}");
        assert!(!calls.contains(&wipe(1)), "{calls:?}");
        let all = if done { vec![waiting(3, 1, 9)] } else { vec![] };
        list(&wb, cx, &all);
        let not = "connection lost — not done: wipe a chat";
        assert_eq!(status(&wb, cx) == not, !done, "{}", status(&wb, cx));
        let head = if done { 9 } else { 1 };
        select(&wb, cx, head);
        assert_eq!(box_text(&wb, cx), "half typed");
        cx.simulate_keystrokes("escape");
        cx.simulate_keystrokes("u");
        draw(cx);
        let steps = if done { vec![unwipe(3)] } else { vec![] };
        assert_eq!(asked(&wb, cx), steps);
    }
    for done in [true, false] {
        let (wb, cx, daemon) = family(cx);
        let after = wipes_chat_1(&wb, cx, &daemon, (3, 9));
        cx.simulate_input("half typed");
        cx.simulate_keystrokes("escape");
        cx.simulate_keystrokes("u");
        breaks(&wb, cx, &unwipe(3));
        sent_all(&wb, cx);
        reconnects(&wb, cx, if done { &daemon } else { &after });
        let all = if done { vec![] } else { vec![waiting(3, 1, 9)] };
        list(&wb, cx, &all);
        let not = "connection lost — not done: bring back a wiped chat";
        assert_eq!(status(&wb, cx) == not, !done, "{}", status(&wb, cx));
        select(&wb, cx, if done { 2 } else { 9 });
        assert_eq!(box_text(&wb, cx), "half typed");
        cx.simulate_keystrokes("u");
        draw(cx);
        let steps = if done { vec![] } else { vec![unwipe(3)] };
        assert_eq!(asked(&wb, cx), steps);
    }
}

#[gpui::test]
fn a_connection_that_breaks_in_the_wait_leaves_the_window_as_it_was(cx: &mut TestAppContext) {
    for read in 0..4 {
        let (wb, cx, daemon) = family(cx);
        let before = stand(&wb, cx, (1, 1)).0;
        let after = daemon.chat_1_wiped(9);
        tell(&wb, cx, after.event(3, (1, 9), false));
        let calls = reads(&wb, cx);
        for call in &calls[..read] {
            answer(&wb, cx, call, after.says(call));
        }
        incoming(&wb, cx, Incoming::Closed("socket closed".into()));
        draw(cx);
        assert_eq!(stand(&wb, cx, (1, 1)).0, before, "{read}");
        reconnects(&wb, cx, &after);
        list(&wb, cx, &[waiting(3, 1, 9)]);
        later(cx, 2000);
        assert_eq!(stand(&wb, cx, (9, 1)).0, before, "{read}");
        assert_eq!(drawn(&wb, cx), [3, 9]);
    }
}

fn connects(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = Model::new("/w");
    m.on_connected();
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.update(|w, _| w.activate_window());
    draw(cx);
    assert!(sent_all(&wb, cx).contains(&Call::WipeList {}));
    let w = Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        ..Default::default()
    };
    answer(&wb, cx, &Call::ProjectList {}, Ok(json!([w])));
    (wb, cx)
}

fn restarts<'a>(
    cx: &'a mut TestAppContext,
    now: &Daemon,
    all: &[WaitingWipe],
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = connects(cx);
    list(&wb, cx, all);
    let nodes = Call::NodeList { project_id: 1 };
    answer(&wb, cx, &nodes, Ok(json!(now.nodes())));
    answer(&wb, cx, &GET, Ok(json!(now.layout)));
    assert!(sent_all(&wb, cx).contains(&Call::WipeList {}));
    list(&wb, cx, all);
    (wb, cx)
}

fn step(wb: &Entity<Workbench>, cx: &mut VisualTestContext, key: &str, call: Call) -> String {
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes(key);
    draw(cx);
    assert_eq!(asked(wb, cx), [call]);
    status(wb, cx)
}

fn waits(wb: &Entity<Workbench>, cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes(key);
    draw(cx);
    assert_eq!(asked(wb, cx), []);
    assert_eq!(status(wb, cx), "still loading");
}

fn loose_heir(id: NodeId, from: NodeId) -> Node {
    let mut n = cut(id, from, false);
    n.status = NodeStatus::Draft;
    n
}

fn comes_back(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &Daemon,
    wipe: (i64, NodeId, NodeId),
) {
    let (id, chat, heir) = wipe;
    answer(wb, cx, &unwipe(id), Ok(json!(null)));
    tell(wb, cx, daemon.event(id, (chat, heir), true));
    daemon.answers(wb, cx);
}

#[gpui::test]
fn undo_and_redo_after_a_restart_name_the_branch(cx: &mut TestAppContext) {
    let daemon = Daemon::family(true);
    let after = daemon.branch_wiped(3, 9);
    let (wb, cx) = restarts(cx, &after, &[waiting(3, 3, 9)]);
    assert_eq!(step(&wb, cx, "u", unwipe(3)), "undid wipe branch");
    comes_back(&wb, cx, &daemon, (3, 3, 9));
    assert_eq!(step(&wb, cx, "ctrl-r", wipe(3)), "redid wipe branch");
}

#[gpui::test]
fn a_branch_wiped_before_its_chat_is_named_after_a_restart(cx: &mut TestAppContext) {
    let daemon = Daemon::family(true);
    let one = daemon.branch_wiped(3, 9);
    let mut both = one.chat_1_wiped(10);
    both.chats.remove(&3);
    both.chats.insert(9, vec![loose_heir(9, 10)]);
    let all = [waiting(3, 3, 9), waiting(4, 1, 10)];
    let (wb, cx) = restarts(cx, &both, &all);
    assert_eq!(step(&wb, cx, "u", unwipe(4)), "undid wipe chat");
    comes_back(&wb, cx, &one, (4, 1, 10));
    assert_eq!(step(&wb, cx, "u", unwipe(3)), "undid wipe branch");
}

#[gpui::test]
fn a_refused_undo_after_a_restart_names_the_branch(cx: &mut TestAppContext) {
    let after = Daemon::family(true).branch_wiped(3, 9);
    let (wb, cx) = restarts(cx, &after, &[waiting(3, 3, 9)]);
    step(&wb, cx, "u", unwipe(3));
    let gone = RpcError::new(ErrorCode::NotFound, "no wipe 3");
    answer(&wb, cx, &unwipe(3), Err(gone));
    let said = "cannot undo \"wipe branch\": it is gone";
    assert_eq!(status(&wb, cx), said);
}

#[gpui::test]
fn undo_before_the_messages_are_read_does_not_guess(cx: &mut TestAppContext) {
    let after = Daemon::family(true).branch_wiped(3, 9);
    let (wb, cx) = connects(cx);
    list(&wb, cx, &[waiting(3, 3, 9)]);
    waits(&wb, cx, "u");
    let nodes = Call::NodeList { project_id: 1 };
    answer(&wb, cx, &nodes, Ok(json!(after.nodes())));
    assert_eq!(step(&wb, cx, "u", unwipe(3)), "undid wipe branch");
}

#[gpui::test]
fn undo_after_a_reconnect_waits_for_the_wipes_and_asks_again(cx: &mut TestAppContext) {
    let after = Daemon::family(true).branch_wiped(3, 9);
    let (wb, cx) = connects(cx);
    list(&wb, cx, &[waiting(3, 3, 9)]);
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    draw(cx);
    reconnects(&wb, cx, &after);
    waits(&wb, cx, "u");
    let failed = RpcError::new(ErrorCode::Internal, "the database is busy");
    answer(&wb, cx, &Call::WipeList {}, Err(failed));
    sent_all(&wb, cx);
    cx.simulate_keystrokes("u");
    draw(cx);
    assert_eq!(status(&wb, cx), "still loading");
    assert_eq!(sent_all(&wb, cx), [Call::WipeList {}]);
    list(&wb, cx, &[waiting(3, 3, 9)]);
    assert_eq!(step(&wb, cx, "u", unwipe(3)), "undid wipe branch");
}

#[gpui::test]
fn a_branch_cut_loose_after_its_wipe_is_not_called_a_chat(cx: &mut TestAppContext) {
    let mut after = Daemon::family(true).branch_wiped(3, 9);
    after.chats.get_mut(&1).unwrap().retain(|n| n.id != 9);
    after.chats.insert(9, vec![loose_heir(9, 1)]);
    let (wb, cx) = restarts(cx, &after, &[waiting(3, 3, 9)]);
    assert_eq!(step(&wb, cx, "u", unwipe(3)), "undid wipe");
}

#[gpui::test]
fn a_branch_that_became_a_chat_is_wiped_again_as_a_chat(cx: &mut TestAppContext) {
    let mut daemon = Daemon::family(true);
    let after = daemon.branch_wiped(3, 9);
    let (wb, cx) = restarts(cx, &after, &[waiting(3, 3, 9)]);
    assert_eq!(step(&wb, cx, "u", unwipe(3)), "undid wipe branch");
    comes_back(&wb, cx, &daemon, (3, 3, 9));
    let node = cut(3, 1, false);
    tell(&wb, cx, Event::NodeUpdated { node });
    tell(&wb, cx, super::clear::cleared(1));
    asked(&wb, cx);
    assert_eq!(step(&wb, cx, "ctrl-r", wipe(3)), "redid wipe chat");
    let family = daemon.chats.get_mut(&1).unwrap();
    family.retain(|n| n.id != 3 && n.id != 4);
    daemon.chats.insert(11, vec![loose_heir(11, 1)]);
    answer(&wb, cx, &wipe(3), Ok(wiped_as(5, 11)));
    tell(&wb, cx, daemon.event(5, (3, 11), false));
    daemon.answers(&wb, cx);
    assert_eq!(step(&wb, cx, "u", unwipe(5)), "undid wipe chat");
}

#[gpui::test]
fn redo_before_the_messages_are_read_waits_for_them(cx: &mut TestAppContext) {
    let (wb, cx) = connects(cx);
    on_model(&wb, cx, |m| {
        let back = vec![unwipe(3)];
        let step = crate::undo::Entry::new("wipe branch", back, vec![wipe(3)]);
        let canvas = crate::undo::Surface::Canvas(1);
        m.undo.push_doing(canvas, step, &[]);
        m.undo.undo(canvas);
    });
    waits(&wb, cx, "ctrl-r");
    let nodes = Call::NodeList { project_id: 1 };
    let all = Daemon::family(true).nodes();
    answer(&wb, cx, &nodes, Ok(json!(all)));
    assert_eq!(step(&wb, cx, "ctrl-r", wipe(3)), "redid wipe branch");
}

#[gpui::test]
fn a_branch_is_named_when_the_answer_comes_after_all_is_read(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    select(&wb, cx, 4);
    enter(cx, "/wipe");
    let after = daemon.branch_wiped(3, 9);
    tell(&wb, cx, after.event(3, (3, 9), false));
    after.answers(&wb, cx);
    answer(&wb, cx, &wipe(3), Ok(wiped_as(3, 9)));
    asked(&wb, cx);
    assert_eq!(step(&wb, cx, "u", unwipe(3)), "undid wipe branch");
}

#[gpui::test]
fn a_wiped_branch_keeps_its_name_when_its_chat_is_cleared(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    select(&wb, cx, 4);
    enter(cx, "/wipe");
    answer(&wb, cx, &wipe(3), Ok(wiped_as(3, 9)));
    let after = daemon.branch_wiped(3, 9);
    tell(&wb, cx, after.event(3, (3, 9), false));
    after.answers(&wb, cx);
    let node = loose_heir(9, 1);
    tell(&wb, cx, Event::NodeUpdated { node });
    tell(&wb, cx, super::clear::cleared(1));
    asked(&wb, cx);
    assert_eq!(step(&wb, cx, "u", unwipe(3)), "undid wipe branch");
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Break {
    OtherFolder,
    WipesFirst,
    NodesFirst,
    WipesLast,
}

pub(super) const BREAKS: [Break; 4] = [
    Break::OtherFolder,
    Break::WipesFirst,
    Break::NodesFirst,
    Break::WipesLast,
];

pub(super) type StillToCome = Vec<(Call, serde_json::Value)>;

pub(super) fn breaks_off_until_the_nodes_are_read(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    how: Break,
    (nodes, wipes, layout): (Vec<Node>, &[WaitingWipe], &CanvasLayout),
) -> StillToCome {
    let wipes = (Call::WipeList {}, json!(wipes));
    let canvas = (GET, json!(layout));
    if let Break::OtherFolder = how {
        let mut there = said(200, None, Role::User, "elsewhere");
        there.project_id = 2;
        opens_with(wb, cx, 2, vec![there]);
        opens_with(wb, cx, 1, nodes);
        return vec![canvas];
    }
    incoming(wb, cx, Incoming::Closed("socket closed".into()));
    super::reconnect::back(wb, cx, &[]);
    let nodes = (Call::NodeList { project_id: 1 }, json!(nodes));
    let (first, rest) = match how {
        Break::WipesFirst => (vec![wipes, nodes], vec![canvas]),
        Break::NodesFirst => (vec![nodes], vec![wipes, canvas]),
        _ => (vec![nodes], vec![canvas, wipes]),
    };
    answers_all(wb, cx, first);
    rest
}

pub(super) fn answers_all(wb: &Entity<Workbench>, cx: &mut VisualTestContext, all: StillToCome) {
    for (call, says) in all {
        answer(wb, cx, &call, Ok(says));
    }
}

pub(super) fn breaks_off(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    how: Break,
    now: (Vec<Node>, &[WaitingWipe], &CanvasLayout),
) {
    let wipes = now.1;
    let rest = breaks_off_until_the_nodes_are_read(wb, cx, how, now);
    answers_all(wb, cx, rest);
    tells_what_is_erased(wb, cx, wipes);
}

fn tells_what_is_erased(wb: &Entity<Workbench>, cx: &mut VisualTestContext, wipes: &[WaitingWipe]) {
    for wiped in wipes {
        sent_all(wb, cx);
        let gone = RpcError::new(ErrorCode::NotFound, "no such chat");
        answer(wb, cx, &chat(wiped.node_id), Err(gone));
        if sent_all(wb, cx).contains(&Call::WipeList {}) {
            list(wb, cx, wipes);
        }
    }
}

pub(super) fn sections_after_undo(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> Vec<Vec<SectionLayout>> {
    sent_all(wb, cx);
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("u");
    draw(cx);
    sections_saved(&sent_all(wb, cx))
}

fn moved_after(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &mut Daemon,
) -> Vec<SectionLayout> {
    let before = daemon.layout.sections.clone();
    daemon.layout = moves_section(wb, cx, 200.);
    answer(wb, cx, &set(&daemon.layout), Ok(json!(null)));
    before
}

#[gpui::test]
fn an_undo_broken_off_leaves_the_older_move_to_the_chat(cx: &mut TestAppContext) {
    for how in BREAKS {
        for wipe_is_read in [true, false] {
            let (wb, cx, mut daemon) = family(cx);
            let before = moved_after(&wb, cx, &mut daemon);
            let after = daemon.chat_1_wiped(9);
            tell(&wb, cx, after.event(3, (1, 9), false));
            if wipe_is_read {
                after.answers(&wb, cx);
            }
            tell(&wb, cx, daemon.event(3, (1, 9), true));
            breaks_off(&wb, cx, how, (daemon.nodes(), &[], &daemon.layout));
            let back = sections_after_undo(&wb, cx);
            assert_eq!(back, [before], "{how:?}, wipe read: {wipe_is_read}");
        }
    }
}

#[gpui::test]
fn an_undo_and_redo_broken_off_leave_the_older_move_to_the_second_heir(cx: &mut TestAppContext) {
    for how in BREAKS {
        let (wb, cx, mut daemon) = family(cx);
        let before = moved_after(&wb, cx, &mut daemon);
        let first = daemon.chat_1_wiped(9);
        tell(&wb, cx, first.event(3, (1, 9), false));
        first.answers(&wb, cx);
        tell(&wb, cx, daemon.event(3, (1, 9), true));
        let second = daemon.chat_1_wiped(10);
        tell(&wb, cx, second.event(4, (1, 10), false));
        let wipes = [waiting(4, 1, 10)];
        breaks_off(&wb, cx, how, (second.nodes(), &wipes, &second.layout));
        let mut of_heir = CanvasLayout {
            sections: before,
            ..Default::default()
        };
        of_heir.swap(1, 10);
        let back = sections_after_undo(&wb, cx);
        assert_eq!(back, [of_heir.sections], "{how:?}");
    }
}

fn wiped_unheard(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext, Daemon) {
    let back = Daemon::family(true);
    let wiped = back.chat_1_wiped(9);
    let (wb, cx) = connects(cx);
    let nodes = Call::NodeList { project_id: 1 };
    answer(&wb, cx, &nodes, Ok(json!(wiped.nodes())));
    answer(&wb, cx, &GET, Ok(json!(wiped.layout)));
    (wb, cx, back)
}

#[gpui::test]
fn an_undo_of_an_unheard_wipe_broken_off_gives_the_heirs_move_to_the_chat(cx: &mut TestAppContext) {
    for how in BREAKS {
        let (wb, cx, mut daemon) = wiped_unheard(cx);
        let mut before = moves_section_of(&wb, cx, 9, 60.);
        answer(&wb, cx, &set(&before), Ok(json!(null)));
        daemon.layout = moves_section_of(&wb, cx, 9, 200.);
        answer(&wb, cx, &set(&daemon.layout), Ok(json!(null)));
        before.swap(1, 9);
        daemon.layout.swap(1, 9);
        tell(&wb, cx, daemon.event(3, (1, 9), true));
        breaks_off(&wb, cx, how, (daemon.nodes(), &[], &daemon.layout));
        list(&wb, cx, &[]);
        let back = sections_after_undo(&wb, cx);
        assert_eq!(back, [before.sections], "{how:?}");
    }
}

#[gpui::test]
fn an_undo_of_an_unheard_wipe_broken_off_gives_the_heirs_words_to_the_chat(
    cx: &mut TestAppContext,
) {
    for how in BREAKS {
        let (wb, cx, daemon) = wiped_unheard(cx);
        select(&wb, cx, 9);
        cx.simulate_keystrokes("enter");
        cx.simulate_input("half typed");
        tell(&wb, cx, daemon.event(3, (1, 9), true));
        breaks_off(&wb, cx, how, (daemon.nodes(), &[], &daemon.layout));
        list(&wb, cx, &[]);
        select(&wb, cx, 2);
        assert_eq!(box_text(&wb, cx), "half typed", "{how:?}");
    }
}
