//! The bars round the canvas are drawn again only when what they show changes.

use super::*;

/// The views drawn and the frames drawn while `change` is on its way to the screen.
fn drawn(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut Workbench),
) -> (u64, u64) {
    let before = cx.update(|w, _| w.draw_counters());
    wb.update(cx, |t, cx| {
        change(t);
        cx.notify();
    });
    cx.run_until_parked();
    let after = cx.update(|w, _| w.draw_counters());
    (after.views - before.views, after.draws - before.draws)
}

/// A canvas at rest: what opening it lit and faded in is over.
fn at_rest(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open(fixtures::load("perf-long-chat").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(10));
    for _ in 0..3 {
        cx.next_frame();
    }
    (wb, cx)
}

#[gpui::test]
fn a_bar_is_drawn_again_only_when_what_it_shows_changes(cx: &mut TestAppContext) {
    let (wb, cx) = at_rest(cx);
    assert_eq!(drawn(&wb, cx, |_| ()), (0, 1), "nothing changed");
    let rail = drawn(&wb, cx, |t| t.scene.inbox += 1);
    assert_eq!(rail, (1, 1), "the rail, in the frame of the change");
    let pan = drawn(&wb, cx, |t| t.camera.pan.x += 40.);
    assert_eq!(pan, (0, 1), "a pan moves what is there");
    let zoom = drawn(&wb, cx, |t| t.scene.zoom_percent += 50);
    assert_eq!(zoom, (0, 1), "a zoom draws only its number again");
    // Tests have no glyphs to look at: this is what the bar reads as it paints.
    let (read, zoom) = wb.read_with(cx, |t, _| {
        let zoom = chrome::zoom_label(&t.scene, t.camera);
        (t.parts.percent.get(), zoom)
    });
    assert_eq!(read, zoom);
    let crumb = drawn(&wb, cx, |t| t.scene.crumb[1].text.push('!'));
    assert_eq!(crumb, (1, 1), "the crumb");
    let bar = drawn(&wb, cx, |t| t.scene.focus = !t.scene.focus);
    assert!(bar.0 >= 1, "the bottom bar");
    assert_eq!(drawn(&wb, cx, |_| ()), (0, 1), "and all rest again");
}
