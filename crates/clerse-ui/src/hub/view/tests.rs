use super::*;
use crate::fixtures::menu as menu_fixtures;
use crate::hub::live::KeyBtn;
use clerse_protocol::FolderChoice;
use gpui::{Modifiers, TestAppContext, px, size};

mod agents;

#[gpui::test]
fn the_sidebar_gives_way_as_the_window_narrows(cx: &mut TestAppContext) {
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
        let m = fit::menu_with(w, false, false);
        let main = cx.debug_bounds("menu-main-card").expect("main card");
        assert_eq!(main.size.width, px(m.main_w), "{w}");
        assert_eq!(main.origin.x + main.size.width, px(w - 16.), "{w}");
        let b = cx.debug_bounds("menu-sidebar").expect("sidebar");
        assert_eq!(b.size.width, px(sidebar_w), "{w}");
    }
}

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

#[gpui::test]
fn a_long_collection_name_leaves_its_count_in_the_row(cx: &mut TestAppContext) {
    let mut scene = menu_fixtures::load("hub-sidebar").unwrap();
    let side = &mut scene.screen.as_mut().unwrap().shell.sidebar;
    side.collections.truncate(1);
    side.collections[0].label = "Everything about the move to the new office".into();
    side.collections[0].count = Some(12);
    side.nav.clear();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let row = cx.debug_bounds("menu-collection-0").unwrap();
    let count = cx.debug_bounds("side-row-count").unwrap();
    assert!(count.right() <= row.right() - px(11.), "{count:?} {row:?}");
    assert!(count.size.width > px(10.), "both digits: {count:?}");
}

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
            if *c != Click::List {
                sink.borrow_mut().push(c.clone());
            }
        })
        .detach();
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
            sink.borrow_mut().push(c.clone());
        })
        .detach();
    });
    let at = cx.debug_bounds("hub-new-canvas").expect("drawn").center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert!(got.borrow().contains(&Click::New), "{:?}", got.borrow());
}

#[gpui::test]
fn the_sidebar_has_the_previews_measures(cx: &mut TestAppContext) {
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
        let (recent, archive) = (b(rows[0]), b(rows[1]));
        assert_eq!(recent.origin.y, px(recent_y), "{fixture}");
        assert_eq!(archive.origin.y, recent.origin.y + px(38.), "{fixture}");
        assert_eq!(
            b(rows[5]).origin.y + px(38.),
            daemon.origin.y + px(lift),
            "{fixture}"
        );
    }
}

fn wheel(cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>, by: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-by))),
        ..Default::default()
    });
    cx.run_until_parked();
}

fn next_frame(cx: &mut gpui::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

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

fn open_menu(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut gpui::VisualTestContext) {
    open_menu_with(cx, 2)
}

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
    let state = |s| Call::ProjectUpdateMany {
        updates: vec![clerse_protocol::ProjectPatch {
            project_id: 2,
            collection_id: None,
            state: Some(s),
        }],
    };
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
    cx.run_until_parked();
    let at = cx.debug_bounds("menu-toast").expect("toast drawn");
    let win = cx.update(|w, _| w.viewport_size());
    assert!((at.center().x - win.width / 2.).abs() < px(1.), "{at:?}");
    assert_eq!(at.origin.y + at.size.height, win.height - px(TOAST_BOTTOM));
    cx.simulate_keystrokes("ctrl-r");
    assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Archived)]);
    assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Menu);
}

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
    assert_eq!(cursor(&wb, cx), before);
    assert_eq!(before.0, View::Menu);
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

