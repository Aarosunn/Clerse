use super::requests::decision_of;
use super::sections::open_small;
use super::*;
use crate::canvas::fit::{self, BAR_DEPTH, BAR_LEN};
use std::time::Duration;

const ZOOM: f32 = 0.8;

fn two_chats(
    cx: &mut TestAppContext,
    head: NodeId,
    map: bool,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.ui.minimap = map;
        l.dirty = true;
    });
    incoming(&wb, cx, request("r1", 1));
    let grace = Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(grace);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(head));
        l.dirty = true;
    });
    land_rows(&wb, cx);
    (wb, cx)
}

fn put_under(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    thing: &'static str,
    at: Point<Pixels>,
) {
    let chat = rect_of(wb, cx, 1);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = ZOOM;
        t.camera.pan = point(200. - chat.x * ZOOM, 200. - chat.y * ZOOM);
    });
    draw(cx);
    for _ in 0..3 {
        let from = cx.debug_bounds(thing).unwrap_or_else(|| panic!("{thing}"));
        let by = (at - from.center()).map(f32::from);
        wb.update(cx, |t, _| t.camera.pan += by);
        land_rows(wb, cx);
    }
    let now = cx.debug_bounds(thing).unwrap();
    assert!(now.contains(&at), "{thing} is at {at:?}: {now:?}");
    sent(wb, cx);
}

