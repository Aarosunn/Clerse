use super::*;
use crate::canvas::scene::Rect;
use crate::canvas::section;
use clerse_protocol::{CanvasLayout, NodeStatus, SectionTile};

fn said(id: NodeId, parent: Option<NodeId>, role: Role) -> clerse_protocol::Node {
    let mut n = node(id, parent, role);
    n.content.text = format!("text {id}");
    n
}

pub(super) fn branch(id: NodeId, docked: bool) -> clerse_protocol::Node {
    let mut n = heads_branch(said(id, Some(2), Role::User));
    n.content.docked = docked;
    n
}

pub(super) fn cut(id: NodeId, docked: bool, from: NodeId) -> Event {
    let mut n = branch(id, false);
    n.parent_id = None;
    n.content.detached_from = Some(from);
    n.content.off_canvas = docked;
    Event::NodeUpdated { node: n }
}

pub(super) fn cleared(node_id: NodeId) -> Event {
    Event::ChatCleared {
        node_id,
        session_epoch: 1,
    }
}

pub(super) fn open_family(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let nodes = vec![
        said(1, None, Role::User),
        said(2, Some(1), Role::Assistant),
        branch(3, false),
        said(4, Some(3), Role::Assistant),
        branch(5, true),
        said(6, Some(5), Role::Assistant),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    for (id, at) in [(1, 2), (2, 4)] {
        let item = json!({"kind": "note", "title": "note", "text": "n"});
        let item = serde_json::from_value(item).unwrap();
        let view = clerse_protocol::View {
            node_id: Some(at),
            ..a_view(id, item)
        };
        m.apply(Event::ViewUpdated { view });
    }
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(json!(CanvasLayout::default())),
    );
    m.select(Some(2));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(2300.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = Some((400., 300.));
        l.dirty = true;
    });
    cx.update(|w, _| w.activate_window());
    draw(cx);
    sent(&wb, cx);
    (wb, cx)
}

pub(super) fn tell(wb: &Entity<Workbench>, cx: &mut VisualTestContext, e: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(e)));
    draw(cx);
}

type Stand = (Vec<(WinId, Rect)>, Vec<Rect>, (f32, f32, f32));

fn stand(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Stand {
    wb.read_with(cx, |t, _| {
        let c = t.target_camera();
        let mut wins: Vec<_> = t.scene.windows.iter().map(|w| (w.id, w.rect)).collect();
        wins.sort_by_key(|w| w.0);
        (
            wins,
            t.scene.sections.iter().map(|s| s.rect).collect(),
            (c.pan.x, c.pan.y, c.zoom),
        )
    })
}

#[gpui::test]
fn clear_moves_no_rect(cx: &mut TestAppContext) {
    moves_no_rect(cx, [cut(3, false, 1), cut(5, true, 1), cleared(1)]);
}

#[gpui::test]
fn clear_moves_no_rect_when_the_answer_comes_first(cx: &mut TestAppContext) {
    moves_no_rect(cx, [cleared(1), cut(3, false, 1), cut(5, true, 1)]);
}

fn moves_no_rect(cx: &mut TestAppContext, events: [Event; 3]) {
    let (wb, cx) = open_family(cx);
    let before = stand(&wb, cx);
    assert_eq!(before.0.len(), 4, "chat, branch and two cards: {before:?}");
    for e in events {
        tell(&wb, cx, e.clone());
        assert_eq!(stand(&wb, cx), before, "after {e:?}");
    }
    later(cx, 2000);
    assert_eq!(stand(&wb, cx), before);
    wb.read_with(cx, |t, _| {
        assert_eq!(t.scene.selected, Some(1));
        let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        assert_eq!(chat.title, "New chat");
    });
    for (sel, drawn) in [
        ("win-cut-frame-3", true),
        ("win-close-frame-3", true),
        ("win-from-frame-3", false),
    ] {
        assert_eq!(cx.debug_bounds(sel).is_some(), drawn, "{sel}");
    }
}

#[gpui::test]
fn a_send_in_a_branch_cut_loose_names_its_own_node(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    tell(&wb, cx, cut(3, false, 1));
    tell(&wb, cx, cleared(1));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.select(Some(4));
            l.dirty = true;
        });
    });
    draw(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("go on");
    cx.simulate_keystrokes("enter");
    let to: Vec<NodeId> = (sent(&wb, cx).iter())
        .filter_map(|c| match c {
            Call::TurnSend { node_id, .. } => Some(*node_id),
            _ => None,
        })
        .collect();
    assert_eq!(to, [4]);
}

