//! Any number of Views windows: tabs, symbols, closing, and which one has the colour.

use super::*;
use crate::canvas::views_window::{Symbol, ViewsWin};
use crate::viewer::view_win;
use clerse_protocol::{SectionLayout, ViewState};

/// The chat with Views 1 and 2 in one place as two windows: card 1 in the hidden one, card 2 in
/// the shown one.
fn open_stacked(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(2));
        let mut s = l.sections[0].layout.clone();
        s.windows = [(1, 1), (2, 2)]
            .map(|(id, card)| clerse_protocol::ViewsWindow {
                id,
                cards: vec![card],
                used: id as u64,
                ..Default::default()
            })
            .to_vec();
        s.stacks = vec![clerse_protocol::ViewsStack {
            tabs: vec![1, 2],
            shown: 2,
        }];
        let calls = l.model.arrange(&[], &[s], None);
        l.send_all(calls);
        l.dirty = true;
    });
    draw(cx);
    sent(&wb, cx);
    (wb, cx)
}

fn layout(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> SectionLayout {
    draw(cx);
    wb.read_with(cx, |t, _| t.live_ref().unwrap().sections[0].layout.clone())
}

/// What the section draws: its Views windows, its symbols, and whether one has the colour.
fn shown(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Vec<ViewsWin>, Vec<Symbol>, bool) {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let s = &t.scene;
        let tiled = s.sections.iter().find_map(|s| s.tiled.clone()).unwrap();
        (tiled.views, tiled.symbols, s.views_lit)
    })
}

fn has_card(wb: &Entity<Workbench>, cx: &mut VisualTestContext, view: i64) -> bool {
    draw(cx);
    wb.read_with(cx, |t, _| {
        t.scene.windows.iter().any(|w| w.id == view_win(view))
    })
}

/// A tab's miniature is small, its window's cards are not: they stay scrolled where they were,
/// whether the tab goes home or becomes a window of its own.
#[gpui::test]
fn a_tab_drag_keeps_its_cards_scrolled_where_they_were(cx: &mut TestAppContext) {
    use super::sections::{screen, settle};
    let (wb, cx) = open_stacked(cx);
    let item = clerse_protocol::ViewItem {
        kind: clerse_protocol::ViewKind::Note,
        text: Some("a line\n\n".repeat(300)),
        ..tool_item(&wb, cx, 1)
    };
    view_answer(&wb, cx, a_view(2, item));
    let scroll = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, cx| t.windows[&view_win(2)].read(cx).scroll.clone())
    };
    let y =
        |wb: &Entity<Workbench>, cx: &mut VisualTestContext| f32::from(scroll(wb, cx).offset().y);
    scroll(&wb, cx).set_offset(point(px(0.), px(-200.)));
    assert_eq!(y(&wb, cx), -200., "the card is longer than its tile");
    let tab = cx.debug_bounds("views-tab-2").unwrap().center();
    let chat = rect_of(&wb, cx, 1);
    let out = screen(&wb, cx, (chat.x + 30., chat.y + chat.h / 2.));
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    for (to, esc) in [(tab + point(px(6.), px(0.)), true), (out, false)] {
        cx.simulate_mouse_move(tab, None, m);
        cx.simulate_mouse_down(tab, MouseButton::Left, m);
        cx.simulate_mouse_move(to, left, m);
        settle(&wb, cx);
        assert!(wb.read_with(cx, |t, _| t.in_hand()));
        if esc {
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_mouse_up(to, MouseButton::Left, m);
        settle(&wb, cx);
        assert_eq!(y(&wb, cx), -200., "esc: {esc}");
    }
    assert_eq!(shown(&wb, cx).0.len(), 2, "the drop made it a window");
}

/// A click on a tab shows its window in the same place, without an undo step.
#[gpui::test]
fn a_click_on_a_tab_shows_its_window_and_moves_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_stacked(cx);
    let (before, ..) = shown(&wb, cx);
    assert_eq!((before[0].id, before[0].tabs.len()), (2, 2));
    click_on(cx, "views-tab-1");
    let (after, _, lit) = shown(&wb, cx);
    assert_eq!((after[0].id, after[0].frame), (1, before[0].frame));
    assert!(lit && after[0].sel, "and it has the colour");
    assert!(has_card(&wb, cx, 1) && !has_card(&wb, cx, 2));
    let undo = wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        (m.undo.next(m.surface().unwrap(), true)).map(|e| e.label.clone())
    });
    assert_eq!(undo, None);
}

