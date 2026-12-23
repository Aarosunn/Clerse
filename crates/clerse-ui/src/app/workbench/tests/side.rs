//! A chat's agents: the chip in its head, the list it opens, and the window with a tab for each.
//! None of it is sent but where the window stands (`canvas.set`).
use super::*;
use crate::canvas::scene::ToolState;
use crate::chat::side::side_win;
use crate::chat::window::SideHit;
use crate::state::side_windows::{SideKey, SideKind};
use clerse_protocol::{Agent, AgentStatus, NodeStatus, PermissionMode, SectionTile};
use clerse_theme::components::SideMark;

const CHAT: SideKey = SideKey {
    kind: SideKind::Agents,
    owner: 1,
};

pub(super) fn agent(id: i64, parent: i64, name: &str) -> Agent {
    Agent {
        id,
        project_id: 1,
        chat_id: 1,
        parent_node_id: parent,
        parent_agent_id: None,
        tool_call_id: format!("t{id}"),
        child_node_id: None,
        description: name.into(),
        agent_type: None,
        model: Some("claude-haiku".into()),
        account_id: None,
        effort: None,
        status: AgentStatus::Running,
        stuck: None,
        asks_folder: false,
        tool_call_count: 3,
        recent_tools: vec!["Read a.txt".into()],
        steps: vec![],
        answer: None,
        started_at: id,
        ended_at: None,
    }
}

/// A chat (1, 2) with branch 3 (3, 4): `agents` were started in them.
fn open_with(
    agents: Vec<Agent>,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    open_answered(Call::AgentList { node_id: 1 }, json!(agents), cx)
}

/// That chat, once the daemon has answered `call`.
pub(super) fn open_answered(
    call: Call,
    answer: serde_json::Value,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(2400.), px(1100.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            heads_branch(node(3, Some(2), Role::User)),
            node(4, Some(3), Role::Assistant),
        ];
        l.model
            .on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        l.model.select(Some(2));
        l.model.on_response(&call, Ok(answer));
        l.dirty = true;
    });
    settle(&wb, cx);
    sent(&wb, cx);
    (wb, cx)
}

/// Two frames, and every glide where it goes.
pub(super) fn settle(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    for _ in 0..3 {
        draw(cx);
        wb.update(cx, |t, _| {
            t.motion.finish();
            if let Some(g) = t.glide.take() {
                t.camera.pan = gpui::point(g.to.0.0, g.to.0.1);
                t.camera.zoom = g.to.1;
            }
        });
    }
    draw(cx);
}

/// The tabs of window `key` and the shown one, as drawn.
pub(super) fn tabs(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    key: SideKey,
) -> Option<(Vec<i64>, i64)> {
    wb.read_with(cx, |t, _| {
        let heads = t.scene.windows.iter().filter_map(|w| w.side.head.as_ref());
        let h = heads.into_iter().find(|h| h.key == key)?;
        Some((h.tabs.iter().map(|t| t.id).collect(), h.shown))
    })
}

fn widths(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(WinId, f32)> {
    wb.read_with(cx, |t, _| {
        (t.scene.windows.iter()).map(|w| (w.id, w.rect.w)).collect()
    })
}

/// The dash of the agents window.
fn dash(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, cx| {
        let win = t.scene.windows.iter().find(|w| w.side.head.is_some());
        let id = win.expect("open").id;
        t.side_event(id, SideHit::Dash, cx)
    });
}

pub(super) fn open_list(wb: &Entity<Workbench>, cx: &mut VisualTestContext, key: SideKey) {
    wb.update(cx, |t, cx| t.toggle_side_list(key, cx));
    settle(wb, cx);
}

