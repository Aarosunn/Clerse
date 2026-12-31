use super::sections::{open_new_chat, open_small};
use super::*;
use clerse_protocol::{ErrorCode, RpcError};

fn off(id: NodeId, off_canvas: bool) -> clerse_protocol::Node {
    let mut root = said(id, None, Role::User, "an older chat");
    root.content.off_canvas = off_canvas;
    root
}

fn two_chats(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    heard(&wb, cx, off(20, false));
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.select(Some(2));
        t.live_mut().unwrap().dirty = true;
    });
    camera_saved(&wb, cx);
    (wb, cx)
}

fn heard(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node: clerse_protocol::Node) {
    let updated = ServerMsg::event(Event::NodeUpdated { node });
    incoming(wb, cx, Incoming::msg(updated));
    draw(cx);
}

fn view(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (String, Rect) {
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    draw(cx);
    (
        wb.read_with(cx, |t, _| format!("{:?}", t.camera)),
        rect_of(wb, cx, 1),
    )
}

fn refuse(wb: &Entity<Workbench>, cx: &mut VisualTestContext, call: &Call) {
    let no = RpcError::new(ErrorCode::CanvasFull, "the canvas is full: 5 work");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, Err(no));
            l.send_all(next);
        });
    });
    draw(cx);
}

#[gpui::test]
fn a_chat_that_leaves_or_comes_back_moves_neither_the_view_nor_the_chat_in_it(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = two_chats(cx);
    let before = view(&wb, cx);
    let shown = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.scene.windows.iter().any(|w| w.id == 20))
    };
    for off_canvas in [true, false] {
        heard(&wb, cx, off(20, off_canvas));
        assert_eq!(view(&wb, cx), before, "off: {off_canvas}");
        assert_eq!(shown(&wb, cx), !off_canvas);
    }
}

fn five_chats_with_the_fourth_open(
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    for id in [20, 30, 40, 50] {
        heard(&wb, cx, said(id, None, Role::User, "a chat"));
    }
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.select(Some(40));
        t.live_mut().unwrap().dirty = true;
    });
    camera_saved(&wb, cx);
    (wb, cx)
}

fn first_chat(off_canvas: bool) -> clerse_protocol::Node {
    let mut root = node(1, None, Role::User);
    root.content.off_canvas = off_canvas;
    root
}

fn look_at_the_fourth(wb: &Entity<Workbench>, cx: &mut VisualTestContext, top: f32, zoom: f32) {
    let chat = rect_of(wb, cx, 40);
    wb.update(cx, |t, cx| {
        t.glide = None;
        t.camera.zoom = zoom;
        t.camera.pan = point(500. - chat.x * zoom, top - chat.y * zoom);
        cx.notify();
    });
    draw(cx);
}

#[gpui::test]
fn the_open_chat_stays_where_it_is_when_an_older_one_leaves_or_comes_back(cx: &mut TestAppContext) {
    let (wb, cx) = five_chats_with_the_fourth_open(cx);
    for (looks, top, zoom) in [
        ("whole, its title well below the top bar", 150., 0.8),
        ("larger than the window, its title out of sight", -200., 1.5),
    ] {
        look_at_the_fourth(&wb, cx, top, zoom);
        let (seen, on_canvas) = (place(cx, "chat-section-40"), rect_of(&wb, cx, 40));
        heard(&wb, cx, first_chat(true));
        assert!(rect_of(&wb, cx, 40).y < on_canvas.y, "it moved up: {looks}");
        assert_near(place(cx, "chat-section-40"), seen, looks);
        heard(&wb, cx, first_chat(false));
        assert_eq!(rect_of(&wb, cx, 40), on_canvas);
        assert_near(place(cx, "chat-section-40"), seen, looks);
    }
}

fn assert_near(is: gpui::Bounds<Pixels>, was: gpui::Bounds<Pixels>, looks: &str) {
    let by = is.origin - was.origin;
    assert!(
        by.x.abs() <= px(1.) && by.y.abs() <= px(1.) && is.size == was.size,
        "{looks}: {was:?} became {is:?}"
    );
}