/// The x closes the window with its cards in one step; one `u` brings all of it back as it was.
#[gpui::test]
fn the_x_closes_a_window_with_its_cards_and_one_u_brings_all_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    draw(cx);
    sent(&wb, cx);
    let before = layout(&wb, cx);
    click_on(cx, "views-win-close");
    let calls = sent(&wb, cx);
    let states = |calls: &[Call]| -> Vec<(i64, ViewState)> {
        (calls.iter())
            .filter_map(|c| match c {
                Call::ViewUpdate {
                    view_id,
                    state: Some(s),
                    ..
                } => Some((*view_id, *s)),
                _ => None,
            })
            .collect()
    };
    let closed = [(1, ViewState::Closed), (2, ViewState::Closed)];
    assert_eq!(states(&calls), closed);
    assert_eq!(shown(&wb, cx).0, [], "gone before the daemon answers");
    let said = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(said, "Views closed with its 2 cards (u undoes)");
    cx.simulate_keystrokes("escape u");
    cx.run_until_parked();
    let back = [(1, ViewState::Open), (2, ViewState::Open)];
    assert_eq!(states(&sent(&wb, cx)), back);
    assert_eq!(layout(&wb, cx), before, "every width as it was");
    assert!(has_card(&wb, cx, 1) && has_card(&wb, cx, 2));
    cx.simulate_keystrokes("ctrl-r");
    cx.run_until_parked();
    assert_eq!(states(&sent(&wb, cx)), closed);
    assert_eq!(shown(&wb, cx).0, []);
}

/// `u` on "add a Views window" closes the window with the cards it got since; `ctrl-r` brings
/// both back.
#[gpui::test]
fn undoing_a_new_window_closes_the_cards_it_got_since(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    draw(cx);
    wb.update(cx, |t, cx| t.add_views_window(cx));
    draw(cx);
    let item = tool_item(&wb, cx, 1);
    view_answer(&wb, cx, a_view(2, item));
    assert_eq!(
        layout(&wb, cx).windows[1].cards,
        [2],
        "the window used last"
    );
    sent(&wb, cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let calls = l.model.undo();
        l.send_all(calls);
        l.dirty = true;
    });
    assert!(has_card(&wb, cx, 1) && !has_card(&wb, cx, 2));
    assert_eq!(shown(&wb, cx).0[0].tabs, []);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let calls = l.model.redo();
        l.send_all(calls);
        l.dirty = true;
    });
    let (wins, ..) = shown(&wb, cx);
    assert_eq!(
        (wins[0].tabs.len(), &wins[0].cards[..]),
        (2, &[view_win(2)][..])
    );
}

/// A press on a window's tab makes it the window a new card goes to.
#[gpui::test]
fn a_press_on_a_tab_makes_it_the_window_used_last(cx: &mut TestAppContext) {
    let (wb, cx) = open_stacked(cx);
    click_on(cx, "views-tab-1");
    let item = tool_item(&wb, cx, 1);
    view_answer(&wb, cx, a_view(3, item));
    assert_eq!(layout(&wb, cx).windows[0].cards, [1, 3]);
}

/// A window of a stack closes by its tab's x: the other one takes the place.
#[gpui::test]
fn a_tabs_x_closes_its_window_alone(cx: &mut TestAppContext) {
    let (wb, cx) = open_stacked(cx);
    let (before, ..) = shown(&wb, cx);
    click_on(cx, "views-tab-x-2");
    let (after, ..) = shown(&wb, cx);
    assert_eq!((after[0].id, after[0].frame), (1, before[0].frame));
    assert_eq!(after[0].tabs, [], "it stands alone");
    assert!(has_card(&wb, cx, 1) && !has_card(&wb, cx, 2));
}

