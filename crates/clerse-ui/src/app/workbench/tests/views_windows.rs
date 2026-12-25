use super::*;
use crate::canvas::views_window::{Symbol, ViewsWin};
use crate::viewer::view_win;
use clerse_protocol::{SectionLayout, ViewState};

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

#[gpui::test]
fn undoing_a_new_window_closes_the_cards_it_got_since(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    draw(cx);
    wb.update(cx, super::super::Workbench::add_views_window);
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

#[gpui::test]
fn a_press_on_a_tab_makes_it_the_window_used_last(cx: &mut TestAppContext) {
    let (wb, cx) = open_stacked(cx);
    click_on(cx, "views-tab-1");
    let item = tool_item(&wb, cx, 1);
    view_answer(&wb, cx, a_view(3, item));
    assert_eq!(layout(&wb, cx).windows[0].cards, [1, 3]);
}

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

#[gpui::test]
fn a_window_whose_last_card_is_minimised_leaves_its_symbol(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let status = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
    };
    for id in [1, 2] {
        assert_eq!(shown(&wb, cx).1.len(), 0);
        assert!(!status(cx).contains("round symbol"));
        wb.update(cx, |t, cx| t.minimise(view_win(id), cx));
        let mut v = a_view(id, tool_item(&wb, cx, id as usize - 1));
        v.state = ViewState::Minimised;
        view_answer(&wb, cx, v);
    }
    let (wins, symbols, _) = shown(&wb, cx);
    assert_eq!((wins.len(), symbols.len(), symbols[0].cards), (0, 1, 2));
    let said = status(cx);
    assert!(
        said.starts_with("Views minimised with its 2 cards"),
        "{said}"
    );
    sent(&wb, cx);
    let id = crate::canvas::views_window::window_id(1, symbols[0].id);
    click_on(cx, Box::leak(format!("views-symbol-{id}").into_boxed_str()));
    let opens = |state| {
        let to =
            move |c: &Call| matches!(c, Call::ViewUpdate { state: Some(s), .. } if *s == state);
        move |calls: Vec<Call>| calls.iter().filter(|c| to(c)).count()
    };
    assert_eq!(opens(ViewState::Open)(sent(&wb, cx)), 2);
    let (wins, symbols, lit) = shown(&wb, cx);
    assert_eq!((wins.len(), symbols.len(), lit), (1, 0, true));
    assert!(has_card(&wb, cx, 1) && has_card(&wb, cx, 2));
    cx.simulate_keystrokes("u");
    assert_eq!(
        opens(ViewState::Minimised)(sent(&wb, cx)),
        2,
        "one step takes both back"
    );
}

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
            t.win_event(crate::chat::window::WinEvent::Select(id), w, cx);
        });
    };
    press(cx, view_win(1));
    assert_eq!(look(cx), (true, 0, true));
    press(cx, 1);
    assert_eq!(look(cx), (false, 2, false));
}

#[gpui::test]
fn a_tab_behind_has_the_fill_of_its_cards_while_their_chat_is_selected(cx: &mut TestAppContext) {
    use super::tab_row::is_filled;
    use clerse_theme::tokens::{BRICK, STACK_TAB_FILL, VIEW_CARD_OWN_TAB, VIEW_TAB};
    let (wb, cx) = open_stacked(cx);
    let press = |cx: &mut VisualTestContext, id| {
        wb.update_in(cx, |t, w, cx| {
            t.win_event(crate::chat::window::WinEvent::Select(id), w, cx);
        });
        for _ in 0..3 {
            draw(cx);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(300));
        }
        draw(cx);
    };
    press(cx, 1);
    is_filled(cx, "views-tab-1", VIEW_CARD_OWN_TAB);
    is_filled(cx, "views-tab-2", VIEW_TAB);
    press(cx, view_win(2));
    is_filled(cx, "views-tab-1", STACK_TAB_FILL);
    is_filled(cx, "views-tab-2", BRICK);
}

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