#[gpui::test]
fn closing_a_branch_cut_loose_and_undo_bring_its_tile_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    tell(&wb, cx, cut(3, false, 1));
    tell(&wb, cx, cleared(1));
    let closes = |id: WinId, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&id].read(cx).can_close_chat)
    };
    assert!(!closes(1, cx) && closes(3, cx));
    let before = stand(&wb, cx).0;
    wb.update_in(cx, |t, w, cx| t.close_window(3, w, cx));
    let closed = |off_canvas| Call::ChatCanvas {
        node_id: 3,
        off_canvas,
    };
    assert_eq!(sent(&wb, cx), [closed(true)]);
    tell(&wb, cx, cut(3, true, 1));
    let left: Vec<WinId> = stand(&wb, cx).0.iter().map(|w| w.0).collect();
    assert!(left.contains(&1) && !left.contains(&3), "{left:?}");
    wb.read_with(cx, |t, _| assert_eq!(t.scene.selected, Some(1)));
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert_eq!(undo, [closed(false)]);
    tell(&wb, cx, cut(3, false, 1));
    assert_eq!(stand(&wb, cx).0, before);
}

#[gpui::test]
fn the_old_chat_closes_and_its_branch_has_a_section_until_it_is_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    tell(&wb, cx, cut(3, false, 1));
    tell(&wb, cx, cleared(1));
    let rects = |cx: &mut VisualTestContext| {
        let chat = rect_of(&wb, cx, 1);
        let branch = rect_of(&wb, cx, 3);
        (branch.x - chat.x, branch.y - chat.y, branch.w, branch.h)
    };
    let roots = |cx: &mut VisualTestContext| -> Vec<NodeId> {
        wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            l.sections.iter().map(|s| s.layout.root).collect()
        })
    };
    let before = rects(cx);
    let chat = |off| {
        let mut n = said(1, None, Role::User);
        n.content.off_canvas = off;
        n.content.window_session_epoch = Some(1);
        Event::NodeUpdated { node: n }
    };
    assert_eq!(roots(cx), [1]);
    tell(&wb, cx, chat(true));
    assert_eq!(roots(cx), [3]);
    tell(&wb, cx, chat(false));
    assert_eq!(roots(cx), [1]);
    assert_eq!(rects(cx), before);
}

#[gpui::test]
fn a_change_of_the_section_before_the_clear_is_undone_after_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    let before = stand(&wb, cx).0;
    let answer = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, calls: Vec<Call>| {
        let [Call::CanvasSet { layout, .. }] = &calls[..] else {
            panic!("{calls:?}");
        };
        let s = layout.sections.iter().find(|s| s.root == 1).unwrap();
        let mine = s.widths.iter().any(|w| w.tile == SectionTile::Branch(3));
        assert!(mine, "it names the branch's tile: {s:?}");
        wb.update(cx, |t, _| t.live_mut().unwrap().dirty = true);
        draw(cx);
    };
    let set = wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let d = l.sections[0].clone();
        let wider = section::drag_edges(&d.layout, (90., 0.));
        l.model.arrange(&[d.layout], &[wider], Some("resize"))
    });
    answer(&wb, cx, set);
    assert_ne!(stand(&wb, cx).0, before);
    tell(&wb, cx, cut(3, false, 1));
    tell(&wb, cx, cleared(1));
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    let [Call::CanvasSet { layout, .. }] = &undo[..] else {
        panic!("{undo:?}");
    };
    let layout = layout.clone();
    wb.update(cx, |t, _| t.live_mut().unwrap().model.layout = Some(layout));
    answer(&wb, cx, undo);
    assert_eq!(stand(&wb, cx).0, before);
}

