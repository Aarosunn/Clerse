use super::composer::{chip_names, model_label};
use super::tips::hover_shows;
use super::*;
use crate::chat::slash::SuggestBody;
use clerse_protocol::{Account, Driver};

const AGY: (usize, i64) = (2, 3);

fn accounts(change: impl Fn(&mut Account)) -> Incoming {
    let mut accounts = fixtures::accounts();
    assert_eq!(accounts[AGY.0].driver, Driver::Antigravity);
    change(&mut accounts[AGY.0]);
    Incoming::msg(ServerMsg::event(Event::AccountsUpdated { accounts }))
}

fn click_on_drawn(cx: &mut VisualTestContext, sel: &'static str) {
    draw(cx);
    click_on(cx, sel);
}

#[gpui::test]
fn the_picker_asks_for_its_models_and_shows_them_once_they_come(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    incoming(&wb, cx, accounts(|a| a.models.clear()));
    sent(&wb, cx);
    click_on_drawn(cx, "composer-model");
    let asked = |cx: &mut VisualTestContext| {
        let of = |c: &Call| match c {
            Call::AccountModels { account_id } => Some(*account_id),
            _ => None,
        };
        sent_all(&wb, cx).iter().filter_map(of).collect::<Vec<_>>()
    };
    assert_eq!(asked(cx), [1, 2, AGY.1, 4]);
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
    assert_eq!(asked(cx), [1, 2, AGY.1, 4], "each time");
}

#[gpui::test]
fn a_list_that_comes_moves_no_row_under_the_pointer(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let told = |change: &dyn Fn(&mut Vec<Account>)| {
        let mut accounts = fixtures::accounts();
        change(&mut accounts);
        Incoming::msg(ServerMsg::event(Event::AccountsUpdated { accounts }))
    };
    let many: Vec<_> = (0..9)
        .map(|i| clerse_protocol::Model {
            id: format!("gpt-{i}"),
            name: format!("GPT {i}"),
            efforts: vec!["low".into()],
        })
        .collect();
    incoming(&wb, cx, told(&|all| all[3].models.clear()));
    let opened = |cx: &mut VisualTestContext| {
        click_on_drawn(cx, "composer-model");
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx);
    };
    let rows = ["picker-panel", "picker-account-3", "picker-model-2"];
    let rows = [
        rows[0],
        rows[1],
        rows[2],
        "picker-effort-0",
        "picker-level-1",
    ];
    let places = |cx: &mut VisualTestContext| rows.map(|r| cx.debug_bounds(r).expect(r).origin.y);
    opened(cx);
    let before = places(cx);
    let on = cx.debug_bounds("picker-model-2").unwrap().center();
    cx.simulate_mouse_move(on, None, gpui::Modifiers::none());
    let list = || {
        told(&|all| {
            all[0].models.swap(0, 2);
            all[0].models.push(many[0].clone());
            all[3].models = many.clone();
        })
    };
    incoming(&wb, cx, list());
    draw(cx);
    assert_eq!(
        places(cx),
        before,
        "five models where there was room for four"
    );
    click(cx, on);
    let win = wb.read_with(cx, |t, _| t.composer_win.unwrap());
    let label =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| model_label(t, win, "Opus 5.5"));
    assert_eq!(label(cx), "Sonnet 5.5");

    incoming(&wb, cx, told(&|all| all[3].models.clear()));
    opened(cx);
    click_on_drawn(cx, "picker-account-3");
    incoming(&wb, cx, list());
    cx.simulate_keystrokes("l j j j j j j j");
    draw(cx);
    draw(cx);
    let bounds = |cx: &mut VisualTestContext, r| cx.debug_bounds(r).expect(r);
    let (row, effort) = (bounds(cx, "picker-model-7"), bounds(cx, "picker-effort-0"));
    assert!(row.bottom() <= effort.top(), "{row:?} {effort:?}");
    assert!(row.top() >= bounds(cx, "picker-panel").top());
    cx.simulate_keystrokes("enter");
    assert_eq!(label(cx), "GPT 7");
}

#[gpui::test]
fn the_pill_says_the_mode_that_really_runs_and_why_there_is_no_bypass(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    click_on_drawn(cx, "composer-model");
    click_on_drawn(cx, "picker-account-2");
    click_on_drawn(cx, "picker-model-0");
    let auto = "text-tip: auto: edits, and commands Antigravity takes for safe, run without asking \u{b7} \
                no bypass: its CLI has that only for all chats at once";
    assert!(hover_shows(cx, "win-mode-frame-1", auto));
    incoming(&wb, cx, accounts(|a| a.auto_asks = true));
    let ask = "text-tip: ask: this login has no auto mode, so more asks \u{b7} no bypass: \
               its CLI has that only for all chats at once";
    assert!(hover_shows(cx, "win-mode-frame-1", ask));
    sent(&wb, cx);
    click_on(cx, "win-mode-frame-1");
    assert_eq!(sent(&wb, cx), [], "there is nothing to change to");
}

