use super::*;
use crate::hub::live::Layer;

fn open_rail(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    (wb, cx)
}

/// The artifact's rail (index.html `.rail`) at 1600x1000: 40 px buttons in the 72 px column,
/// logo and Add at the top; `?`, Waiting, Clerse, Settings stacked up from the bottom.
#[gpui::test]
fn the_rail_holds_the_artifacts_buttons_in_its_places(cx: &mut TestAppContext) {
    let (_, cx) = open_rail(cx);
    for (sel, top) in [
        ("rail-Home", 20.),
        ("rail-New", 140.3),
        ("rail-Keys", 775.),
        ("rail-Inbox", 841.),
        ("rail-Clerse", 896.),
        ("rail-Settings", 938.),
    ] {
        let b = cx.debug_bounds(sel).expect(sel);
        assert_eq!(
            (b.origin.x, b.size),
            (px(16.), gpui::size(px(40.), px(40.))),
            "{sel}"
        );
        assert!((f32::from(b.origin.y) - top).abs() <= 0.5, "{sel}: {b:?}");
    }
    for gone in ["rail-Canvas", "rail-Daemon"] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone}");
    }
}

/// `?` shows the keys (from the composer too), and again closes them.
#[gpui::test]
fn the_rail_keys_button_toggles_the_keys_sheet(cx: &mut TestAppContext) {
    let (wb, cx) = open_rail(cx);
    let state = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            (m.help, m.mode)
        })
    };
    cx.simulate_keystrokes("enter");
    click_on(cx, "rail-Keys");
    assert_eq!(state(&wb, cx), (true, Mode::Normal));
    click_on(cx, "rail-Keys");
    assert_eq!(state(&wb, cx), (false, Mode::Normal));
}

/// Waiting and Settings open their sheet alone over the canvas (no list behind it) and closing
/// it goes back to the canvas; Clerse opens the Hub's list. (The logo has its own test in
/// `canvas_input`, Add in `drawer`.)
#[gpui::test]
fn the_rails_bottom_buttons_open_their_screens(cx: &mut TestAppContext) {
    let (wb, cx) = open_rail(cx);
    for (sel, layer) in [
        ("rail-Inbox", Layer::Waiting),
        ("rail-Settings", Layer::Settings),
        ("rail-Clerse", Layer::None),
    ] {
        click_on(cx, sel);
        let got = wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            (m.view, m.menu.layer)
        });
        assert_eq!(got, (View::Menu, layer), "{sel}");
        cx.run_until_parked();
        let list = cx.debug_bounds("menu-sidebar").is_some();
        assert_eq!(list, layer == Layer::None, "{sel}: the list shows behind");
        if layer != Layer::None {
            cx.simulate_keystrokes("escape");
        } else {
            cx.simulate_keystrokes("tab");
        }
        cx.run_until_parked();
        assert_eq!(view_of(&wb, cx), View::Canvas, "{sel}: back");
    }
}

/// The keys sheet lists what the artifact's `CANVAS_KEYS` lists: groups, rows and order. The
/// table is read from `artifact/index.html` so a change there fails here.
#[test]
fn the_canvas_keys_are_the_artifacts_table() {
    let html = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../artifact/index.html"
    ))
    .unwrap();
    let start = html.find("const CANVAS_KEYS = [").expect("table") + "const CANVAS_KEYS = ".len();
    let table = &html[start..start + html[start..].find("\n  ];").unwrap()];
    // Every group is one line: ["Title", [["keys", "what"], ...]],
    let want: Vec<(String, Vec<(String, String)>)> = table
        .lines()
        .filter_map(|l| l.trim().strip_prefix("[\""))
        .map(|l| {
            let (title, rows) = l.split_once("\", [").unwrap();
            let mut strs = rows.split('"').skip(1).step_by(2).map(js_unescape);
            let mut pairs = vec![];
            while let (Some(k), Some(d)) = (strs.next(), strs.next()) {
                pairs.push((k, d));
            }
            (title.to_string(), pairs)
        })
        .collect();
    let got: Vec<_> = super::super::overlays::canvas_keys()
        .groups
        .into_iter()
        .map(|g| (g.title, g.rows))
        .collect();
    assert_eq!(got, want);
    assert_eq!(got.len(), 3);
}

/// The `↵` escapes of the artifact's string literals.
fn js_unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' && it.next() == Some('u') {
            let hex: String = it.by_ref().take(4).collect();
            out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
        } else {
            out.push(c);
        }
    }
    out
}

/// A press on the sheet's dim closes it; a press on its panel does not.
#[gpui::test]
fn a_click_outside_the_keys_sheet_closes_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_rail(cx);
    let help = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.help)
    };
    click_on(cx, "rail-Keys");
    assert!(help(&wb, cx));
    click_on(cx, "keys-panel");
    assert!(help(&wb, cx), "the panel keeps it open");
    click(cx, gpui::point(px(600.), px(100.)));
    assert!(!help(&wb, cx), "the dim closes it");
}

/// Each time the Hub closes the rail's logo gets a new turn to play (index.html `logoTurn`).
#[gpui::test]
fn the_logo_turns_each_time_the_hub_closes(cx: &mut TestAppContext) {
    let (wb, cx) = open_rail(cx);
    let turns =
        |wb: &Entity<Workbench>, cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.logo_turn);
    assert_eq!(turns(&wb, cx), 0);
    for n in 1..=2 {
        click_on(cx, "rail-Clerse");
        cx.run_until_parked();
        assert_eq!(turns(&wb, cx), n - 1, "no turn while the Hub shows");
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert_eq!(turns(&wb, cx), n);
    }
}
