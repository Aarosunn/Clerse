use super::*;
use crate::hub::live::KeyBtn;
use gpui::{Modifiers, TestAppContext, px, size};

#[gpui::test]
fn the_sidebar_gives_way_as_the_window_narrows(cx: &mut TestAppContext) {
    // Rewritten (H6): the inbox's side card (misc-6) went with the inbox; the main card takes
    // the width beside the sidebar, which shrinks to its icons at the smallest window.
    let scene = menu_fixtures::load("hub-list").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    for (w, h, sidebar_w) in [
        (2240., 1300., fit::SIDEBAR_W),
        (1600., 1000., fit::SIDEBAR_W),
        (1280., 800., fit::SIDEBAR_W),
        (1000., 640., fit::SIDEBAR_W),
        (fit::MIN_W, fit::MIN_H, fit::SIDEBAR_ICONS_W),
    ] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.run_until_parked();
        let m = fit::menu(w);
        let main = cx.debug_bounds("menu-main-card").expect("main card");
        assert_eq!(main.size.width, px(m.main_w), "{w}");
        assert_eq!(main.origin.x + main.size.width, px(w - 16.), "{w}");
        let b = cx.debug_bounds("menu-sidebar").expect("sidebar");
        assert_eq!(b.size.width, px(sidebar_w), "{w}");
    }
}

/// A reason longer than a line wraps, in the empty list and above a full one, and its button is
/// in the window; one line would be cut off at both ends.
#[gpui::test]
fn a_long_reason_wraps(cx: &mut TestAppContext) {
    let height = |cx: &mut TestAppContext, fixture, sel, why: &str| {
        let mut scene = menu_fixtures::load(fixture).unwrap();
        let h = &mut scene.screen.as_mut().unwrap().main;
        h.empty.as_mut().or(h.notice.as_mut()).unwrap().sub = Some(why.into());
        let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
        cx.simulate_resize(size(px(1000.), px(640.)));
        cx.run_until_parked();
        let card = cx.debug_bounds("menu-main-card").unwrap();
        let button = cx.debug_bounds("hub-restart").unwrap();
        assert!(card.contains(&button.origin) && card.contains(&button.bottom_right()));
        cx.debug_bounds(sel).unwrap().size.height
    };
    for (fixture, sel) in [
        ("hub-list-no-daemon", "ws-empty"),
        ("hub-list-no-daemon-rows", "hub-notice"),
    ] {
        let short = height(cx, fixture, sel, "short");
        let long = height(cx, fixture, sel, &"a long reason ".repeat(25));
        assert!(long > short + px(20.), "{fixture}: {short:?} {long:?}");
    }
}

/// The keyboard's focus on New: its ring ends 4 px outside the button (`.cm-new.kfoc`).
#[gpui::test]
fn new_has_a_ring_while_the_keyboard_is_on_it(cx: &mut TestAppContext) {
    let mut scene = menu_fixtures::load("hub-sidebar").unwrap();
    scene.screen.as_mut().unwrap().shell.sidebar.focus = Some(SideItem::New);
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let button = cx.debug_bounds("menu-new").unwrap();
    assert_eq!(cx.debug_bounds("focus-ring"), Some(button.dilate(px(4.))));
}

/// A long collection name ends before its count, which keeps its place at the row's end.
#[gpui::test]
fn a_long_collection_name_leaves_its_count_in_the_row(cx: &mut TestAppContext) {
    let mut scene = menu_fixtures::load("hub-sidebar").unwrap();
    let side = &mut scene.screen.as_mut().unwrap().shell.sidebar;
    side.collections.truncate(1);
    side.collections[0].label = "Everything about the move to the new office".into();
    side.collections[0].count = Some(12);
    // Only the collection has a count, so the selectors name its parts.
    side.nav.clear();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let row = cx.debug_bounds("menu-collection-0").unwrap();
    let count = cx.debug_bounds("side-row-count").unwrap();
    assert!(count.right() <= row.right() - px(11.), "{count:?} {row:?}");
    assert!(count.size.width > px(10.), "both digits: {count:?}");
}

/// Rewritten (H2b): the header's "+" went (menu.js has none); "New" asks for a new workspace,
/// "New collection" for the name field, each sidebar row for its own `Click`.
#[gpui::test]
fn each_sidebar_control_sends_its_own_click(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-sidebar").unwrap();
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let got = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let sink = got.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, c: &Click, _| {
            // A press also tells the list it has the keys when it lands on the card.
            if *c != Click::List {
                sink.borrow_mut().push(c.clone())
            }
        })
        .detach()
    });
    for sel in [
        "menu-new",
        "menu-nav-1",
        "menu-collection-2",
        "menu-add-collection",
        "menu-waiting",
        "menu-canvas",
        "menu-daemon",
        "menu-logo",
        "menu-status-keys",
    ] {
        let at = cx.debug_bounds(sel).expect(sel).center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }
    assert_eq!(
        *got.borrow(),
        [
            Click::New,
            Click::Nav(1),
            Click::Collection(2),
            Click::AddCollection,
            Click::Waiting,
            Click::Canvas,
            Click::Daemon,
            Click::Canvas,
            Click::Key(KeyBtn::Keys),
        ]
    );
}

/// H8a: the empty list's "New canvas" asks for the same folder picker as the sidebar's New.
#[gpui::test]
fn the_empty_lists_new_canvas_button_is_new(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-list-empty").unwrap();
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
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
    let at = cx.debug_bounds("hub-new-canvas").expect("drawn").center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert!(got.borrow().contains(&Click::New), "{:?}", got.borrow());
}

/// The sidebar's measures, at 1600 x 1000: rows 38 tall (their pill 36), New 118 x 44 (icons
/// 48 x 48), the sidebar 240 or 64, the daemon card its full width. Icons stand where the canvas
/// rail's buttons do (menu.css `.ic`): New 58 down, the rows 9 and the daemon card 8.5 lower.
#[gpui::test]
fn the_sidebar_has_the_previews_measures(cx: &mut TestAppContext) {
    // Rows: Recent, Archive, the last collection, New collection, Waiting, Canvas.
    const LABELS: [&str; 6] = [
        "menu-nav-0",
        "menu-nav-1",
        "menu-collection-5",
        "menu-add-collection",
        "menu-waiting",
        "menu-canvas",
    ];
    const ICONS: [&str; 6] = [
        "menu-icon-nav-0",
        "menu-icon-nav-1",
        "menu-icon-collection-5",
        "menu-icon-add-collection",
        "menu-icon-waiting",
        "menu-icon-canvas",
    ];
    // The daemon card: labels the sidebar's full width; icons inside its 12 px padding (menu.css
    // `.ic .cm-daemon` margin 0), 14 + 2 + 13 + 14 tall with its rule, 20 off the foot (drawn
    // 8.5 lower). The search bar: centred between the sidebar and the 67 px controls, 8 px clear
    // of each (`.cm-sw`).
    for (fixture, w, new, recent_y, rows, (daemon_x, daemon_w), daemon_foot, search_x, lift) in [
        (
            "hub-sidebar",
            fit::SIDEBAR_W,
            (118., 44.),
            64. + 5. + 44. + 14.,
            LABELS,
            (0., fit::SIDEBAR_W),
            0.,
            606.5,
            0.,
        ),
        (
            "hub-sidebar-icons",
            fit::SIDEBAR_ICONS_W,
            (48., 48.),
            64. + 5. + 58. + 48. + 14. + 9.,
            ICONS,
            (12., 40.),
            11.5,
            518.5,
            0.5,
        ),
    ] {
        let scene = menu_fixtures::load(fixture).unwrap();
        let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        let mut b = |sel: &'static str| cx.debug_bounds(sel).expect(sel);
        assert_eq!(b("menu-sidebar").size.width, px(w), "{fixture}");
        let got = b("menu-new").size;
        assert_eq!((got.width, got.height), (px(new.0), px(new.1)), "{fixture}");
        let daemon = b("menu-daemon");
        assert_eq!(
            (daemon.origin.x, daemon.size.width),
            (px(daemon_x), px(daemon_w)),
            "{fixture}"
        );
        assert_eq!(
            daemon.origin.y + daemon.size.height,
            px(1000. - daemon_foot),
            "{fixture}"
        );
        if fixture == "hub-sidebar-icons" {
            assert_eq!(daemon.size.height, px(44.));
        }
        assert_eq!(b("menu-search").origin.x, px(search_x), "{fixture}");
        for row in rows {
            assert_eq!(b(row).size.height, px(38.), "{row}");
        }
        // Recent starts under New, Archive right under it.
        let (recent, archive) = (b(rows[0]), b(rows[1]));
        assert_eq!(recent.origin.y, px(recent_y), "{fixture}");
        assert_eq!(archive.origin.y, recent.origin.y + px(38.), "{fixture}");
        // The pinned rows sit on the daemon card.
        assert_eq!(
            b(rows[5]).origin.y + px(38.),
            daemon.origin.y + px(lift),
            "{fixture}"
        );
    }
}

