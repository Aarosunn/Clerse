use super::scroll::{bar_shows, chat_offset, notch, says};
use super::*;
use crate::chat::slash::SuggestBody;
use clerse_theme::tokens::{SUGGEST_LIST_MAX_H, SUGGEST_PAD, SUGGEST_ROW_GAP, SUGGEST_ROW_H};
use gpui::Bounds;
use serde_json::Value;

const STRIDE: f32 = SUGGEST_ROW_H + SUGGEST_ROW_GAP;
const FILES: usize = 30;

fn answers(wb: &Entity<Workbench>, cx: &mut VisualTestContext, q: &str, n: usize) {
    let files: Vec<_> = (0..n).map(|i| format!("src/file_{i}.rs")).collect();
    answered(wb, cx, q, json!({ "files": files }));
}

fn answered(wb: &Entity<Workbench>, cx: &mut VisualTestContext, q: &str, answer: Value) {
    let ask = Call::ProjectFiles {
        project_id: 1,
        node_id: Some(1),
        query: q.into(),
        limit: Some(crate::chat::mention::LIMIT),
    };
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(100));
    cx.run_until_parked();
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&ask, Ok(answer));
            l.dirty = true;
        });
    });
    cx.run_until_parked();
}

fn lists<'a>(
    typed: &str,
    zoom: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.update(|w, _| w.activate_window());
    super::stream::start_turn(&wb, cx);
    says(&wb, cx, 60);
    advance_chats(cx, 8.);
    wb.update(cx, |t, cx| t.set_zoom(zoom, point(800., 400.), cx));
    advance_chats(cx, 1.);
    wb.update_in(cx, Workbench::focus_composer);
    cx.simulate_input(typed);
    if typed == "@" {
        answers(&wb, cx, "", FILES);
    }
    advance_chats(cx, 1.);
    (wb, cx)
}

fn row(cx: &mut VisualTestContext, i: usize) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(sel(format!("suggest-row-{i}")))
}

fn scrolled(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> f32 {
    wb.read_with(cx, |t, _| t.slash.scroll.at())
}

fn behind(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Pixels, (f32, f32, f32)) {
    let camera = wb.read_with(cx, |t, _| (t.camera.pan.x, t.camera.pan.y, t.camera.zoom));
    (chat_offset(wb, 1, cx), camera)
}

fn moves_to(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
}

#[gpui::test]
fn the_wheel_over_the_list_moves_it_and_not_what_is_behind(cx: &mut TestAppContext) {
    for typed in ["/", "@"] {
        for zoom in [0.7, 1., 1.5] {
            let of = format!("{typed} at {zoom}");
            let (wb, cx) = lists(typed, zoom, cx);
            let was = behind(&wb, cx);
            let top = row(cx, 0).unwrap_or_else(|| panic!("{of}: no list")).top();
            let at = row(cx, 2).unwrap().center();
            cx.simulate_event(notch(at, point(0., -1.)));
            draw(cx);
            assert_eq!(behind(&wb, cx), was, "{of}");
            let by = scrolled(&wb, cx);
            assert!(by > 10., "{of}: {by}");
            let i = (by / STRIDE) as usize + 1;
            let moved = row(cx, i).unwrap().top() - top;
            let want = (i as f32 * STRIDE - by) * zoom;
            assert!((moved - px(want)).abs() <= px(1.), "{of}: {moved:?} {want}");
            for _ in 0..3 {
                wb.update_in(cx, |t, _, cx| t.sync(cx));
                draw(cx);
            }
            assert_eq!(scrolled(&wb, cx), by, "{of}: it stays");

            for end in [-1000., 1000.] {
                cx.simulate_event(notch(at, point(0., end)));
                cx.simulate_event(notch(at, point(0., end)));
                draw(cx);
                assert_eq!(behind(&wb, cx), was, "{of}: at its end");
            }
            assert_eq!(scrolled(&wb, cx), 0., "{of}");
        }
    }
}

fn whole_w(label: &str) -> Pixels {
    px(label.chars().count() as f32 * 12.5 * 0.6)
}

#[gpui::test]
fn a_name_that_fits_the_widest_list_is_shown_whole(cx: &mut TestAppContext) {
    let (wb, cx) = lists("@", 1., cx);
    cx.simulate_input("x");
    let name = "crates/a-folder-with-a-long-name/src/x_file_with_a_long_name.rs";
    answered(&wb, cx, "x", json!({ "files": [name] }));
    advance_chats(cx, 1.);
    let label = cx.debug_bounds("suggest-label-0").unwrap();
    assert!(
        label.size.width >= whole_w(name) - px(0.5),
        "{:?} of {:?}",
        label.size.width,
        whole_w(name)
    );
}

fn letters_of_row(cx: &mut VisualTestContext, i: usize) -> Vec<(gpui::FontId, gpui::GlyphId)> {
    let (row, scale) = (row(cx, i).unwrap(), cx.update(|w, _| w.scale_factor()));
    let inside = |g: &gpui::DrawnGlyph| row.contains(&g.at.map(|v| px(v / scale))) && g.whole;
    let mut letters: Vec<_> = cx.glyphs().into_iter().filter(inside).collect();
    letters.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    letters.into_iter().map(|g| g.glyph).collect()
}

#[gpui::test]
fn a_path_that_is_too_long_still_shows_its_file_name(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = lists("@", 1., cx);
    cx.simulate_input("x");
    let name = "x_deep_one.rs";
    let deep = format!("{}{name}", "a_folder_in_a_folder/".repeat(12));
    answered(&wb, cx, "x", json!({ "files": [name, deep] }));
    advance_chats(cx, 1.);
    let (short, long) = (letters_of_row(cx, 0), letters_of_row(cx, 1));
    assert!(short.len() >= name.len(), "{short:?}");
    assert!(long.len() < deep.len(), "it is too long");
    let end = |letters: &[_]| letters[letters.len() - name.len()..].to_vec();
    assert_eq!(end(&long), end(&short));
}

#[gpui::test]
fn a_long_description_leaves_a_command_its_name(cx: &mut TestAppContext) {
    let (wb, cx) = lists("", 1., cx);
    let ask = Call::ChatCommands {
        node_id: 1,
        account_id: Some(1),
    };
    let about = "what it does, said at length ".repeat(8);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let commands = json!([{"name": "verify", "description": about}]);
            l.model.on_response(&ask, Ok(commands));
            l.dirty = true;
        });
    });
    draw(cx);
    cx.simulate_input("/verify");
    advance_chats(cx, 1.);
    let [row, label, note] = ["suggest-row-0", "suggest-label-0", "suggest-note-0"]
        .map(|s| cx.debug_bounds(s).unwrap_or_else(|| panic!("no {s}")));
    assert!(
        label.size.width >= whole_w("/verify") - px(0.5),
        "{label:?}"
    );
    assert!(note.left() >= label.right(), "{note:?} beside {label:?}");
    assert!(note.right() <= row.right(), "{note:?} in {row:?}");
}