fn chats(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> (Vec<Call>, Option<NodeId>, Vec<WinId>) {
    let calls = goes_out(wb, cx);
    wb.read_with(cx, |t, _| {
        let open = t.scene.windows.iter().map(|w| w.id).collect();
        (calls, t.live_ref().unwrap().model.selected, open)
    })
}

const THINGS: [(&str, NodeId); 4] = [
    ("allow once", 2),
    ("win-mode-frame-1", 2),
    ("win-close-frame-1", 2),
    ("win-1", 4),
];

fn drawn_as(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    thing: &'static str,
) -> &'static str {
    match thing {
        "allow once" => decision_of(wb, cx, "r1", "y"),
        _ => thing,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shows {
    zoom: f32,
    focus: bool,
    map: bool,
}

fn shows(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Shows {
    wb.read_with(cx, |t, _| Shows {
        zoom: t.target_camera().zoom,
        focus: t.scene.focus,
        map: t.scene.minimap,
    })
}

#[gpui::test]
fn a_click_on_a_bar_reaches_nothing_under_it(cx: &mut TestAppContext) {
    let c = chrome::canvas_rect(1600., 1000.);
    let bar_end = point(
        px(c.x + fit::popout_start(c, BAR_LEN) + 5.),
        px(c.y + c.h - BAR_DEPTH / 2.),
    );
    let corner = point(px(c.x + c.w - 4.), px(c.y + c.h - 4.));
    let same = |map| Shows {
        zoom: ZOOM,
        focus: false,
        map,
    };
    let (shut, open) = (same(false), same(true));
    let places = [
        (
            "bar-Focus",
            None,
            Shows {
                focus: true,
                ..shut
            },
        ),
        ("bar-ZoomOut", None, Shows { zoom: 0.7, ..shut }),
        ("bar-ZoomReset", None, Shows { zoom: 1., ..shut }),
        ("bar-ZoomIn", None, Shows { zoom: 0.9, ..shut }),
        ("the end of the bar", Some(bar_end), shut),
        ("minimap-open", None, open),
        ("minimap-hide", None, shut),
        ("the corner of the open map", Some(corner), open),
    ];
    for (thing, selected) in THINGS {
        let (wb, cx) = two_chats(cx, selected, false);
        let drawn = drawn_as(&wb, cx, thing);
        for (place, at, after) in places {
            wb.update(cx, |t, _| {
                let l = t.live_mut().unwrap();
                l.ui.minimap = place == "minimap-hide" || at == Some(corner);
                l.ui.focus = false;
                l.dirty = true;
            });
            draw(cx);
            let at = at.unwrap_or_else(|| cx.debug_bounds(place).expect(place).center());
            put_under(&wb, cx, drawn, at);
            let before = chats(&wb, cx);
            click(cx, at);
            draw(cx);
            assert_eq!(chats(&wb, cx), before, "{place} over {thing}");
            assert_eq!(shows(&wb, cx), after, "{place} over {thing}");
        }
        let free = point(px(700.), px(500.));
        put_under(&wb, cx, drawn, free);
        click(cx, free);
        let (calls, now, _) = chats(&wb, cx);
        let did = match thing {
            "allow once" => matches!(calls[..], [Call::PermissionRespond { .. }]),
            "win-mode-frame-1" => matches!(calls[..], [Call::ChatSetMode { .. }]),
            "win-close-frame-1" => !calls.is_empty(),
            _ => now != Some(selected),
        };
        assert!(did, "a click on {thing} itself: {calls:?}");
    }
}

const OVER: [&str; 4] = ["crumb-thread", "bar-ZoomIn", "minimap-open", "rail-Keys"];

#[gpui::test]
fn a_drag_let_go_over_a_bar_ends_there(cx: &mut TestAppContext) {
    let m = Modifiers::default();
    for bar in OVER {
        let (wb, cx) = open_small(cx);
        let over = cx.debug_bounds(bar).expect(bar).center();
        let title = cx
            .debug_bounds("section-title")
            .expect("the title")
            .center();
        drag_by(cx, title, over - title);
        assert_eq!(sections_saved(&sent(&wb, cx)).len(), 1, "{bar}: saved");
        assert!(!wb.read_with(cx, |t, _| t.pointer_holds()), "{bar}");

        let empty = point(px(1200.), px(500.));
        for button in [MouseButton::Left, MouseButton::Middle] {
            let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.pan);
            let start = pan(cx);
            cx.simulate_mouse_move(empty, None, m);
            cx.simulate_mouse_down(empty, button, m);
            cx.simulate_mouse_move(over, button, m);
            cx.simulate_mouse_up(over, button, m);
            assert_ne!(pan(cx), start, "{bar}: {button:?} pans");
            assert!(
                !wb.read_with(cx, |t, _| t.pointer_holds()),
                "{bar}: {button:?}"
            );
        }
    }
}

#[gpui::test]
fn the_view_in_the_map_let_go_over_a_bar_stays(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx, 4, true);
    let m = Modifiers::default();
    let map = cx.debug_bounds("minimap-hide").unwrap().center() + point(px(-60.), px(60.));
    for bar in ["crumb-thread", "bar-ZoomIn"] {
        let over = cx.debug_bounds(bar).expect(bar).center();
        cx.simulate_mouse_move(map, None, m);
        cx.simulate_mouse_down(map, MouseButton::Left, m);
        assert!(wb.read_with(cx, |t, _| t.map_drag.is_some()), "{bar}: held");
        cx.simulate_mouse_move(over, MouseButton::Left, m);
        cx.simulate_mouse_up(over, MouseButton::Left, m);
        assert!(wb.read_with(cx, |t, _| t.map_drag.is_none()), "{bar}");
    }
}

#[gpui::test]
fn a_double_click_on_a_hub_row_presses_no_bar(cx: &mut TestAppContext) {
    for bar in ["crumb-thread", "bar-ZoomIn", "minimap-open"] {
        let (wb, cx) = two_chats(cx, 4, false);
        let before = shows(&wb, cx);
        wb.update(cx, |t, _| t.came_by_click = true);
        let at = cx.debug_bounds(bar).expect(bar).center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(shows(&wb, cx), before, "{bar}");
        assert_eq!(wb.read_with(cx, |t, _| t.switcher), None, "{bar}");
    }
}

#[gpui::test]
fn the_wheel_over_a_bar_still_pans(cx: &mut TestAppContext) {
    for bar in ["bar-ZoomIn", "minimap-open"] {
        let (wb, cx) = open_small(cx);
        let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.pan);
        let (at, before) = (cx.debug_bounds(bar).expect(bar).center(), pan(cx));
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(-30.), px(-50.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
        let by = pan(cx) - before;
        assert_eq!((by.x.round(), by.y.round()), (-30., -50.), "{bar}");
    }
}

#[gpui::test]
fn a_bar_saves_the_name_and_leaves_the_text_box(cx: &mut TestAppContext) {
    for bar in ["bar-ZoomIn", "bar-Focus", "minimap-open", "minimap-hide"] {
        let (wb, cx) = two_chats(cx, 2, bar == "minimap-hide");
        cx.update(|w, _| w.activate_window());
        wb.update_in(cx, |t, w, cx| t.start_rename(1, w, cx));
        draw(cx);
        cx.simulate_input("Fresh");
        sent(&wb, cx);
        click_on(cx, bar);
        draw(cx);
        let calls = goes_out(&wb, cx);
        let named = |c: &Call| matches!(c, Call::ChatUpdate { title: Some(t), .. } if t == "Fresh");
        assert!(calls.iter().any(named), "{bar}: {calls:?}");

        wb.update_in(cx, super::super::Workbench::focus_composer);
        draw(cx);
        assert!(wb.update_in(cx, |t, w, cx| t.input.read(cx).focus.is_focused(w)));
        let bar = match bar {
            "minimap-open" => "minimap-hide",
            "minimap-hide" => "minimap-open",
            _ => bar,
        };
        click_on(cx, bar);
        assert!(wb.update_in(cx, |t, w, _| t.focus.is_focused(w)), "{bar}");
    }
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>, click_count: usize) {
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at, None, modifiers);
    cx.simulate_event(MouseDownEvent {
        button,
        position: at,
        modifiers,
        click_count,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        button,
        position: at,
        modifiers,
        click_count,
    });
    draw(cx);
}

