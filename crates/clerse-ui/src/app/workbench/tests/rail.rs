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

/// Waiting and Settings open the menu with their sheet up; Clerse opens the Hub's list.
/// (The logo has its own test in `canvas_input`, Add in `drawer`.)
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
        if layer != Layer::None {
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert_eq!(view_of(&wb, cx), View::Canvas, "{sel}: back");
    }
}