/// The dash makes a symbol that names the window and counts its cards; a click brings it back in
/// its place, with the colour.
#[gpui::test]
fn a_symbol_stands_for_a_minimised_window_and_brings_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let (before, ..) = shown(&wb, cx);
    click_on(cx, "views-win-min");
    let (wins, symbols, lit) = shown(&wb, cx);
    assert_eq!((wins.len(), lit), (0, false));
    let named: Vec<_> = (symbols.iter())
        .map(|s| (s.name.as_str(), s.cards))
        .collect();
    assert_eq!(named, [("Views", 2)]);
    assert!(symbols[0].own, "its cards were opened from the chat");
    assert!(
        cx.debug_bounds("symbol-tip: Views \u{b7} 2 cards")
            .is_some()
    );
    let id = crate::canvas::views_window::window_id(1, symbols[0].id);
    let symbol: &'static str = Box::leak(format!("views-symbol-{id}").into_boxed_str());
    // Its name fades in under the pointer and out again, 120 ms each (`.vsym .tip`).
    let mut now = clerse_theme::motion::now_ms();
    let mut after = |cx: &mut VisualTestContext, ms: f64| {
        now += ms;
        clerse_theme::motion::hold_clock(now);
        draw(cx);
    };
    let at = cx.debug_bounds(symbol).unwrap().center();
    after(cx, 0.);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    after(cx, 0.);
    after(cx, 60.);
    assert!(cx.debug_bounds("symbol-tip-at-0.8").is_some(), "half way");
    assert!(cx.debug_bounds("symbol-tip-at-1.0").is_none());
    after(cx, 60.);
    assert!(cx.debug_bounds("symbol-tip-at-1.0").is_some());
    click_on(cx, symbol);
    let (after, symbols, lit) = shown(&wb, cx);
    assert_eq!(
        (after[0].frame, symbols.len(), lit),
        (before[0].frame, 0, true)
    );
}

/// A View asked for again shows where it is: its tab comes to the front, its minimised window
/// comes back.
#[gpui::test]
fn a_card_that_cannot_be_seen_is_brought_to_sight(cx: &mut TestAppContext) {
    let (wb, cx) = open_stacked(cx);
    assert!(!has_card(&wb, cx, 1));
    wb.update(cx, |t, cx| t.open_view(1, cx));
    assert!(has_card(&wb, cx, 1), "its tab is in front");
    click_on(cx, "views-win-min");
    assert!(!has_card(&wb, cx, 1));
    wb.update(cx, |t, cx| t.open_tool(2, 0, cx));
    assert!(has_card(&wb, cx, 1), "its window is back");
}

/// A later edit of a file whose View cannot be seen: the daemon hands back that View, showing the
/// edit, and its window comes back.
#[gpui::test]
fn a_later_edit_brings_the_files_view_to_sight(cx: &mut TestAppContext) {
    let (wb, cx) = open_stacked(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let edit = |id: &str, at| clerse_protocol::ToolCall {
            id: id.into(),
            name: "Edit".into(),
            kind: clerse_protocol::ToolKind::Edit,
            input: json!({"file_path": "/w/a.rs", "old_string": "a", "new_string": "b"}),
            result: Some("ok".into()),
            text_offset: Some(at),
            ..Default::default()
        };
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        n.content.text = "First. Then.".into();
        n.content.tools = vec![edit("first", 6), edit("later", 12)];
    });
    let item = tool_item(&wb, cx, 0);
    view_answer(&wb, cx, a_view(1, item));
    for hide in [None, Some("views-win-min")] {
        if let Some(dash) = hide {
            click_on(cx, dash);
        }
        assert!(!has_card(&wb, cx, 1), "out of sight: {hide:?}");
        sent(&wb, cx);
        let t = if hide.is_some() { 0 } else { 1 };
        wb.update(cx, |w, cx| w.open_tool(2, t, cx));
        let calls = sent(&wb, cx);
        let [create @ Call::ViewCreate { item, .. }] = &calls[..] else {
            panic!("{calls:?}")
        };
        let view = a_view(1, item.clone());
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.on_response(create, Ok(json!(view)));
            l.dirty = true;
        });
        assert!(has_card(&wb, cx, 1), "in sight: {hide:?}");
    }
}