/// A wheel over `at`, `by` px down the content.
fn wheel(cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>, by: f32) {
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-by))),
        ..Default::default()
    });
    cx.run_until_parked();
}

/// The frame the list asked for after it moved itself (the test window draws none on its own).
fn next_frame(cx: &mut gpui::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// A settings page taller than the sheet scrolls to its end; the footer stays put.
#[gpui::test]
fn a_wheel_moves_a_cost_page_taller_than_the_sheet(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-cost").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(700.)));
    cx.run_until_parked();
    let b = |cx: &mut gpui::VisualTestContext, sel| cx.debug_bounds(sel).expect(sel);
    let keys = b(cx, "settings-keys");
    let table = b(cx, "settings-cost-table");
    assert!(
        table.bottom() > keys.top(),
        "the page is taller than the sheet"
    );
    let at = b(cx, "settings-cost-total").center();
    wheel(cx, at, 2000.);
    let table_after = b(cx, "settings-cost-table");
    assert!(table_after.top() < table.top(), "the page moved");
    assert!(table_after.bottom() <= keys.top(), "its end is reachable");
    assert_eq!(b(cx, "settings-keys"), keys);
}

/// A list taller than the card scrolls: the wheel moves it, and a cursor that walks past the edge
/// brings its row into view.
#[gpui::test]
fn a_long_canvas_list_scrolls_and_follows_the_cursor(cx: &mut TestAppContext) {
    let (_, cx) = open_menu_with(cx, 16);
    cx.simulate_resize(size(px(1200.), px(420.)));
    cx.run_until_parked();
    let b = |cx: &mut gpui::VisualTestContext, sel| cx.debug_bounds(sel).expect(sel);
    let view = b(cx, "menu-main-scroll");
    let first = b(cx, "ws-row-0");
    wheel(cx, view.center(), 300.);
    assert_eq!(b(cx, "ws-row-0").top(), first.top() - px(300.));
    for _ in 0..15 {
        cx.simulate_keystrokes("j");
    }
    next_frame(cx);
    let last = b(cx, "ws-row-15");
    assert!(
        last.bottom() <= view.bottom() && last.top() >= view.top(),
        "{last:?}"
    );
    for _ in 0..15 {
        cx.simulate_keystrokes("k");
    }
    next_frame(cx);
    let top = b(cx, "ws-row-0");
    assert!(
        top.top() >= view.top() && top.bottom() <= view.bottom(),
        "{top:?}"
    );
}

use crate::app::workbench::Workbench;
use crate::state::{Model, View};
use clerse_protocol::{Call, Project};
use gpui::Entity;
use serde_json::json;

/// A connected model with two workspaces, the menu open.
fn open_menu(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut gpui::VisualTestContext) {
    open_menu_with(cx, 2)
}

/// [`open_menu`] with `n` workspaces.
fn open_menu_with(
    cx: &mut TestAppContext,
    n: i64,
) -> (Entity<Workbench>, &mut gpui::VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = Model::new("/w");
    m.on_connected();
    let ps: Vec<Project> = (1..=n)
        .map(|id| {
            let name = match id {
                1 => "alpha".to_string(),
                2 => "beta".to_string(),
                _ => format!("w{id}"),
            };
            Project {
                id,
                path: format!("/{name}"),
                name,
                created_at: id,
                ..Default::default()
            }
        })
        .collect();
    m.on_response(&Call::ProjectList {}, Ok(json!(ps)));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    wb.update(cx, |t, _| t.live_mut().unwrap().outbox.clear());
    (wb, cx)
}

fn center(cx: &mut gpui::VisualTestContext, sel: &'static str) -> gpui::Point<gpui::Pixels> {
    cx.debug_bounds(sel).expect(sel).center()
}

fn click_on(cx: &mut gpui::VisualTestContext, sel: &'static str) {
    let at = center(cx, sel);
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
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
fn dd_archives_the_cursor_workspace_and_u_ctrl_r_undo_and_redo_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    let sent = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox))
    };
    // Rewritten (H4a): `d d` archives the marked canvases, else the cursor's, in one
    // `project.update_many`, labelled with the count.
    let state = |s| Call::ProjectUpdateMany {
        updates: vec![clerse_protocol::ProjectPatch {
            project_id: 2,
            collection_id: None,
            state: Some(s),
        }],
    };
    // Rows newest first: beta (2) has the cursor.
    cx.simulate_keystrokes("d d");
    assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Archived)]);
    cx.simulate_keystrokes("u");
    assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Active)]);
    let toast = wb.read_with(cx, |t, _| {
        t.live_ref()
            .unwrap()
            .model
            .menu
            .toast_text()
            .map(str::to_string)
    });
    assert_eq!(toast.as_deref(), Some("Undid: archive 1 canvas"));
    // The toast floats over the Hub (menu.css `.cm-toast`): centred, 62 px up from its foot.
    cx.run_until_parked();
    let at = cx.debug_bounds("menu-toast").expect("toast drawn");
    let win = cx.update(|w, _| w.viewport_size());
    assert!((at.center().x - win.width / 2.).abs() < px(1.), "{at:?}");
    assert_eq!(at.origin.y + at.size.height, win.height - px(TOAST_BOTTOM));
    cx.simulate_keystrokes("ctrl-r");
    assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Archived)]);
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Menu);
}

/// H4a wiring: the space bar reaches the list as its mark key, and the status line draws the
/// counts after the position (menu.js `status`), "1 marked" then "1 cut".
#[gpui::test]
fn space_marks_and_x_cuts_and_the_status_line_draws_the_counts(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    let drawn = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        let at = cx.debug_bounds("menu-status-extra").expect("extras drawn");
        at.size.width > px(0.)
    };
    assert!(!drawn(cx), "nothing marked, nothing drawn");
    cx.simulate_keystrokes("space");
    assert_eq!(status(&wb, cx).extra, "1 marked");
    assert!(drawn(cx));
    cx.simulate_keystrokes("x");
    assert_eq!(status(&wb, cx).extra, "1 cut");
    assert!(drawn(cx));
    assert!(sent(&wb, cx).is_empty(), "nothing moves before p");
}

/// Press on the element `from`, pull it to the element `to` in steps (the pointer is `at` the
/// last one), and release there unless `held`.
fn drag(cx: &mut gpui::VisualTestContext, from: &'static str, to: &'static str, release: bool) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let (a, b) = (center(cx, from), center(cx, to));
    let left = Some(gpui::MouseButton::Left);
    cx.simulate_mouse_move(a, None, Modifiers::default());
    cx.simulate_mouse_down(a, gpui::MouseButton::Left, Modifiers::default());
    for k in 1..=4 {
        let at = a + (b - a) * (k as f32 / 4.);
        cx.simulate_mouse_move(at, left, Modifiers::default());
    }
    if release {
        cx.simulate_mouse_up(b, gpui::MouseButton::Left, Modifiers::default());
    }
    cx.run_until_parked();
}

/// H4b wiring: a row pulled onto a sidebar collection and released sends the one move (the
/// pointer's whole path is the view's: the rows' drag, the collection's drop); released on
/// Recent, which is no drop target, it sends nothing.
#[gpui::test]
fn a_row_dragged_onto_a_collection_sends_one_move_and_onto_recent_none(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    let cursor = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        wb.read_with(cx, |t, _| (t.view(), t.live_ref().unwrap().model.menu.ws))
    };
    let before = cursor(&wb, cx);
    drag(cx, "ws-row-0", "menu-nav-0", true);
    assert!(sent(&wb, cx).is_empty());
    drag(cx, "ws-row-0", "menu-collection-1", true);
    // A drag never opens the canvas nor moves the cursor.
    assert_eq!(cursor(&wb, cx), before);
    assert_eq!(before.0, View::Menu);
    // Rows newest first: beta (2) is row 0. Work is collection 2.
    assert_eq!(
        sent(&wb, cx),
        [Call::ProjectUpdateMany {
            updates: vec![clerse_protocol::ProjectPatch {
                project_id: 2,
                collection_id: Some(2),
                state: None,
            }],
        }]
    );
    assert_eq!(
        wb.read_with(cx, |t, _| t
            .live_ref()
            .unwrap()
            .model
            .menu
            .toast_text()
            .map(str::to_string)),
        Some("Moved 1 canvas to Work".into())
    );
}

