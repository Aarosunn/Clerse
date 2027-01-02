use super::*;
use crate::canvas::drag::MOVE_SLOP;
use crate::state::Model;
use clerse_model::test_support::node;
use clerse_protocol::{Aside, Call, NodeContent, NodeStatus, Project, Role};
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
use serde_json::json;

const LINK: &str = "md-link-0-0";

fn open<'a>(
    answer: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = Model::new("/w");
    m.on_connected();
    let p = Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(json!([p])));
    let mut nodes = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    nodes[1].content.text = answer.into();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.select(Some(2));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    redraw(cx);
    (wb, cx)
}

fn redraw(cx: &mut VisualTestContext) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    redraw(cx);
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is drawn"))
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let to = at(cx, name).center();
    cx.simulate_mouse_move(to, None, Modifiers::none());
    cx.simulate_click(to, Modifiers::none());
    redraw(cx);
}

fn shown(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    redraw(cx);
    let open = wb.read_with(cx, |t, _| t.words.link().map(SharedString::to_string));
    assert!(open.is_none() || cx.debug_bounds("link-panel").is_some());
    open
}

#[gpui::test]
fn a_click_shows_the_address_and_only_open_opens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open(
        "See [https://good.example](https://evil.example/x?a=1#b) now",
        cx,
    );
    click(cx, LINK);
    assert_eq!(shown(&wb, cx).unwrap(), "https://evil.example/x?a=1#b");
    assert_eq!(cx.opened_url(), None);
    click(cx, "link-open");
    assert_eq!(cx.opened_url().unwrap(), "https://evil.example/x?a=1#b");
    assert_eq!(shown(&wb, cx), None);
}

#[gpui::test]
fn a_click_on_a_plain_address_shows_it_first(cx: &mut TestAppContext) {
    let (wb, cx) = open("See https://a.example/__init__.py.", cx);
    click(cx, LINK);
    assert_eq!(shown(&wb, cx).unwrap(), "https://a.example/__init__.py");
    assert_eq!(cx.opened_url(), None);
}

#[gpui::test]
fn a_relative_link_can_only_be_copied(cx: &mut TestAppContext) {
    let (wb, cx) = open("In [the file](src/main.rs)", cx);
    click(cx, LINK);
    assert!(shown(&wb, cx).is_some());
    assert!(cx.debug_bounds("link-open").is_none());
    click(cx, "link-copy");
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.unwrap(), "src/main.rs");
    assert_eq!((shown(&wb, cx), cx.opened_url()), (None, None));
}

#[gpui::test]
fn esc_a_click_elsewhere_and_scrolling_close_it(cx: &mut TestAppContext) {
    let (wb, cx) = open("See [this](https://a.example)", cx);
    let elsewhere = point(px(1500.), px(900.));
    let wheel = |modifiers| ScrollEvent {
        position: elsewhere,
        delta: ScrollDelta::Pixels(point(px(0.), px(-30.))),
        modifiers,
        ..Default::default()
    };
    let ways: [&dyn Fn(&mut VisualTestContext); 4] = [
        &|cx| cx.simulate_keystrokes("escape"),
        &|cx| cx.simulate_click(elsewhere, Modifiers::none()),
        &|cx| cx.simulate_event(wheel(Modifiers::none())),
        &|cx| cx.simulate_event(wheel(Modifiers::control())),
    ];
    for (i, close) in ways.into_iter().enumerate() {
        click(cx, LINK);
        assert!(shown(&wb, cx).is_some(), "{i}");
        close(cx);
        assert_eq!(shown(&wb, cx), None, "{i}");
    }
    assert_eq!(cx.opened_url(), None);
}

#[gpui::test]
fn a_press_that_moves_is_no_click(cx: &mut TestAppContext) {
    let (wb, cx) = open("See [this long name of a link](https://a.example)", cx);
    let from = at(cx, LINK).center();
    let (none, left) = (Modifiers::none(), MouseButton::Left);
    for back in [false, true] {
        cx.simulate_mouse_move(from, None, none);
        cx.simulate_mouse_down(from, left, none);
        let mut to = from + point(px(MOVE_SLOP + 2.), px(0.));
        cx.simulate_mouse_move(to, Some(left), none);
        if back {
            to = from;
            cx.simulate_mouse_move(to, Some(left), none);
        }
        cx.simulate_mouse_up(to, left, none);
        assert_eq!(shown(&wb, cx), None, "back: {back}");
    }
}

#[gpui::test]
fn the_text_box_keeps_its_text_and_the_keys_stay_out_of_it(cx: &mut TestAppContext) {
    let (wb, cx) = open("See [this](https://a.example)", cx);
    wb.update_in(cx, crate::app::workbench::Workbench::focus_composer);
    redraw(cx);
    cx.simulate_input("half a thought");
    let text = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string())
    };
    click(cx, LINK);
    cx.simulate_keystrokes("x enter backspace");
    assert_eq!(text(&wb, cx), "half a thought");
    assert!(shown(&wb, cx).is_some());
    cx.simulate_keystrokes("escape");
    cx.simulate_input("!");
    assert_eq!(text(&wb, cx), "half a thought!");
}