#[gpui::test]
fn the_view_after_full_screen_has_the_open_chat_where_it_was_though_an_older_one_left(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = five_chats_with_the_fourth_open(cx);
    look_at_the_fourth(&wb, cx, 150., 0.8);
    let seen = place(cx, "chat-section-40");
    let turn = |cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(40), w, cx));
        draw(cx);
    };
    turn(cx);
    assert!(wb.read_with(cx, |t, _| t.scene.is_expanded()));
    heard(&wb, cx, first_chat(true));
    turn(cx);
    assert!(!wb.read_with(cx, |t, _| t.scene.is_expanded()));
    assert_near(place(cx, "chat-section-40"), seen, "after full screen");
}

#[gpui::test]
fn the_view_stays_when_the_open_chat_is_out_of_sight_or_something_is_held(cx: &mut TestAppContext) {
    let (wb, cx) = five_chats_with_the_fourth_open(cx);
    tool_ran(&wb, cx, "a", "Read", json!({"file_path": "/w/a.rs"}));
    let mut view = a_view(1, tool_item(&wb, cx, 0));
    let chat = rect_of(&wb, cx, 40);
    view.node_id = Some(40);
    view.place = Some(clerse_protocol::ViewPlace {
        x: f64::from(chat.x) + 1000.,
        y: f64::from(chat.y),
        w: 400.,
        h: 300.,
    });
    view_answer(&wb, cx, view);
    let (none, left) = (Modifiers::default(), MouseButton::Left);
    let leaves = |cx: &mut VisualTestContext, looks: &str| {
        let chat = rect_of(&wb, cx, 40);
        let pan = wb.read_with(cx, |t, _| t.camera.pan);
        heard(&wb, cx, first_chat(true));
        assert!(rect_of(&wb, cx, 40).y < chat.y, "it moved up: {looks}");
        assert_eq!(wb.read_with(cx, |t, _| t.camera.pan), pan, "{looks}");
        heard(&wb, cx, first_chat(false));
    };
    look_at_the_fourth(&wb, cx, 1100., 0.5);
    leaves(cx, "under the window");

    look_at_the_fourth(&wb, cx, 300., 0.5);
    let chat = rect_of(&wb, cx, 40);
    let title = super::sections::screen(&wb, cx, (chat.x + 30., chat.y - 28.));
    cx.simulate_mouse_move(title, None, none);
    cx.simulate_mouse_down(title, left, none);
    assert!(wb.read_with(cx, |t, _| t.win_hold.is_some()));
    leaves(cx, "its title is held");
    cx.simulate_mouse_up(title, left, none);
    assert!(wb.read_with(cx, |t, _| t.win_hold.is_none()));

    look_at_the_fourth(&wb, cx, 200., 0.5);
    let card = super::windows::head_of(cx, crate::viewer::view_win(1)).center();
    cx.simulate_mouse_move(card, None, none);
    cx.simulate_mouse_down(card, left, none);
    cx.simulate_mouse_move(card + point(px(6.), px(0.)), left, none);
    let hand = wb.read_with(cx, |t, _| (t.in_hand(), t.scene.selected));
    assert_eq!(hand, (true, Some(40)));
    leaves(cx, "a card is in the hand");
}

#[gpui::test]
fn the_view_stays_when_someone_puts_the_open_chat_elsewhere(cx: &mut TestAppContext) {
    let (wb, cx) = five_chats_with_the_fourth_open(cx);
    look_at_the_fourth(&wb, cx, 300., 0.5);
    let pan = wb.read_with(cx, |t, _| t.camera.pan);
    let first = rect_of(&wb, cx, 40).y;
    let mut at = wb.read_with(cx, |t, _| {
        let sections = &t.live_ref().unwrap().sections;
        let fourth = sections.iter().find(|s| s.layout.root == 40);
        fourth.unwrap().layout.clone()
    });
    for (down, what) in [
        (60., "put there"),
        (120., "put elsewhere"),
        (0., "taken back"),
    ] {
        at.y += f64::from(first + down - rect_of(&wb, cx, 40).y);
        let placed = if down > 0. { vec![at.clone()] } else { vec![] };
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.layout.as_mut().unwrap().sections = placed;
            l.dirty = true;
        });
        draw(cx);
        assert_eq!(rect_of(&wb, cx, 40).y, first + down, "{what}");
        assert_eq!(wb.read_with(cx, |t, _| t.camera.pan), pan, "{what}");
    }
}