#[gpui::test]
fn the_chip_opens_the_list_and_a_row_a_tab(cx: &mut TestAppContext) {
    let agents = vec![agent(10, 2, "Reader"), agent(11, 2, "Writer")];
    let (wb, cx) = open_with(agents, cx);
    let before = widths(&wb, cx);
    click_on(cx, "agents-chip-1");
    settle(&wb, cx);
    assert!(cx.debug_bounds("side-panel").is_some());
    assert_eq!(tabs(&wb, cx, CHAT), None, "nothing opens by itself");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(320));
    draw(cx);
    click_on(cx, "side-row-0");
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![10], 10)));
    click_on(cx, "side-row-1");
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![10, 11], 11)));
    let (selected, lit) = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.side.head.is_some());
        (t.scene.selected, w.unwrap().side.head.as_ref().unwrap().lit)
    });
    assert_eq!(
        (selected, lit),
        (Some(1), true),
        "what is typed goes to the chat"
    );
    assert!(cx.debug_bounds("side-panel").is_some(), "the list stays");
    // Every one with a tab is filled there (page `.ag-r.on`), the shown one or not.
    let filled = |cx: &mut VisualTestContext, row: &'static str| {
        let b = cx.debug_bounds(row).expect(row);
        let k = cx.update(|w, _| w.scale_factor());
        let n = |v: Pixels| (f32::from(v) * k * 100.).round() / 100.;
        let (x, y, w, h) = (n(b.left()), n(b.top()), n(b.size.width), n(b.size.height));
        let at = format!("{x} {y} {w}x{h} seen");
        let fill = format!(
            "{:?}",
            gpui::Background::from(clerse_theme::tokens::color(
                clerse_theme::tokens::SIDE_ROW_ON
            ))
        );
        cx.scene()
            .iter()
            .any(|l| l.starts_with(&at) && l.contains(&fill))
    };
    assert!(filled(cx, "side-row-0") && filled(cx, "side-row-1"));
    click_on(cx, "agent-tab-10");
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![10, 11], 10)));
    // The dash takes the shown one out, then the window; `u` takes each back.
    dash(&wb, cx);
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![11], 11)));
    let one = widths(&wb, cx);
    dash(&wb, cx);
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), None);
    assert_eq!(widths(&wb, cx), before);
    cx.simulate_keystrokes("u");
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![11], 11)));
    assert_eq!(widths(&wb, cx), one);
    cx.simulate_keystrokes("u");
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![10, 11], 10)));
    cx.simulate_keystrokes("ctrl-r");
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![11], 11)));
}

#[gpui::test]
fn a_branch_lists_only_its_own(cx: &mut TestAppContext) {
    let agents = vec![
        agent(10, 2, "Reader"),
        agent(11, 4, "Writer"),
        agent(12, 99, "Of a turn not shown"),
    ];
    let (wb, cx) = open_with(agents, cx);
    let of = wb.read_with(cx, |t, _| {
        let ids = |owner| {
            let list = t.live_ref().unwrap().sides.get(&SideKey { owner, ..CHAT });
            (list.into_iter().flatten())
                .map(|e| e.id)
                .collect::<Vec<_>>()
        };
        (ids(1), ids(3), ids(99))
    });
    assert_eq!(of, (vec![10], vec![11], vec![]));
}

#[gpui::test]
fn the_list_stays_with_its_owner(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    open_list(&wb, cx, CHAT);
    wb.update(cx, |t, cx| t.click_window(3, None, cx));
    settle(&wb, cx);
    let (selected, list) = wb.read_with(cx, |t, _| (t.scene.selected, t.side_list_owner()));
    assert_eq!((selected, list), (Some(3), Some(CHAT)));
    cx.simulate_keystrokes("escape");
    settle(&wb, cx);
    assert_eq!(wb.read_with(cx, |t, _| t.side_list_owner()), None);
}

#[gpui::test]
fn a_hidden_tab_keeps_its_scroll(cx: &mut TestAppContext) {
    let long = "a long task\n\n".repeat(200);
    let agents = vec![agent(10, 2, &long), agent(11, 2, "Writer")];
    let (wb, cx) = open_with(agents, cx);
    wb.update(cx, |t, cx| t.open_side(CHAT, 11, cx));
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    let win = side_win(SideKind::Agents, 10);
    let at = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&win].read(cx).scroll.offset().y)
    };
    wb.update(cx, |t, cx| {
        t.windows[&win].update(cx, |w, cx| {
            w.follow_tail = false;
            w.scroll.set_offset(point(px(0.), px(-200.)));
            cx.notify();
        })
    });
    settle(&wb, cx);
    let was = at(cx);
    assert!(was < px(0.), "scrolled: {was:?}");
    wb.update(cx, |t, cx| t.open_side(CHAT, 11, cx));
    settle(&wb, cx);
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    assert_eq!(at(cx), was);
}

#[gpui::test]
fn open_leaves_full_screen(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
    settle(&wb, cx);
    assert!(wb.read_with(cx, |t, _| t.expanded_win().is_some()));
    open_list(&wb, cx, CHAT);
    assert!(cx.debug_bounds("side-panel").is_some(), "inside the chat");
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    let (full, list) = wb.read_with(cx, |t, _| (t.expanded_win(), t.side_list_owner()));
    assert_eq!((full, list), (None, Some(CHAT)));
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![10], 10)));
    // Going into full screen shuts it.
    wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
    settle(&wb, cx);
    assert_eq!(wb.read_with(cx, |t, _| t.side_list_owner()), None);
}

/// Agent 10 asks to run a command.
fn asks() -> Incoming {
    let ask = json!({
        "request_id": "r1", "project_id": 1, "node_id": 2, "agent_id": 10, "allow": "always",
        "tool_name": "Bash", "deadline_ms": 0, "input": {"command": "ls"},
    });
    let mut ask: PermissionRequest = serde_json::from_value(ask).unwrap();
    ask.kind = crate::fixtures::kind_of("Bash");
    Incoming::msg(ServerMsg::event(Event::ControlRequest(ask)))
}