#[gpui::test]
fn a_card_names_its_branch_after_the_branch_went(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_branch_card(cx);
    let name = branch_name(&wb, cx);
    assert_eq!(owner_of_card(&wb, cx), Some((Some(name.clone()), true)));
    delete_branch(&wb, cx);
    let gone = format!("{name} (deleted)");
    assert_eq!(owner_of_card(&wb, cx), Some((Some(gone), false)));
}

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
        l.ui.view_owners.clear();
        l.dirty = true;
    });
    assert_eq!(owner_of_card(&wb, cx), Some((Some(name.clone()), false)));
    delete_branch(&wb, cx);
    let gone = format!("{name} (deleted)");
    assert_eq!(owner_of_card(&wb, cx), Some((Some(gone), false)));
}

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

fn said(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Option<String>, String) {
    wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        let next = m.undo.next(m.surface().unwrap(), true);
        (next.map(|e| e.label.clone()), m.status.clone())
    })
}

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

#[gpui::test]
fn a_card_dropped_on_a_symbol_goes_into_its_window(cx: &mut TestAppContext) {
    use super::sections::{screen, settle};
    let (wb, cx) = open_stacked(cx);
    click_on(cx, "views-tab-1");
    click_on(cx, "views-win-min");
    let (views, symbols, _) = shown(&wb, cx);
    assert_eq!((views.len(), views[0].id), (1, 2));
    assert_eq!((symbols[0].id, symbols[0].cards), (1, 1));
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
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(60.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
        cx.run_until_parked();
    };
    for (tab, scrolls) in [("views-tab-2", true), ("views-win-label", false)] {
        draw(cx);
        let tab = cx.debug_bounds(tab).expect("the tab").center();
        let chat = rect_of(&wb, cx, 1);
        let over = screen(&wb, cx, (chat.x + 200., chat.y + chat.h / 2.));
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

#[gpui::test]
fn a_chat_chosen_in_the_list_is_seen_from_its_left_edge(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    draw(cx);
    let canvas = crate::canvas::scene::Rect {
        x: 0.,
        y: 0.,
        w: 1100.,
        h: 900.,
    };
    let (pan, zoom, win) = wb.update(cx, |t, cx| {
        t.click_window(1, None, cx);
        t.camera.zoom = 0.9;
        t.glide = None;
        let section = t.scene.sections[0].rect;
        assert!(section.w * 0.9 > canvas.w, "{section:?}");
        t.section_fit = Some((section, true));
        t.fit_section(canvas, cx);
        let win = t.scene.windows.iter().find(|w| w.id == 1).unwrap().rect;
        let to = t.target_camera();
        (to.pan, to.zoom, win)
    });
    let left = pan.x + win.x * zoom;
    assert!(left >= 0. && left < canvas.w / 2., "{left}");
}

thread_local! {
    static FRAME_MARKS: std::cell::RefCell<Vec<gpui::Mark>> = const { std::cell::RefCell::new(vec![]) };
}

fn mark_of(name: &str) -> Option<gpui::Mark> {
    FRAME_MARKS.with_borrow(|marks| marks.iter().rev().find(|m| m.name == name).cloned())
}

fn step_ms(wb: &Entity<Workbench>, cx: &mut VisualTestContext, now: &mut f64, dt: f64) {
    *now += dt;
    clerse_theme::motion::hold_clock(*now);
    wb.update(cx, |t, cx| {
        t.frozen_ms = Some(*now);
        cx.notify();
    });
    draw(cx);
}

fn same_bounds(a: gpui::Bounds<Pixels>, b: gpui::Bounds<Pixels>, tol: f32) -> bool {
    (f32::from(a.origin.x) - f32::from(b.origin.x)).abs() < tol
        && (f32::from(a.origin.y) - f32::from(b.origin.y)).abs() < tol
        && (f32::from(a.size.width) - f32::from(b.size.width)).abs() < tol
        && (f32::from(a.size.height) - f32::from(b.size.height)).abs() < tol
}

fn open_free_drag(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext, f64) {
    gpui::on_marks(|marks, _| FRAME_MARKS.set(marks.to_vec()));
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let mut now = 1000.;
    clerse_theme::motion::hold_clock(now);
    wb.update(cx, |t, _| {
        t.frozen_ms = Some(now);
        let l = t.live_mut().unwrap();
        let mut s = l.sections[0].layout.clone();
        s.w = 820.;
        s.h = 460.;
        let calls = l.model.arrange(&[], &[s], None);
        l.send_all(calls);
        l.dirty = true;
    });
    draw(cx);
    let f = wb.read_with(cx, |t, _| {
        t.scene
            .sections
            .iter()
            .find(|s| s.tiled.is_some())
            .unwrap()
            .rect
    });
    wb.update(cx, |t, cx| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.5;
        t.camera.pan = point(100. - f.x * 0.5, 60. - f.y * 0.5);
        for w in t.windows.values() {
            w.update(cx, |w, _| w.stand());
        }
    });
    step_ms(&wb, cx, &mut now, 16.);
    sent(&wb, cx);
    (wb, cx, now)
}

#[gpui::test]
fn a_card_over_free_space_keeps_its_size_and_has_no_box(cx: &mut TestAppContext) {
    use super::sections::screen;
    use super::windows::{answer_updates, head_of};
    let (wb, cx, mut now) = open_free_drag(cx);
    let card = view_win(2);
    let sel = format!("win-{card}");
    let f = wb.read_with(cx, |t, _| t.scene.sections[0].rect);
    let tile_world = rect_of(&wb, cx, card);
    assert!(tile_world.w < 420. || tile_world.h < 300., "{tile_world:?}");
    let open = screen(&wb, cx, (f.x + 120., f.y + f.h + 120.));
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));

    let grab = head_of(cx, card).center();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(8.), px(0.)), left, m);
    wb.update(cx, |t, _| t.play_held());
    cx.simulate_mouse_move(open, left, m);
    for _ in 0..24 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    assert!(mark_of("landing-box").is_none(), "no box over free space");
    let before = mark_of(&sel).expect("card drawn");
    assert!(
        (before.opacity - 1.).abs() < 1e-3,
        "full opacity in hand: {before:?}"
    );
    assert!(
        f32::from(before.bounds.size.width) >= 420. * 0.5 - 1.
            && f32::from(before.bounds.size.height) >= 300. * 0.5 - 1.,
        "final size in hand: {before:?}"
    );
    cx.simulate_mouse_up(open, MouseButton::Left, m);
    let calls = sent(&wb, cx);
    assert!(!calls.is_empty());
    let mut answered = false;
    for i in 0..45 {
        step_ms(&wb, cx, &mut now, 16.);
        if i == 2 && !answered {
            answer_updates(&wb, cx, &calls);
            answered = true;
            step_ms(&wb, cx, &mut now, 0.);
        }
        let at = mark_of(&sel).expect("card stays drawn");
        assert!(
            same_bounds(before.bounds, at.bounds, 0.6),
            "tiled pull frame {i}: {:?} vs {:?}",
            before.bounds,
            at.bounds
        );
        assert!(
            (at.opacity - 1.).abs() < 1e-3,
            "tiled pull frame {i}: opacity {}",
            at.opacity
        );
        assert!(
            mark_of("landing-box").is_none(),
            "tiled pull frame {i}: no landing-box"
        );
        assert!(
            wb.read_with(cx, |t, _| t.box_fade.is_none()),
            "tiled pull frame {i}: no box fade"
        );
    }

    let wide = f32::from(mark_of(&sel).unwrap().bounds.size.width);
    let open2 = open + point(px(80.), px(30.));
    let grab = head_of(cx, card).center();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(8.), px(0.)), left, m);
    wb.update(cx, |t, _| t.play_held());
    cx.simulate_mouse_move(open2, left, m);
    for i in 0..24 {
        step_ms(&wb, cx, &mut now, 16.);
        assert!(
            mark_of("landing-box").is_none(),
            "loose drag frame {i}: no box at old place or free space"
        );
        assert!(
            wb.read_with(cx, |t, _| t.box_fade.is_none()),
            "loose drag frame {i}: no box fade"
        );
    }
    let before2 = mark_of(&sel).expect("loose card drawn");
    assert!(
        (before2.opacity - 1.).abs() < 1e-3,
        "loose opacity: {before2:?}"
    );
    cx.simulate_mouse_up(open2, MouseButton::Left, m);
    let calls = sent(&wb, cx);
    assert!(!calls.is_empty());
    let mut answered = false;
    for i in 0..45 {
        step_ms(&wb, cx, &mut now, 16.);
        if i == 2 && !answered {
            answer_updates(&wb, cx, &calls);
            answered = true;
            step_ms(&wb, cx, &mut now, 0.);
        }
        let at = mark_of(&sel).expect("loose card stays drawn");
        assert!(
            same_bounds(before2.bounds, at.bounds, 0.6),
            "loose move frame {i}: {:?} vs {:?}",
            before2.bounds,
            at.bounds
        );
        assert!(
            (at.opacity - 1.).abs() < 1e-3,
            "loose move frame {i}: opacity {}",
            at.opacity
        );
        assert!(
            mark_of("landing-box").is_none(),
            "loose move frame {i}: no landing-box"
        );
        assert!(
            wb.read_with(cx, |t, _| t.box_fade.is_none()),
            "loose move frame {i}: no box fade"
        );
    }

    let c1 = rect_of(&wb, cx, view_win(1));
    let dock = screen(&wb, cx, (c1.x + c1.w / 2., c1.y + c1.h * 0.85));
    let grab = head_of(cx, card).center();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(8.), px(0.)), left, m);
    wb.update(cx, |t, _| t.play_held());
    cx.simulate_mouse_move(dock, left, m);
    for _ in 0..24 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    assert!(
        mark_of("landing-box").is_some(),
        "docking place shows the box"
    );
    let small = f32::from(mark_of(&sel).unwrap().bounds.size.width);
    assert!(small < wide * 0.6, "small over dock: {small} vs {wide}");
    cx.simulate_mouse_move(open, left, m);
    for _ in 0..24 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    assert!(mark_of("landing-box").is_none(), "moved away: box is gone");
    let back_w = f32::from(mark_of(&sel).unwrap().bounds.size.width);
    assert!(
        (back_w - wide).abs() < 1.,
        "moved away: full width again {back_w} vs {wide}"
    );
    cx.simulate_mouse_move(dock, left, m);
    for _ in 0..24 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    cx.simulate_mouse_up(dock, MouseButton::Left, m);
    let calls = sent(&wb, cx);
    answer_updates(&wb, cx, &calls);
    let mut saw_dock_fade = false;
    for _ in 0..35 {
        step_ms(&wb, cx, &mut now, 16.);
        if wb.read_with(cx, |t, _| t.carrying.is_none() && t.box_fade.is_some()) {
            assert!(mark_of("landing-box").is_some());
            saw_dock_fade = true;
        }
    }
    assert!(saw_dock_fade, "docking fades the box out after landing");
    assert!(mark_of("landing-box").is_none());
    assert!(wb.read_with(cx, |t, _| {
        t.carrying.is_none()
            && t.box_fade.is_none()
            && t.scene
                .windows
                .iter()
                .any(|w| w.id == card && w.section.is_some())
    }));

    let t0 = mark_of(&sel).expect("tiled again").bounds;
    let grab = head_of(cx, card).center();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(8.), px(0.)), left, m);
    wb.update(cx, |t, _| t.play_held());
    cx.simulate_mouse_move(open, left, m);
    for _ in 0..24 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    let grown = mark_of(&sel).unwrap().bounds;
    assert!(
        f32::from(grown.size.width) > f32::from(t0.size.width) + 5.
            || f32::from(grown.size.height) > f32::from(t0.size.height) + 5.,
        "grew over free space: {t0:?} -> {grown:?}"
    );
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(open, MouseButton::Left, m);
    for i in 0..30 {
        step_ms(&wb, cx, &mut now, 16.);
        let at = mark_of(&sel).expect("esc card drawn");
        assert!(
            (at.opacity - 1.).abs() < 1e-3,
            "esc frame {i}: opacity {}",
            at.opacity
        );
        assert!(
            mark_of("landing-box").is_none(),
            "esc frame {i}: no landing-box blink"
        );
        assert!(
            wb.read_with(cx, |t, _| t.box_fade.is_none()),
            "esc frame {i}: no box fade"
        );
    }
    assert!(wb.read_with(cx, |t, _| t.carrying.is_none()));
    let t1 = mark_of(&sel).expect("back in tile").bounds;
    assert!(
        same_bounds(t0, t1, 0.6),
        "Esc back to old size: {t0:?} vs {t1:?}"
    );
    assert!(wb.read_with(cx, |t, _| {
        t.scene
            .windows
            .iter()
            .any(|w| w.id == card && w.section.is_some())
    }));
}