#[gpui::test]
fn every_kept_view_goes_along_with_the_open_chat(cx: &mut TestAppContext) {
    use crate::canvas::camera::{Ease, Glide};
    let (wb, cx) = five_chats_with_the_fourth_open(cx);
    let cam = |y: f32, zoom: f32| ((7., y), zoom);
    wb.update(cx, |t, _| {
        t.camera = Camera {
            pan: point(7., 10.),
            zoom: 0.5,
        };
        t.key_pan.goal = Some((3., 40.));
        t.glide = Some(Glide {
            from: cam(20., 0.5),
            to: cam(30., 2.),
            start_ms: 0.,
            dur_ms: 1.,
            ease: Ease::Standard,
        });
        t.keep_side_view();
        t.left_slide = t.side_view;
        t.go_along((0., -100.));
        assert_eq!((t.camera.pan, t.camera.zoom), (point(7., 60.), 0.5));
        assert_eq!(t.key_pan.goal, Some((3., 90.)));
        let glide = t.glide.unwrap();
        assert_eq!((glide.from, glide.to), (cam(70., 0.5), cam(230., 2.)));
        for slide in [t.left_slide, t.side_view] {
            assert_eq!(slide.unwrap().back(cam(230., 2.)), Some(cam(230., 2.)));
        }

        t.expanded = Some(crate::canvas::expand::Expand {
            win: 40,
            rect: t.scene.windows[0].rect,
            camera: cam(10., 0.5),
            arriving: true,
        });
        let glide = t.glide;
        t.go_along((0., -100.));
        assert_eq!(t.expanded.unwrap().camera, cam(60., 0.5));
        assert_eq!((t.camera.pan, t.glide), (point(7., 60.), glide));
    });
}

#[gpui::test]
fn a_new_chat_without_room_leaves_the_view_and_says_why_in_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    let before = view(&wb, cx);
    click_on(cx, "rail-New");
    click_on(cx, "add-row-0");
    let calls = sent(&wb, cx);
    let [made @ Call::BranchCreate { .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    cx.simulate_input("keep these words");
    refuse(&wb, cx, made);
    assert_eq!(view(&wb, cx), before);
    wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        assert_eq!(m.live_selected(), Some(2));
        assert_eq!(m.status, "The canvas is full: 5 work");
        assert!(!m.status_is_error());
    });
    assert_eq!(box_text(&wb, cx), "keep these words");
}

fn check_full_canvas_under_new_chat(cx: &mut TestAppContext, draft: &str) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_new_chat(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = None;
        l.dirty = true;
    });
    draw(cx);
    if !draft.is_empty() {
        click_on(cx, "composer-box");
        cx.simulate_input(draft);
        draw(cx);
    }
    let before = place(cx, "composer-box");
    assert!(cx.debug_bounds("composer-status").is_none());
    click_on(cx, "rail-New");
    click_on(cx, "add-row-0");
    let calls = sent(&wb, cx);
    let [made @ Call::BranchCreate { .. }] = &calls[..] else {
        panic!("{calls:?}");
    };
    let why = "the canvas is full: 5 are pinned. Wait, or unpin or close a chat.";
    let no = RpcError::new(ErrorCode::CanvasFull, why);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(made, Err(no));
            l.send_all(next);
        });
    });

    let words = "The canvas is full: 5 are pinned. Wait, or unpin or close a chat.";
    assert_eq!(super::refused::told(&wb, cx).as_deref(), Some(words));
    let line = place(cx, "composer-status");
    assert!(line.top() > before.bottom(), "{line:?} {before:?}");
    assert_eq!(place(cx, "composer-box"), before);
    assert_eq!(box_text(&wb, cx), draft);
    assert_eq!(
        super::refused::inks(cx, "composer-status").len(),
        super::refused::letters(cx, words)
    );
}

#[gpui::test]
fn full_canvas_under_new_chat_with_an_empty_box(cx: &mut TestAppContext) {
    check_full_canvas_under_new_chat(cx, "");
}

