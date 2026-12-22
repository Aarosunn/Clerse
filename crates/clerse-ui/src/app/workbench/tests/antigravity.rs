//! A chat on Antigravity: its models come when the picker asks for them, its pill says the mode it
//! really runs in, and what it does not have says so before anything is sent (ADR 0035).

use super::composer::{chip_names, model_label};
use super::tips::hover_shows;
use super::*;
use clerse_protocol::{Account, Driver};

/// The account of the page that runs on Antigravity, by its place and its id.
const AGY: (usize, i64) = (2, 3);

fn accounts(change: impl Fn(&mut Account)) -> Incoming {
    let mut accounts = fixtures::accounts();
    assert_eq!(accounts[AGY.0].driver, Driver::Antigravity);
    change(&mut accounts[AGY.0]);
    Incoming::msg(ServerMsg::event(Event::AccountsUpdated { accounts }))
}

fn click_on_drawn(cx: &mut VisualTestContext, sel: &'static str) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    click_on(cx, sel);
}

#[gpui::test]
fn the_picker_asks_for_its_models_and_shows_them_once_they_come(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    incoming(&wb, cx, accounts(|a| a.models.clear()));
    sent(&wb, cx);
    click_on_drawn(cx, "composer-model");
    let ask = Call::AccountModels { account_id: AGY.1 };
    assert_eq!(sent(&wb, cx), [ask], "only of the one that has said none");
    click_on_drawn(cx, "picker-account-2");
    let models = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let view = t.controls.picker().expect("it is open");
            view.rows.accounts[view.shown].models.clone()
        })
    };
    assert_eq!(models(cx), ["Default"]);
    incoming(&wb, cx, accounts(|_| {}));
    assert_eq!(models(cx), ["Gemini 4 Neon", "Gemini 4 Hydrogen"]);
    click_on_drawn(cx, "picker-model-1");
    let win = wb.read_with(cx, |t, _| t.composer_win.unwrap());
    let label = wb.read_with(cx, |t, _| model_label(t, win, "Opus 5.5"));
    assert!(label.contains("Gemini 4 Hydrogen"), "{label}");
    camera_saved(&wb, cx);
    sent(&wb, cx);
    click_on_drawn(cx, "composer-model");
    assert_eq!(sent(&wb, cx), [], "they are known now");
}

/// Picked for the next message, so that is what the pill is about.
#[gpui::test]
fn the_pill_says_the_mode_that_really_runs_and_why_there_is_no_bypass(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    click_on_drawn(cx, "composer-model");
    click_on_drawn(cx, "picker-account-2");
    click_on_drawn(cx, "picker-model-0");
    let auto = "text-tip: auto: Antigravity decides what is safe, the rest asks \u{b7} no bypass: \
                its CLI has that only for all chats at once";
    assert!(hover_shows(cx, "win-mode-frame-1", auto));
    incoming(&wb, cx, accounts(|a| a.auto_asks = true));
    let ask = "text-tip: ask: this login has no auto mode, so more asks \u{b7} no bypass: \
               its CLI has that only for all chats at once";
    assert!(hover_shows(cx, "win-mode-frame-1", ask));
    sent(&wb, cx);
    click_on(cx, "win-mode-frame-1");
    assert_eq!(sent(&wb, cx), [], "there is nothing to change to");
}

/// A chat whose messages are on Antigravity.
fn open_on_it(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            for n in &mut l.model.nodes {
                n.account_id = AGY.1;
            }
            l.dirty = true;
        })
    });
    cx.run_until_parked();
    sent(&wb, cx);
    (wb, cx)
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

#[gpui::test]
fn a_side_question_and_an_image_say_why_not_and_send_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_on_it(cx);
    cx.simulate_keystrokes("shift-b");
    assert!(wb.read_with(cx, |t, _| t.btw_mode()).is_none(), "no box");
    let no = "Antigravity does not answer side questions here";
    assert_eq!(status(&wb, cx), no);

    let dir = tempfile::tempdir().unwrap();
    let (image, text) = (dir.path().join("a.png"), dir.path().join("a.txt"));
    std::fs::write(&image, "x").unwrap();
    std::fs::write(&text, "x").unwrap();
    let both = [text, image];
    wb.update_in(cx, |t, w, cx| t.attach_paths(&both, false, w, cx));
    assert_eq!(chip_names(&wb, cx), ["a.txt"], "a text still goes along");
    assert_eq!(status(&wb, cx), "Antigravity takes no images here");
    wb.update_in(cx, |t, w, cx| t.paste_attach(w, cx));
    assert_eq!(status(&wb, cx), "Antigravity takes no images here");

    let described = wb.update_in(cx, |t, _, _| t.live_mut().unwrap().model.describe(1));
    assert_eq!(described, []);
    assert_eq!(status(&wb, cx), no);
    assert_eq!(sent(&wb, cx), []);
}