#[gpui::test]
fn a_scrolled_card_keeps_its_first_line_when_moved_over_free_space(cx: &mut TestAppContext) {
    use super::sections::screen;
    use super::windows::{answer_updates, head_of};
    let (wb, cx, mut now) = open_free_drag(cx);
    let text = (0..200)
        .map(|i| format!("line {i:03}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let item = clerse_protocol::ViewItem {
        kind: clerse_protocol::ViewKind::Note,
        text: Some(text),
        ..tool_item(&wb, cx, 1)
    };
    view_answer(&wb, cx, a_view(2, item));
    step_ms(&wb, cx, &mut now, 16.);
    let card = view_win(2);
    let scroll = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&card].read(cx).scroll.clone())
    };
    let scroll_y =
        |wb: &Entity<Workbench>, cx: &mut VisualTestContext| f32::from(scroll(wb, cx).offset().y);
    let max_y = f32::from(scroll(&wb, cx).max_offset().y);
    assert!(max_y > 200., "card is scrollable: {max_y}");
    let mid = -(max_y / 2.).round();
    scroll(&wb, cx).set_offset(point(px(0.), px(mid)));
    step_ms(&wb, cx, &mut now, 16.);
    let before = scroll_y(&wb, cx);
    assert!((before - mid).abs() < 1., "{before} vs {mid}");

    let f = wb.read_with(cx, |t, _| t.scene.sections[0].rect);
    let open = screen(&wb, cx, (f.x + 120., f.y + f.h + 120.));
    let c1 = rect_of(&wb, cx, view_win(1));
    let dock = screen(&wb, cx, (c1.x + c1.w / 2., c1.y + c1.h * 0.85));
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    sent(&wb, cx);

    let grab = head_of(cx, card).center();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(8.), px(0.)), left, m);
    wb.update(cx, |t, _| t.play_held());
    cx.simulate_mouse_move(open, left, m);
    for _ in 0..24 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    assert!(
        (scroll_y(&wb, cx) - before).abs() < 0.6,
        "held over free space: {} vs {before}",
        scroll_y(&wb, cx)
    );
    cx.simulate_mouse_up(open, MouseButton::Left, m);
    let calls = sent(&wb, cx);
    answer_updates(&wb, cx, &calls);
    for _ in 0..30 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    assert!(
        (scroll_y(&wb, cx) - before).abs() < 0.6,
        "after pulling out: {} vs {before}",
        scroll_y(&wb, cx)
    );

    let grab = head_of(cx, card).center();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(8.), px(0.)), left, m);
    wb.update(cx, |t, _| t.play_held());
    cx.simulate_mouse_move(dock, left, m);
    for _ in 0..24 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    cx.simulate_mouse_move(open + point(px(60.), px(20.)), left, m);
    for _ in 0..24 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    cx.simulate_mouse_up(open + point(px(60.), px(20.)), MouseButton::Left, m);
    let calls = sent(&wb, cx);
    answer_updates(&wb, cx, &calls);
    for _ in 0..30 {
        step_ms(&wb, cx, &mut now, 16.);
    }
    assert!(
        (scroll_y(&wb, cx) - before).abs() < 0.6,
        "after dock-and-away move: {} vs {before}",
        scroll_y(&wb, cx)
    );
}