#[gpui::test]
fn full_canvas_under_new_chat_with_a_typed_draft(cx: &mut TestAppContext) {
    check_full_canvas_under_new_chat(cx, "Keep these words");
}

#[gpui::test]
fn news_of_two_lines_stands_under_the_box_of_a_new_chat_one_under_the_other(
    cx: &mut TestAppContext,
) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_new_chat(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = None;
        l.dirty = true;
    });
    draw(cx);
    let the_box = place(cx, "composer-box");
    let [wiped, left] = ["chat wiped", "\"Chat 3\" left the canvas"];
    let mut says = |words: String| {
        let news = clerse_theme::components::Tone::News;
        let window = wb.read_with(cx, |t, _| t.windows.values().next().unwrap().clone());
        window.update(cx, |w, cx| {
            w.status = Some((words, news));
            cx.notify();
        });
        draw(cx);
        assert_eq!(place(cx, "composer-box"), the_box, "the box stays");
        place(cx, "composer-status")
    };
    let first = says(wiped.into());
    let last = says(format!("{wiped}\n{left}"));
    assert!(last.top() >= first.bottom(), "{last:?} {first:?}");
    assert_eq!(
        super::refused::inks(cx, "composer-status").len(),
        super::refused::letters(cx, left)
    );
}

pub(super) fn canvas_says(wb: &Entity<Workbench>, cx: &mut VisualTestContext, pinned: bool) {
    let canvas = clerse_protocol::CanvasChats {
        project_id: 1,
        chats: vec![clerse_protocol::CanvasChat {
            chat_id: 1,
            folder_id: 1,
            pinned,
            used_at: 0,
            number: None,
            place: None,
        }],
    };
    let now = ServerMsg::event(Event::CanvasChatsUpdated { canvas });
    incoming(wb, cx, Incoming::msg(now));
    draw(cx);
}

fn one_chat(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_small(cx);
    canvas_says(&wb, cx, false);
    (wb, cx)
}

fn to_pin(node_id: NodeId, pinned: bool) -> Call {
    Call::CanvasPin { node_id, pinned }
}

fn place(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Bounds<Pixels> {
    let at = cx.debug_bounds(selector);
    at.unwrap_or_else(|| panic!("{selector} is drawn"))
}

pub(super) fn titled(wb: &Entity<Workbench>, cx: &mut VisualTestContext, title: &str) {
    let mut root = node(1, None, Role::User);
    root.content.title = Some(title.into());
    heard(wb, cx, root);
}

#[gpui::test]
fn the_pin_in_the_round_menu_pins_its_chat_and_u_takes_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    assert!(
        cx.debug_bounds("section-pin").is_none(),
        "the canvas is not read yet"
    );
    for pinned in [false, true] {
        canvas_says(&wb, cx, pinned);
        crate::popups::radial::tests::open_left(&wb, cx);
        assert!(cx.debug_bounds("radial-history").is_some());
        assert!(
            cx.debug_bounds("radial-pin").is_none(),
            "it left the round menu for the section's tab"
        );
        camera_saved(&wb, cx);
        click_on(cx, "section-pin");
        assert_eq!(sent(&wb, cx), [to_pin(1, !pinned)]);
        cx.simulate_keystrokes("escape u");
        assert_eq!(sent(&wb, cx), [to_pin(1, pinned)]);
    }
}

#[gpui::test]
fn the_pin_stands_right_of_the_title_in_the_middle_of_the_tab(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(cx);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let (title, section) = (place(cx, "section-title"), place(cx, "chat-section-1"));
    let pin = place(cx, "section-pin-off");
    let gap = f32::from(pin.left() - title.right()) / zoom;
    assert!((5. ..10.).contains(&gap), "{gap}");
    let middle = section.top() - px(clerse_theme::tokens::SECTION_TAB / 2. * zoom);
    assert!((pin.center().y - middle).abs() < px(0.6), "{pin:?}");
    let height = f32::from(pin.size.height) / zoom;
    assert!((10. ..=14.).contains(&height), "as the letters: {height}");
}