#[gpui::test]
fn a_row_dragged_onto_a_collection_icon_lights_it_and_drops_there(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    cx.simulate_keystrokes("[");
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

#[gpui::test]
fn a_click_moves_the_cursor_then_opens_across_the_day_headers(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.projects[0].created_at = crate::chat::live::unix_ms();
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

#[gpui::test]
fn bracket_and_the_chevron_collapse_the_sidebar_and_the_choice_is_saved(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    let file = std::env::temp_dir().join(format!("clerse-ui-prefs-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.load_prefs(file.clone());
    });
    let width = |cx: &mut gpui::VisualTestContext| {
        cx.debug_bounds("menu-sidebar").expect("sidebar").size.width
    };
    let saved = || crate::app::prefs::UiPrefs::load(&file).sidebar_collapsed;
    assert_eq!(width(cx), px(fit::SIDEBAR_W));
    cx.simulate_keystrokes("[");
    assert_eq!(width(cx), px(fit::SIDEBAR_ICONS_W));
    assert!(saved());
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
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    assert!(cx.debug_bounds("menu-bulge").is_none());
    let row = cx.debug_bounds("menu-icon-nav-1").expect("row").center();
    cx.simulate_mouse_move(row, None, Modifiers::default());
    bulge_out(cx);
    let b = cx.debug_bounds("menu-bulge").expect("bulge open");
    assert_eq!(b.origin.x + px(BULGE_LEAD), px(fit::SIDEBAR_ICONS_W));
    assert_eq!(b.size.height, px(BULGE_H + 2. * BULGE_FILLET));
    let onto = gpui::point(px(fit::SIDEBAR_ICONS_W + 20.), row.y);
    cx.simulate_mouse_move(onto, None, Modifiers::default());
    cx.run_until_parked();
    let hot = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            t.menu_view.as_ref().unwrap().read(cx).side_hot()
        })
    };
    assert_eq!(hot(&wb, cx), Some(SideItem::Nav(1)));
    let away = gpui::point(px(700.), px(500.));
    cx.simulate_mouse_move(away, None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(hot(&wb, cx), None);
}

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

#[gpui::test]
fn a_click_on_the_bulge_does_not_also_click_the_table_row_under_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    cx.simulate_keystrokes("[");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let got = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let sink = got.clone();
    let menu = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
    cx.update(|_, cx| {
        cx.subscribe(&menu, move |_, c: &Click, _| {
            sink.borrow_mut().push(c.clone());
        })
        .detach();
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
        let on = gpui::point(b.origin.x + px(BULGE_LEAD + 30.), b.center().y + px(15.));
        got.borrow_mut().clear();
        cx.simulate_click(on, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(*got.borrow(), [Click::Collection(row)], "row {row}");
        assert_eq!(
            status(&wb, cx).location,
            name,
            "row {row} shows its collection"
        );
    }
}

fn settle(cx: &mut gpui::VisualTestContext, ms: u64) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms + 40));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

fn bulge_out(cx: &mut gpui::VisualTestContext) {
    settle(cx, clerse_theme::motion::BULGE_OUT.ms);
}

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
    cx.simulate_keystrokes("w o r k [ d backspace backspace enter");
    assert_eq!(
        sent(&wb, cx),
        [Call::CollectionAdd {
            name: "work".into()
        }]
    );
    let sb = menu_scene(&wb, cx).screen.unwrap().shell.sidebar;
    assert_eq!((sb.name_field, sb.collapsed), (None, false));
    click_on(cx, "menu-add-collection");
    cx.simulate_keystrokes("x");
    click_on(cx, "menu-main-card");
    let sb = menu_scene(&wb, cx).screen.unwrap().shell.sidebar;
    assert_eq!(sb.name_field, None);
    assert!(sent(&wb, cx).is_empty());
}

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
    let (typed, drawn) = view.read_with(cx, |v, _| {
        let c = v.field_closing.as_ref().unwrap();
        (c.0.clone(), c.2.is_some())
    });
    assert_eq!((typed.typed.as_str(), drawn), ("x", true));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    assert_eq!(view.read_with(cx, |v, _| v.closing()), None, "slid away");
}

fn later(cx: &mut gpui::VisualTestContext, ms: u64) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

