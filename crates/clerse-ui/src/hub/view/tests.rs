use super::*;
use gpui::{Modifiers, TestAppContext, px, size};

#[gpui::test]
fn the_side_card_and_the_sidebar_give_way_as_the_window_narrows(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("menu-1").unwrap();
    let (_, cx) = cx.add_window_view(|w, cx| MenuView::new(scene, w, cx));
    for (w, h, side, sidebar_w) in [
        (2240., 1300., true, fit::SIDEBAR_W),
        (1600., 1000., true, fit::SIDEBAR_W),
        (1280., 800., true, fit::SIDEBAR_W),
        (1000., 640., false, fit::SIDEBAR_W),
        (fit::MIN_W, fit::MIN_H, false, fit::SIDEBAR_ICONS_W),
    ] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.run_until_parked();
        // (gpui keeps a selector's last bounds after it stops drawing: check the main card.)
        let m = fit::menu(w, Some(352.));
        assert_eq!(m.side, side, "{w}");
        let main = cx.debug_bounds("menu-main-card").expect("main card");
        assert_eq!(main.size.width, px(m.main_w), "{w}");
        if side {
            let b = cx.debug_bounds("menu-side-card").expect("side card");
            assert_eq!(b.origin.x + b.size.width, px(w - 16.), "{w}");
        }
        let b = cx.debug_bounds("menu-sidebar").expect("sidebar");
        assert_eq!(b.size.width, px(sidebar_w), "{w}");
    }
}

#[gpui::test]
fn new_and_the_workspaces_plus_both_ask_for_a_new_workspace(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("menu-1").unwrap();
    let (view, cx) = cx.add_window_view(|w, cx| MenuView::new(scene, w, cx));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let got = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let sink = got.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, c: &Click, _| {
            sink.borrow_mut().push(c.clone())
        })
        .detach()
    });
    for sel in ["menu-new", "menu-ws-add"] {
        let at = cx.debug_bounds(sel).expect(sel).center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }
    assert_eq!(*got.borrow(), [Click::New, Click::New]);
}

#[gpui::test]
fn the_search_bar_centres_over_the_main_card_in_both_sidebar_states(cx: &mut TestAppContext) {
    for fixture in ["menu-1", "menu-1-collapsed"] {
        let scene = menu_fixtures::load(fixture).unwrap();
        let (_, cx) = cx.add_window_view(|w, cx| MenuView::new(scene, w, cx));
        for (w, h) in [
            (2240., 1300.),
            (1600., 1000.),
            (1280., 800.),
            (fit::MIN_W, fit::MIN_H),
        ] {
            cx.simulate_resize(size(px(w), px(h)));
            cx.run_until_parked();
            let m = fit::menu_with(w, Some(352.), fixture.ends_with("collapsed"), true);
            let bar = cx.debug_bounds("menu-search").expect("search bar");
            assert!(bar.size.width <= px(560.), "{fixture} {w}");
            if m.side {
                let main = cx.debug_bounds("menu-main-card").expect("main card");
                let (a, b) = (bar.center().x, main.center().x);
                assert!((a - b).abs() < px(0.5), "{fixture} {w}: {a:?} vs {b:?}");
                assert_eq!(bar.size.width, px(560.), "{fixture} {w}");
            }
        }
    }
}

use crate::state::{Model, View};
use clerse_protocol::{Call, Project};
use serde_json::json;

/// A connected model with two workspaces, the menu open.
fn open_menu(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut gpui::VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = Model::new("/w");
    m.on_connected();
    let ps: Vec<Project> = [(1, "alpha"), (2, "beta")]
        .iter()
        .map(|&(id, name)| Project {
            id,
            path: format!("/{name}"),
            name: name.into(),
            created_at: id,
            ..Default::default()
        })
        .collect();
    m.on_response(
        &Call::ProjectList {
            include_trashed: true,
        },
        Ok(json!(ps)),
    );
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    wb.update(cx, |t, _| t.live_mut().unwrap().outbox.clear());
    (wb, cx)
}

fn center(cx: &mut gpui::VisualTestContext, sel: &'static str) -> gpui::Point<gpui::Pixels> {
    cx.debug_bounds(sel).expect(sel).center()
}

#[gpui::test]
fn the_rail_wordmark_opens_the_hub_like_the_logo(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_keystrokes("tab");
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas);
    let at = center(cx, "rail-wordmark");
    cx.simulate_click(at, Modifiers::default());
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Menu);
}

