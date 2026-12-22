//! `/clear` keeps every window in place (ADR 0015 amendment): the branches it cuts loose stay tiles
//! of the section, and only what hung from the cleared window closes.
use super::*;
use crate::canvas::scene::Rect;
use crate::canvas::section;
use clerse_protocol::{CanvasLayout, SectionTile};

fn said(id: NodeId, parent: Option<NodeId>, role: Role) -> clerse_protocol::Node {
    let mut n = node(id, parent, role);
    n.content.text = format!("text {id}");
    n
}

fn branch(id: NodeId, docked: bool) -> clerse_protocol::Node {
    let mut n = heads_branch(said(id, Some(2), Role::User));
    n.content.docked = docked;
    n
}

/// What the daemon makes of [`branch`] when window `from` is cleared.
fn cut(id: NodeId, docked: bool, from: NodeId) -> Event {
    let mut n = branch(id, false);
    n.parent_id = None;
    n.content.detached_from = Some(from);
    n.content.off_canvas = docked;
    Event::NodeUpdated { node: n }
}

fn cleared(node_id: NodeId) -> Event {
    Event::ChatCleared {
        node_id,
        session_epoch: 1,
    }
}

/// Chat 1 -> 2 with an open branch 3 -> 4, a docked one 5 -> 6 and a Views window with a card made
/// in the chat and one made in branch 3. The chat is selected.
fn open_family(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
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

fn tell(wb: &Entity<Workbench>, cx: &mut VisualTestContext, e: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(e)));
    draw(cx);
}

/// Every window and section with its rect, and where the camera is going.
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

/// REF `P9-clear`: camera and every rect are what they were, after each of the daemon's events;
/// also when the answer to `chat.clear`, which empties the chat too, comes before them.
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
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    advance_chats(&wb, cx, 1.);
    assert_eq!(stand(&wb, cx), before);
    wb.read_with(cx, |t, _| {
        assert_eq!(t.scene.selected, Some(1));
        let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        assert_eq!(chat.title, "New chat");
    });
    // The branch says what became of its message, and has an x in place of the dash.
    for (sel, drawn) in [
        ("win-cut-frame-3", true),
        ("win-close-frame-3", true),
        ("win-from-frame-3", false),
    ] {
        assert_eq!(cx.debug_bounds(sel).is_some(), drawn, "{sel}");
    }
}

/// What is typed in it goes to its own chat, not to the one whose section it stands in.
#[gpui::test]
fn a_send_in_a_branch_cut_loose_names_its_own_node(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    tell(&wb, cx, cut(3, false, 1));
    tell(&wb, cx, cleared(1));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.select(Some(4));
            l.dirty = true;
        })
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

/// Its x closes its chat; `u` brings the tile back where it was. The chat it stood by is selected.
#[gpui::test]
fn closing_a_branch_cut_loose_and_undo_bring_its_tile_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_family(cx);
    tell(&wb, cx, cut(3, false, 1));
    tell(&wb, cx, cleared(1));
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

/// The chat a branch was cut from closes: the branch, which may still run, gets a section, stored
/// where no other is. The chat comes back: so does the tile.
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

/// The section made wider before the clear: that undo step names the section by its chat, which
/// it still is after it.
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
        let wider = section::drag_edges(&d.layout, &d.open, (90., 0.));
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

/// A branch shown in place at a counter: `/clear` typed there clears the window, not the branch.
/// The branch goes with its message, and the cleared window keeps the selection and its place.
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

/// The left list and the side question of the cleared window close, another window's stay; a
/// second `chat_cleared` of the same epoch closes nothing.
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

/// Moves the clocks of the windows on by `ms`, without a draw between.
fn later(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ms: f64) {
    wb.update(cx, |t, cx| {
        for w in t.windows.values() {
            w.update(cx, |w, _| w.clock_skew += ms / 1e3);
        }
    });
    draw(cx);
}

/// REF `P9-clear`: with an open branch the old thread, its title and the branch's old label last
/// for the 700 ms its line takes; then the empty chat comes, its box from where the composer was.
/// With motion off the first frame has the end state.
#[gpui::test]
fn a_clear_plays_out_and_with_motion_off_is_there_at_once(cx: &mut TestAppContext) {
    plays_out(cx, [cut(3, false, 1), cleared(1)]);
}

#[gpui::test]
fn a_clear_plays_out_when_the_answer_comes_first(cx: &mut TestAppContext) {
    plays_out(cx, [cleared(1), cut(3, false, 1)]);
}

fn plays_out(cx: &mut TestAppContext, [first, second]: [Event; 2]) {
    let (wb, cx) = open_family(cx);
    let title =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, cx| t.windows[&1].read(cx).clear_title());
    let held = |cx: &mut VisualTestContext| wb.read_with(cx, |t, cx| t.held_titles(cx));
    let shown = |cx: &mut VisualTestContext| {
        ["win-from-frame-3", "win-cut-frame-3"].map(|s| cx.debug_bounds(s).is_some())
    };
    let box_top = |cx: &mut VisualTestContext| {
        cx.update(|w, cx| f32::from(wb.read(cx).input.read(cx).on_screen(w).top()))
    };
    assert_eq!(shown(cx), [true, false]);
    let foot = box_top(cx);
    tell(&wb, cx, first);
    tell(&wb, cx, second);
    // The windows' clocks run on real time too, and a draw can be slow: each moment is set just
    // before it is looked at. The branch was cut 300 ms from now.
    wb.update(cx, |t, cx| {
        for until in t.cut_lines.values_mut() {
            *until = clerse_theme::motion::now_ms() + 700.;
        }
        t.windows[&3].update(cx, |w, _| w.cut = w.cut.map(|_| w.clock() + 0.3));
        t.live_mut().unwrap().dirty = true;
    });
    if clerse_theme::motion::disabled() {
        assert_eq!((shown(cx), title(cx)), ([false, true], None));
        assert!(held(cx).is_empty());
        let middle = box_top(cx);
        later(&wb, cx, 1000.);
        assert_eq!(box_top(cx), middle);
        return;
    }
    let old = held(cx)[&1].clone();
    assert_ne!(old.as_ref(), "New chat");
    // The messages are gone after 260 ms; the thread is still the old one.
    let clock = |cx: &mut VisualTestContext, ms| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        cx.run_until_parked();
    };
    clock(cx, 300);
    later(&wb, cx, 300.);
    assert_eq!(title(cx), Some((Some(old), 0.)));
    assert_eq!(shown(cx), [true, false], "the label goes last");
    clock(cx, 2000);
    assert!(held(cx).is_empty(), "the empty chat is there");
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, _| w.cleared = w.cleared.map(|_| w.clock()))
    });
    assert!(matches!(title(cx), Some((None, o)) if o < 1.));
    later(&wb, cx, 1000.);
    assert_eq!(shown(cx), [false, true]);
    assert_eq!(title(cx), None);
    let middle = box_top(cx);
    assert!(middle < foot - 100., "from {foot} to {middle}");
}

/// No open branch: nothing waits for a line.
#[gpui::test]
fn a_clear_without_an_open_branch_is_as_long_as_its_messages(cx: &mut TestAppContext) {
    if clerse_theme::motion::disabled() {
        return;
    }
    let (wb, cx) = open_family(cx);
    tell(&wb, cx, cut(3, false, 1));
    wb.update(cx, |t, _| t.cut_lines.clear());
    tell(&wb, cx, cleared(1));
    let holds =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, cx| t.windows[&1].read(cx).in_hold());
    assert!(holds(cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(18 + 260));
    cx.run_until_parked();
    assert!(!holds(cx));
}