/// The collection under a dragged row lights up, and only a collection does; the light goes
/// when the drag ends, however it ends. A press that stays under the drag threshold is still
/// the row's click.
#[gpui::test]
fn a_dragged_row_lights_the_collection_under_it_until_the_drag_ends(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    let view = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
    let lit = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        let at = cx.update(|_, cx| cx.has_active_drag());
        (at, view.read_with(cx, |v, _| v.dropping()))
    };
    drag(cx, "ws-row-0", "menu-collection-1", false);
    assert_eq!(lit(cx), (true, Some(SideItem::Collection(1))));
    let held = |cx: &mut gpui::VisualTestContext, sel: &'static str| {
        let at = center(cx, sel);
        cx.simulate_mouse_move(at, Some(gpui::MouseButton::Left), Modifiers::default());
        at
    };
    held(cx, "menu-nav-0");
    assert_eq!(lit(cx), (true, None), "Recent is no target");
    held(cx, "menu-collection-0");
    assert_eq!(lit(cx), (true, Some(SideItem::Collection(0))));
    let at = held(cx, "ws-row-1");
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::default());
    assert_eq!(
        lit(cx),
        (false, None),
        "released on a row: no drop, no light"
    );
}

/// The collapsed sidebar has two drop elements per collection, its icon row and (while shown)
/// its bulge, and both report every drag move. Each one's "not over" takes back only its own
/// "over", whichever order they report in.
#[gpui::test]
fn the_icon_row_and_its_bulge_do_not_clear_each_others_light(cx: &mut TestAppContext) {
    let (view, cx) =
        cx.add_window_view(|_, _| MenuView::new(menu_fixtures::load("hub-list").unwrap()));
    let work = SideItem::Collection(1);
    let report = |cx: &mut gpui::VisualTestContext, over: bool, bulge: bool| {
        view.update(cx, |v, _| v.report_over(work, over, bulge));
        view.read_with(cx, |v, _| v.dropping())
    };
    assert_eq!(report(cx, true, true), Some(work), "the bulge is over it");
    assert_eq!(report(cx, false, false), Some(work), "the row's 'not over'");
    assert_eq!(report(cx, true, false), Some(work));
    assert_eq!(report(cx, false, true), Some(work), "the row still is");
    assert_eq!(report(cx, false, false), None);
}

/// The collapsed sidebar's collection icons are drop targets too: lit under the pointer, a drop
/// there sends the move; its Recent icon takes nothing.
#[gpui::test]
fn a_row_dragged_onto_a_collection_icon_lights_it_and_drops_there(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    cx.simulate_keystrokes("[");
    // The collapse's slide wrapper leaves the tree when it ends: let it, as the bulge test does.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    let view = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
    drag(cx, "ws-row-0", "menu-icon-nav-0", false);
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.dropping()), None, "Recent");
    drag(cx, "ws-row-0", "menu-icon-collection-1", false);
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.dropping()),
        Some(SideItem::Collection(1))
    );
    let at = center(cx, "menu-icon-collection-1");
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let sent = sent(&wb, cx);
    assert!(
        matches!(&sent[..], [Call::ProjectUpdateMany { updates }] if updates[0].collection_id == Some(2)),
        "{sent:?}"
    );
}

/// The ghost hangs off the pointer's lower right, whatever part of the row was grabbed, so it
/// never covers the collection under the pointer.
#[gpui::test]
fn the_drag_ghost_sits_beside_the_pointer(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    drag(cx, "ws-row-0", "menu-collection-1", false);
    cx.run_until_parked();
    let pointer = center(cx, "menu-collection-1");
    let ghost = cx.debug_bounds("menu-ghost").expect("ghost drawn");
    let off = ghost.origin - pointer;
    assert!(
        (off.x - px(14.)).abs() < px(0.5) && (off.y - px(14.)).abs() < px(0.5),
        "{off:?}"
    );
}

/// A press that moves a pixel and lets go is the row's click, not a drag: it puts the cursor
/// there and sends nothing.
#[gpui::test]
fn a_press_that_barely_moves_is_a_click_not_a_drag(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    let row = center(cx, "ws-row-1");
    cx.simulate_mouse_move(row, None, Modifiers::default());
    cx.simulate_mouse_down(row, gpui::MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        row + gpui::point(px(1.), px(0.)),
        Some(gpui::MouseButton::Left),
        Modifiers::default(),
    );
    cx.simulate_mouse_up(row, gpui::MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(!cx.update(|_, cx| cx.has_active_drag()));
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.ws),
        Some(1)
    );
    assert!(sent(&wb, cx).is_empty());
}

/// Rewritten (H3): the column names no longer sort (that half went with the sort). A click on a
/// row puts the cursor there and sends nothing; a click on the cursor row opens it. The day
/// headers between rows are not rows: row 1 sits under "Earlier", after "Today" and row 0.
#[gpui::test]
fn a_click_moves_the_cursor_then_opens_across_the_day_headers(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    // alpha was active just now (Today); beta keeps its 1970 add time (Earlier).
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.projects[0].created_at = crate::chat::live::unix_ms()
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let y = |cx: &mut gpui::VisualTestContext, sel: &'static str| center(cx, sel).y;
    assert!(y(cx, "ws-group-0") < y(cx, "ws-row-0"));
    assert!(y(cx, "ws-row-0") < y(cx, "ws-group-1"));
    assert!(y(cx, "ws-group-1") < y(cx, "ws-row-1"));
    let ws = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.ws)
    };
    click_on(cx, "ws-row-1");
    assert_eq!(ws(&wb, cx), Some(2), "first click: the cursor, on beta");
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Menu);
    let sent = wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox));
    assert!(sent.is_empty(), "{sent:?}");
    click_on(cx, "ws-row-1");
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas);
}

/// The list's measures, as drawn: the column names' band 36 px, a day header 38, a row 40,
/// and a status pill 20 (the list at 1600 x 1000).
#[gpui::test]
fn the_list_draws_its_head_headers_rows_and_pills_at_their_heights(cx: &mut TestAppContext) {
    let mut sc = menu_fixtures::load("hub-list").unwrap();
    sc.toast = None;
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(sc));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let h = |cx: &mut gpui::VisualTestContext, sel: &'static str| {
        cx.debug_bounds(sel).expect(sel).size.height
    };
    assert_eq!(h(cx, "ws-head"), px(36.));
    assert_eq!(h(cx, "ws-group-0"), px(38.));
    assert_eq!(h(cx, "ws-row-0"), px(40.));
    assert_eq!(h(cx, "ws-pill"), px(20.));
}

/// Rewritten (H2b): the key is `[` (menu.js), not `b`.
#[gpui::test]
fn bracket_and_the_chevron_collapse_the_sidebar_and_the_choice_is_saved(cx: &mut TestAppContext) {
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
    cx.simulate_keystrokes("[");
    assert_eq!(width(cx), px(fit::SIDEBAR_ICONS_W));
    assert!(saved());
    // The chevron sits past the icon column and expands it again. (The brand block slides
    // with the sidebar: let it land first.)
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let at = center(cx, "menu-sidebar-toggle");
    cx.simulate_click(at, Modifiers::default());
    assert_eq!(width(cx), px(fit::SIDEBAR_W));
    assert!(!saved());
    let _ = std::fs::remove_file(&file);
}

#[gpui::test]
fn hovering_a_collapsed_row_opens_its_bulge_and_leaving_closes_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_keystrokes("[");
    // Let the slide end first: its wrapper leaving the tree resets the bulge's hover state,
    // which made this test flaky.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    assert!(cx.debug_bounds("menu-bulge").is_none());
    let row = cx.debug_bounds("menu-icon-nav-1").expect("row").center();
    cx.simulate_mouse_move(row, None, Modifiers::default());
    bulge_out(cx);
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
    assert_eq!(hot(&wb, cx), Some(SideItem::Nav(1)));
    // Out over the main card: closed.
    let away = gpui::point(px(700.), px(500.));
    cx.simulate_mouse_move(away, None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(hot(&wb, cx), None);
}

/// Waiting opened from its row's label, the pointer then moved onto the sheet: closed, no label
/// is left out.
#[gpui::test]
fn the_label_that_opened_waiting_is_gone_when_it_closes(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_keystrokes("[");
    settle(cx, 450);
    let row = cx.debug_bounds("menu-icon-waiting").expect("row").center();
    cx.simulate_mouse_move(row, None, Modifiers::default());
    bulge_out(cx);
    let label = gpui::point(px(fit::SIDEBAR_ICONS_W + 20.), row.y);
    cx.simulate_mouse_move(label, None, Modifiers::default());
    cx.run_until_parked();
    let view = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
    assert_eq!(
        view.read_with(cx, |v, _| v.side_hot()),
        Some(SideItem::Waiting)
    );
    cx.simulate_click(label, Modifiers::default());
    cx.run_until_parked();
    assert!(menu_scene(&wb, cx).overlay.is_some(), "Waiting is open");
    cx.simulate_mouse_move(gpui::point(px(800.), px(500.)), None, Modifiers::default());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(menu_scene(&wb, cx).overlay.is_none(), "closed");
    assert_eq!(view.read_with(cx, |v, _| v.side_hot()), None);
}

/// Hfix (menu.css 369: an open sheet covers the icon sidebar): the hover label is deferred, so
/// it would paint and take clicks above the `?` sheet's dim. With the sheet up it is not drawn,
/// though the keyboard's focus keeps a row open.
#[gpui::test]
fn no_bulge_shows_over_the_keys_sheet(cx: &mut TestAppContext) {
    let (_wb, cx) = open_menu(cx);
    cx.simulate_keystrokes("[");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-h ?");
    cx.run_until_parked();
    assert!(cx.debug_bounds("menu-bulge").is_none());
}

