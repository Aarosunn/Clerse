use super::*;
use crate::hub::live::OPEN_DELAY_MS;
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
    cx.simulate_keystrokes("ctrl-o");
    cx.run_until_parked();
    let add = Call::ProjectAdd {
        path: "/w".into(),
        collection_id: None,
    };
    assert_eq!(sent(&wb, cx), std::slice::from_ref(&add));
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
        });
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

fn blank(id: i64, name: &str) -> Project {
    Project {
        id,
        path: format!("/clerse/{name}"),
        name: name.into(),
        home: Some(format!("/clerse/{name}")),
        ..Default::default()
    }
}

fn click_new(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update_in(cx, |t, w, cx| {
        t.folder_picker = || panic!("the folder picker opened");
        t.model_key("tab", false, w, cx);
    });
    cx.run_until_parked();
    sent(wb, cx);
    let at = cx.debug_bounds("menu-new").expect("New").center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn new_asks_a_name_and_enter_opens_the_blank_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    click_new(&wb, cx);
    assert_eq!(sent(&wb, cx), [], "nothing goes out before Enter");
    cx.simulate_keystrokes("w e b space / space a p i enter");
    cx.run_until_parked();
    let create = Call::ProjectCreate {
        name: Some("web / api".into()),
        collection_id: None,
    };
    assert_eq!(sent(&wb, cx), std::slice::from_ref(&create));
    assert!(cx.debug_bounds("menu-name-field").is_none());
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l
                .model
                .on_response(&create, Ok(json!(blank(7, "web / api"))));
            l.send_all(next);
        });
    });
    cx.run_until_parked();
    let at = wb.read_with(cx, |t, _| (t.view(), t.live_ref().unwrap().model.project));
    assert_eq!(at, (View::Canvas, Some(7)), "at once, without a toast");
    let next = sent(&wb, cx);
    assert!(next.contains(&Call::NodeList { project_id: 7 }), "{next:?}");
    assert!(!next.contains(&create), "{next:?}");
}

#[gpui::test]
fn the_field_of_new_is_under_new_also_in_the_narrowest_window(cx: &mut TestAppContext) {
    for (width, height) in [(1600., 1000.), (896., 561.)] {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(width), px(height)));
        click_new(&wb, cx);
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let new = cx.debug_bounds("menu-new").unwrap();
        let field = cx.debug_bounds("menu-name-field").expect("the field");
        let recent = cx.debug_bounds("menu-nav-0").unwrap();
        assert!(new.bottom() <= field.top(), "{new:?} {field:?}");
        assert!(field.bottom() <= recent.top(), "{field:?} {recent:?}");
    }
}

#[gpui::test]
fn the_empty_chat_of_a_new_canvas_stays_in_the_middle_as_its_answers_come(cx: &mut TestAppContext) {
    for (width, height) in [(1600., 1000.), (896., 561.)] {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(width), px(height)));
        click_new(&wb, cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let create = sent(&wb, cx).pop().expect("the new canvas");
        let steps = [
            (create, json!(blank(7, "canvas"))),
            (
                Call::CanvasChats { project_id: 7 },
                json!({"project_id": 7, "chats": []}),
            ),
            (Call::NodeList { project_id: 7 }, json!([])),
            (Call::CanvasGet { project_id: 7 }, json!(null)),
        ];
        let mut stood = None;
        for (call, value) in steps {
            wb.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    let next = l.model.on_response(&call, Ok(value));
                    l.send_all(next);
                });
            });
            if stood.is_none() {
                advance_chats(cx, 2.);
            }
            for _ in 0..20 {
                advance_chats(cx, 0.1);
                let win = sel(format!("win-{EMPTY_WIN}"));
                let now = cx.debug_bounds(win).expect("the empty chat");
                let c = wb.read_with(cx, |t, _| t.last_canvas.unwrap());
                let aside = f32::from(now.center().x) - (c.x + c.w / 2.);
                assert!(aside.abs() < 1., "{width}: after {call:?} at {now:?}");
                let by = now.origin - stood.get_or_insert(now).origin;
                let still = by.x.abs() < px(1.) && by.y.abs() < px(1.);
                assert!(still, "{width}: {call:?} moved it by {by:?}");
            }
        }
    }
}