#[gpui::test]
fn a_link_over_two_lines_is_one_on_both_and_not_beside_them(cx: &mut TestAppContext) {
    let words = "several words that go on ".repeat(8);
    let (wb, cx) = open(
        &format!("Before it [{words}](https://a.example) after it"),
        cx,
    );
    let (first, second) = (at(cx, LINK), at(cx, "md-link-0-1"));
    assert!(first.left() > second.left() && second.top() >= first.bottom() - px(1.));
    let beside = point(first.left() - px(4.), first.center().y);
    cx.simulate_click(beside, Modifiers::none());
    assert_eq!(shown(&wb, cx), None);
    for row in [LINK, "md-link-0-1"] {
        click(cx, row);
        assert!(shown(&wb, cx).is_some(), "{row}");
        cx.simulate_keystrokes("escape");
    }
}

#[gpui::test]
fn a_very_long_address_scrolls_in_the_popup(cx: &mut TestAppContext) {
    let long = format!("https://a.example/{}", "abcdefghij".repeat(300));
    let (_, cx) = open(&format!("See [this]({long})"), cx);
    click(cx, LINK);
    let (room, text) = (at(cx, "link-address"), at(cx, "link-address-text"));
    assert!(
        text.size.height > room.size.height * 2.,
        "{text:?} in {room:?}"
    );
    assert!(text.size.width <= room.size.width, "wrapped");
    cx.simulate_event(ScrollEvent {
        position: room.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-50.))),
        ..Default::default()
    });
    assert!(at(cx, "link-address-text").top() < text.top());
}

#[gpui::test]
fn a_link_in_a_btw_answer_opens_the_same_popup(cx: &mut TestAppContext) {
    let (wb, cx) = open("No link here", cx);
    wb.update_in(cx, |t, w, cx| {
        t.live_mut().unwrap().model.asides = vec![Aside {
            id: 7,
            project_id: 1,
            node_id: Some(2),
            question: "why".into(),
            status: NodeStatus::Done,
            content: NodeContent {
                text: "Read [this](https://b.example)".into(),
                ..Default::default()
            },
            created_at: 0,
            account_id: 1,
            branch_node_id: None,
            view_id: None,
        }];
        t.toggle_btw_history(1, w, cx);
    });
    redraw(cx);
    cx.executor()
        .advance_clock(clerse_theme::motion::LEFT_POPUP_IN.dur());
    click(cx, "btw-row-7");
    click(cx, LINK);
    assert_eq!(shown(&wb, cx).unwrap(), "https://b.example");
}

#[test]
fn what_has_a_scheme_opens_and_a_path_does_not() {
    for yes in [
        "https://a.example",
        "mailto:a@b.example",
        "file:///etc/hosts",
        "zed://file/x",
        "tel:123",
    ] {
        assert!(opens(yes), "{yes}");
    }
    for no in [
        "src/main.rs",
        "/etc/hosts",
        "../a.md#top",
        "#top",
        "main.rs:12",
        "main.rs:12:5",
        "src/main.rs:12",
        "C:\\a.txt",
        "//a.example/x",
        "",
    ] {
        assert!(!opens(no), "{no}");
    }
}

#[test]
fn characters_that_hide_are_spelled_out() {
    let address = "https://a.example/\u{202e}gpj.exe\u{200b}\n\u{7}\u{a0}\u{e9}";
    let shown = "https://a.example/\\u{202e}gpj.exe\\u{200b}\\u{a}\\u{7}\\u{a0}\u{e9}";
    assert_eq!(spelled_out(address), shown);
    let plain = "https://a.example/a b?q=%20#c";
    assert_eq!(spelled_out(plain), plain);
}

#[test]
fn a_host_the_system_reads_otherwise_is_named() {
    let named = |address: &str| host_read_otherwise(address);
    for plain in [
        "https://a.example/x",
        "https://A.Example:80/x",
        "https://me:pw@a.example",
        "mailto:a@b.example",
        "src/main.rs",
    ] {
        assert_eq!(named(plain), None, "{plain}");
    }
    let apple = Some("xn--pple-43d.com".to_string());
    assert_eq!(named("https://\u{430}pple.com/x"), apple);
    assert_eq!(named("https://\u{430}pple.com/?xn--pple-43d.com"), apple);
    assert_eq!(named("https://%D0%B0pple.com"), apple);
    assert_eq!(named("https:evil.example"), Some("evil.example".into()));
}

#[gpui::test]
fn a_link_of_a_far_chat_opens_no_file_and_no_program_here(cx: &mut TestAppContext) {
    for (address, is_offered) in [
        ("https://a.example/x", true),
        ("http://a.example/x", true),
        ("mailto:a@b.example", true),
        ("file:///etc/hosts", false),
        ("FILE:///etc/hosts", false),
        ("zed://file/etc/hosts", false),
        ("ssh://a.example", false),
    ] {
        let (wb, cx) = open(&format!("See [this]({address})"), cx);
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| l.model.is_of_far_machine("Server"));
        });
        click(cx, LINK);
        assert!(shown(&wb, cx).is_some(), "{address}");
        let offered = cx.debug_bounds("link-open").is_some();
        assert_eq!(offered, is_offered, "{address}");
        let says_why = cx.debug_bounds("link-not-opened").is_some();
        let is_file = address.to_lowercase().starts_with("file:");
        assert_eq!(says_why, is_file, "{address}");
        click(cx, "link-copy");
        let copied = cx.read_from_clipboard().and_then(|c| c.text());
        assert_eq!(copied.as_deref(), Some(address));
    }
}