#[gpui::test]
fn a_finished_slide_does_not_replay_and_a_stale_hot_row_is_dropped(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_keystrokes("[");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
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
    let row = cx.debug_bounds("menu-icon-nav-1").expect("row").center();
    cx.simulate_mouse_move(row, None, Modifiers::default());
    let view = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
    assert_eq!(
        view.read_with(cx, |v, _| v.side_hot()),
        Some(SideItem::Nav(1))
    );
    cx.simulate_keystrokes("tab");
    cx.simulate_mouse_move(gpui::point(px(200.), px(300.)), None, Modifiers::default());
    cx.simulate_keystrokes("tab");
    assert_eq!(view.read_with(cx, |v, _| v.side_hot()), None);
}

/// Rewritten (H2b): the sidebar's rows below the nav are collections (a click shows one), not
/// workspaces (a click opened one); the bulge still must not pass the click to the table.
#[gpui::test]
fn a_click_on_the_bulge_does_not_also_click_the_table_row_under_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    cx.simulate_keystrokes("[");
    // Let the collapse slide end first (its wrapper leaves the tree when it does, which
    // would swallow a click that straddles it).
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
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
    for (row, name) in [(0, "Inbox"), (1, "Work")] {
        let at = cx
            .debug_bounds(["menu-icon-collection-0", "menu-icon-collection-1"][row])
            .expect("row")
            .center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.run_until_parked();
        bulge_out(cx);
        let b = cx.debug_bounds("menu-bulge").expect("bulge open");
        // Over the bulge's body, to the right of the label's start: inside the main card,
        // where the workspace table's rows are.
        let on = gpui::point(b.origin.x + px(BULGE_LEAD + 30.), b.center().y + px(15.));
        got.borrow_mut().clear();
        cx.simulate_click(on, Modifiers::default());
        cx.run_until_parked();
        // Only the sidebar row's click: had it fallen through to the card beneath, a
        // `Click::List` (and maybe a `Click::Row`) would come with it.
        assert_eq!(*got.borrow(), [Click::Collection(row)], "row {row}");
        assert_eq!(
            status(&wb, cx).location,
            name,
            "row {row} shows its collection"
        );
    }
}

/// Let a motion of `ms` finish and draw its end.
fn settle(cx: &mut gpui::VisualTestContext, ms: u64) {
    // A frame first: a transition starts when its new state is first drawn.
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms + 40));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// Let the bulge finish sliding out.
fn bulge_out(cx: &mut gpui::VisualTestContext) {
    settle(cx, clerse_theme::motion::BULGE_OUT.ms);
}

/// `names` as the daemon's collection list (the Inbox first).
fn collections(wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext, names: &[&str]) {
    wb.update(cx, |t, cx| {
        t.live_mut().unwrap().model.collections = names
            .iter()
            .enumerate()
            .map(|(i, n)| clerse_protocol::Collection {
                id: i as i64 + 1,
                name: (*n).into(),
                position: i as u32,
            })
            .collect();
        cx.notify();
    });
    cx.run_until_parked();
}

fn menu_scene(wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext) -> MenuScene {
    wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        crate::hub::live::scene(&m.menu_live(0), &m.menu)
    })
}

fn status(wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext) -> StatusLine {
    menu_scene(wb, cx).screen.unwrap().shell.status
}

fn sent(wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext) -> Vec<Call> {
    wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox))
}

#[gpui::test]
fn new_collection_opens_the_name_field_and_enter_adds_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox"]);
    assert!(cx.debug_bounds("menu-name-field").is_none());
    let at = center(cx, "menu-add-collection");
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("menu-name-field").is_some(),
        "the field is open"
    );
    // Keys are its text, `[` and `d` too; Enter adds the name.
    cx.simulate_keystrokes("w o r k [ d backspace backspace enter");
    assert_eq!(
        sent(&wb, cx),
        [Call::CollectionAdd {
            name: "work".into()
        }]
    );
    let sb = menu_scene(&wb, cx).screen.unwrap().shell.sidebar;
    assert_eq!((sb.name_field, sb.collapsed), (None, false));
    // A press anywhere else closes a field that is open, nothing added.
    click_on(cx, "menu-add-collection");
    cx.simulate_keystrokes("x");
    click_on(cx, "menu-main-card");
    let sb = menu_scene(&wb, cx).screen.unwrap().shell.sidebar;
    assert_eq!(sb.name_field, None);
    assert!(sent(&wb, cx).is_empty());
}

/// H2b review: a closing name field slides back up over the sidebar's time (`.cm-slide`
/// reversed) with what was typed, timed from its first draw, then leaves the tree.
/// Read from the view's state: the test window's debug bounds can lag a frame behind under load.
#[gpui::test]
fn the_name_field_slides_back_up_when_it_closes(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    click_on(cx, "menu-add-collection");
    cx.simulate_keystrokes("x");
    let view = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
    assert_eq!(view.read_with(cx, |v, _| v.closing()), None);
    cx.simulate_keystrokes("escape");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // It slides with what was typed; its time started when a frame drew it.
    let (typed, drawn) = view.read_with(cx, |v, _| {
        let c = v.field_closing.as_ref().unwrap();
        (c.0.clone(), c.2.is_some())
    });
    assert_eq!((typed.as_str(), drawn), ("x", true));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    assert_eq!(view.read_with(cx, |v, _| v.closing()), None, "slid away");
}

#[gpui::test]
fn a_click_on_archive_or_a_collection_changes_the_location(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    click_on(cx, "menu-nav-1");
    let sc = menu_scene(&wb, cx).screen.unwrap();
    assert_eq!(
        (
            sc.shell.status.location.as_str(),
            sc.shell.top.search_placeholder.as_str()
        ),
        ("Archive", "Search Archive")
    );
    click_on(cx, "menu-collection-0");
    let sc = menu_scene(&wb, cx).screen.unwrap();
    assert_eq!(sc.shell.status.location, "Inbox");
    assert_eq!(sc.shell.status.position, "1 of 2");
    assert_eq!(sc.shell.top.search_placeholder, "Search Inbox");
}

#[gpui::test]
fn ctrl_h_focuses_the_sidebar_and_a_pointer_move_hides_the_mark(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    let focus = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        menu_scene(wb, cx).screen.unwrap().shell.sidebar.focus
    };
    cx.simulate_keystrokes("ctrl-h j j j");
    assert_eq!(focus(&wb, cx), Some(SideItem::Collection(1)));
    // `< <` on Work would move it before the Inbox: refused, nothing sent. `d d` deletes it.
    cx.simulate_keystrokes("< <");
    assert!(sent(&wb, cx).is_empty());
    cx.simulate_keystrokes("d d");
    assert_eq!(sent(&wb, cx), [Call::CollectionDelete { collection_id: 2 }]);
    // A real pointer move hides the mark; the keys stay with the sidebar, and come back on a key.
    cx.simulate_mouse_move(gpui::point(px(700.), px(400.)), None, Modifiers::default());
    cx.simulate_mouse_move(gpui::point(px(720.), px(410.)), None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(focus(&wb, cx), None);
    cx.simulate_keystrokes("k");
    assert!(focus(&wb, cx).is_some());
    cx.simulate_keystrokes("ctrl-l");
    assert_eq!(focus(&wb, cx), None);
}

#[gpui::test]
fn a_narrow_window_shows_icons_until_the_sidebar_is_opened_there(cx: &mut TestAppContext) {
    let (_, cx) = open_menu(cx);
    cx.simulate_resize(size(px(900.), px(800.)));
    cx.run_until_parked();
    let width = |cx: &mut gpui::VisualTestContext| {
        cx.debug_bounds("menu-sidebar").expect("sidebar").size.width
    };
    assert_eq!(width(cx), px(fit::SIDEBAR_ICONS_W));
    cx.simulate_keystrokes("[");
    assert_eq!(width(cx), px(fit::SIDEBAR_W));
    cx.simulate_keystrokes("[");
    assert_eq!(width(cx), px(fit::SIDEBAR_ICONS_W));
}