/// An agent's question stands in its window and in the chat that started it; the first answer is
/// for both.
#[gpui::test]
fn one_answer_clears_both_cards(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    incoming(&wb, cx, asks());
    settle(&wb, cx);
    let cards = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let at = &t.live_ref().unwrap().request_of_item;
            let mut at: Vec<_> = at.keys().copied().collect();
            at.sort();
            at
        })
    };
    let both = cards(cx);
    assert_eq!(both.len(), 2);
    let mine = both[1];
    assert_eq!(mine.0, side_win(SideKind::Agents, 10));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(
            crate::state::MODAL_GRACE_MS + 50,
        ));
    let allow: &'static str = Box::leak(format!("decide-{}-{}-y", mine.0, mine.1).into_boxed_str());
    click_on(cx, allow);
    assert_eq!(
        responses(&sent(&wb, cx)),
        vec![("r1".to_string(), Decision::Allow)]
    );
    resolved(&wb, cx, "r1", true);
    settle(&wb, cx);
    assert_eq!(cards(cx), vec![]);
}

/// A drag by the head moves the window within its section.
#[gpui::test]
fn an_agents_window_is_moved_by_its_head(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    let win = side_win(SideKind::Agents, 10);
    let mid = |id: WinId, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let r = t.scene.windows.iter().find(|w| w.id == id).unwrap().rect;
            let c = t.camera;
            point(
                px(c.pan.x + (r.x + r.w * 0.85) * c.zoom),
                px(c.pan.y + (r.y + r.h / 2.) * c.zoom),
            )
        })
    };
    let row = cx.debug_bounds("agent-tab-row").unwrap();
    let from = point(row.right() - px(8.), row.center().y);
    let to = mid(3, cx);
    cx.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::default());
    for k in 1..=6 {
        let at = from + (to - from) * (k as f32 / 6.);
        cx.simulate_mouse_move(at, gpui::MouseButton::Left, Modifiers::default());
        draw(cx);
    }
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, Modifiers::default());
    settle(&wb, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    settle(&wb, cx);
    let (agents, branch) = (mid(win, cx), mid(3, cx));
    assert!(
        agents.x > branch.x,
        "right of the branch: {agents:?} {branch:?}"
    );
    let stored = sent(&wb, cx);
    let kept = stored.iter().any(|c| match c {
        Call::CanvasSet { layout, .. } => (layout.sections.iter())
            .any(|s| format!("{:?}", s.tree).contains(&format!("{:?}", SectionTile::Agents(1)))),
        _ => false,
    });
    assert!(kept, "{stored:?}");
}

/// The no with a reason opens its box on the card that was clicked.
#[gpui::test]
fn a_no_with_a_reason_is_typed_where_it_was_clicked(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    incoming(&wb, cx, asks());
    settle(&wb, cx);
    let agents = side_win(SideKind::Agents, 10);
    for (on, want) in [(Some(1), 1), (Some(agents), agents), (None, agents)] {
        cx.update(|w, cx| {
            wb.update(cx, |t, cx| {
                t.cancel_perm_reply(w, cx);
                t.start_perm_reply(on, w, cx);
                assert_eq!(t.perm_reply.as_ref().map(|r| r.win), Some(want), "{on:?}");
            })
        });
    }
}

/// Undo, redo, undo: a tab opened after the first undo is there after the last.
#[gpui::test]
fn undoing_a_redone_step_keeps_a_tab_opened_in_between(cx: &mut TestAppContext) {
    let agents = vec![agent(10, 2, "Reader"), agent(11, 2, "Writer")];
    let (wb, cx) = open_with(agents, cx);
    let step = |back: bool, cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| {
            let l = t.live_mut().unwrap();
            let calls = if back { l.model.undo() } else { l.model.redo() };
            l.send_all(calls);
            l.dirty = true;
            cx.notify();
        });
        settle(&wb, cx);
    };
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    dash(&wb, cx);
    settle(&wb, cx);
    step(true, cx);
    wb.update(cx, |t, cx| t.open_side(CHAT, 11, cx));
    settle(&wb, cx);
    step(false, cx);
    assert_eq!(tabs(&wb, cx, CHAT), None);
    step(true, cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![10, 11], 11)));
}