#[gpui::test]
fn the_lists_bar_stands_outside_the_box_and_drags_it(cx: &mut TestAppContext) {
    for typed in ["/", "@"] {
        for zoom in [0.7, 1., 1.5] {
            let of = format!("{typed} at {zoom}");
            let (wb, cx) = lists(typed, zoom, cx);
            let was = behind(&wb, cx);
            moves_to(cx, point(px(2.), px(2.)));
            advance_chats(cx, 3.);
            assert!(!bar_shows(cx), "{of}: nobody is there");
            let over = row(cx, 2).unwrap();
            moves_to(cx, over.center());
            assert!(bar_shows(cx), "{of}: the pointer over the list shows it");

            let edge = over.right() + px(SUGGEST_PAD.1 * zoom);
            let thumb = cx.debug_bounds("suggest-bar-thumb").unwrap();
            let out = f32::from(thumb.left() - edge) / zoom;
            assert!((out - 4.).abs() < 0.8, "{of}: {out} outside");

            moves_to(cx, thumb.center());
            cx.simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::default());
            let to = thumb.center() + point(px(60.), px(20. * zoom));
            cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
            draw(cx);
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
            draw(cx);
            assert!(scrolled(&wb, cx) > 40., "{of}: {}", scrolled(&wb, cx));
            let now = cx.debug_bounds("suggest-bar-thumb").unwrap();
            let by = f32::from(now.top() - thumb.top()) / zoom;
            assert!((by - 20.).abs() < 1.5, "{of}: with the pointer, {by}");
            assert_eq!(behind(&wb, cx), was, "{of}");
            assert_eq!(box_text(&wb, cx), typed, "{of}: still typing");
        }
    }
}