fn slow_click(cx: &mut gpui::VisualTestContext, sel: &'static str) {
    let at = center(cx, sel);
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, Modifiers::default());
    later(cx, 100);
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::default());
    later(cx, 1000);
}

#[gpui::test]
fn a_slow_click_beside_the_open_name_field_closes_it_and_counts(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    for (sel, location) in [
        ("menu-nav-1", "Archive"),
        ("menu-nav-0", "Recent"),
        ("menu-collection-0", "Inbox"),
        ("menu-collection-1", "Work"),
    ] {
        click_on(cx, "menu-new");
        cx.simulate_keystrokes("x");
        later(cx, 1000);
        assert!(cx.debug_bounds("menu-name-field").is_some(), "{sel}");
        slow_click(cx, sel);
        let shell = menu_scene(&wb, cx).screen.unwrap().shell;
        assert_eq!(shell.status.location, location);
        assert_eq!(shell.sidebar.name_field, None, "{sel}");
    }
    click_on(cx, "menu-add-collection");
    cx.simulate_keystrokes("x");
    later(cx, 1000);
    slow_click(cx, "menu-add-collection");
    let field = menu_scene(&wb, cx).screen.unwrap().shell.sidebar.name_field;
    let again = SideField {
        under: SideItem::AddCollection,
        typed: String::new(),
    };
    assert_eq!(field, Some(again), "the row under its own field counts too");
    assert!(sent(&wb, cx).is_empty(), "no project and no collection");
}

#[gpui::test]
fn only_a_press_beside_the_name_field_closes_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    collections(&wb, cx, &["Inbox", "Work"]);
    let typed = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
        let sidebar = menu_scene(wb, cx).screen.unwrap().shell.sidebar;
        sidebar.name_field.map(|f| f.typed)
    };
    let open = |cx: &mut gpui::VisualTestContext| {
        click_on(cx, "menu-new");
        cx.simulate_keystrokes("x");
        later(cx, 1000);
        ["menu-name-field", "menu-nav-1", "menu-main-card"].map(|sel| center(cx, sel))
    };
    let (left, right) = (gpui::MouseButton::Left, gpui::MouseButton::Right);
    let [field, archive, card] = open(cx);

    cx.simulate_mouse_down(archive, left, Modifiers::default());
    cx.simulate_mouse_up(field, left, Modifiers::default());
    assert_eq!(typed(&wb, cx).as_deref(), Some("x"), "let go in the field");
    cx.simulate_mouse_down(field, left, Modifiers::default());
    cx.simulate_mouse_up(archive, left, Modifiers::default());
    assert_eq!(typed(&wb, cx).as_deref(), Some("x"), "slipped out of it");
    cx.simulate_mouse_down(archive, left, Modifiers::default());
    cx.simulate_mouse_up(card, left, Modifiers::default());
    assert_eq!(typed(&wb, cx), None);
    let location = menu_scene(&wb, cx).screen.unwrap().shell.status.location;
    assert_eq!(location, "Recent", "no row was clicked");

    let [_, _, card] = open(cx);
    cx.simulate_mouse_down(card, right, Modifiers::default());
    assert_eq!(typed(&wb, cx), None, "another button closes it at once");

    open(cx);
    drag(cx, "ws-row-0", "menu-collection-1", true);
    assert_eq!(typed(&wb, cx), None);
    let moved = sent(&wb, cx);
    assert_eq!(moved.len(), 1, "the dragged canvas is filed: {moved:?}");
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
    cx.simulate_keystrokes("< <");
    assert!(sent(&wb, cx).is_empty());
    cx.simulate_keystrokes("d d");
    assert_eq!(sent(&wb, cx), [Call::CollectionDelete { collection_id: 2 }]);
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