/// The tabs of one window share their row: another tab's window draws it from where it was scrolled,
/// so a tab left of what is seen comes in at the left end, not from the row's start.
#[gpui::test]
fn the_row_keeps_its_scroll_when_another_tab_shows(cx: &mut TestAppContext) {
    let agents = (10..18).map(|id| agent(id, 2, "Reads the docs")).collect();
    let (wb, cx) = open_with(agents, cx);
    wb.update(cx, |t, cx| t.open_all_sides(CHAT, cx));
    settle(&wb, cx);
    for tab in [17, 14] {
        wb.update(cx, |t, cx| t.open_side(CHAT, tab, cx));
        settle(&wb, cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        settle(&wb, cx);
    }
    let tab = cx.debug_bounds("agent-tab-14").unwrap().left();
    let row = cx.debug_bounds("agent-tab-row").unwrap().left();
    assert!((tab - row).abs() < px(1.), "{tab:?} at {row:?}");
}

type View = ((f32, f32), f32);

fn view(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> View {
    wb.read_with(cx, |t, _| {
        let c = t.camera;
        ((c.pan.x, c.pan.y), c.zoom)
    })
}

fn near(a: View, b: View) -> bool {
    (a.0.0 - b.0.0).abs() < 1. && (a.0.1 - b.0.1).abs() < 1. && (a.1 - b.1).abs() < 0.001
}

/// The view from before the list and the window is there again when both are gone, not sooner; one
/// the user moved meanwhile stays.
#[gpui::test]
fn the_view_comes_back_when_list_and_window_are_gone(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    // The chat stands at the left edge, so the list needs room.
    wb.update(cx, |t, _| t.camera.pan.x -= 380.);
    for moved in [false, true] {
        let before = view(&wb, cx);
        open_list(&wb, cx, CHAT);
        wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
        settle(&wb, cx);
        let open = view(&wb, cx);
        assert!(!near(open, before), "made room: {open:?}");
        if moved {
            wb.update(cx, |t, _| t.camera.pan.x += 40.);
        }
        dash(&wb, cx);
        settle(&wb, cx);
        assert!(!near(view(&wb, cx), before), "the list stands yet");
        if moved {
            wb.update(cx, |t, _| t.camera.pan.x += 40.);
        }
        open_list(&wb, cx, CHAT);
        assert_eq!(near(view(&wb, cx), before), !moved, "moved: {moved}");
    }
}

/// `/clear` takes the windows of the cleared chat's agents, not a branch's.
#[gpui::test]
fn a_clear_closes_the_agents_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader"), agent(11, 4, "Writer")], cx);
    let branch = SideKey { owner: 3, ..CHAT };
    wb.update(cx, |t, cx| {
        t.open_side(branch, 11, cx);
        t.open_side(CHAT, 10, cx);
    });
    settle(&wb, cx);
    let gone = Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(gone)));
    settle(&wb, cx);
    wb.read_with(cx, |t, _| {
        let sides = &t.live_ref().unwrap().ui.sides;
        assert_eq!(sides.get(CHAT), None);
        assert!(sides.get(branch).is_some());
    });
}

/// An agent's own chat is read when its window shows. Then the window is that conversation: each
/// message is a stored one, so a reply there can be hidden. No chat of the project has them.
#[gpui::test]
fn an_agents_window_shows_its_own_messages(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    let ask = Call::AgentNodes { agent_id: 10 };
    assert!(!sent_all(&wb, cx).contains(&ask), "nobody looks");
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    let asked = sent_all(&wb, cx);
    assert_eq!(asked.iter().filter(|c| **c == ask).count(), 1, "once");
    let said = |id, parent, role| {
        let mut n = node(id, parent, role);
        n.content.text = format!("message {id}");
        n.content.agent_id = Some(10);
        n
    };
    let nodes = [
        said(50, None, Role::User),
        said(51, Some(50), Role::Assistant),
    ];
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.on_response(&ask, Ok(json!(nodes)));
        l.dirty = true;
    });
    settle(&wb, cx);
    let win = side_win(SideKind::Agents, 10);
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert_eq!(l.node_of_item.get(&(win, 0)), Some(&50));
        assert_eq!(l.node_of_item.get(&(win, 1)), Some(&51));
        assert!(l.model.index_of(50).is_none() && l.model.selected == Some(2));
    });
    sent(&wb, cx);
    wb.update(cx, |t, cx| t.hide_reply(win, 1, cx));
    let hides = |c: &Call| {
        matches!(
            c,
            Call::ReplyUpdate {
                node_id: 51,
                hidden: Some(true),
                ..
            }
        )
    };
    assert!(sent(&wb, cx).iter().any(hides));
    cx.update(|w, cx| {
        wb.update(cx, |t, cx| {
            t.edit_reply(win, 1, w, cx);
            assert_eq!(t.msg_edit.as_ref().map(|e| e.node()), Some(51));
        })
    });
}