#[gpui::test]
fn the_pin_says_what_a_click_does_and_shows_at_once_that_it_is_pinned(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(cx);
    let at = place(cx, "section-pin").center();
    let points_at_it = |cx: &mut VisualTestContext, tip| {
        cx.simulate_mouse_move(point(px(1500.), px(900.)), None, Modifiers::default());
        draw(cx);
        assert!(cx.debug_bounds(tip).is_none(), "{tip} is not drawn yet");
        cx.simulate_mouse_move(at, None, Modifiers::default());
        assert_eq!(cx.cursor_style(), gpui::CursorStyle::PointingHand);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        draw(cx);
        assert!(cx.debug_bounds(tip).is_some(), "{tip}");
    };
    points_at_it(cx, "text-tip: Keep on the canvas");
    assert!(cx.debug_bounds("section-pin-on").is_none());
    canvas_says(&wb, cx, true);
    let on = place(cx, "section-pin-on").center();
    assert!((on - at).magnitude() < 1., "{on:?} {at:?}");
    points_at_it(cx, "text-tip: Unpin");
}

#[gpui::test]
fn a_press_on_the_pin_neither_drags_nor_renames_nor_resets_its_section(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(cx);
    let edge = place(cx, "section-Right").center();
    drag_by(cx, edge, point(px(20.), px(0.)));
    draw(cx);
    let layout = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().sections[0].layout.clone())
    };
    let widened = layout(cx);
    sent(&wb, cx);
    let at = place(cx, "section-pin").center();
    drag_by(cx, at, point(px(40.), px(30.)));
    draw(cx);
    assert_eq!(sent(&wb, cx), [to_pin(1, true)]);
    double_click(cx, at);
    draw(cx);
    assert_eq!(sent(&wb, cx), [to_pin(1, true), to_pin(1, true)]);
    assert_eq!(layout(cx), widened);
    assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
}

#[gpui::test]
fn the_pin_of_another_chat_pins_that_chat_and_leaves_the_selection(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    canvas_says(&wb, cx, false);
    wb.update(cx, |t, _| {
        (t.glide, t.camera_auto, t.camera.zoom) = (None, false, 0.4);
        t.camera.pan = point(200., 100.);
    });
    draw(cx);
    camera_saved(&wb, cx);
    let (pin, section) = (place(cx, "section-pin"), place(cx, "chat-section-20"));
    assert!(pin.bottom() <= section.top() + px(1.) && pin.left() > section.left());
    click(cx, pin.center());
    assert_eq!(sent(&wb, cx), [to_pin(20, true)]);
    let selected = |t: &Workbench| t.live_ref().unwrap().model.live_selected();
    assert_eq!(wb.read_with(cx, |t, _| selected(t)), Some(2));
}

#[gpui::test]
fn a_long_title_is_cut_and_its_pin_is_whole(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(cx);
    titled(&wb, cx, "Short");
    let (short, short_pin) = (place(cx, "section-title"), place(cx, "section-pin-off"));
    titled(&wb, cx, &"A long title ".repeat(30));
    let (title, pin) = (place(cx, "section-title"), place(cx, "section-pin-off"));
    assert!(title.size.width > short.size.width);
    let gaps = [(short, short_pin), (title, pin)].map(|(title, pin)| pin.left() - title.right());
    assert!((gaps[0] - gaps[1]).abs() < px(0.6), "{gaps:?}");
    assert!((pin.size.width - short_pin.size.width).abs() < px(0.6));
    assert!((pin.size.height - short_pin.size.height).abs() < px(0.6));
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let room = f32::from(place(cx, "chat-section-1").right() - pin.right());
    let slope = 56. + clerse_theme::tokens::SECTION_RADIUS;
    assert!(room / zoom > slope - 1., "the tab ends in its box: {room}");
    click_on(cx, "section-pin");
    assert_eq!(sent(&wb, cx), [to_pin(1, true)]);
}

#[gpui::test]
fn the_pin_stays_beside_the_field_while_the_title_is_edited(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(cx);
    let title = place(cx, "section-title").center();
    double_click(cx, title);
    for typed in ["A", " name with quite a few more letters"] {
        cx.simulate_input(typed);
        draw(cx);
        let (field, pin) = (place(cx, "section-rename"), place(cx, "section-pin-off"));
        let gap = pin.left() - field.right();
        assert!(gap > px(2.) && gap < px(9.), "{gap:?} after {typed:?}");
    }
    sent(&wb, cx);
    click_on(cx, "section-pin");
    let calls = sent(&wb, cx);
    assert!(calls.contains(&to_pin(1, true)), "{calls:?}");
}