/// A closed card opened from the Views list brings its minimised window back with it.
#[gpui::test]
fn a_closed_card_of_a_minimised_window_opens_to_sight(cx: &mut TestAppContext) {
    let (wb, cx) = open_stacked(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let v = l.model.views.iter().find(|v| v.id == 2).unwrap().clone();
        let closed = clerse_protocol::View {
            state: ViewState::Closed,
            ..v
        };
        l.model
            .apply(clerse_protocol::Event::ViewUpdated { view: closed });
        let mut s = l.sections[0].layout.clone();
        s.windows[1].minimised = true;
        let calls = l.model.arrange(&[], &[s], None);
        l.send_all(calls);
        l.dirty = true;
    });
    assert!(!has_card(&wb, cx, 2));
    wb.update(cx, |t, cx| t.open_view(2, cx));
    assert!(
        !layout(&wb, cx)
            .windows
            .iter()
            .any(|w| w.id == 2 && w.minimised)
    );
}

/// A press on a card gives its Views window the colour and takes it from the chat, whose cards are
/// not marked meanwhile; a press on the chat turns both round.
#[gpui::test]
fn a_card_lights_its_window_and_the_chat_lights_its_cards(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    let look = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, cx| {
            let own = (t.scene.windows.iter()).filter(|w| w.own).count();
            (t.scene.views_lit, own, t.windows[&1].read(cx).muted)
        })
    };
    assert_eq!(look(cx), (false, 2, false));
    let press = |cx: &mut VisualTestContext, id| {
        wb.update_in(cx, |t, w, cx| {
            t.win_event(crate::chat::window::WinEvent::Select(id), w, cx)
        });
    };
    press(cx, view_win(1));
    assert_eq!(look(cx), (true, 0, true));
    press(cx, 1);
    assert_eq!(look(cx), (false, 2, false));
}

/// Minimising a card is a press on it, so its window takes the colour; so does the window of one
/// that the list brings back.
#[gpui::test]
fn a_card_minimised_or_brought_back_lights_its_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    assert!(!shown(&wb, cx).2);
    let minus = format!("win-min-frame-{}", view_win(1));
    click_on(cx, Box::leak(minus.into_boxed_str()));
    let mut v = a_view(1, tool_item(&wb, cx, 0));
    v.state = ViewState::Minimised;
    view_answer(&wb, cx, v);
    assert!(!has_card(&wb, cx, 1) && shown(&wb, cx).2);
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    assert!(!shown(&wb, cx).2, "the chat has it again");
    wb.update(cx, |t, cx| t.open_view(1, cx));
    let item = tool_item(&wb, cx, 0);
    view_answer(&wb, cx, a_view(1, item));
    assert!(has_card(&wb, cx, 1) && shown(&wb, cx).2);
}

/// [`open_with_views`] with View 1 made in branch 31 of the chat (31 asks, 32 answers), its reply
/// selected.
pub(super) fn open_with_branch_card(
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_with_views(cx);
    let branch = |id, parent, role| {
        wb.read_with(cx, |t, _| {
            let mut n = t.live_ref().unwrap().model.nodes[0].clone();
            (n.id, n.parent_id, n.role) = (id, Some(parent), role);
            n
        })
    };
    let nodes = [
        branch(30, 2, Role::User),
        branch(31, 2, Role::User),
        branch(32, 31, Role::Assistant),
    ];
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for node in nodes {
            l.model.apply(Event::NodeCreated { node });
        }
        l.model.views[0].node_id = Some(32);
        l.model.select(Some(32));
        l.dirty = true;
    });
    (wb, cx)
}

/// The branch that View 1's card names, and whether the card is lit.
fn owner_of_card(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> Option<(Option<String>, bool)> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == view_win(1));
        w.map(|w| (w.meta.clone(), w.own))
    })
}

/// The name of branch 31.
fn branch_name(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 31).unwrap();
        w.branch.clone().unwrap()
    })
}

fn delete_branch(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::NodeDeleted { node_id: 31 });
        l.dirty = true;
    });
}

/// A card opened from a branch says so, and still does once the branch is deleted.
#[gpui::test]
fn a_card_names_its_branch_after_the_branch_went(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_branch_card(cx);
    let name = branch_name(&wb, cx);
    assert_eq!(owner_of_card(&wb, cx), Some((Some(name.clone()), true)));
    delete_branch(&wb, cx);
    let gone = format!("{name} (deleted)");
    assert_eq!(owner_of_card(&wb, cx), Some((Some(gone), false)));
}