/// Esc shuts the list and the view goes back; one pressed in the text box only leaves that.
#[gpui::test]
fn esc_closes_the_list_after_the_text_box(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    wb.update(cx, |t, _| t.camera.pan.x -= 380.);
    let before = view(&wb, cx);
    let list = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.side_list.stands());
    open_list(&wb, cx, CHAT);
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("escape");
    settle(&wb, cx);
    assert!(list(cx), "that Esc was the text box's");
    cx.simulate_keystrokes("escape");
    settle(&wb, cx);
    assert!(!list(cx));
    assert!(near(view(&wb, cx), before));
    cx.simulate_keystrokes("escape");
    settle(&wb, cx);
    assert!(
        near(view(&wb, cx), before),
        "shut already: Esc does nothing"
    );
}

/// R-F2e: a new branch of a chat with agents joins its section, and the camera fits that.
#[gpui::test]
fn a_new_branch_is_shown_with_its_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let agents = json!([agent(10, 2, "Reader")]);
        (l.model).on_response(&Call::AgentList { node_id: 1 }, Ok(agents));
        l.dirty = true;
    });
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan = gpui::point(0., -4000.);
        let l = t.live_mut().unwrap();
        branch_3_made(&mut l.model);
        l.dirty = true;
    });
    draw(cx);
    wb.read_with(cx, |t, _| {
        let of = |id| t.scene.windows.iter().find(|w| w.id == id).unwrap().section;
        assert!(of(3).is_some() && of(3) == of(1), "in the chat's section");
    });
    fits_section(&wb, cx, 1);
}

/// An agent in the background outlives its turn: the chip, the list and the open tab say so until
/// it ends. What its call returned at once ("launched") is never shown as its answer.
#[gpui::test]
fn an_agent_in_the_background_runs_on_after_its_turn(cx: &mut TestAppContext) {
    let reader = Agent {
        child_node_id: Some(50),
        ..agent(10, 2, "Reader")
    };
    let (wb, cx) = open_with(vec![reader.clone()], cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let reply = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        reply.content.tools = serde_json::from_value(json!([{
            "id": "t10", "name": "Agent", "input": {}, "result": "Async agent launched",
        }]))
        .unwrap();
        assert_eq!(reply.status, NodeStatus::Done, "the turn is over");
        l.dirty = true;
    });
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    let shows = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let of = |id| t.scene.windows.iter().find(|w| w.id == id).unwrap();
            let chip = of(1).side.chips[0].clone();
            let tab = of(side_win(SideKind::Agents, 10));
            let row = &t.live_ref().unwrap().sides[&CHAT][0];
            let mark = tab.side.head.as_ref().unwrap().tabs[0].mark;
            (chip.text.to_string(), mark, row.mark, row.now.clone())
        })
    };
    let running = SideMark::Running;
    let is = ("1 agent".into(), running, running, "Read a.txt".into());
    assert_eq!(shows(cx), is);
    let ended = Agent {
        status: AgentStatus::Done,
        ended_at: Some(60_000),
        ..reader
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let agent = ended.clone();
        l.model.apply(Event::AgentUpdated { agent });
        l.dirty = true;
    });
    settle(&wb, cx);
    let done = SideMark::Done;
    assert_eq!(shows(cx), ("1 done".into(), done, done, "Done".into()));
    // Its answer is what the daemon says of it; an older one leaves it to its own chat, once read.
    let tell = |answer: Option<&str>, cx: &mut VisualTestContext| {
        let agent = Agent {
            answer: answer.map(Into::into),
            ..ended.clone()
        };
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.apply(Event::AgentUpdated { agent });
            l.dirty = true;
        });
        settle(&wb, cx);
    };
    tell(Some("Three of them"), cx);
    assert_eq!(shows(cx).3, "Three of them");
    tell(None, cx);
    let mut said = node(51, Some(50), Role::Assistant);
    said.content.text = "Three call sites".into();
    said.content.agent_id = Some(10);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let ask = Call::AgentNodes { agent_id: 10 };
        l.model.on_response(&ask, Ok(json!([said])));
        l.dirty = true;
    });
    settle(&wb, cx);
    assert_eq!(shows(cx).3, "Three call sites");
}