fn open_on_it(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            for n in &mut l.model.nodes {
                n.account_id = AGY.1;
            }
            l.dirty = true;
        });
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
    let told = super::refused::told(&wb, cx);
    assert_eq!(told.as_deref(), Some("Antigravity takes no images here"));
    wb.update_in(cx, super::super::Workbench::paste_attach);
    let told = super::refused::told(&wb, cx);
    assert_eq!(told.as_deref(), Some("Antigravity takes no images here"));

    let described = wb.update_in(cx, |t, _, _| t.live_mut().unwrap().model.describe(1));
    assert_eq!(described, []);
    assert_eq!(status(&wb, cx), no);
    assert_eq!(sent(&wb, cx), []);
}

#[gpui::test]
fn an_image_is_refused_by_the_chat_it_was_dropped_on_in_another_workspace_too(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("a.png");
    std::fs::write(&image, "x").unwrap();
    let (wb, cx) = open_on_it(cx);
    wb.update_in(cx, |t, w, cx| t.attach_paths(&[image], false, w, cx));
    open_workspace(&wb, cx, 2, &[]);
    let kept = wb.read_with(cx, |t, _| {
        t.drafts.values().map(|d| d.files.len()).sum::<usize>()
    });
    assert_eq!(kept, 0);
    assert_eq!(super::refused::told(&wb, cx), None, "not of this workspace");
    let chat = [node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    open_workspace(&wb, cx, 1, &chat);
    let told = super::refused::told(&wb, cx);
    assert_eq!(told.as_deref(), Some("Antigravity takes no images here"));
}

#[gpui::test]
fn compact_is_not_offered_and_typed_it_says_why_and_sends_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_on_it(cx);
    cx.update(|w, _| w.activate_window());
    let list = |cx: &mut VisualTestContext| -> Vec<String> {
        wb.read_with(cx, |t, cx| {
            let w = t.windows.get(&1).expect("the chat's window").read(cx);
            let s = w.composer_ui.as_ref().and_then(|c| c.suggest.clone());
            match s.map(|s| s.body) {
                Some(SuggestBody::Rows { rows, .. }) => {
                    rows.iter().map(|r| r.label.to_string()).collect()
                }
                Some(SuggestBody::Message(m)) => vec![m.to_string()],
                None => vec![],
            }
        })
    };
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/");
    assert_eq!(
        list(cx),
        [
            "/clear",
            "/wipe",
            "/wipe-now",
            "/model",
            "/effort",
            "/context",
            "/usage",
            "/resume"
        ]
    );
    sent_all(&wb, cx);
    cx.simulate_input("compact");
    assert_eq!(list(cx), [""; 0]);
    let why = ["/compact is not available with Antigravity"];
    for more in ["", " keep the tests"] {
        cx.simulate_input(more);
        cx.simulate_keystrokes("enter");
        assert_eq!(list(cx), why);
    }
    assert_eq!(
        box_text(&wb, cx),
        "/compact keep the tests",
        "the text stays"
    );
    click_on_drawn(cx, "composer-send");
    assert_eq!(list(cx), why, "the button too");
    assert_eq!(sent(&wb, cx), []);
}

#[gpui::test]
fn the_folder_card_offers_to_start_anyway_or_not_now(cx: &mut TestAppContext) {
    let (wb, cx) = open_on_it(cx);
    let send = Call::TurnSend {
        node_id: 2,
        prompt: "go".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    };
    let get = Call::FolderGet {
        project_id: 1,
        path: Some("/w".into()),
        driver: Driver::Antigravity,
    };
    let record = json!({"project_id": 1, "driver": "antigravity", "seen": "ab",
        "files": ["AGENTS.md"], "problems": [],
        "found": [{"kind": "whole", "file": "AGENTS.md", "name": "", "text": "be kind"}]});
    let asked = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let why =
                    clerse_protocol::RpcError::folder_question(Driver::Antigravity, "/w", "ask");
                let next = l.model.on_response(&send, Err(why));
                assert_eq!(next, std::slice::from_ref(&get), "about its own files");
                l.model.on_response(&get, Ok(record.clone()));
            });
        });
        draw(cx);
        draw(cx);
        let time = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
        cx.executor().advance_clock(time);
    };
    asked(&wb, cx);
    assert_eq!(cx.debug_bounds("folder-no-1"), None, "it could not be kept");
    click_on(cx, "folder-later-1");
    assert_eq!(box_text(&wb, cx), "go", "the text stays");
    assert_eq!(sent(&wb, cx), []);
    asked(&wb, cx);
    camera_saved(&wb, cx);
    click_on(cx, "folder-yes-1");
    let yes = Call::FolderAnswer {
        project_id: 1,
        path: Some("/w".into()),
        driver: Driver::Antigravity,
        answer: clerse_protocol::FolderChoice::Yes,
        seen: Some("ab".into()),
    };
    assert_eq!(sent(&wb, cx), [yes]);
}

#[gpui::test]
fn long_words_can_be_read(cx: &mut TestAppContext) {
    let (_wb, cx) = open_on_it(cx);
    cx.simulate_keystrokes("shift-b");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let whole = "text-tip: Antigravity does not answer side questions here";
    assert!(hover_shows(cx, "composer-status", whole));
    let auto = "text-tip: auto: edits, and commands Antigravity takes for safe, run without asking \u{b7} \
                no bypass: its CLI has that only for all chats at once";
    assert!(hover_shows(cx, "win-mode-frame-1", auto));
    let tip = cx.debug_bounds(auto).unwrap();
    assert!(
        tip.size.width < px(crate::canvas::fit::MIN_W / 2. + 10.),
        "{tip:?}"
    );
}