#[gpui::test]
fn a_cleared_chat_shows_that_its_branch_cannot_be_unmade(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    let made = Call::BranchCreate {
        project_id: 1,
        parent_id: Some(2),
        message_id: None,
        options: Default::default(),
        repos: None,
    };
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.on_response(&made, Ok(json!(branch(3, false))));
        m.select(Some(2));
    });
    for e in [cut(3, false, 1), cleared(1)] {
        tell(&wb, cx, e);
    }
    sent(&wb, cx);
    cx.simulate_keystrokes("escape u");
    draw(cx);
    let calls = sent(&wb, cx);
    let asks = |c: &Call| matches!(c, Call::NodeDelete { .. });
    assert!(!calls.iter().any(asks), "{calls:?}");
    let said = "cannot undo \"branch from a message\": it is a chat of its own now";
    let line = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).status.clone());
    let news = clerse_theme::components::Tone::News;
    assert_eq!(line, Some((said.into(), news)), "an empty chat draws news");
}

#[gpui::test]
fn clear_with_a_branch_in_place_clears_the_window_that_shows_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.dock_pick.insert(1, 5);
        l.model.select(Some(6));
        l.dirty = true;
    });
    draw(cx);
    let before = stand(&wb, cx);
    wb.read_with(cx, |t, _| assert_eq!(t.live_ref().unwrap().line_in(1), 5));
    sent(&wb, cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/clear");
    cx.simulate_keystrokes("enter");
    assert!(sent(&wb, cx).contains(&Call::ChatClear { node_id: 2 }));
    for e in [cut(3, false, 1), cut(5, true, 1), cleared(1)] {
        tell(&wb, cx, e.clone());
        assert_eq!(stand(&wb, cx), before, "after {e:?}");
        wb.read_with(cx, |t, _| assert_eq!(t.scene.selected, Some(1), "{e:?}"));
    }
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert_eq!((l.line_in(1), l.model.live_selected()), (1, Some(2)));
    });
}

#[gpui::test]
fn a_clear_closes_what_hangs_from_that_window_only_and_once(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    let views = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open())
    };
    cx.simulate_keystrokes("a");
    draw(cx);
    assert!(views(cx));
    tell(&wb, cx, cleared(3));
    assert!(views(cx), "it hangs from the chat");
    tell(&wb, cx, cleared(1));
    assert!(!views(cx));
    wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx));
    draw(cx);
    tell(&wb, cx, cleared(1));
    let btw = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            t.live_ref().unwrap().model.btw_mode().is_some() && t.btw.panel.is_some()
        })
    };
    assert!(btw(cx), "the same clear, told again");
    let again = Event::ChatCleared {
        node_id: 1,
        session_epoch: 2,
    };
    tell(&wb, cx, again);
    assert!(!btw(cx));
}

pub(super) fn later(cx: &mut VisualTestContext, ms: u64) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms));
    draw(cx);
}

#[gpui::test]
fn a_clear_plays_out_and_with_motion_off_is_there_at_once(cx: &mut TestAppContext) {
    plays_out(cx, [cut(3, false, 1), cleared(1)]);
}

#[gpui::test]
fn a_clear_plays_out_when_the_answer_comes_first(cx: &mut TestAppContext) {
    plays_out(cx, [cleared(1), cut(3, false, 1)]);
}