/// The CLI answers the call at once; the line says how the agent stands, and changes when that does.
#[gpui::test]
fn the_line_of_a_background_agent_changes_when_it_ends(cx: &mut TestAppContext) {
    let runs = agent(10, 2, "Count the lines");
    let (wb, cx) = open_with(vec![runs.clone()], cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let reply = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        reply.content.tools = serde_json::from_value(json!([
            {"id": "t10", "name": "Agent", "kind": "agent", "input": {}, "result": "launched",
             "started_at": 1, "finished_at": 400},
        ]))
        .unwrap();
        l.dirty = true;
    });
    settle(&wb, cx);
    let line = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
            let Body::Thread { items, .. } = &w.body else {
                panic!("a thread")
            };
            let row = items.iter().find_map(|it| match it {
                Item::Tool(r) => Some((r.target.clone(), r.note(), r.state)),
                _ => None,
            });
            row.expect("its line")
        })
    };
    let task = || "Count the lines".to_string();
    let running = "running in background".to_string();
    assert_eq!(line(cx), (task(), running, ToolState::Running));
    let ends = |status, after, cx: &mut VisualTestContext| {
        let agent = Agent {
            status,
            ended_at: Some(runs.started_at + after),
            ..runs.clone()
        };
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.apply(Event::AgentUpdated { agent });
            l.dirty = true;
        });
        settle(&wb, cx);
    };
    ends(AgentStatus::Done, 42_000, cx);
    assert_eq!(line(cx), (task(), "42s".into(), ToolState::Done));
    // One that failed at once has no tick either.
    ends(AgentStatus::Failed, 700, cx);
    assert_eq!(line(cx).2, ToolState::Failed);
}

/// No turn runs, but an agent does: the send button stops it, unless there is something to send. So
/// does ctrl-c. (The branch beside it has a send button all the time.)
#[gpui::test]
fn the_send_button_stops_agents_while_the_box_is_empty(cx: &mut TestAppContext) {
    let runs = agent(10, 2, "Count the lines");
    let (wb, cx) = open_with(vec![runs.clone()], cx);
    let stop = [Call::TurnCancel { node_id: Some(2) }];
    click_on(cx, "composer-stop");
    assert_eq!(sent(&wb, cx), stop);
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(sent(&wb, cx), stop);
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(status, "", "the agent's row says it");
    cx.simulate_keystrokes("escape enter");
    cx.simulate_input("next");
    cx.run_until_parked();
    assert!(cx.debug_bounds("composer-stop").is_none());
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::TurnSend { prompt, .. }] if prompt == "next"),
        "{calls:?}"
    );
    let agent = Agent {
        status: AgentStatus::Stopped,
        ended_at: Some(20),
        ..runs
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::AgentUpdated { agent });
        l.dirty = true;
    });
    settle(&wb, cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("composer-stop").is_none());
}

/// The branch waits for an answer: a Stop in the chat beside it ends that chat's agents, and the card
/// stays unanswered.
#[gpui::test]
fn a_stop_of_agents_is_for_the_selected_chat_and_no_answer(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Count the lines")], cx);
    let mut request = permission("p1", 1);
    request.node_id = 4;
    let event = Event::ControlRequest(request);
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    // The card took the selection with it. The user goes back.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(2));
        l.dirty = true;
    });
    settle(&wb, cx);
    sent(&wb, cx);
    let stop = [Call::TurnCancel { node_id: Some(2) }];
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(sent(&wb, cx), stop);
    wb.update_in(cx, |t, w, cx| {
        t.composer_hit(clerse_theme::components::ComposerHit::Stop, w, cx)
    });
    assert_eq!(sent(&wb, cx), stop);
    // The square that is drawn last is the branch's, which waits: it stops the branch.
    click_on(cx, "composer-stop");
    assert_eq!(sent(&wb, cx), [Call::TurnCancel { node_id: Some(4) }]);
    let waits = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.permissions.len());
    assert_eq!(waits, 1);
}

/// An agent is taken to keep the mode of its process, so the chat says that it does, with a Stop. That
/// ends every agent, and while a reply runs it would end that instead: then there is none.
#[gpui::test]
fn agents_with_the_rights_of_a_bypass_that_is_over_can_be_stopped_in_the_chat(
    cx: &mut TestAppContext,
) {
    let runs = vec![agent(10, 2, "Count the lines"), agent(11, 2, "Read on")];
    let (wb, cx) = open_with(runs.clone(), cx);
    let change = |cx: &mut VisualTestContext, f: &dyn Fn(&mut Model)| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            f(&mut l.model);
            l.dirty = true;
        });
        settle(&wb, cx);
    };
    let mode = |m: &mut Model, mode| {
        m.apply(Event::ChatModeUpdated {
            node_id: 1,
            mode,
            bypass_cli: None,
        })
    };
    let lines = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
            let Body::Thread { items, .. } = &w.body else {
                panic!("a thread")
            };
            let line = |it: &Item| match it {
                Item::AgentRights { text, stop } => Some((text.clone(), *stop)),
                _ => None,
            };
            items.iter().filter_map(line).collect::<Vec<_>>()
        })
    };
    change(cx, &|m| mode(m, PermissionMode::Auto));
    assert_eq!(lines(cx), [], "they were started in Auto");
    change(cx, &|m| {
        m.nodes[0].content.permission_mode = Some(PermissionMode::Bypass);
        mode(m, PermissionMode::Bypass);
    });
    assert_eq!(lines(cx), []);
    change(cx, &|m| mode(m, PermissionMode::Auto));
    let says =
        |name: &str| format!("Agent \u{201c}{name}\u{201d} still works with the rights of Bypass");
    let two = [
        (says("Count the lines"), None),
        (says("Read on"), Some((2, 2))),
    ];
    assert_eq!(lines(cx), two);
    sent(&wb, cx);
    click_on(cx, "agents-rights-stop");
    assert_eq!(sent(&wb, cx), [Call::TurnCancel { node_id: Some(2) }]);
    change(cx, &|m| {
        m.apply(Event::AgentUpdated {
            agent: Agent {
                status: AgentStatus::Stopped,
                ended_at: Some(20),
                ..runs[1].clone()
            },
        })
    });
    assert_eq!(lines(cx), [(says("Count the lines"), Some((2, 1)))]);
    // The next reply runs.
    change(cx, &|m| {
        let mut asked = node(5, Some(2), Role::User);
        asked.content.permission_mode = Some(PermissionMode::Auto);
        let mut reply = node(6, Some(5), Role::Assistant);
        reply.status = NodeStatus::Streaming;
        m.nodes.extend([asked, reply]);
    });
    assert_eq!(lines(cx), [(says("Count the lines"), None)]);
}