/// menu.css `.cm-sheet`: 1120 x 848 at 1600 x 1000 with its section list 236 wide; a window under
/// 948 px wide shrinks the list to 172 instead of hiding it; the Daemon card's rows are 68 high.
#[gpui::test]
fn the_settings_sheet_keeps_its_size_and_shrinks_its_section_list(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-daemon").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    for (w, h, sheet_w, sheet_h, nav_w) in [
        (1600., 1000., 1120., 848., 236.),
        // The list shrinks when the sheet is under 900 wide: a window under 948.
        (948., 700., 900., 592., 236.),
        (947., 700., 899., 592., 172.),
        (900., 700., 852., 592., 172.),
    ] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.run_until_parked();
        let b = cx.debug_bounds("settings-sheet").expect("sheet");
        assert_eq!(
            (b.size.width, b.size.height),
            (px(sheet_w), px(sheet_h)),
            "{w}"
        );
        assert_eq!(
            (b.origin.x, b.origin.y),
            (px((w - sheet_w) / 2.), px(84.)),
            "{w}"
        );
        let nav = cx.debug_bounds("settings-nav").expect("nav");
        assert_eq!(nav.size.width, px(nav_w), "{w}");
        for sel in [
            "settings-daemon-row-0",
            "settings-daemon-row-1",
            "settings-daemon-row-2",
            "settings-daemon-row-3",
        ] {
            let row = cx.debug_bounds(sel).expect(sel);
            assert_eq!(row.size.height, px(68.), "{w} {sel}");
        }
    }
}

/// A press on a section row and on the footer's `? keys` each send their own `Click`.
#[gpui::test]
fn the_settings_nav_and_footer_send_their_clicks(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-daemon").unwrap();
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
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
    for sel in ["settings-nav-1", "settings-nav-3", "settings-keys"] {
        let at = cx.debug_bounds(sel).expect(sel).center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }
    assert_eq!(
        *got.borrow(),
        [
            Click::Section(Section::Permissions),
            Click::Section(Section::Cost),
            Click::SheetKeys,
        ]
    );
}

/// A press on the keys sheet's dim shows or hides it again; a press on its panel does nothing.
#[gpui::test]
fn the_keys_sheet_closes_on_its_dim_and_not_on_its_panel(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-keys").unwrap();
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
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
    let at = cx.debug_bounds("keys-panel").expect("panel").center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(*got.borrow(), []);
    // Top left of the window: the dim, over the sheet and the Hub.
    cx.simulate_click(gpui::point(px(300.), px(120.)), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(*got.borrow(), [Click::SheetKeys]);
}

/// The clicks a view sends, from `subscribe`.
fn clicks_of(
    view: &gpui::Entity<MenuView>,
    cx: &mut gpui::VisualTestContext,
) -> std::rc::Rc<std::cell::RefCell<Vec<Click>>> {
    let got = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let sink = got.clone();
    cx.update(|_, cx| {
        cx.subscribe(view, move |_, c: &Click, _| {
            sink.borrow_mut().push(c.clone())
        })
        .detach()
    });
    got
}

/// H7b (menu.css 383-415): the card's rows are 68 high and the always-allowed tools 52; a press
/// on the choice's button puts the keys on its row and opens it, a press on a rule's `x` puts
/// them on that rule and removes it.
#[gpui::test]
fn the_permissions_page_rows_send_their_clicks(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-permissions").unwrap();
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    for (sel, h) in [
        ("settings-row-timeout", 68.),
        ("settings-row-questions", 68.),
        ("settings-row-when", 68.),
        ("settings-rule-3", 52.),
        ("settings-rule-1", 52.),
    ] {
        assert_eq!(cx.debug_bounds(sel).expect(sel).size.height, px(h), "{sel}");
    }
    // Three rules and the two borders: no scroll yet.
    let card = cx.debug_bounds("settings-rules").expect("rules");
    assert_eq!(card.size.height, px(3. * 52. + 2.));
    let got = clicks_of(&view, cx);
    for sel in [
        "settings-questions-1",
        "settings-when-button",
        "settings-rule-x-2",
    ] {
        let at = cx.debug_bounds(sel).expect(sel).center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }
    assert_eq!(
        *got.borrow(),
        [
            Click::QuestionsWait(false),
            Click::PageRow(1),
            Click::When(true),
            Click::PageRow(3),
            Click::RemoveRule(2),
        ]
    );
    // In a small window the text makes room for the buttons.
    cx.simulate_resize(size(px(900.), px(700.)));
    cx.run_until_parked();
    let row = cx.debug_bounds("settings-row-questions").expect("the row");
    let last = cx.debug_bounds("settings-questions-1").expect("its button");
    assert!(last.right() < row.right(), "{last:?} in {row:?}");
}

/// The open choice: a press on an option picks it and nothing under the menu hears it; a press
/// outside it closes it and reaches nothing else.
#[gpui::test]
fn the_open_choice_picks_on_a_press_and_closes_on_one_outside(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-dropdown").unwrap();
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let menu = cx.debug_bounds("choice-option-1").expect("option");
    let button = cx.debug_bounds("settings-when-button").expect("button");
    // `.ddm`: right edges aligned, 40 below the button's top, 300 wide less its 6 px padding.
    assert_eq!(menu.size.width, px(300. - 2. - 12.));
    assert_eq!(
        menu.origin.x + menu.size.width,
        button.origin.x + button.size.width - px(7.)
    );
    let got = clicks_of(&view, cx);
    cx.simulate_click(menu.center(), Modifiers::default());
    cx.run_until_parked();
    cx.simulate_click(gpui::point(px(300.), px(500.)), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(*got.borrow(), [Click::WhenPick(1), Click::Dismiss]);
}

/// No always-allowed tool: the card says how one is added.
#[gpui::test]
fn the_permissions_page_without_rules_says_nothing_yet(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-norules").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings-rules-empty").is_some());
    assert!(cx.debug_bounds("settings-rule-3").is_none());
}

/// The last rule removed: its row folds shut, then the card says how one is added.
#[gpui::test]
fn the_card_of_the_last_removed_rule_says_nothing_yet(cx: &mut TestAppContext) {
    let mut scene = menu_fixtures::load("hub-settings-permissions").unwrap();
    let Some(crate::hub::model::Overlay::Settings(sheet)) = &mut scene.overlay else {
        panic!("the settings are open");
    };
    let crate::hub::model::Page::Permissions(p) = &mut sheet.page else {
        panic!("on Permissions");
    };
    p.rules.truncate(1);
    p.rules[0].leaving = true;
    let row: &'static str = format!("settings-rule-{}", p.rules[0].id).leak();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    if !clerse_theme::motion::disabled() {
        assert!(cx.debug_bounds("settings-rules-empty").is_none());
        assert!(cx.debug_bounds(row).expect("folding").size.height > px(0.));
    }
    for _ in 0..30 {
        cx.next_frame();
    }
    let says = cx.debug_bounds("settings-rules-empty").expect("the words");
    let card = cx.debug_bounds("settings-rules").expect("the card");
    assert_eq!(cx.debug_bounds(row).unwrap().size.height, px(0.));
    assert_eq!(card.size.height, says.size.height + px(2.));
}

/// P10 (menu.css 241-246): the other agents' pill is on the cursor row alone, right of the name:
/// one 13 px mark padded 8 and 3.
#[gpui::test]
fn only_the_cursor_row_shows_the_other_agents(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-list-agents").unwrap();
    let rows: Vec<_> = scene.screen.as_ref().unwrap().main.table.rows().collect();
    assert!(rows[0].cursor && !rows[1].cursor);
    assert!(!rows[0].others.is_empty() && !rows[1].others.is_empty());
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    // Bounds are kept by name and row 1 is drawn after row 0: a pill of its own would be found.
    let pill = cx.debug_bounds("agents-pill").expect("pill");
    let row = cx.debug_bounds("ws-row-0").expect("row");
    assert_eq!(pill.size, size(px(29.), px(19.)));
    assert!(row.contains(&pill.origin) && row.contains(&pill.bottom_right()));
}

/// H7c, P10 (menu.css 416-437): an account's header is 32 high, its window rows 44, its bars
/// 160x6; clicking a header sends its account's `Click::UsageFold`; folded hides that card and
/// shows its summary; an account without a report shows the empty notice.
#[gpui::test]
fn the_usage_page_measures_and_clicks_match_the_spec(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-usage-accounts").unwrap();
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    for id in [1, 2] {
        let mut at = |what: &str| {
            let sel: &'static str = format!("settings-usage-{what}").leak();
            cx.debug_bounds(sel).expect(sel).size
        };
        assert_eq!(at(&format!("header-{id}")).height, px(32.));
        assert!(at(&format!("updated-{id}")).width > px(0.));
        for i in [0, 1] {
            assert_eq!(at(&format!("row-{id}-{i}")).height, px(44.));
            assert_eq!(at(&format!("bar-{id}-{i}")), size(px(160.), px(6.)));
        }
    }
    assert!(cx.debug_bounds("settings-usage-empty-3").is_some());
    assert!(cx.debug_bounds("settings-usage-updated-3").is_none());
    let got = clicks_of(&view, cx);
    let at = cx
        .debug_bounds("settings-usage-header-2")
        .expect("header")
        .center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(*got.borrow(), [Click::UsageFold(2)]);

    let folded = menu_fixtures::load("hub-settings-usage-folded").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(folded));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings-usage-card-1").is_none());
    assert!(cx.debug_bounds("settings-usage-summary-1").is_some());

    let empty = menu_fixtures::load("hub-settings-usage-empty").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(empty));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings-usage-empty-1").is_some());
    assert!(cx.debug_bounds("settings-usage-updated-1").is_none());
}