pub(super) fn plays_out(cx: &mut TestAppContext, [first, second]: [Event; 2]) {
    let (wb, cx) = open_family(cx);
    let title =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, cx| t.windows[&1].read(cx).clear_title());
    let held = |cx: &mut VisualTestContext| wb.read_with(cx, super::super::Workbench::held_titles);
    let shown = |cx: &mut VisualTestContext| {
        ["win-from-frame-3", "win-cut-frame-3"].map(|s| cx.debug_bounds(s).is_some())
    };
    let box_top = |cx: &mut VisualTestContext| {
        cx.update(|w, cx| f32::from(wb.read(cx).input.read(cx).on_screen(w).top()))
    };
    assert_eq!(shown(cx), [true, false]);
    let foot = box_top(cx);
    let height =
        |cx: &mut VisualTestContext| f32::from(cx.debug_bounds("note-field").unwrap().size.height);
    tell(&wb, cx, first);
    tell(&wb, cx, second);
    if clerse_theme::motion::disabled() {
        assert_eq!((shown(cx), title(cx)), ([false, true], None));
        assert!(held(cx).is_empty());
        let middle = box_top(cx);
        later(cx, 1000);
        assert_eq!(box_top(cx), middle);
        return;
    }
    let old = held(cx)[&1].clone();
    assert_ne!(old.as_ref(), "New chat");
    later(cx, 300);
    assert_eq!(title(cx), Some((Some(old.clone()), 0.)));
    assert_eq!(shown(cx), [true, false], "the label goes last");
    later(cx, 399);
    assert_eq!(title(cx), Some((Some(old), 0.)));
    later(cx, 1);
    assert!(held(cx).is_empty(), "the empty chat is there");
    assert_eq!(title(cx), Some((None, 0.)));
    assert_eq!(shown(cx), [false, true]);
    let k = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).drawn_scale());
    let low = 15.5 * 1.5 * k;
    let foot = foot - (15.5 - 14.) * 1.5 * k;
    let near = |a: f32, b: f32| (a - b).abs() < 1.;
    assert!(near(box_top(cx), foot), "{} at {foot}", box_top(cx));
    assert!(near(height(cx), low), "{} is {low}", height(cx));
    let e = clerse_theme::motion::CLEAR_COMPOSER.at(300.);
    let way = |from: f32, to: f32| from + (to - from) * e;
    later(cx, 300);
    let half = (box_top(cx), height(cx));
    later(cx, 300);
    assert_eq!(title(cx), None);
    let middle = box_top(cx);
    let high = height(cx);
    assert!(high > 3. * low, "from {low} to {high}");
    assert!(
        near(half.0, way(foot, middle)),
        "{half:?}, {foot} to {middle}"
    );
    assert!(near(half.1, way(low, high)), "{half:?}, {low} to {high}");
    assert!(middle < foot - 100., "from {foot} to {middle}");
}

#[gpui::test]
fn a_clear_without_an_open_branch_is_as_long_as_its_messages(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_family(cx);
    tell(&wb, cx, cut(3, false, 1));
    wb.update(cx, |t, _| t.cut_lines.clear());
    tell(&wb, cx, cleared(1));
    let holds =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, cx| t.windows[&1].read(cx).in_hold());
    assert!(holds(cx));
    later(cx, 18 + 259);
    assert!(holds(cx));
    later(cx, 1);
    assert!(!holds(cx));
}