/// An agent that another agent started stands under that one in the chat's list, a step further in,
/// and a click on the line of the call that started it opens its window, as in a chat.
#[gpui::test]
fn an_agent_of_an_agent_is_listed_under_it_and_opens_from_its_line(cx: &mut TestAppContext) {
    let under = |id, by, node, name| Agent {
        parent_agent_id: Some(by),
        ..agent(id, node, name)
    };
    let agents = vec![
        agent(10, 2, "Outer"),
        agent(11, 2, "Other"),
        under(12, 10, 51, "Middle"),
        Agent {
            stuck: Some("No answer".into()),
            ..under(13, 12, 61, "Inner")
        },
        // Whoever started it is not here: neither is it.
        under(14, 99, 71, "Lost"),
    ];
    let (wb, cx) = open_with(agents, cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let reply = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        reply.content.tools = serde_json::from_value(json!([
            {"id": "t10", "name": "Agent", "kind": "agent", "input": {}},
            {"id": "gone", "name": "Agent", "kind": "agent", "input": {}},
        ]))
        .unwrap();
        l.dirty = true;
    });
    settle(&wb, cx);
    let (list, chip) = wb.read_with(cx, |t, _| {
        let list = t.live_ref().unwrap().sides[&CHAT].clone();
        let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        (list, chat.side.chips[0].text.clone())
    });
    // The stuck one takes those above it along, before the other that runs.
    let rows: Vec<_> = list.iter().map(|e| (e.id, e.depth)).collect();
    assert_eq!(rows, [(10, 0), (12, 1), (13, 2), (11, 0)]);
    assert_eq!(chip, "1 stuck");

    // The chat's line of a call opens what it started; one that started nothing known is no link.
    let opens = |win: WinId, cx: &mut VisualTestContext| -> Vec<(usize, usize, bool)> {
        wb.read_with(cx, |t, _| {
            let w = t.scene.windows.iter().find(|w| w.id == win).unwrap();
            let Body::Thread { items, .. } = &w.body else {
                panic!("a thread")
            };
            (items.iter().enumerate())
                .filter_map(|(i, it)| match it {
                    Item::Tool(r) => Some((i, r.index, r.opens)),
                    _ => None,
                })
                .collect()
        })
    };
    let lines = opens(1, cx);
    let links: Vec<_> = lines.iter().map(|l| (l.1, l.2)).collect();
    assert_eq!(links, [(0, true), (1, false)]);
    let click = |line: &'static str, cx: &mut VisualTestContext| {
        click_on(cx, line);
        settle(&wb, cx);
    };
    // The list may stand beside it.
    open_list(&wb, cx, CHAT);
    click("tool-1-1-0", cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![10], 10)));

    // So does the agent's line in its own window, into the same window.
    let mut run = node(51, Some(50), Role::Assistant);
    run.content.agent_id = Some(10);
    run.content.tools = serde_json::from_value(json!([
        {"id": "t12", "name": "Agent", "kind": "agent", "input": {"prompt": "Count them"}},
    ]))
    .unwrap();
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let ask = Call::AgentNodes { agent_id: 10 };
        l.model.on_response(&ask, Ok(json!([run])));
        l.dirty = true;
    });
    settle(&wb, cx);
    let outer = side_win(SideKind::Agents, 10);
    let lines = opens(outer, cx);
    assert_eq!((lines.len(), lines[0].2), (1, true));
    let line = format!("tool-{outer}-{}-0", lines[0].0);
    click(Box::leak(line.into_boxed_str()), cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![10, 12], 12)));
    let task = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.side.head.is_some());
        match w.unwrap().side.head.clone().unwrap().facts {
            crate::chat::side::Facts::Agent(f) => f.task,
            f => panic!("{f:?}"),
        }
    });
    assert_eq!(task, "Count them", "its call is known from that chat");
}

