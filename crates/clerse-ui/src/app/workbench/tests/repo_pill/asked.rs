use super::super::live_files::rows_inside;
use super::super::refused::no_spaces;
use super::*;
use clerse_protocol::{Driver, FolderChoice};
use serde_json::Value;

const API: &str = "/home/me/code/api";
const WEB: &str = "/home/me/code/web";

fn no_repo(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = one_chat(&[], cx);
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.home = Some("/home/me".into());
    });
    (wb, cx)
}

fn hook(driver: Driver, command: &str, answer: Option<FolderChoice>) -> Value {
    let file = ".claude/settings.json";
    json!({"project_id": 1, "driver": driver, "answer": answer, "seen": "ab", "files": [file],
        "found": [{"kind": "hook", "file": file, "name": "Stop", "text": command}], "problems": []})
}

fn get(driver: Driver, path: &str) -> Call {
    Call::FolderGet {
        project_id: 1,
        path: Some(path.into()),
        driver,
    }
}

fn hears_all(wb: &Entity<Workbench>, cx: &mut VisualTestContext, all: Vec<(Call, Value)>) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            for (call, value) in all {
                l.model.on_response(&call, Ok(value));
            }
        });
    });
    draw(cx);
    draw(cx);
}

fn both_added(wb: &Entity<Workbench>, cx: &mut VisualTestContext, command: &str) {
    let add = |path: &str| Call::RepoAdd {
        node_id: 1,
        path: path.into(),
    };
    let settings = || hook(Driver::Claude, command, None);
    let all = vec![
        (add(API), json!(chat(&[API]))),
        (add(WEB), json!(chat(&[API, WEB]))),
        (get(Driver::Claude, API), settings()),
        (get(Driver::Claude, WEB), settings()),
    ];
    hears_all(wb, cx, all);
}

fn says_yes_to_api(wb: &Entity<Workbench>, cx: &mut VisualTestContext, command: &str) {
    let time = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(time);
    sent(wb, cx);
    click_on(cx, "folder-yes-1");
    let calls = sent(wb, cx);
    let [yes @ Call::FolderAnswer { path, answer, .. }] = &calls[..] else {
        panic!("{calls:?}");
    };
    assert_eq!(
        (path.as_deref(), *answer),
        (Some(API), FolderChoice::Yes),
        "the first card is about api"
    );
    let taken = hook(Driver::Claude, command, Some(FolderChoice::Yes));
    hears_all(wb, cx, vec![(yes.clone(), taken)]);
}

fn begins(cx: &mut VisualTestContext, words: &str) {
    let card = cx.debug_bounds("perm-card").expect("the card");
    let rows = rows_inside(card, cx).into_iter().map(|(_, row)| row);
    let read = no_spaces(&rows.collect::<String>());
    let tt_is_one_glyph = "?";
    let words = no_spaces(words).replace("tt", tt_is_one_glyph);
    assert!(read.starts_with(&words), "{read} begins with {words}");
}

#[gpui::test]
fn the_cards_of_two_repos_with_the_same_hook_name_their_repo(cx: &mut TestAppContext) {
    let (wb, cx) = no_repo(cx);
    both_added(&wb, cx, "make lint");
    let api = "api has its own Claude settings ~/code/api Hook Stop";
    begins(cx, api);
    says_yes_to_api(&wb, cx, "make lint");
    let web = "web has its own Claude settings ~/code/web Hook Stop";
    begins(cx, web);
}

#[gpui::test]
fn the_next_repos_card_is_read_from_its_name_on(cx: &mut TestAppContext) {
    let (wb, cx) = no_repo(cx);
    let long = "make lint\n".repeat(80);
    both_added(&wb, cx, &long);
    let list = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.bounds());
    let head_shows = |cx: &mut VisualTestContext| {
        let down = cx.debug_bounds("perm-card").unwrap().top() - list.top();
        down >= px(0.) && down < px(60.)
    };
    assert!(head_shows(cx), "the first card opens at its name");
    cx.simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-9000.))),
        ..Default::default()
    });
    draw(cx);
    assert!(!head_shows(cx), "its answers stand far below");
    says_yes_to_api(&wb, cx, &long);
    assert!(head_shows(cx), "and so does the second");
}

#[gpui::test]
fn the_card_names_any_folder_whole(cx: &mut TestAppContext) {
    let (wb, cx) = no_repo(cx);
    let deep = format!("/w/{}/api", "a-long-name/".repeat(20).trim_end_matches('/'));
    let claude = "has its own Claude settings";
    let antigravity = "has files that Antigravity reads by itself";
    for (driver, path, words) in [
        (Driver::Claude, "/w/api", format!("api {claude} /w/api")),
        (
            Driver::Antigravity,
            "/w/api",
            format!("api {antigravity} /w/api"),
        ),
        (Driver::Claude, "/home/me", format!("me {claude} ~")),
        (Driver::Claude, "/", format!("/ {claude} /")),
        (Driver::Claude, &deep, format!("api {claude} {deep}")),
        (
            Driver::Claude,
            "/w/a\u{202e}b",
            format!("a?b {claude} /w/a?b"),
        ),
    ] {
        let send = Call::TurnSend {
            node_id: 2,
            prompt: "go".into(),
            options: Default::default(),
            attachments: vec![],
            goes_on: true,
        };
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let why = clerse_protocol::RpcError::folder_question(driver, path, "ask");
                l.model.on_response(&send, Err(why));
            });
        });
        let settings = hook(driver, "make lint", None);
        hears_all(&wb, cx, vec![(get(driver, path), settings)]);
        begins(cx, &format!("{words} Hook Stop"));
        click_on(cx, "folder-later-1");
    }
}