#[gpui::test]
fn a_chat_that_left_is_found_behind_the_chats_name_and_opens_with_a_click(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    let opened = |chat| Call::ChatCanvas {
        node_id: chat,
        off_canvas: false,
    };
    let row = |cx: &mut VisualTestContext, i: usize| {
        let on = cx.debug_bounds(
            [
                "switcher-row-0-on",
                "switcher-row-1-on",
                "switcher-row-2-on",
            ][i],
        );
        on.or_else(|| cx.debug_bounds(["switcher-row-0", "switcher-row-1", "switcher-row-2"][i]))
    };
    click_on(cx, "crumb-thread");
    assert!(
        row(cx, 1).is_some() && row(cx, 2).is_none(),
        "both are open"
    );
    cx.simulate_keystrokes("escape");
    for (id, name) in [(20, "an older chat"), (30, "older still")] {
        let mut root = off(id, true);
        root.content.title = Some(name.into());
        heard(&wb, cx, root);
    }
    click_on(cx, "crumb-thread");
    let first = row(cx, 1).expect("one is open, two are closed");
    assert!(row(cx, 2).unwrap().top() > first.bottom());
    assert!(
        first.top() - row(cx, 0).unwrap().bottom() > px(15.),
        "a title is between"
    );
    sent(&wb, cx);
    cx.simulate_keystrokes("up up enter");
    draw(cx);
    assert!(sent(&wb, cx).contains(&opened(30)), "the newest is first");
    heard(&wb, cx, off(30, false));
    click_on(cx, "crumb-thread");
    let at = row(cx, 2).unwrap().center();
    cx.simulate_click(at, Default::default());
    assert!(sent(&wb, cx).contains(&opened(20)));
    assert_eq!(wb.read_with(cx, |t, _| t.switcher), None);
}

#[gpui::test]
fn the_line_of_a_full_canvas_leaves_the_box_when_another_chat_closes(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    let on_canvas = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, chats: &[NodeId]| {
        let chat = |&chat_id: &NodeId| clerse_protocol::CanvasChat {
            chat_id,
            folder_id: 1,
            pinned: true,
            used_at: 0,
            number: None,
            place: None,
        };
        let canvas = clerse_protocol::CanvasChats {
            project_id: 1,
            chats: chats.iter().map(chat).collect(),
        };
        let now = ServerMsg::event(Event::CanvasChatsUpdated { canvas });
        incoming(wb, cx, Incoming::msg(now));
        draw(cx);
    };
    let line = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&1].read(cx).status.clone())
    };
    on_canvas(&wb, cx, &[1, 20]);
    let open = Call::ChatCanvas {
        node_id: 30,
        off_canvas: false,
    };
    refuse(&wb, cx, &open);
    let full = "The canvas is full: 5 work".to_string();
    assert_eq!(
        line(&wb, cx),
        Some((full, clerse_theme::components::Tone::News))
    );
    on_canvas(&wb, cx, &[1]);
    assert_eq!(line(&wb, cx), None);
}

fn stand(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chats: &[NodeId]) {
    let chat = |&chat_id: &NodeId| clerse_protocol::CanvasChat {
        chat_id,
        folder_id: 1,
        pinned: false,
        used_at: 0,
        number: None,
        place: None,
    };
    let canvas = clerse_protocol::CanvasChats {
        project_id: 1,
        chats: chats.iter().map(chat).collect(),
    };
    let now = ServerMsg::event(Event::CanvasChatsUpdated { canvas });
    incoming(wb, cx, Incoming::msg(now));
    draw(cx);
}