#[gpui::test]
fn rail_search_opens_the_palette_over_the_canvas_and_esc_or_a_click_beside_returns(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_resize(size(px(1600.), px(1000.)));
    let hub_drawn = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            crate::hub::live::scene(&l.model.menu_live(0), &l.model.menu)
                .screen
                .is_some()
        })
    };
    for close in ["escape", "click"] {
        cx.simulate_keystrokes("tab");
        assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas);
        let at = center(cx, "rail-Search");
        cx.simulate_click(at, Modifiers::default());
        let layer = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.layer);
        assert_eq!(layer, crate::hub::live::Layer::Palette);
        assert!(!hub_drawn(&wb, cx), "no Hub screen behind the palette");
        if close == "escape" {
            cx.simulate_keystrokes("escape");
        } else {
            cx.run_until_parked();
            cx.simulate_click(gpui::point(px(800.), px(900.)), Modifiers::default());
        }
        assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas, "{close}");
        cx.simulate_keystrokes("tab");
    }
    // The Hub's own ctrl-k keeps the Hub behind the palette.
    cx.simulate_keystrokes("ctrl-k");
    assert!(hub_drawn(&wb, cx));
}

#[gpui::test]
fn dd_trashes_the_cursor_workspace_and_u_ctrl_r_undo_and_redo_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    let sent = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox))
    };
    let state = |s| Call::ProjectUpdate {
        project_id: 2,
        starred: None,
        collection: None,
        state: Some(s),
    };
    // Rows newest first: beta (2) has the cursor.
    cx.simulate_keystrokes("d d");
    assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Trashed)]);
    cx.simulate_keystrokes("u");
    assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Active)]);
    let toast = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.toast.clone());
    assert_eq!(toast.as_deref(), Some("undid trash beta"));
    cx.simulate_keystrokes("ctrl-r");
    assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Trashed)]);
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Menu);
}

#[gpui::test]
fn a_click_moves_the_cursor_then_opens_and_a_ui_control_sends_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    let ws = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.ws)
    };
    // Rows: newest first, so row 1 is alpha (project 1).
    let at = center(cx, "ws-row-1");
    cx.simulate_click(at, Modifiers::default());
    assert_eq!(ws(&wb, cx), Some(1), "first click: the cursor");
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Menu);
    // A filter chip opens its dropdown; nothing goes to the daemon.
    let chip = center(cx, "filter-chip-0");
    cx.simulate_click(chip, Modifiers::default());
    let (open, sent) = wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        (
            l.model.menu.ui.open.is_some(),
            std::mem::take(&mut l.outbox),
        )
    });
    assert!(open);
    assert!(sent.is_empty(), "{sent:?}");
    // Click outside closes it; a second click on the cursor row opens the workspace.
    cx.simulate_keystrokes("escape");
    let at = center(cx, "ws-row-1");
    cx.simulate_click(at, Modifiers::default());
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas);
}

#[gpui::test]
fn b_and_the_chevron_collapse_the_sidebar_and_the_choice_is_saved(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    let file = std::env::temp_dir().join(format!("clerse-ui-prefs-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.load_prefs(file.clone())
    });
    let width = |cx: &mut gpui::VisualTestContext| {
        cx.debug_bounds("menu-sidebar").expect("sidebar").size.width
    };
    let saved = || crate::app::prefs::UiPrefs::load(&file).sidebar_collapsed;
    assert_eq!(width(cx), px(fit::SIDEBAR_W));
    cx.simulate_keystrokes("b");
    assert_eq!(width(cx), px(fit::SIDEBAR_ICONS_W));
    assert!(saved());
    // The chevron sits past the icon column and expands it again. (The brand block slides
    // with the sidebar: let it land first, animations run on the real clock.)
    std::thread::sleep(std::time::Duration::from_millis(400));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let at = center(cx, "menu-sidebar-toggle");
    cx.simulate_click(at, Modifiers::default());
    assert_eq!(width(cx), px(fit::SIDEBAR_W));
    assert!(!saved());
    let _ = std::fs::remove_file(&file);
}