/// D4: a double click on an account's name asks for its field and leaves the fold as it was; the
/// row under the accounts and an idle field of its form send their clicks, a press away from the
/// name's field ends it.
#[gpui::test]
fn an_accounts_name_and_the_add_row_take_clicks(cx: &mut TestAppContext) {
    let open = |name: &str, cx: &mut TestAppContext| {
        let scene = menu_fixtures::load(name).unwrap();
        let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        let got = clicks_of(&view, cx);
        (got, cx.clone())
    };
    let (got, mut vcx) = open("hub-settings-usage-accounts", cx);
    let at = (vcx.debug_bounds("settings-account-name-2").expect("name")).center();
    for click_count in [1, 2] {
        vcx.simulate_event(gpui::MouseDownEvent {
            position: at,
            click_count,
            ..Default::default()
        });
        vcx.simulate_event(gpui::MouseUpEvent {
            position: at,
            click_count,
            ..Default::default()
        });
    }
    let fold = Click::UsageFold(2);
    assert_eq!(*got.borrow(), [fold.clone(), Click::AccountName(2), fold]);
    got.borrow_mut().clear();
    let add = vcx.debug_bounds("settings-account-add").expect("add row");
    assert_eq!(add.size.height, px(32.));
    vcx.simulate_click(add.center(), Modifiers::default());
    assert_eq!(*got.borrow(), [Click::AddAccount]);

    let (got, mut vcx) = open("hub-settings-add-account", cx);
    assert!(vcx.debug_bounds("settings-account-refused").is_some());
    let name = vcx.debug_bounds("settings-account-field-0").expect("field");
    vcx.simulate_click(name.center(), Modifiers::default());
    assert_eq!(*got.borrow(), [Click::AccountField(AccountField::Name)]);

    let (got, mut vcx) = open("hub-settings-rename-account", cx);
    let field = (vcx.debug_bounds("settings-account-name-field-2")).expect("field");
    vcx.simulate_click(field.center(), Modifiers::default());
    assert_eq!(*got.borrow(), [], "a click in it is the field's");
    let nav = vcx.debug_bounds("settings-nav-0").expect("section");
    vcx.simulate_click(nav.center(), Modifiers::default());
    assert_eq!(got.borrow()[0], Click::FieldAway);
}

/// H7d (menu.css 438-501): Cost plot is 236 high, table rows 56 high; clicking a segmented pill
/// emits `Click::CostBy`; moving the pointer over the plot shows the floating tooltip and leaving
/// hides it; empty state renders the empty notice.
#[gpui::test]
fn the_cost_page_measures_pills_and_hover_tooltip_match_the_spec(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-cost").unwrap();
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();

    let plot = cx.debug_bounds("settings-cost-plot").expect("cost plot");
    assert_eq!(plot.size.height, px(236.));
    assert_eq!(
        cx.debug_bounds("settings-cost-row-0")
            .expect("row 0")
            .size
            .height,
        px(56.)
    );
    assert!(cx.debug_bounds("settings-cost-tip").is_none());

    // Hovering inside the plot opens the day tooltip; moving away closes it.
    cx.simulate_mouse_move(plot.center(), None, Modifiers::default());
    cx.run_until_parked();
    let tip = cx.debug_bounds("settings-cost-tip").expect("hover tip");
    assert_eq!(tip.size.width, px(256.));

    cx.simulate_mouse_move(gpui::point(px(10.), px(10.)), None, Modifiers::default());
    cx.run_until_parked();
    // It fades out over its last day, so ask the view: `debug_bounds` keeps the last drawn box.
    assert_eq!(view.read_with(cx, |v, _| v.local.cost_hover), None);

    // Clicking the Section and Model pills emits Click::CostBy.
    let got = clicks_of(&view, cx);
    for (sel, want) in [
        ("settings-cost-by-1", Click::CostBy(CostBy::Section)),
        ("settings-cost-by-2", Click::CostBy(CostBy::Model)),
    ] {
        let at = cx.debug_bounds(sel).expect(sel).center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(got.borrow().last(), Some(&want), "{sel}");
    }

    let empty = menu_fixtures::load("hub-settings-cost-empty").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(empty));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings-cost-empty").is_some());
    assert!(cx.debug_bounds("settings-cost-plot").is_none());

    // Tokens and no price: a chart of money would be flat.
    let tokens = menu_fixtures::load("hub-settings-cost-tokens").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(tokens));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let shown = [
        "settings-cost-note",
        "settings-cost-tokens",
        "settings-cost-table",
        "settings-cost-plot",
        "settings-cost-provider",
    ]
    .map(|s| cx.debug_bounds(s).is_some());
    assert_eq!(shown, [true, true, true, false, false]);
}

// ---- Waiting (H6): wiring and geometry; its behaviour is in hub::live::tests::waiting ----------

/// The menu with two requests waiting on the real clock (the bar reads it): a command asked
/// 30 s ago with 30 s left, then a 12-line script with 90 s left. Waiting opened from its row.
fn open_waiting(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut gpui::VisualTestContext) {
    let (wb, cx) = open_menu(cx);
    let now = crate::chat::live::unix_ms();
    let script: Vec<String> = (1..=12).map(|i| format!("echo step {i}")).collect();
    let ask = |id: &str, command: String, left: i64| clerse_protocol::PermissionRequest {
        driver: clerse_protocol::Driver::Claude,
        request_id: id.into(),
        project_id: 1,
        node_id: 2,
        agent_id: None,
        allow: clerse_protocol::Allow::Always,
        tool_name: "Bash".into(),
        kind: crate::fixtures::kind_of("Bash"),
        input: json!({ "command": command }),
        description: None,
        decision_reason: None,
        ask_rule: None,
        files: vec![],
        details: vec![],
        requested_at: Some(now - 30_000),
        deadline_ms: Some(now + left),
        counts_from: None,
        tool_use_id: None,
        mode: Default::default(),
    };
    wb.update(cx, |t, cx| {
        let m = &mut t.live_mut().unwrap().model;
        m.apply(clerse_protocol::Event::ControlRequest(ask(
            "r1",
            "cargo test".into(),
            30_000,
        )));
        m.apply(clerse_protocol::Event::ControlRequest(ask(
            "r2",
            script.join("\n"),
            90_000,
        )));
        cx.notify();
    });
    cx.run_until_parked();
    click_on(cx, "menu-waiting");
    (wb, cx)
}

/// The open row: the scene's body and the drawn sheet's width.
fn open_row(wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext) -> (WaitOpen, f32) {
    let Some(Overlay::Waiting(w)) = menu_scene(wb, cx).overlay else {
        panic!("Waiting is not up")
    };
    let open = w
        .rows
        .iter()
        .find_map(|r| r.open.clone())
        .expect("a row open");
    let sheet = cx.debug_bounds("wait-sheet").expect("sheet drawn");
    (open, f32::from(sheet.size.width))
}

fn laid(cx: &mut gpui::VisualTestContext, o: &WaitOpen, sheet_w: f32) -> waiting::Laid {
    cx.update(|w, _| waiting::Laid::new(o, sheet_w, w))
}

#[gpui::test]
fn the_bar_is_drawn_its_share_of_the_sheet_wide(cx: &mut TestAppContext) {
    let opened = std::time::Instant::now();
    let (_, cx) = open_waiting(cx);
    // The sheet grows to its width as it pops in.
    settle(cx, clerse_theme::motion::WAIT_IN.ms);
    let sheet = cx.debug_bounds("wait-sheet").expect("sheet drawn");
    let win = cx.update(|w, _| w.viewport_size());
    assert_eq!(sheet.size.width, px(waiting::width(f32::from(win.width))));
    let track = cx.debug_bounds("wait-bar").expect("track");
    assert_eq!(track.size.width, sheet.size.width - px(2.));
    // Half the span left: half the track, less what drained since (1/60 of it a second, by the real
    // clock: a busy machine needs seconds to get here).
    let fill = f32::from(cx.debug_bounds("wait-bar-fill").expect("fill").size.width);
    let share = fill / f32::from(track.size.width);
    let least = 0.5 - opened.elapsed().as_secs_f32() / 60. - 0.013;
    assert!(
        (least..=0.505).contains(&share),
        "{share}, at least {least}"
    );
}