#[gpui::test]
fn the_settings_sheet_keeps_its_size_and_shrinks_its_section_list(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-daemon").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    for (w, h, sheet_w, sheet_h, nav_w) in [
        (1600., 1000., 1120., 848., 236.),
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
            sink.borrow_mut().push(c.clone());
        })
        .detach();
    });
    for sel in ["settings-nav-1", "settings-nav-4", "settings-keys"] {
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
            sink.borrow_mut().push(c.clone());
        })
        .detach();
    });
    let at = cx.debug_bounds("keys-panel").expect("panel").center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(*got.borrow(), []);
    cx.simulate_click(gpui::point(px(300.), px(120.)), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(*got.borrow(), [Click::SheetKeys]);
}

fn clicks_of(
    view: &gpui::Entity<MenuView>,
    cx: &mut gpui::VisualTestContext,
) -> std::rc::Rc<std::cell::RefCell<Vec<Click>>> {
    let got = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let sink = got.clone();
    cx.update(|_, cx| {
        cx.subscribe(view, move |_, c: &Click, _| {
            sink.borrow_mut().push(c.clone());
        })
        .detach();
    });
    got
}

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
    cx.simulate_resize(size(px(900.), px(700.)));
    cx.run_until_parked();
    let row = cx.debug_bounds("settings-row-questions").expect("the row");
    let last = cx.debug_bounds("settings-questions-1").expect("its button");
    assert!(last.right() < row.right(), "{last:?} in {row:?}");
}

fn answers_about(paths: &[&str], answer: FolderChoice) -> (MenuScene, Vec<Click>) {
    use clerse_protocol::{Driver, FolderAnswered};
    let row = |path: &&str| FolderRow {
        name: path.rsplit('/').next().unwrap().into(),
        path: Some(path.to_string()),
        answered: FolderAnswered {
            project_id: 0,
            path: Some(path.to_string()),
            driver: Driver::Claude,
            answer,
        },
    };
    let rows: Vec<_> = paths.iter().map(row).collect();
    let clicks = rows.iter().map(|r| Click::Folder(r.answered.clone()));
    let clicks = clicks.collect();
    let mut scene = menu_fixtures::load("hub-settings-permissions").unwrap();
    let Some(Overlay::Settings(sheet)) = &mut scene.overlay else {
        panic!("no settings");
    };
    let Page::Permissions(page) = &mut sheet.page else {
        panic!("another page");
    };
    page.folders = rows;
    (scene, clicks)
}

#[gpui::test]
fn each_answer_about_a_repo_has_its_path_and_its_own_button_on_the_page(cx: &mut TestAppContext) {
    let long = "long-".repeat(12);
    let (scene, clicks) = answers_about(
        &["/code/api", "/work/api", &format!("/{long}/{long}")],
        FolderChoice::No,
    );
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    let got = clicks_of(&view, cx);
    for width in [1600., 640.] {
        cx.simulate_resize(size(px(width), px(1000.)));
        cx.run_until_parked();
        let page = cx.debug_bounds("settings-folders").expect("the part");
        let mut heights = vec![];
        for [row, path, button] in [
            [
                "settings-folder-0",
                "settings-folder-path-0",
                "settings-folder-answer-0",
            ],
            [
                "settings-folder-1",
                "settings-folder-path-1",
                "settings-folder-answer-1",
            ],
            [
                "settings-folder-2",
                "settings-folder-path-2",
                "settings-folder-answer-2",
            ],
        ] {
            let [row, path, button] = [row, path, button].map(|s| cx.debug_bounds(s).expect(s));
            assert!(row.right() < page.right(), "{width}: {row:?} in {page:?}");
            assert_eq!(button.right(), row.right() - px(8.), "{width}");
            assert!(path.top() > row.top() && path.bottom() < row.bottom());
            heights.push((row.size.height, path.size.height));
            assert!(path.size.width > px(40.), "{width}: {path:?}");
            assert!(
                path.right() <= button.left(),
                "{width}: {path:?}, {button:?}"
            );
            cx.simulate_click(button.center(), Modifiers::default());
            cx.run_until_parked();
        }
        assert_eq!(got.take(), clicks, "{width}");
        let [api, _, long] = heights[..] else {
            panic!("{heights:?}");
        };
        assert_eq!(api.0, px(52.));
        assert!(long.1 > api.1 * 2., "{width}: the path is cut: {long:?}");
    }
}

