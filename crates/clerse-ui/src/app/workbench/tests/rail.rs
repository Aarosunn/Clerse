use super::*;
use crate::hub::live::Layer;

fn open_rail(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    (wb, cx)
}

/// The artifact's rail (index.html `.rail`) at 1600x1000: 40 px buttons centred in the 64 px
/// column (UX page `.rail { width: 64px }`),
/// logo and Add at the top; `?`, Waiting, Clerse, Settings stacked up from the bottom. Offsets
/// are the page's (measured in a browser: mark top 12, Add button 128.8, bottom group 902-992).
#[gpui::test]
fn the_rail_holds_the_artifacts_buttons_in_its_places(cx: &mut TestAppContext) {
    let (_, cx) = open_rail(cx);
    for (sel, top) in [
        ("rail-Home", 4.),
        ("rail-New", 131.),
        ("rail-Keys", 785.),
        ("rail-Inbox", 851.),
        ("rail-Clerse", 906.),
        ("rail-Settings", 948.),
    ] {
        let b = cx.debug_bounds(sel).expect(sel);
        assert_eq!(
            (b.origin.x, b.size),
            (px(12.), gpui::size(px(40.), px(40.))),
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

/// The keys sheet lists what the UX page's `CANVAS_KEYS` lists: groups, rows and order. The
/// table is read from `docs/artifact/versions/ux/index.html` so a change there fails here.
#[test]
fn the_canvas_keys_are_the_artifacts_table() {
    let html = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/artifact/versions/ux/index.html"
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
        // The page knows one agent, the app several.
        .map(|(title, mut rows)| {
            for (_, what) in &mut rows {
                *what = what.replace("Answer Claude's question", "Answer its question");
            }
            (title.replace("Claude asks", "An agent asks"), rows)
        })
        .collect();
    let got: Vec<_> = super::super::overlays::canvas_keys()
        .groups
        .into_iter()
        .map(|g| (g.title, g.rows))
        .collect();
    assert_eq!(got, want);
    assert_eq!(got.len(), 4);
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

/// The Hub and the canvas cross-fade (menu.js `open`, `close`): the canvas shows through on the way
/// in and out, so neither starts with a dark window.
#[gpui::test]
fn the_hub_and_the_canvas_cross_fade(cx: &mut TestAppContext) {
    if clerse_theme::motion::disabled() {
        return; // CLERSE_NO_MOTION=1: nothing fades.
    }
    let (_wb, cx) = open_rail(cx);
    opened(cx);
    // How strongly the Hub's ground covers the window; None: it is not drawn.
    let cover = |cx: &mut VisualTestContext| {
        let [w, h] = cx.update(|w, _| {
            let (size, k) = (w.viewport_size(), w.scale_factor());
            [size.width, size.height].map(|v| f32::from(v) * k)
        });
        let all = format!("0 0 {w}x{h} seen");
        let ground = clerse_theme::tokens::color(clerse_theme::tokens::MENU_APP);
        let ground = format!("{ground:?}");
        let but_alpha = ground.split("a: ").next().unwrap();
        let ground = format!("{but_alpha}a: ");
        (cx.scene().iter())
            .filter(|l| l.contains(&all))
            .filter_map(|l| {
                let alpha = l.split_once(&ground)?.1.split(' ').next()?;
                alpha.parse().ok()
            })
            .reduce(f32::max)
    };
    let wait = |cx: &mut VisualTestContext, ms: u64| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        draw(cx);
    };
    assert_eq!(cover(cx), None);
    let bounds = cx.debug_bounds("rail-Clerse").unwrap();
    click(cx, bounds.center());
    draw(cx);
    assert_eq!(cover(cx), Some(0.), "it starts on the canvas");
    wait(cx, 40);
    let some = cover(cx).unwrap();
    assert!(0. < some && some < 1., "{some}");
    wait(cx, 200);
    assert_eq!(cover(cx), Some(1.));
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(cover(cx), Some(1.), "it leaves from there");
    wait(cx, 40);
    let some = cover(cx).unwrap();
    assert!(0. < some && some < 1., "{some}");
    // One layer of the Hub hides the canvas. A second as strong would hide it before the Hub shows,
    // and both would be dark.
    let ground = |hex| {
        let c = format!("{:?}", clerse_theme::tokens::color(hex));
        c.split("a: ").next().unwrap().to_string()
    };
    let [app, card] = [
        clerse_theme::tokens::MENU_APP,
        clerse_theme::tokens::MENU_CARD,
    ]
    .map(ground);
    let hiding = (cx.scene().iter())
        .filter(|l| l.contains(&format!("Solid({app}")) || l.contains(&format!("Solid({card}")))
        .filter(|l| {
            let mut words = l.split([' ', 'x']).map(|v| v.parse::<f32>().ok());
            let [_, _, w, h] = std::array::from_fn(|_| words.next().flatten().unwrap_or(0.));
            w * h > 1_000_000.
        })
        .count();
    assert_eq!(hiding, 1);
    wait(cx, 200);
    assert_eq!(cover(cx), None);
}

/// F2: the `?` keys sheet is modal on the canvas: canvas bindings (`j`, `h`, `+`, `m`, `e`, `B`)
/// do not mutate the canvas behind it, and Esc closes `?` before an open btw panel.
#[gpui::test]
fn keys_sheet_is_modal_over_canvas_and_btw(cx: &mut TestAppContext) {
    let (wb, cx) = open_rail(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    click_on(cx, "rail-Keys");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.help));

    let before = wb.read_with(cx, |t, _| {
        (
            t.live_ref().unwrap().model.selected,
            t.camera.pan,
            t.camera.zoom,
            t.scene.minimap,
        )
    });
    for key in ["j", "h", "+", "m", "e", "shift-b"] {
        cx.simulate_keystrokes(key);
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    }
    let after = wb.read_with(cx, |t, _| {
        (
            t.live_ref().unwrap().model.selected,
            t.camera.pan,
            t.camera.zoom,
            t.scene.minimap,
            t.renaming.is_some(),
            t.btw.panel.is_some(),
            t.live_ref().unwrap().model.help,
        )
    });
    assert_eq!(after.0, before.0, "j must not move selection behind ?");
    assert_eq!(after.1, before.1, "h must not pan behind ?");
    assert_eq!(after.2, before.2, "+ must not zoom behind ?");
    assert_eq!(after.3, before.3, "m must not toggle minimap behind ?");
    assert!(!after.4, "e must not start rename behind ?");
    assert!(!after.5, "B must not open btw behind ?");
    assert!(after.6, "keys sheet must remain open");

    // Close `?`, open btw, reopen `?`, then press Esc: Esc must close `?` and leave btw open.
    cx.simulate_keystrokes("escape");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(!wb.read_with(cx, |t, _| t.live_ref().unwrap().model.help));

    cx.simulate_keystrokes("shift-b");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(
        wb.read_with(cx, |t, _| t.btw.panel.is_some()),
        "B should open btw"
    );

    click_on(cx, "rail-Keys");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.help));

    cx.simulate_keystrokes("escape");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(
        !wb.read_with(cx, |t, _| t.live_ref().unwrap().model.help),
        "Esc must close the keys sheet first"
    );
    assert!(
        wb.read_with(cx, |t, _| t.btw.panel.is_some()),
        "Esc closing `?` must leave btw open"
    );
}