#[derive(Clone, Copy, Debug)]
enum ChromePlace {
    Bar,
    MapTab,
    MapPicture,
    MapEdge,
}

use ChromePlace::{Bar, MapEdge, MapPicture, MapTab};

impl ChromePlace {
    fn open(
        self,
        cx: &mut TestAppContext,
    ) -> (Entity<Workbench>, &mut VisualTestContext, Point<Pixels>) {
        let (wb, cx) = two_chats(cx, 2, matches!(self, MapPicture | MapEdge));
        let c = chrome::canvas_rect(1600., 1000.);
        let at = match self {
            Bar => point(
                px(c.x + fit::popout_start(c, BAR_LEN) + 5.),
                px(c.y + c.h - BAR_DEPTH / 2.),
            ),
            MapTab => cx.debug_bounds("minimap-open").unwrap().center(),
            MapPicture => {
                cx.debug_bounds("minimap-hide").unwrap().center() + point(px(-60.), px(60.))
            }
            MapEdge => point(px(c.x + c.w - 4.), px(c.y + c.h - 4.)),
        };
        (wb, cx, at)
    }
}

#[gpui::test]
fn a_press_on_empty_chrome_saves_the_chat_name(cx: &mut TestAppContext) {
    for place in [Bar, MapPicture, MapEdge] {
        let (wb, cx, at) = place.open(cx);
        cx.update(|w, _| w.activate_window());
        wb.update_in(cx, |t, w, cx| t.start_rename(1, w, cx));
        draw(cx);
        cx.simulate_input("Fresh");
        sent(&wb, cx);
        let pan = wb.read_with(cx, |t, _| t.target_camera().pan);
        press(cx, at, 1);
        assert_eq!(
            goes_out(&wb, cx),
            vec![Call::ChatUpdate {
                node_id: 1,
                title: Some("Fresh".into()),
                tab_named: Some(true),
                description: None,
                by: clerse_protocol::Author::Owner,
                collection: None,
                state: None,
            }],
            "{place:?}"
        );
        assert!(
            wb.update_in(cx, |t, w, _| t.renaming.is_none() && t.focus.is_focused(w)),
            "{place:?}"
        );
        assert_eq!(
            wb.read_with(cx, |t, _| t.target_camera().pan) != pan,
            matches!(place, MapPicture),
            "{place:?}"
        );
    }
}