#[gpui::test]
fn a_press_on_a_folders_answer_never_ends_on_the_one_that_took_its_place(cx: &mut TestAppContext) {
    let (scene, clicks) = answers_about(&["/work/api"], FolderChoice::No);
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let got = clicks_of(&view, cx);
    let at = cx
        .debug_bounds("settings-folder-answer-0")
        .unwrap()
        .center();
    let left = gpui::MouseButton::Left;
    let other = FolderChoice::Yes;
    for (then, answer, says) in [
        ("/work/api", FolderChoice::No, clicks),
        ("/work/api", other, vec![]),
        ("/code/api", other, vec![]),
    ] {
        cx.simulate_mouse_down(at, left, Modifiers::default());
        let (scene, _) = answers_about(&[then], answer);
        view.update(cx, |v, cx| v.set_scene(scene, cx));
        cx.run_until_parked();
        cx.simulate_mouse_up(at, left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(got.take(), says, "{then} {answer:?}");
    }
}

#[gpui::test]
fn the_open_choice_picks_on_a_press_and_closes_on_one_outside(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-dropdown").unwrap();
    let (view, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let menu = cx.debug_bounds("choice-option-1").expect("option");
    let button = cx.debug_bounds("settings-when-button").expect("button");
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

#[gpui::test]
fn the_permissions_page_without_rules_says_nothing_yet(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-settings-norules").unwrap();
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings-rules-empty").is_some());
    assert!(cx.debug_bounds("settings-rule-3").is_none());
}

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

#[gpui::test]
fn only_the_cursor_row_shows_the_other_agents(cx: &mut TestAppContext) {
    let scene = menu_fixtures::load("hub-list-agents").unwrap();
    let rows: Vec<_> = scene.screen.as_ref().unwrap().main.table.rows().collect();
    assert!(rows[0].cursor && !rows[1].cursor);
    assert!(!rows[0].others.is_empty() && !rows[1].others.is_empty());
    let (_, cx) = cx.add_window_view(|_, _| MenuView::new(scene));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let pill = cx.debug_bounds("agents-pill").expect("pill");
    let row = cx.debug_bounds("ws-row-0").expect("row");
    assert_eq!(pill.size, size(px(29.), px(19.)));
    assert!(row.contains(&pill.origin) && row.contains(&pill.bottom_right()));
}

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

    cx.simulate_mouse_move(plot.center(), None, Modifiers::default());
    cx.run_until_parked();
    let tip = cx.debug_bounds("settings-cost-tip").expect("hover tip");
    assert_eq!(tip.size.width, px(256.));

    cx.simulate_mouse_move(gpui::point(px(10.), px(10.)), None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.local.cost_hover), None);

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
        opens: None,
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
    settle(cx, clerse_theme::motion::WAIT_IN.ms);
    let sheet = cx.debug_bounds("wait-sheet").expect("sheet drawn");
    let win = cx.update(|w, _| w.viewport_size());
    assert_eq!(sheet.size.width, px(waiting::width(f32::from(win.width))));
    let track = cx.debug_bounds("wait-bar").expect("track");
    assert_eq!(track.size.width, sheet.size.width - px(2.));
    let fill = f32::from(cx.debug_bounds("wait-bar-fill").expect("fill").size.width);
    let share = fill / f32::from(track.size.width);
    let least = 0.5 - opened.elapsed().as_secs_f32() / 60. - 0.013;
    assert!(
        (least..=0.505).contains(&share),
        "{share}, at least {least}"
    );
}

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
    let (o, w) = open_row(&wb, cx);
    assert!(!laid(cx, &o, w).long());
    assert!(
        (h(cx) - waiting::open_h(&o, &laid(cx, &o, w), true)).abs() < 1.,
        "{} vs {}",
        h(cx),
        waiting::open_h(&o, &laid(cx, &o, w), true)
    );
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

#[gpui::test]
fn a_lines_number_is_as_tall_as_its_code(cx: &mut TestAppContext) {
    let (_, cx) = open_waiting(cx);
    cx.simulate_keystrokes("j");
    cx.run_until_parked();
    let number = cx.debug_bounds("wait-number-1").expect("the script's");
    assert_eq!(f32::from(number.size.height), WAIT_CODE_LINE);
}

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
    let holds = (waiting::code_w(w) / (TYPE_MONO_CODE * 0.6)).floor();
    let rows = (command.chars().count() as f32 / holds).ceil();
    let pre = cx.debug_bounds("wait-pre").expect("pre");
    assert_eq!(f32::from(pre.size.height), rows * WAIT_CODE_LINE + 20.);
}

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
    let panel = cx.debug_bounds("keys-panel").expect("panel");
    cx.simulate_click(
        gpui::point(panel.center().x, panel.origin.y - px(10.)),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert!(!keys_up(&wb, cx));
}