/// A branch folded onto its message keeps its cards: they name it and are not lit as the chat's
/// own, and still name it when it is deleted from there.
#[gpui::test]
fn a_folded_branch_keeps_its_cards(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_branch_card(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let ask = l.model.nodes.iter_mut().find(|n| n.id == 31).unwrap();
        ask.content.text = "Try the parser".into();
        l.dirty = true;
    });
    let name = branch_name(&wb, cx);
    assert_eq!(name, "try-the-parser");
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let head = l.model.nodes.iter_mut().find(|n| n.id == 31).unwrap();
        head.content.docked = true;
        l.model.select(Some(2));
        // A restart remembers no owner.
        l.ui.view_owners.clear();
        l.dirty = true;
    });
    assert_eq!(owner_of_card(&wb, cx), Some((Some(name.clone()), false)));
    delete_branch(&wb, cx);
    let gone = format!("{name} (deleted)");
    assert_eq!(owner_of_card(&wb, cx), Some((Some(gone), false)));
}

/// The branch of a card is deleted in a chat whose section was never stored: it is stored then,
/// so the card is still there after a restart, when only the section knows whose it is.
#[gpui::test]
fn a_card_outlives_its_branch_and_a_restart(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_branch_card(cx);
    let stored = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, _| {
            let layout = t.live_ref().unwrap().model.layout.clone().unwrap();
            layout.sections.iter().any(|s| s.root == 1)
        })
    };
    assert!(!stored(cx), "the only chat, never arranged");
    delete_branch(&wb, cx);
    assert!(stored(cx));
    let set = |c: &Call| matches!(c, Call::CanvasSet { .. });
    assert!(sent(&wb, cx).iter().any(set), "and the daemon has it");
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.view_owners.clear();
        l.ui.laid.clear();
        l.dirty = true;
    });
    let owner = Some("Branch (deleted)".to_string());
    assert_eq!(owner_of_card(&wb, cx), Some((owner, false)));
}

/// The label of the next undo step, and the status line.
fn said(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Option<String>, String) {
    wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        let next = m.undo.next(m.surface().unwrap(), true);
        (next.map(|e| e.label.clone()), m.status.clone())
    })
}

/// `tabRow`: a hidden tab dragged past the shown one takes its place in the row. The box shows
/// that place, no window moves, the same tab shows, and `u` puts the row back.
#[gpui::test]
fn a_tab_dragged_along_its_row_takes_another_place(cx: &mut TestAppContext) {
    use super::sections::settle;
    let (wb, cx) = open_stacked(cx);
    let before = shown(&wb, cx).0;
    let at = |cx: &mut VisualTestContext, tab| {
        draw(cx);
        cx.debug_bounds(tab).expect("drawn")
    };
    let (one, two) = (at(cx, "views-tab-1"), at(cx, "views-tab-2"));
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    let to = two.center() + point(px(4.), px(0.));
    cx.simulate_mouse_move(one.center(), None, m);
    cx.simulate_mouse_down(one.center(), MouseButton::Left, m);
    cx.simulate_mouse_move(to, left, m);
    settle(&wb, cx);
    let mark = at(cx, "landing-box");
    assert!((mark.size.width - one.size.width).abs() < px(1.5));
    assert!(mark.left() > one.right(), "{mark:?} after {one:?}");
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    settle(&wb, cx);
    let (label, status) = said(&wb, cx);
    assert_eq!(label.as_deref(), Some("move a tab"));
    assert_eq!(status, "Views moved in the row (u undoes)");
    let order = |s: &SectionLayout| (s.stacks[0].tabs.clone(), s.stacks[0].shown);
    assert_eq!(order(&layout(&wb, cx)), (vec![2, 1], 2));
    let after = shown(&wb, cx).0;
    assert_eq!((after[0].id, after[0].frame), (2, before[0].frame));
    let saves = sent(&wb, cx);
    let saves = saves.iter().filter(|c| matches!(c, Call::CanvasSet { .. }));
    assert_eq!(saves.count(), 1);
    cx.simulate_keystrokes("escape u");
    assert_eq!(order(&layout(&wb, cx)), (vec![1, 2], 2));
}