#[gpui::test]
fn an_arrow_after_the_wheel_brings_the_chosen_row_into_view(cx: &mut TestAppContext) {
    for typed in ["/", "@"] {
        let (wb, cx) = lists(typed, 1., cx);
        let at = row(cx, 2).unwrap().center();
        cx.simulate_event(notch(at, point(0., -100.)));
        draw(cx);
        assert!(scrolled(&wb, cx) > 9. * STRIDE, "{typed}: wheeled away");
        cx.simulate_keystrokes("down");
        draw(cx);
        assert_eq!(scrolled(&wb, cx), STRIDE, "{typed}: row 1 is the top one");
        cx.simulate_event(notch(at, point(0., 100.)));
        cx.simulate_keystrokes("down down down down down down");
        draw(cx);
        let want = 7. * STRIDE + SUGGEST_ROW_H - SUGGEST_LIST_MAX_H;
        assert_eq!(scrolled(&wb, cx), want, "{typed}: row 7 is the last one");
    }
}

#[gpui::test]
fn a_click_after_the_wheel_picks_the_row_under_the_pointer(cx: &mut TestAppContext) {
    let (wb, cx) = lists("@", 1., cx);
    let at = row(cx, 2).unwrap().center();
    cx.simulate_event(notch(at, point(0., -1000.)));
    draw(cx);
    click_on(cx, sel(format!("suggest-row-{}", FILES - 1)));
    let want = format!("@src/file_{}.rs ", FILES - 1);
    assert_eq!(box_text(&wb, cx), want);
}

#[gpui::test]
fn new_letters_put_the_list_back_to_its_top_and_a_short_one_has_no_bar(cx: &mut TestAppContext) {
    let (wb, cx) = lists("@", 1., cx);
    let at = row(cx, 2).unwrap().center();
    cx.simulate_event(notch(at, point(0., -2.)));
    assert!(scrolled(&wb, cx) > 0.);
    cx.simulate_input("s");
    answers(&wb, cx, "s", FILES);
    draw(cx);
    assert_eq!(scrolled(&wb, cx), 0.);

    cx.simulate_input("r");
    answers(&wb, cx, "sr", 4);
    advance_chats(cx, 1.);
    let was = behind(&wb, cx);
    let over = row(cx, 2).unwrap().center();
    moves_to(cx, over);
    assert!(!bar_shows(cx));
    cx.simulate_event(notch(over, point(0., 2.)));
    draw(cx);
    assert_eq!((behind(&wb, cx), scrolled(&wb, cx)), (was, 0.));
}

#[gpui::test]
fn commands_that_come_while_one_scrolls_do_not_move_the_list(cx: &mut TestAppContext) {
    let (wb, cx) = lists("/", 1., cx);
    let at = row(cx, 2).unwrap().center();
    cx.simulate_event(notch(at, point(0., -2.)));
    let was = scrolled(&wb, cx);
    assert!(was > 0.);
    let commands: Vec<_> = (0..20)
        .map(|i| json!({ "name": format!("own-{i}") }))
        .collect();
    let of = Event::ChatCommandsUpdated {
        node_id: 1,
        account_id: 1,
        commands: serde_json::from_value(json!(commands)).unwrap(),
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(of)));
    draw(cx);
    let label = |t: &Workbench| t.slash.shown.iter().any(|s| s.label == "/own-3");
    assert!(wb.read_with(cx, |t, _| label(t)), "they are listed");
    assert_eq!(scrolled(&wb, cx), was);
}

const SAYS: &str = "Not all files are listed";

fn labels(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    wb.read_with(cx, |t, _| match t.slash.view().map(|v| v.body) {
        Some(SuggestBody::Rows { rows, .. }) => rows.iter().map(|r| r.label.to_string()).collect(),
        _ => Vec::new(),
    })
}

#[gpui::test]
fn a_cut_off_file_list_ends_in_a_row_that_says_so_and_cannot_be_picked(cx: &mut TestAppContext) {
    let (wb, cx) = lists("@", 1., cx);
    assert_eq!(labels(&wb, cx).len(), FILES);
    assert!(!labels(&wb, cx).iter().any(|l| l == SAYS), "a whole list");

    cx.simulate_input("s");
    answered(
        &wb,
        cx,
        "s",
        json!({ "files": ["src/s.rs"], "truncated": true }),
    );
    assert_eq!(labels(&wb, cx), ["src/s.rs", SAYS]);

    cx.simulate_keystrokes("down");
    draw(cx);
    click_on(cx, "suggest-row-1");
    assert_eq!(box_text(&wb, cx), "@s", "the last row is no file");
    cx.simulate_keystrokes("enter");
    assert_eq!(box_text(&wb, cx), "@src/s.rs ");
}