#[gpui::test]
fn i_and_the_chevrons_collapse_the_side_card_to_a_strip_and_the_choice_is_saved(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_menu(cx);
    let file = std::env::temp_dir().join(format!("clerse-ui-details-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.load_prefs(file.clone())
    });
    let saved = || crate::app::prefs::UiPrefs::load(&file).details_collapsed;
    // Let a slide finish: the card's width is at its end only once the clock has run.
    let settle = |cx: &mut gpui::VisualTestContext| {
        // (gpui animations run on the real clock, not the executor's.)
        std::thread::sleep(std::time::Duration::from_millis(400));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    };
    let width = |cx: &mut gpui::VisualTestContext| {
        cx.debug_bounds("menu-side-card").expect("card").size.width
    };
    // Home has a side card once a workspace is under the cursor (alpha, from the model).
    assert_eq!(width(cx), px(352.));
    assert!(
        cx.debug_bounds("menu-details-toggle").is_some(),
        "hide button"
    );
    cx.simulate_keystrokes("i");
    settle(cx);
    assert_eq!(width(cx), px(fit::STRIP_W));
    assert!(saved());
    // The strip's button opens it again.
    let at = center(cx, "menu-details-toggle");
    cx.simulate_click(at, Modifiers::default());
    settle(cx);
    assert_eq!(width(cx), px(352.));
    assert!(!saved());
    // The card's own chevron closes it; typing `i` into the filter is text, not the toggle.
    let at = center(cx, "menu-details-toggle");
    cx.simulate_click(at, Modifiers::default());
    settle(cx);
    assert_eq!(width(cx), px(fit::STRIP_W));
    cx.simulate_keystrokes("i");
    settle(cx);
    cx.simulate_keystrokes("/ i");
    settle(cx);
    assert_eq!(
        width(cx),
        px(352.),
        "the first i opened it; the typed one did not close it"
    );
    let _ = std::fs::remove_file(&file);
}

#[gpui::test]
fn the_palette_drops_from_the_top_bar_over_a_live_screen(cx: &mut TestAppContext) {
    let (_, cx) = open_menu(cx);
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.simulate_keystrokes("ctrl-k");
    // (gpui animations run on the real clock: let the 200 ms reveal finish.)
    std::thread::sleep(std::time::Duration::from_millis(300));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let want = fit::palette_drop(1000., &fit::menu(1600., Some(352.)));
    let b = cx.debug_bounds("menu-palette-drop").expect("palette");
    assert_eq!(
        (b.origin.x, b.origin.y, b.size.width, b.size.height),
        (px(want.x), px(want.y), px(want.w), px(want.h))
    );
}

#[gpui::test]
fn hovering_a_collapsed_row_opens_its_bulge_and_leaving_closes_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_keystrokes("b");
    // Let the slide end first: its wrapper leaving the tree resets the bulge's hover state,
    // which made this test flaky.
    std::thread::sleep(std::time::Duration::from_millis(450));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    assert!(cx.debug_bounds("menu-bulge").is_none());
    // Row 1 is the first workspace.
    let row = cx.debug_bounds("menu-icon-row-1").expect("row").center();
    cx.simulate_mouse_move(row, None, Modifiers::default());
    let b = cx.debug_bounds("menu-bulge").expect("bulge open");
    // Its body starts at the sidebar's right edge (after the 12 px lead) and is 52 px tall
    // plus the two fillets.
    assert_eq!(b.origin.x + px(BULGE_LEAD), px(fit::SIDEBAR_ICONS_W));
    assert_eq!(b.size.height, px(BULGE_H + 2. * BULGE_FILLET));
    // The pointer can walk from the icon onto the bulge without it closing.
    let onto = gpui::point(px(fit::SIDEBAR_ICONS_W + 20.), row.y);
    cx.simulate_mouse_move(onto, None, Modifiers::default());
    cx.run_until_parked();
    // (`debug_bounds` keeps the last drawn box, so it cannot show the bulge is still there:
    // ask the view whose row is open.)
    let hot = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            t.menu_view.as_ref().unwrap().read(cx).side_hot()
        })
    };
    assert_eq!(hot(&wb, cx), Some(1));
    // Out over the main card: closed.
    let away = gpui::point(px(700.), px(500.));
    cx.simulate_mouse_move(away, None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(hot(&wb, cx), None);
}