/// `cardPlace`: a card dropped on a minimised window's symbol shrinks into it. The window stays
/// minimised with one card more, and `u` brings the card back.
#[gpui::test]
fn a_card_dropped_on_a_symbol_goes_into_its_window(cx: &mut TestAppContext) {
    use super::sections::{screen, settle};
    let (wb, cx) = open_stacked(cx);
    click_on(cx, "views-tab-1");
    click_on(cx, "views-win-min");
    let (views, symbols, _) = shown(&wb, cx);
    assert_eq!((views.len(), views[0].id), (1, 2));
    assert_eq!((symbols[0].id, symbols[0].cards), (1, 1));
    // All of the section on screen, its symbols too.
    let f = wb.update(cx, |t, _| {
        let f = t.scene.sections[0].rect;
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.4;
        t.camera.pan = point(100. - f.x * 0.4, 150. - f.y * 0.4);
        f
    });
    draw(cx);
    sent(&wb, cx);
    let r = crate::canvas::views_window::symbol_rect(f, 0, 1);
    let to = screen(&wb, cx, (r.x + r.w / 2., r.y + r.h / 2.));
    let grab = super::windows::head_of(cx, view_win(2)).center();
    let m = Modifiers::default();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    settle(&wb, cx);
    wb.update(cx, |t, _| t.play_held());
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.run_until_parked();
    assert!(!has_card(&wb, cx, 2), "it left the canvas");
    assert!(cx.debug_bounds("in-hand").is_some(), "and is on its way");
    settle(&wb, cx);
    assert!(wb.read_with(cx, |t, _| t.carrying.is_none()));
    let (label, status) = said(&wb, cx);
    assert_eq!(label.unwrap(), "put View ls into Views");
    assert_eq!(
        status,
        "View ls is in Views, which stays minimised (u undoes)"
    );
    let (views, symbols, _) = shown(&wb, cx);
    assert!(views.is_empty(), "its own window went with its last card");
    assert_eq!((symbols[0].id, symbols[0].cards), (1, 2));
    cx.simulate_keystrokes("escape u");
    let (views, symbols, _) = shown(&wb, cx);
    assert_eq!((views[0].id, symbols[0].cards), (2, 1));
    assert!(has_card(&wb, cx, 2));
}

/// `stPeek`: a card held over a hidden tab opens it after 450 ms and can land in its window. Sent
/// home, the stack shows what it showed and nothing was stored.
#[gpui::test]
fn a_card_held_over_a_hidden_tab_opens_it(cx: &mut TestAppContext) {
    use super::sections::{screen, settle};
    let (wb, cx) = open_stacked(cx);
    let top = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| shown(wb, cx).0[0].id;
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    for drop in [false, true] {
        draw(cx);
        let tab = cx.debug_bounds("views-tab-1").expect("the tab").center();
        let grab = super::windows::head_of(cx, view_win(2)).center();
        cx.simulate_mouse_move(grab, None, m);
        cx.simulate_mouse_down(grab, MouseButton::Left, m);
        cx.simulate_mouse_move(tab, left, m);
        cx.run_until_parked();
        assert_eq!(top(&wb, cx), 2, "not at once");
        settle(&wb, cx);
        assert_eq!(top(&wb, cx), 1, "it opened");
        assert!(wb.read_with(cx, |t, _| t.in_hand()), "the card is held on");
        assert!(sent(&wb, cx).is_empty(), "nothing is stored");
        let r = rect_of(&wb, cx, view_win(1));
        let to = screen(&wb, cx, (r.x + r.w / 2., r.y + r.h - 4.));
        if drop {
            cx.simulate_mouse_move(to, left, m);
            settle(&wb, cx);
            cx.simulate_mouse_up(to, MouseButton::Left, m);
        } else {
            cx.simulate_keystrokes("escape");
            cx.simulate_mouse_up(tab, MouseButton::Left, m);
        }
        settle(&wb, cx);
        assert!(wb.read_with(cx, |t, _| t.carrying.is_none()));
        assert_eq!(top(&wb, cx), if drop { 1 } else { 2 });
        assert!(has_card(&wb, cx, 2));
        assert_eq!(sent(&wb, cx).is_empty(), !drop);
    }
    assert!(has_card(&wb, cx, 1), "both are in window 1");
    assert_eq!(said(&wb, cx).0.as_deref(), Some("move View ls"));
    cx.simulate_keystrokes("escape u");
    let s = layout(&wb, cx);
    assert_eq!((s.stacks[0].shown, &s.windows[1].cards[..]), (2, &[2][..]));
}