#[test]
fn the_bar_drains_on_from_each_new_scene() {
    let at = |left_ms: u64| Countdown {
        request: "r1".into(),
        fraction: left_ms as f32 / 60_000.,
        left_ms,
    };
    let (first, later) = (at(30_000), at(29_600));
    let t = 400. / first.left_ms as f32;
    let full = 798.;
    let was = waiting::bar_w(full, first.fraction, t);
    assert!((was - waiting::bar_w(full, later.fraction, 0.)).abs() < 1e-3);
    assert_ne!(waiting::drain_id(&first), waiting::drain_id(&later));
    assert_eq!(waiting::bar_w(full, later.fraction, 1.), 0.);
    let other = Countdown {
        request: "r2".into(),
        ..first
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

#[gpui::test]
fn a_detail_breaks_between_words_and_a_word_too_long_for_a_row_in_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    let (_, w) = open_row(&wb, cx);
    let holds = ((w - 42.) / (TYPE_MONO_CODE * 0.6)).floor() as usize;
    let rows = |cx: &mut gpui::VisualTestContext, details: Vec<String>| {
        wb.update(cx, |t, cx| {
            let m = &mut t.live_mut().unwrap().model;
            let ask = m.permissions.iter_mut().find(|r| r.request_id == "r1");
            ask.unwrap().details = details;
            cx.notify();
        });
        cx.run_until_parked();
        let drawn = cx.debug_bounds("wait-details").expect("details drawn");
        (f32::from(drawn.size.height) / clerse_theme::tokens::WAIT_CODE_LINE).round()
    };
    let of_always = rows(cx, vec![]);
    let words = vec!["w".repeat(holds * 6 / 10); 5].join(" ");
    assert_eq!(rows(cx, vec![words]) - of_always, 5.);
    let word = "w".repeat(holds * 5 / 2);
    assert_eq!(rows(cx, vec![word]) - of_always, 3.);
}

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

#[gpui::test]
fn a_double_click_answers_one_request(cx: &mut TestAppContext) {
    let (wb, cx) = open_waiting(cx);
    for click_count in [1, 2] {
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
        settle(cx, clerse_theme::motion::WAIT_LEAVE_FOLD.total_ms() + 60);
    }
    let held = wb.read_with(cx, |w, _| w.live_ref().unwrap().model.menu.held.len());
    assert_eq!(held, 1);
}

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

fn letters_before_the_caret(
    cx: &mut gpui::VisualTestContext,
    field: &'static str,
    caret: u32,
    typed: &str,
) -> Vec<gpui::DrawnGlyph> {
    let row = cx.debug_bounds(field).expect(field);
    let (scale, all) = cx.update(|w, _| {
        let run = gpui::TextRun {
            len: typed.len(),
            font: gpui::font(ui_font()),
            color: color(caret),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text = SharedString::from(typed.to_string());
        let line = (w.text_system()).shape_line(text, px(TYPE_BODY), &[run], None);
        let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
        let inked = glyphs.filter(|g| !typed[g.index..].starts_with(' '));
        (w.scale_factor(), inked.map(|g| g.id).collect::<Vec<_>>())
    });
    let inside = |g: &gpui::DrawnGlyph| {
        let of_the_field = g.size == TYPE_BODY * scale;
        g.whole && of_the_field && row.contains(&g.at.map(|v| px(v / scale)))
    };
    let mut letters: Vec<_> = cx.glyphs().into_iter().filter(inside).collect();
    letters.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    let shown: Vec<_> = letters.iter().map(|g| g.glyph.1).collect();
    assert!(!shown.is_empty() && all.ends_with(&shown), "{typed:?}");

    let fill = format!("{:?}", gpui::Background::from(color(caret)));
    let scene = cx.scene();
    let mut carets = scene
        .iter()
        .filter(|l| l.contains(" quad ") && l.contains(&fill));
    let words: Vec<_> = carets.next().expect("a caret").split(' ').collect();
    assert_eq!(carets.next(), None, "one caret");
    assert_eq!(words[..3], words[4..7], "{typed:?}: the caret is whole");
    let behind = words[0].parse::<f32>().unwrap() - letters.last().unwrap().at.x;
    assert!(
        (0. ..TYPE_BODY * scale).contains(&behind),
        "{typed:?}: {behind}"
    );
    letters
}

fn with_fonts(cx: &mut TestAppContext) {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(clerse_theme::fonts::register);
}

#[gpui::test]
fn a_long_name_in_the_sidebar_shows_its_end_and_the_caret(cx: &mut TestAppContext) {
    with_fonts(cx);
    let (_wb, cx) = open_menu(cx);
    let (short, rest) = ("My plan", " and first thing with a löng name for it");
    for button in ["menu-new", "menu-add-collection"] {
        click_on(cx, button);
        cx.simulate_input(short);
        later(cx, 1000);
        let shown = |cx: &mut _, typed: &str| {
            letters_before_the_caret(cx, "menu-name-field", ACCENT_TEXT, typed)
        };
        let whole = shown(cx, short);
        assert_eq!(whole.len(), "Myplan".len(), "{button}");
        cx.simulate_input(rest);
        let end = shown(cx, &format!("{short}{rest}"));
        assert!(end.len() > 15, "{button}: the field is full");
        for _ in rest.chars() {
            cx.simulate_keystrokes("backspace");
        }
        assert_eq!(shown(cx, short), whole, "{button}: back at the left");
        cx.simulate_keystrokes("escape");
        later(cx, 1000);
    }
}

#[gpui::test]
fn a_long_filter_shows_its_end_and_the_caret(cx: &mut TestAppContext) {
    with_fonts(cx);
    let (_wb, cx) = open_menu(cx);
    click_on(cx, "menu-search");
    cx.simulate_input("alpha");
    later(cx, 1000);
    let shown =
        |cx: &mut _, typed: &str| letters_before_the_caret(cx, "menu-search", SEARCH_CARET, typed);
    let whole = shown(cx, "alpha");
    assert_eq!(whole.len(), 5);
    let rest = " and every other canvas about the move to the new office".repeat(2);
    cx.simulate_input(&rest);
    assert!(shown(cx, &format!("alpha{rest}")).len() > 40, "it is full");
    for _ in rest.chars() {
        cx.simulate_keystrokes("backspace");
    }
    assert_eq!(shown(cx, "alpha"), whole, "back at the left");
}