/// `--fixture canvas-agent-tabs` opens with its list and its window whole in sight.
#[gpui::test]
fn the_agents_fixture_opens_with_its_list_in_sight(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let model = crate::fixtures::sides::model();
    let (wb, cx) = cx.add_window_view(|w, cx| {
        let mut wb = Workbench::with_model(model, w, cx);
        wb.show_sides(false);
        wb
    });
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT).unwrap().0.len(), 5);
    // Its rows: the panel's own bounds have room for its shadow.
    let row = cx.debug_bounds("side-row-0").expect("the list");
    let canvas = wb.read_with(cx, |t, _| t.last_canvas).unwrap();
    let left: f32 = row.left().into();
    assert!(left >= canvas.x, "{row:?} in {canvas:?}");
}

/// UX page `winDrag` on `.bw-head`: a tab holds the whole window, the shown one and a hidden one.
/// The release of the drag shows no other tab.
#[gpui::test]
fn an_agents_window_is_moved_by_any_of_its_tabs(cx: &mut TestAppContext) {
    let agents = vec![agent(10, 2, "Reader"), agent(11, 2, "Writer")];
    let (wb, cx) = open_with(agents, cx);
    wb.update(cx, |t, cx| t.open_all_sides(CHAT, cx));
    settle(&wb, cx);
    let shown = tabs(&wb, cx, CHAT).unwrap().1;
    let win = side_win(SideKind::Agents, shown);
    let x = |id: WinId, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            t.scene.windows.iter().find(|w| w.id == id).unwrap().rect.x
        })
    };
    let (m, left) = (Modifiers::default(), MouseButton::Left);
    for (tab, right) in [("agent-tab-10", true), ("agent-tab-11", false)] {
        // Onto the far side of the branch, then of what is left of it.
        let to = wb.read_with(cx, |t, _| {
            let r = t.scene.windows.iter().find(|w| w.id == 3).unwrap().rect;
            let (c, k) = (t.camera, if right { 0.85 } else { 0.15 });
            point(
                px(c.pan.x + (r.x + r.w * k) * c.zoom),
                px(c.pan.y + (r.y + r.h / 2.) * c.zoom),
            )
        });
        let from = cx.debug_bounds(tab).unwrap().center();
        cx.simulate_mouse_down(from, left, m);
        cx.simulate_mouse_move(from + point(px(3.), px(0.)), left, m);
        assert!(!wb.read_with(cx, |t, _| t.in_hand()), "3 px are a click");
        for k in 1..=6 {
            cx.simulate_mouse_move(from + (to - from) * (k as f32 / 6.), left, m);
            draw(cx);
        }
        assert!(wb.read_with(cx, |t, _| t.in_hand()), "{tab}");
        cx.simulate_mouse_up(to, left, m);
        settle(&wb, cx);
        assert_eq!(x(win, cx) > x(3, cx), right, "{tab}");
        assert_eq!(tabs(&wb, cx, CHAT).unwrap().1, shown);
        wb.update(cx, |t, _| t.carrying = None);
    }
}

/// UX page `syncBr`: the crumb's last word is the window with the colour.
#[gpui::test]
fn the_crumb_names_the_selected_agent(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    let last = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.scene.crumb.last().unwrap().text.clone())
    };
    assert_eq!(last(cx), "main");
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    assert_eq!(last(cx), "Reader");
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    settle(&wb, cx);
    assert_eq!(last(cx), "main");
}

/// The quiet line stands in the agent's own window: its reply is the silent one, not the chat's.
#[gpui::test]
fn a_silent_agent_says_so_in_its_own_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![agent(10, 2, "Reader")], cx);
    wb.update(cx, |t, cx| t.open_side(CHAT, 10, cx));
    settle(&wb, cx);
    let mut run = node(51, None, Role::Assistant);
    run.content.agent_id = Some(10);
    run.status = clerse_protocol::NodeStatus::Streaming;
    for (minutes, says) in [(4, false), (6, true)] {
        let at = crate::chat::live::unix_ms() - minutes * 60_000;
        let ev = Event::NodeUpdated { node: run.clone() };
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.hear(&ev, at);
            l.model.apply(ev);
            l.dirty = true;
        });
        settle(&wb, cx);
        let line = cx.debug_bounds("reply-quiet");
        assert_eq!(line.is_some(), says, "{minutes} min");
    }
}