#[gpui::test]
fn a_branch_cut_loose_keeps_its_line(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    let line = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let w = t.scene.windows.iter().find(|w| w.id == 3).unwrap();
            w.about.clone().unwrap().text
        })
    };
    let before = line(cx);
    assert!(before.starts_with("Working on: "), "{before}");
    let stored = |text: &str, by: clerse_protocol::Author| {
        let Event::NodeUpdated { mut node } = cut(3, false, 1) else {
            unreachable!()
        };
        node.content.description = Some(text.into());
        node.content.described_by = Some(by);
        Event::NodeUpdated { node }
    };
    let first = branch(3, false).content.text;
    tell(&wb, cx, stored(&first, clerse_protocol::Author::Agent));
    assert_eq!(line(cx), before);
    sent(&wb, cx);
    wb.update_in(cx, |t, w, cx| {
        t.start_about_edit(3, w, cx);
        t.finish_about_edit(crate::app::workbench::about::AboutEnd::Save, w, cx);
    });
    assert_eq!(sent(&wb, cx), vec![]);
    for by in [
        clerse_protocol::Author::Agent,
        clerse_protocol::Author::Owner,
    ] {
        tell(&wb, cx, stored("Timeouts by tool", by));
        assert_eq!(line(cx), "Timeouts by tool");
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Arrives {
    InTheHold,
    OnTheWay,
    AtOnce,
    NotDrawn,
}

#[gpui::test]
fn the_next_message_shows_when_it_comes_in_the_hold(cx: &mut TestAppContext) {
    next_message_shows(cx, Arrives::InTheHold);
}

#[gpui::test]
fn the_next_message_shows_when_it_comes_as_the_box_moves(cx: &mut TestAppContext) {
    next_message_shows(cx, Arrives::OnTheWay);
}

#[gpui::test]
fn the_next_message_shows_when_all_comes_in_one_batch(cx: &mut TestAppContext) {
    next_message_shows(cx, Arrives::AtOnce);
}

#[gpui::test]
fn the_next_message_shows_when_the_window_was_not_drawn(cx: &mut TestAppContext) {
    next_message_shows(cx, Arrives::NotDrawn);
}

fn next_message_shows(cx: &mut TestAppContext, how: Arrives) {
    let (wb, cx) = open_family(cx);
    click_on(cx, "win-max-frame-1");
    draw(cx);
    let of_epoch_1 = |mut n: clerse_protocol::Node, status| {
        n.content.session_epoch = 1;
        n.status = status;
        n
    };
    let ask = of_epoch_1(said(7, Some(2), Role::User), NodeStatus::Done);
    let mut reply = of_epoch_1(node(8, Some(7), Role::Assistant), NodeStatus::Streaming);
    let begins = [
        Event::NodeCreated { node: ask },
        Event::NodeCreated {
            node: reply.clone(),
        },
        Event::AssistantDelta {
            node_id: 8,
            text: "an answer".into(),
            offset: None,
        },
    ];
    reply.status = NodeStatus::Done;
    reply.content.text = "an answer".into();
    let clear = [cut(3, false, 1), cleared(1)];
    let turn = (begins.into_iter()).chain([Event::NodeUpdated { node: reply }]);
    let one_by_one = |cx: &mut VisualTestContext, events: Vec<Event>| {
        for e in events {
            incoming(&wb, cx, Incoming::msg(ServerMsg::event(e)));
            cx.next_frame();
        }
    };
    match how {
        Arrives::AtOnce => wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                for e in clear.into_iter().chain(turn) {
                    l.on_incoming(Incoming::msg(ServerMsg::event(e)));
                }
            });
            cx.notify();
        }),
        Arrives::InTheHold | Arrives::OnTheWay => {
            one_by_one(cx, clear.into());
            let ms = if how == Arrives::InTheHold { 100 } else { 900 };
            pass(cx, ms);
            one_by_one(cx, turn.collect());
        }
        Arrives::NotDrawn => {
            one_by_one(cx, clear.into());
            show_view(&wb, cx, View::Menu);
            one_by_one(cx, turn.collect());
            pass(cx, 2000);
            show_view(&wb, cx, View::Canvas);
        }
    }
    cx.next_frame();
    for _ in 0..8 {
        pass(cx, 100);
    }
    let shown = |cx: &mut VisualTestContext| {
        (0..2)
            .map(|i| {
                let row: &'static str = Box::leak(format!("msg-1-{i}").into_boxed_str());
                cx.debug_bounds(row).is_some()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(cx), [true, false], "one message of yours");
    wb.read_with(cx, |t, cx| {
        let w = t.windows[&1].read(cx);
        assert!(!w.in_hold());
        let Body::Thread { items, .. } = &w.win.body else {
            panic!("a chat is a thread")
        };
        assert!(items.len() >= 2, "and its answer: {items:?}");
    });
}

fn pass(cx: &mut VisualTestContext, ms: u64) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms));
    cx.run_until_parked();
    cx.next_frame();
}

pub(super) fn show_view(wb: &Entity<Workbench>, cx: &mut VisualTestContext, view: View) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.view = view);
        cx.notify();
    });
    cx.next_frame();
}