/// menu.css `.ch`: the buttons 28 tall, 8 apart; "open thread" at the row's right end.
#[gpui::test]
fn the_open_rows_buttons_sit_eight_apart(cx: &mut TestAppContext) {
    let (_, cx) = open_waiting(cx);
    let b = |cx: &mut gpui::VisualTestContext, k: &str| {
        cx.debug_bounds(Box::leak(format!("wait-btn-{k}").into_boxed_str()))
            .unwrap_or_else(|| panic!("{k}"))
    };
    let (y, a) = (b(cx, "y"), b(cx, "a"));
    assert_eq!(y.size.height, px(28.));
    assert_eq!(a.origin.x - (y.origin.x + y.size.width), px(8.));
    // "open thread" ends 10 px past the body's 20 px padding (its own `margin-right: -10px`),
    // like "? keys" in the header ends at the padding.
    let sheet = cx.debug_bounds("wait-sheet").expect("sheet");
    let inner = sheet.origin.x + sheet.size.width - px(1. + 20.);
    let open = b(cx, "↵");
    assert_eq!(open.origin.x + open.size.width, inner + px(10.));
    let keys = cx.debug_bounds("wait-keys").expect("keys hint");
    assert_eq!(keys.origin.x + keys.size.width, inner);
}

#[gpui::test]
fn the_open_row_is_as_tall_as_its_parts_capped_until_e(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    let h = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        f32::from(cx.debug_bounds("wait-open").expect("open row").size.height)
    };
    // One short command: no cap, no "show more".
    let (o, w) = open_row(&wb, cx);
    assert!(!laid(cx, &o, w).long());
    assert!(
        (h(cx) - waiting::open_h(&o, &laid(cx, &o, w), true)).abs() < 1.,
        "{} vs {}",
        h(cx),
        waiting::open_h(&o, &laid(cx, &o, w), true)
    );
    // The script is capped at seven rows with its footer; e opens all twelve.
    // Wait out the 380 ms open-in-place animation before checking the settled height.
    cx.simulate_keystrokes("j");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(
            clerse_theme::motion::WAIT_OPEN.ms + 60,
        ));
    cx.update(|w, _| w.refresh());
    let (o, w) = open_row(&wb, cx);
    assert!(laid(cx, &o, w).long());
    let capped = h(cx);
    assert!(
        (capped - waiting::open_h(&o, &laid(cx, &o, w), false)).abs() < 1.,
        "{capped}"
    );
    cx.simulate_keystrokes("e");
    let (o, w) = open_row(&wb, cx);
    assert!(o.code.expanded);
    let all = h(cx);
    assert!(
        (all - waiting::open_h(&o, &laid(cx, &o, w), false)).abs() < 1.,
        "{all}"
    );
    assert!(
        (all - capped - 5. * WAIT_CODE_LINE).abs() < 1.,
        "{all} vs {capped}"
    );
}

/// menu.css `.ln`: a line's number stands in the line of its code, so both have one baseline.
#[gpui::test]
fn a_lines_number_is_as_tall_as_its_code(cx: &mut TestAppContext) {
    let (_, cx) = open_waiting(cx);
    cx.simulate_keystrokes("j");
    cx.run_until_parked();
    let number = cx.debug_bounds("wait-number-1").expect("the script's");
    assert_eq!(f32::from(number.size.height), WAIT_CODE_LINE);
}

/// Pressed on "allow" of one request, let go over that of the next, which has come into its place and
/// has the keys by then.
#[gpui::test]
fn a_press_in_waiting_never_ends_on_the_next_request(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    settle(cx, clerse_theme::motion::WAIT_IN.ms);
    let m = Modifiers::default();
    let there = center(cx, "wait-btn-y");
    cx.simulate_mouse_move(there, None, m);
    cx.simulate_mouse_down(there, gpui::MouseButton::Left, m);
    wb.update(cx, |t, cx| {
        let l = &mut t.live_mut().unwrap().model;
        let gone = l.permissions.iter().position(|p| p.request_id == "r1");
        l.permissions.remove(gone.unwrap());
        cx.notify();
    });
    cx.run_until_parked();
    // A key for the one that went only picks the one that shows.
    cx.simulate_keystrokes("n");
    settle(cx, clerse_theme::motion::WAIT_OPEN.ms);
    let there = center(cx, "wait-btn-y");
    cx.simulate_mouse_move(there, Some(gpui::MouseButton::Left), m);
    cx.simulate_mouse_up(there, gpui::MouseButton::Left, m);
    cx.run_until_parked();
    let held = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.held.len());
    assert_eq!(held, 0);
    click_on(cx, "wait-btn-y");
    let held = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.held.len());
    assert_eq!(held, 1, "pressed anew, it counts");
}

/// The open row is measured when it opens and when its text or the sheet's width is another, not each
/// time Waiting is drawn.
#[gpui::test]
fn the_open_row_is_measured_once(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    let menu = wb.read_with(cx, |t, _| t.menu_view.clone().expect("the Hub is up"));
    let kept = |cx: &mut gpui::VisualTestContext| {
        menu.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        menu.read_with(cx, |m, _| m.wait_laid.all())
    };
    let first = kept(cx);
    let again = kept(cx);
    assert_eq!((first.len(), again.len()), (1, 1));
    assert!(std::rc::Rc::ptr_eq(&first[0], &again[0]));
    // The other row has another text, and the first one's rows are not kept.
    drop((first, again));
    cx.simulate_keystrokes("j");
    let script = kept(cx);
    assert!(script.len() == 1 && script[0].long());
    let size = cx.update(|w, _| w.viewport_size());
    cx.simulate_resize(gpui::size(gpui::px(500.), size.height));
    let narrow = kept(cx);
    let other = narrow.iter().any(|l| !std::rc::Rc::ptr_eq(l, &script[0]));
    assert!(other, "measured for the narrow sheet");
}

/// A row of a long command holds what fits by the text as it is drawn, whatever its letters.
#[gpui::test]
fn the_rows_of_a_long_command_go_by_its_drawn_width(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    let command = "\u{e9}\u{43b}".repeat(120);
    wb.update(cx, |t, cx| {
        let m = &mut t.live_mut().unwrap().model;
        let ask = m.permissions.iter_mut().find(|r| r.request_id == "r1");
        ask.unwrap().input = json!({ "command": command });
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("e");
    cx.run_until_parked();
    let (_, w) = open_row(&wb, cx);
    // Each letter is 0.6 em wide in the tests' text system.
    let holds = (waiting::code_w(w) / (TYPE_MONO_CODE * 0.6)).floor();
    let rows = (command.chars().count() as f32 / holds).ceil();
    let pre = cx.debug_bounds("wait-pre").expect("pre");
    assert_eq!(f32::from(pre.size.height), rows * WAIT_CODE_LINE + 20.);
}

/// menu.css `.full.cap pre::after`: the fade covers the capped box's last 40 px, down to the
/// "Show all" line, with no bare strip between.
#[gpui::test]
fn the_capped_codes_fade_ends_where_show_all_begins(cx: &mut TestAppContext) {
    let (_, cx) = open_waiting(cx);
    cx.simulate_keystrokes("j");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(
            clerse_theme::motion::WAIT_OPEN.ms + 60,
        ));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let fade = cx.debug_bounds("wait-fade").expect("fade");
    let pre = cx.debug_bounds("wait-pre").expect("pre");
    let more = cx.debug_bounds("wait-more").expect("show all");
    assert_eq!(fade.size.height, px(40.));
    assert_eq!(fade.bottom(), pre.bottom());
    assert_eq!(fade.bottom(), more.origin.y);
    assert_eq!(more.size.height, px(32.));
}

/// menu.js 531: only a click on the scrim closes the keys sheet, not one on its panel.
#[gpui::test]
fn a_click_inside_the_keys_panel_keeps_it_up(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    let keys_up = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        let sc = menu_scene(wb, cx);
        assert!(
            matches!(sc.overlay, Some(Overlay::Waiting(_))),
            "Waiting is not up"
        );
        sc.keys.is_some()
    };
    cx.simulate_keystrokes("?");
    cx.run_until_parked();
    assert!(keys_up(&wb, cx));
    click_on(cx, "keys-panel");
    assert!(keys_up(&wb, cx), "a click on the panel closed it");
    // The scrim above the panel closes it.
    let panel = cx.debug_bounds("keys-panel").expect("panel");
    cx.simulate_click(
        gpui::point(panel.center().x, panel.origin.y - px(10.)),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert!(!keys_up(&wb, cx));
}

/// A scene drawn mid-drain starts its own drain where the last one has got to (no time taken
/// off twice, no snap back), and two requests never share a drain.
#[test]
fn the_bar_drains_on_from_each_new_scene() {
    let at = |left_ms: u64| Countdown {
        request: "r1".into(),
        fraction: left_ms as f32 / 60_000.,
        left_ms,
    };
    let (first, later) = (at(30_000), at(29_600));
    // 400 ms into the first scene's drain is where the later scene starts.
    let t = 400. / first.left_ms as f32;
    let full = 798.;
    let was = waiting::bar_w(full, first.fraction, t);
    assert!((was - waiting::bar_w(full, later.fraction, 0.)).abs() < 1e-3);
    assert_ne!(waiting::drain_id(&first), waiting::drain_id(&later));
    // And it ends empty at the deadline.
    assert_eq!(waiting::bar_w(full, later.fraction, 1.), 0.);
    let other = Countdown {
        request: "r2".into(),
        ..first.clone()
    };
    assert_ne!(waiting::drain_id(&first), waiting::drain_id(&other));
}

#[gpui::test]
fn c_and_the_copy_button_put_the_request_on_the_clipboard(cx: &mut TestAppContext) {
    let (_, cx) = open_waiting(cx);
    let clip = |cx: &mut gpui::VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text());
    cx.simulate_keystrokes("c");
    cx.run_until_parked();
    assert_eq!(clip(cx).as_deref(), Some("cargo test"));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("other".into()));
    click_on(cx, "wait-copy");
    assert_eq!(clip(cx).as_deref(), Some("cargo test"));
}