#[gpui::test]
fn an_empty_new_chat_says_under_its_box_which_chat_left_for_it(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    stand(&wb, cx, &[1, 20]);
    click_on(cx, "rail-New");
    click_on(cx, "add-row-0");
    let calls = sent(&wb, cx);
    let [made @ Call::BranchCreate { .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    let mut new = node(30, None, Role::User);
    new.status = clerse_protocol::NodeStatus::Draft;
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(made, Ok(json!(new)));
            l.send_all(next);
        });
    });
    view(&wb, cx);
    let the_box = place(cx, "composer-box");
    assert!(cx.debug_bounds("composer-status").is_none());

    let mut left = off(20, true);
    left.content.title = Some("Chat 3".into());
    heard(&wb, cx, left);
    stand(&wb, cx, &[30, 1]);
    let said = wb.read_with(cx, |t, cx| t.windows[&30].read(cx).status.clone());
    let (words, tone) = said.expect("the new chat says it");
    let left = "\"Chat 3\" left the canvas. It is under Closed, behind the chat's name.";
    assert_eq!(words, left);
    assert!(!matches!(
        tone,
        clerse_theme::components::Tone::Failed { .. }
    ));
    let line = place(cx, "composer-status");
    assert!(line.top() > the_box.bottom(), "{line:?} {the_box:?}");
    assert_eq!(place(cx, "composer-box"), the_box, "the box stays");
}

fn sixty_closed(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(896.), px(561.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for id in 101..=160 {
            let mut node = off(id, true);
            node.content.title = Some(format!("Closed {id}"));
            l.model.apply(Event::NodeUpdated { node });
        }
        l.dirty = true;
    });
    draw(cx);
    click_on(cx, "crumb-thread");
    sent(&wb, cx);
    (wb, cx)
}

fn opened(chat: NodeId) -> Call {
    Call::ChatCanvas {
        node_id: chat,
        off_canvas: false,
    }
}

#[gpui::test]
fn all_sixty_closed_chats_are_in_the_list_and_the_keys_show_each(cx: &mut TestAppContext) {
    let (wb, cx) = sixty_closed(cx);
    let panel = place(cx, "chat-switcher");
    for i in 1..=60 {
        cx.simulate_keystrokes("down");
        draw(cx);
        let row = place(cx, sel(format!("switcher-row-{i}-on")));
        assert!(
            row.top() > panel.top() && row.bottom() <= panel.bottom(),
            "row {i}: {row:?} in {panel:?}"
        );
        assert_eq!(place(cx, "chat-switcher"), panel, "row {i}");
    }
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(sent(&wb, cx).contains(&opened(101)), "the oldest is last");
}

#[gpui::test]
fn a_click_on_the_oldest_of_sixty_closed_chats_opens_it(cx: &mut TestAppContext) {
    let (wb, cx) = sixty_closed(cx);
    let panel = place(cx, "chat-switcher");
    cx.simulate_event(gpui::ScrollEvent {
        position: panel.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-9000.))),
        ..Default::default()
    });
    draw(cx);
    let last = place(cx, "switcher-row-60");
    assert!(
        panel.contains(&last.center()),
        "{last:?} at the end of {panel:?}"
    );
    cx.simulate_click(last.center(), Default::default());
    draw(cx);
    assert!(sent(&wb, cx).contains(&opened(101)));
    assert_eq!(wb.read_with(cx, |t, _| t.switcher), None);
}

#[gpui::test]
fn only_the_closed_chats_in_sight_are_built_and_the_list_is_as_wide_as_the_longest(
    cx: &mut TestAppContext,
) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = sixty_closed(cx);
    cx.simulate_keystrokes("escape");
    let title = "The oldest one has the longest name of all sixty chats that were closed";
    let mut oldest = off(101, true);
    oldest.content.title = Some(title.into());
    heard(&wb, cx, oldest);
    click_on(cx, "crumb-thread");
    draw(cx);
    let panel = place(cx, "chat-switcher");
    assert!(cx.debug_bounds("switcher-row-1").is_some());
    assert!(cx.debug_bounds("switcher-row-60").is_none(), "out of sight");
    cx.simulate_keystrokes("up");
    draw(cx);
    assert!(cx.debug_bounds("switcher-row-1").is_none(), "scrolled away");
    assert_eq!(place(cx, "chat-switcher"), panel);
    let drawn = super::refused::inks(cx, "switcher-row-60-on").len();
    assert_eq!(drawn, super::refused::letters(cx, title), "it is not cut");
}