#[gpui::test]
fn a_press_on_empty_chrome_saves_the_chat_description(cx: &mut TestAppContext) {
    for place in [Bar, MapPicture, MapEdge] {
        let (wb, cx, at) = place.open(cx);
        cx.update(|w, _| w.activate_window());
        let mut chat = node(1, None, Role::User);
        chat.content.description = Some("Notes".into());
        chat.content.described_by = Some(clerse_protocol::Author::Owner);
        turn_ends(&wb, cx, Event::NodeUpdated { node: chat });
        wb.update_in(cx, |t, w, cx| t.start_about_edit(1, w, cx));
        draw(cx);
        cx.simulate_input(" revised");
        sent(&wb, cx);
        press(cx, at, 1);
        assert_eq!(
            goes_out(&wb, cx),
            vec![Call::ChatUpdate {
                node_id: 1,
                title: None,
                tab_named: None,
                description: Some("Notes revised".into()),
                by: clerse_protocol::Author::Owner,
                collection: None,
                state: None,
            }],
            "{place:?}"
        );
        assert!(
            wb.update_in(cx, |t, w, _| t.about_edit.is_none()
                && t.focus.is_focused(w)),
            "{place:?}"
        );
    }
}

#[gpui::test]
fn a_file_dropped_on_chrome_is_attached_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "A note").unwrap();
    for place in [Bar, MapTab, MapPicture, MapEdge] {
        let (wb, cx, position) = place.open(cx);
        let paths = gpui::ExternalPaths(vec![file.clone()].into());
        cx.simulate_event(gpui::FileDropEvent::Entered { position, paths });
        cx.simulate_event(gpui::FileDropEvent::Pending { position });
        cx.simulate_event(gpui::FileDropEvent::Submit { position });
        draw(cx);
        wb.read_with(cx, |t, _| {
            assert_eq!(
                t.live_ref().unwrap().model.attachments,
                vec![clerse_protocol::AttachmentInput {
                    kind: clerse_protocol::AttachmentKind::File,
                    name: "notes.txt".into(),
                    media_type: None,
                    data: "A note".into(),
                    upload: None
                }],
                "{place:?}"
            );
            assert_eq!(t.newest_drop, 1, "{place:?}");
        });
    }
}

fn hub(wb: &Entity<Workbench>, cx: &mut VisualTestContext, open: impl FnOnce(&mut Model)) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.view = View::Menu;
        open(&mut l.model);
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    opened(cx);
}

#[gpui::test]
fn the_second_press_after_the_hub_opened_the_canvas_presses_no_bar(cx: &mut TestAppContext) {
    for (way, bar) in [
        ("ws-row-0", "crumb-thread"),
        ("ws-row-0", "bar-ZoomIn"),
        ("menu-canvas", "crumb-thread"),
        ("menu-canvas", "bar-ZoomIn"),
        ("menu-canvas", "minimap-open"),
    ] {
        let (wb, cx) = two_chats(cx, 4, false);
        let at = cx.debug_bounds(bar).expect(bar).center();
        hub(&wb, cx, |_| {});
        let from = cx.debug_bounds(way).expect(way).center();
        press(cx, from, 1);
        assert_eq!(view_of(&wb, cx), View::Canvas, "{way}");
        let seen = |cx: &mut VisualTestContext| {
            let title = wb.read_with(cx, |t, _| (t.switcher, t.renaming.is_some()));
            (shows(&wb, cx), title)
        };
        let before = seen(cx);
        press(cx, at, 2);
        assert_eq!(seen(cx), before, "{way}, {bar}: the second press");
        press(cx, at, 1);
        assert_ne!(seen(cx), before, "{way}, {bar}: the next click");
    }
}

#[gpui::test]
fn the_hub_hears_the_second_press_of_a_double_click(cx: &mut TestAppContext) {
    use crate::hub::live::{Editing, open_settings};
    use crate::hub::model::Section;
    let (wb, cx) = two_chats(cx, 4, false);
    hub(&wb, cx, |m| {
        open_settings(&mut m.menu, Some(Section::Usage));
    });
    let name = "settings-account-name-1";
    let at = cx.debug_bounds(name).expect(name).center();
    press(cx, at, 1);
    press(cx, at, 2);
    let editing = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.editing);
    assert_eq!(editing, Editing::Account(1));
}