#[gpui::test]
fn a_finished_slide_does_not_replay_and_a_stale_hot_row_is_dropped(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_keystrokes("b");
    std::thread::sleep(std::time::Duration::from_millis(450));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // Any later redraw (reopen, a resize that un-draws the animated element) draws the settled
    // layout at once, not from 240 again.
    cx.simulate_resize(size(px(1600.), px(900.)));
    cx.simulate_keystrokes("tab tab");
    cx.run_until_parked();
    let card = cx.debug_bounds("menu-main-card").expect("card");
    assert_eq!(card.origin.x, px(fit::SIDEBAR_ICONS_W), "reopened");
    cx.simulate_resize(size(px(900.), px(900.)));
    cx.run_until_parked();
    cx.simulate_resize(size(px(1600.), px(900.)));
    cx.run_until_parked();
    let card = cx.debug_bounds("menu-main-card").expect("card");
    assert_eq!(
        card.origin.x,
        px(fit::SIDEBAR_ICONS_W),
        "resized across 960"
    );
    // A hot row left over from before the menu closed is dropped, wherever the pointer is.
    let row = cx.debug_bounds("menu-icon-row-1").expect("row").center();
    cx.simulate_mouse_move(row, None, Modifiers::default());
    let view = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
    assert_eq!(view.read_with(cx, |v, _| v.side_hot()), Some(1));
    cx.simulate_keystrokes("tab");
    cx.simulate_mouse_move(gpui::point(px(200.), px(300.)), None, Modifiers::default());
    cx.simulate_keystrokes("tab");
    assert_eq!(view.read_with(cx, |v, _| v.side_hot()), None);
}

#[gpui::test]
fn the_details_card_does_not_slide_from_a_card_that_was_never_drawn(cx: &mut TestAppContext) {
    let (_, cx) = open_menu(cx);
    cx.simulate_resize(size(px(1000.), px(800.)));
    cx.run_until_parked();
    // 1000 px with the full sidebar: the card does not fit, the strip does.
    cx.simulate_keystrokes("i");
    let w = cx.debug_bounds("menu-side-card").expect("card").size.width;
    assert!(w <= px(352.), "{w:?}");
    assert!(
        cx.debug_bounds("menu-main-card").expect("main").size.width >= px(560.),
        "the main card is never squeezed below its minimum"
    );
}

#[gpui::test]
fn a_click_on_the_bulge_does_not_also_click_the_table_row_under_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_keystrokes("b");
    // Let the collapse slide end first (its wrapper leaves the tree when it does, which
    // would swallow a click that straddles it).
    std::thread::sleep(std::time::Duration::from_millis(450));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // Every Click the menu emits, to check the bulge's click is the only one.
    let got = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let sink = got.clone();
    let menu = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
    cx.update(|_, cx| {
        cx.subscribe(&menu, move |_, c: &Click, _| {
            sink.borrow_mut().push(c.clone())
        })
        .detach()
    });
    let mut seen = vec![];
    // Rewritten: the sidebar has four nav rows (Home, Starred, Archive, Trash), so the
    // first two workspaces are rows 4 and 5. Rewritten again: a workspace row now opens its
    // canvas on one click, so the Hub is reopened before the second row, and the check is
    // on the emitted clicks rather than the cursor the click used to leave behind.
    for row in [4, 5] {
        // Back to Home (the table), then hover sidebar row `row` and click its bulge.
        if wb.read_with(cx, |t, _| t.view()) != View::Menu {
            cx.simulate_keystrokes("tab");
        }
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.menu.screen = crate::hub::live::MenuScreen::Home;
        });
        cx.run_until_parked();
        let at = cx
            .debug_bounds(["menu-icon-row-4", "menu-icon-row-5"][row - 4])
            .expect("row")
            .center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.run_until_parked();
        let b = cx.debug_bounds("menu-bulge").expect("bulge open");
        // Over the bulge's body, to the right of the label's start: inside the main card,
        // where the workspace table's rows are.
        // (Row 5's bulge body overlaps the first table row from its middle down.)
        let on = gpui::point(b.origin.x + px(BULGE_LEAD + 30.), b.center().y + px(15.));
        got.borrow_mut().clear();
        cx.simulate_click(on, Modifiers::default());
        cx.run_until_parked();
        // Only the sidebar row's click: had it fallen through to the table row beneath, a
        // `Click::Row` would follow it.
        assert_eq!(*got.borrow(), [Click::Nav(row)], "row {row}");
        let (view, project) =
            wb.read_with(cx, |t, _| (t.view(), t.live_ref().unwrap().model.project));
        assert_eq!(view, View::Canvas, "row {row} opens its workspace");
        seen.push(project);
    }
    assert_ne!(seen[0], seen[1], "{seen:?}");
}
