//! H8a wiring: the Hub's New runs the folder picker (stubbed here: no terminal, no portal),
//! `project.add`s its folder, and an existing canvas opens when the toast's timer runs out.
use super::*;
use crate::hub::live::{Click, OPEN_DELAY_MS};
use std::time::Duration;

#[gpui::test]
fn new_picks_a_folder_adds_it_and_an_existing_canvas_opens_after_the_toast(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_live(cx);
    wb.update_in(cx, |t, w, cx| {
        t.folder_picker = || Ok(Some("/w".into()));
        t.model_key("tab", false, w, cx);
    });
    cx.run_until_parked();
    sent(&wb, cx);
    wb.update_in(cx, |t, w, cx| t.menu_click(Click::New, w, cx));
    cx.run_until_parked();
    let add = Call::ProjectAdd {
        path: "/w".into(),
        collection_id: None,
    };
    assert_eq!(sent(&wb, cx), std::slice::from_ref(&add));
    // The daemon answers the canvas it has for /w: project 1.
    let p = Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        ..Default::default()
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(&add, Ok(json!(p)));
            l.send_all(next);
        })
    });
    cx.run_until_parked();
    let view =
        |wb: &Entity<Workbench>, cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.view());
    assert_eq!(view(&wb, cx), View::Menu);
    cx.executor()
        .advance_clock(Duration::from_millis(OPEN_DELAY_MS - 100));
    cx.run_until_parked();
    assert_eq!(view(&wb, cx), View::Menu, "the toast shows first");
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(view(&wb, cx), View::Canvas);
}