/// The page's wheel while a Views window is held by its tab over the chat: a tab out of a row is a
/// miniature, so the chat under it scrolls; a window with no other tab is over the chat itself, so
/// nothing does. The canvas stands still both times.
#[gpui::test]
fn the_wheel_while_a_tab_is_held_scrolls_the_chat_under_it(cx: &mut TestAppContext) {
    use super::sections::{screen, settle};
    let (wb, cx) = open_stacked(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let reply = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        reply.content.text = "a line\n\n".repeat(300);
        l.dirty = true;
    });
    draw(cx);
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    let state = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            let y = f32::from(t.windows[&1].read(cx).scroll.offset().y);
            (y, t.camera.pan)
        })
    };
    let wheel = |cx: &mut VisualTestContext, at| {
        cx.simulate_event(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(60.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        cx.run_until_parked();
    };
    for (tab, scrolls) in [("views-tab-2", true), ("views-tab-1", false)] {
        draw(cx);
        let tab = cx.debug_bounds(tab).expect("the tab").center();
        let chat = rect_of(&wb, cx, 1);
        let over = screen(&wb, cx, (chat.x + 200., chat.y + chat.h / 2.));
        // Over the bare canvas it pans, but not with something in the hand.
        let bare = point(px(1590.), px(500.));
        let pan = state(&wb, cx).1;
        wheel(cx, bare);
        assert!((state(&wb, cx).1.y - pan.y - 60.).abs() < 1.);
        wb.update(cx, |t, _| t.camera.pan = pan);
        draw(cx);
        cx.simulate_mouse_move(tab, None, m);
        cx.simulate_mouse_down(tab, MouseButton::Left, m);
        cx.simulate_mouse_move(bare, left, m);
        settle(&wb, cx);
        wheel(cx, bare);
        assert_eq!(state(&wb, cx).1, pan);
        cx.simulate_mouse_move(over, left, m);
        settle(&wb, cx);
        assert!(wb.read_with(cx, |t, _| t.in_hand()));
        let before = state(&wb, cx);
        wheel(cx, over);
        let after = state(&wb, cx);
        assert_eq!(after.0 != before.0, scrolls, "{before:?} {after:?}");
        assert_eq!(after.1, before.1, "the canvas stands still");
        cx.simulate_keystrokes("escape");
        cx.simulate_mouse_up(over, MouseButton::Left, m);
        settle(&wb, cx);
        // The second time window 1 has no other tab beside it.
        if scrolls {
            click_on(cx, "views-tab-2");
            click_on(cx, "views-win-min");
        }
    }
}

struct Flying(crate::canvas::views_window::ViewsWin);
impl Render for Flying {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::views::window::ghost(&self.0, (400., 320.))
    }
}

/// On its way into or out of its symbol a Views window looks as it does at rest: the selected one
/// has the colour (page: the window itself flies).
#[gpui::test]
fn a_flying_window_keeps_its_colour(cx: &mut TestAppContext) {
    let mut drawn = |sel| {
        let win = crate::canvas::views_window::ViewsWin {
            chat: 1,
            id: 1,
            frame: crate::canvas::scene::Rect {
                x: 0.,
                y: 0.,
                w: 400.,
                h: 300.,
            },
            name: "Views".into(),
            cards: vec![],
            tabs: vec![],
            sel,
        };
        let (_, cx) = cx.add_window_view(|_, _| Flying(win));
        draw(cx);
        let brick = clerse_theme::tokens::color(clerse_theme::tokens::BRICK);
        let brick = format!("{brick:?}");
        (cx.scene().iter()).filter(|l| l.contains(&brick)).count()
    };
    assert!(drawn(true) > drawn(false));
}