#[gpui::test]
fn the_arrows_reach_the_cut_off_note_with_the_last_file(cx: &mut TestAppContext) {
    let (wb, cx) = lists("@", 1., cx);
    cx.simulate_input("s");
    let files: Vec<_> = (0..FILES).map(|i| format!("src/s_{i}.rs")).collect();
    answered(&wb, cx, "s", json!({ "files": files, "truncated": true }));
    let end = (FILES + 1) as f32 * STRIDE - SUGGEST_ROW_GAP - SUGGEST_LIST_MAX_H;

    cx.simulate_keystrokes("up");
    draw(cx);
    assert_eq!(scrolled(&wb, cx), end, "up from the first file");

    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(scrolled(&wb, cx), 0.);
    for _ in 1..FILES {
        cx.simulate_keystrokes("down");
    }
    draw(cx);
    assert_eq!(scrolled(&wb, cx), end, "down to the last file");
}

#[gpui::test]
fn a_cut_off_search_without_a_match_says_so_and_takes_no_keys(cx: &mut TestAppContext) {
    let (wb, cx) = lists("@", 1., cx);
    cx.simulate_input("zz");
    let none = json!({ "files": [], "truncated": true });
    answered(&wb, cx, "zz", none);
    advance_chats(cx, 1.);
    assert_eq!(labels(&wb, cx), [SAYS]);

    cx.simulate_keystrokes("down");
    click_on(cx, "suggest-row-0");
    assert_eq!(box_text(&wb, cx), "@zz");
    cx.simulate_keystrokes("escape");
    assert_eq!(labels(&wb, cx), Vec::<String>::new(), "escape closes it");

    cx.simulate_input("z");
    answered(&wb, cx, "zzz", json!({ "files": [], "truncated": true }));
    cx.simulate_keystrokes("enter");
    assert_eq!(box_text(&wb, cx), "", "enter sends the text");
}

#[gpui::test]
fn a_pick_from_another_repo_writes_its_whole_path(cx: &mut TestAppContext) {
    for (moves, writes) in [("enter", "@s.rs "), ("down enter", "@/x/api/s.rs ")] {
        let (wb, cx) = lists("@", 1., cx);
        cx.simulate_input("s");
        let both = json!({ "files": ["s.rs", "api/s.rs"], "paths": {"1": "/x/api/s.rs"} });
        answered(&wb, cx, "s", both);
        assert_eq!(labels(&wb, cx), ["s.rs", "api/s.rs"]);
        cx.simulate_keystrokes(moves);
        assert_eq!(box_text(&wb, cx), writes);
    }
}

#[gpui::test]
fn files_of_another_chat_are_not_offered(cx: &mut TestAppContext) {
    let (wb, cx) = lists("", 1., cx);
    for n in [node(4, None, Role::User), node(5, Some(4), Role::Assistant)] {
        let event = Event::NodeCreated { node: n };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    }
    let to = |cx: &mut VisualTestContext, chat| {
        wb.update_in(cx, |t, w, cx| t.type_in(chat, w, cx));
        draw(cx);
    };
    let pause = |cx: &mut VisualTestContext| {
        (cx.executor()).advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        let mut calls = sent(&wb, cx).into_iter();
        calls.find(|c| matches!(c, Call::ProjectFiles { .. }))
    };
    let ask = |chat: NodeId| {
        let ask = json!({"method": "project.files",
            "params": {"project_id": 1, "node_id": chat, "query": "s", "limit": 50}});
        serde_json::from_value::<Call>(ask).unwrap()
    };
    let hears = |cx: &mut VisualTestContext, ask: &Call, file: &str| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.on_response(ask, Ok(json!({ "files": [file] })));
                l.dirty = true;
            });
        });
        cx.run_until_parked();
    };
    to(cx, 1);
    cx.simulate_input("@s");
    let of_one = pause(cx).unwrap();
    assert_eq!(json!(of_one), json!(ask(1)));
    assert_eq!(json!(of_one)["params"]["node_id"], 1);
    to(cx, 4);
    cx.simulate_input("@s");
    hears(cx, &of_one, "one/s.rs");
    assert_eq!(labels(&wb, cx), [""; 0], "chat 4 has not asked yet");

    let of_four = pause(cx).unwrap();
    assert_eq!(json!(of_four)["params"]["node_id"], 4);
    hears(cx, &of_one, "one/s.rs");
    assert_eq!(labels(&wb, cx), [""; 0], "an answer that comes late");
    hears(cx, &of_four, "four/s.rs");
    assert_eq!(labels(&wb, cx), ["four/s.rs"]);

    to(cx, 1);
    assert_eq!(box_text(&wb, cx), "@s");
    assert_eq!(labels(&wb, cx), [""; 0], "a list goes with its chat");
}