/// S8: with no canvas open, clicking the Canvas row or the top-bar logo stays in the Hub and
/// toasts "No canvas yet: + New adds one".
#[gpui::test]
fn clicking_canvas_row_or_logo_with_no_canvas_toasts(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    wb.update(cx, |w, cx| {
        let l = w.live_mut().unwrap();
        l.model.project = None;
        l.model.menu.toast = None;
        w.sync(cx);
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    click_on(cx, "menu-canvas");
    assert_eq!(
        wb.read_with(cx, |w, _| w
            .live_ref()
            .unwrap()
            .model
            .menu
            .toast_text()
            .map(str::to_string)),
        Some("No canvas yet: + New adds one".into())
    );
    assert!(cx.debug_bounds("menu-toast").is_some());

    wb.update(cx, |w, cx| {
        w.live_mut().unwrap().model.menu.toast = None;
        w.sync(cx);
    });
    cx.update(|w, _| w.refresh());
    click_on(cx, "menu-logo");
    assert_eq!(
        wb.read_with(cx, |w, _| w
            .live_ref()
            .unwrap()
            .model
            .menu
            .toast_text()
            .map(str::to_string)),
        Some("No canvas yet: + New adds one".into())
    );
}

/// S29: clicking `wait-btn-N` opens the deny-reason reply box, and Enter holds a Deny with the
/// written message sent through `permission.respond`.
#[gpui::test]
fn capital_n_button_opens_reply_box_and_sends_deny_message(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    assert!(cx.debug_bounds("wait-reply").is_none());
    click_on(cx, "wait-btn-N");
    assert!(cx.debug_bounds("wait-reply").is_some());
    cx.simulate_keystrokes("u s e space c h e c k enter");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let (editing, text, held_call) = wb.read_with(cx, |w, _| {
        let m = &w.live_ref().unwrap().model.menu;
        (
            m.editing,
            m.text.clone(),
            m.held.last().map(|h| h.call.clone()),
        )
    });
    assert_eq!(editing, crate::hub::live::Editing::None, "text={text:?}");
    assert_eq!(
        held_call,
        Some(Call::PermissionRespond {
            request_id: "r1".into(),
            decision: clerse_protocol::Decision::Deny,
            updated_input: None,
            message: Some("use check".into()),
        })
    );
    assert_eq!(open_row(&wb, cx).0.reply, None);
}

/// What else an allow covers is drawn whole, and the row's height counts it.
#[gpui::test]
fn the_open_row_draws_every_detail(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    wb.update(cx, |t, cx| {
        let m = &mut t.live_mut().unwrap().model;
        let ask = m.permissions.iter_mut().find(|r| r.request_id == "r1");
        ask.unwrap().details = vec!["short".into(), "opens /srv/data for writing ".repeat(12)];
        cx.notify();
    });
    cx.run_until_parked();
    let (o, w) = open_row(&wb, cx);
    assert_eq!(o.details.len(), 3, "and what an always covers");
    let drawn = cx.debug_bounds("wait-details").expect("details drawn");
    let line = clerse_theme::tokens::WAIT_CODE_LINE;
    assert!(f32::from(drawn.size.height) >= 4. * line, "{drawn:?}");
    let h = f32::from(cx.debug_bounds("wait-open").expect("open row").size.height);
    assert!(
        (h - waiting::open_h(&o, &laid(cx, &o, w), true)).abs() < 1.,
        "{h}"
    );
}

/// The name of a server's tool can be longer than the row: "open thread" stays in the sheet.
#[gpui::test]
fn a_long_always_is_cut_and_its_tooltip_has_the_whole(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    let tool = format!("mcp__{}__search", "a_long_server".repeat(8));
    wb.update(cx, |t, cx| {
        let m = &mut t.live_mut().unwrap().model;
        let ask = m.permissions.iter_mut().find(|r| r.request_id == "r1");
        ask.unwrap().tool_name = tool.clone();
        cx.notify();
    });
    // The sheet is in its place, and the row as long as its new name.
    let settle = |cx: &mut gpui::VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    };
    settle(cx);
    let row = cx.debug_bounds("wait-open").expect("open row");
    let always = cx.debug_bounds("wait-btn-a").expect("always");
    let deny = cx.debug_bounds("wait-btn-n").expect("deny");
    let thread = cx.debug_bounds("wait-btn-\u{21b5}").expect("open thread");
    assert!(always.right() <= deny.left() && thread.right() <= row.right());
    cx.simulate_mouse_move(always.center(), None, gpui::Modifiers::none());
    settle(cx);
    let tip = wb.update(cx, |t, _| {
        let asks = &t.live_mut().unwrap().model.permissions;
        let ask = asks.iter().find(|r| r.request_id == "r1").unwrap();
        crate::derive::always_covers(ask).unwrap()
    });
    assert!(tip.starts_with(&format!("always allow {tool} in this project: ")));
    let tip = format!("text-tip: {tip}");
    assert!(
        cx.debug_bounds(Box::leak(tip.into_boxed_str())).is_some(),
        "the whole"
    );
}

/// The smallest window: a limit's share stands in its card, and the form that has the keys is in
/// view, down to the sign-in command under a refusal of two lines.
#[gpui::test]
fn the_usage_page_shows_shares_and_the_form_in_the_smallest_window(cx: &mut TestAppContext) {
    let (w, h) = (crate::canvas::fit::MIN_W, crate::canvas::fit::MIN_H);
    let mut scene = menu_fixtures::load("hub-settings-add-account").unwrap();
    let Some(Overlay::Settings(s)) = &mut scene.overlay else {
        panic!("the settings");
    };
    let Page::Usage(page) = &mut s.page else {
        panic!("their usage page");
    };
    let long = "Claude and GPT models \u{b7} Current session";
    page.accounts[0].rows[0].label = long.into();
    let form = page.add.form.as_mut().unwrap();
    form.refused = Some("account Claude 2 already uses /home/me/projects/of-the-team ".repeat(2));
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(w), px(h)));
    cx.run_until_parked();
    // The page scrolls in the frame after the one that finds the form out of sight.
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let at = |cx: &mut gpui::VisualTestContext, s: &'static str| cx.debug_bounds(s).expect(s);
    let row = at(cx, "settings-usage-row-1-0");
    let share = at(cx, "settings-usage-share-1-0");
    assert!(share.right() < row.right(), "{share:?} in {row:?}");
    let (body, form) = (at(cx, "settings-body"), at(cx, "settings-account-form"));
    let command = at(cx, "settings-account-signin");
    assert!(command.bottom() < form.bottom(), "{command:?} in {form:?}");
    assert!(form.bottom() <= body.bottom(), "{form:?} in {body:?}");
}

/// A double click on "allow once" answers one request, not the one that takes its place too.
#[gpui::test]
fn a_double_click_answers_one_request(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    for click_count in [1, 2] {
        // The second press is on the button of the request that opened after the first.
        let at = center(cx, "wait-btn-y");
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count,
        });
        next_frame(cx);
        // The answered row folds away, and covers that button until it has.
        settle(cx, clerse_theme::motion::WAIT_LEAVE_FOLD.total_ms() + 60);
    }
    let held = wb.read_with(cx, |w, _| w.live_ref().unwrap().model.menu.held.len());
    assert_eq!(held, 1);
}

/// The wheel moved the list away from the cursor. A canvas that comes to the top gives the cursor's
/// another place, and the list stays where it is.
#[gpui::test]
fn a_canvas_that_moves_up_does_not_scroll_the_list(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu_with(cx, 16);
    cx.simulate_resize(size(px(1200.), px(420.)));
    cx.simulate_keystrokes("j k");
    next_frame(cx);
    let b = |cx: &mut gpui::VisualTestContext, sel| cx.debug_bounds(sel).expect(sel);
    let view = b(cx, "menu-main-scroll");
    wheel(cx, view.center(), 300.);
    let top = b(cx, "ws-row-0").top();
    wb.update(cx, |t, cx| {
        let m = &mut t.live_mut().unwrap().model;
        let mut last = m.projects.iter().find(|p| p.id == 1).unwrap().clone();
        last.restored_at = Some(i64::MAX);
        m.apply(clerse_protocol::Event::ProjectUpdated { project: last });
        t.sync(cx);
    });
    next_frame(cx);
    next_frame(cx);
    assert_eq!(b(cx, "ws-row-0").top(), top);
}
