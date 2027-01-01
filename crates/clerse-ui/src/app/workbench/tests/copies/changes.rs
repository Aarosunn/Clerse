use super::*;
use clerse_protocol::{
    CopyDiff, CopyMerged, ErrorCode, FileChange, FilePatch, NodeStatus, PatchHunk, RpcError,
    ViewState,
};
use std::path::PathBuf;

const PATH: &str = "/fix-timeout";
const CARD: clerse_protocol::ViewId = 50;
const ADD: &str = "copy-add";
const OFF: &str = "copy-add-off";
const READY: &str = "copy-says: Deletes the copy with .env and target/. No undo.";

fn patch(path: &str, lines: &[&str]) -> FilePatch {
    FilePatch {
        path: path.into(),
        change: FileChange::Edited,
        hunks: vec![PatchHunk {
            old_start: 1,
            new_start: 1,
            lines: lines.iter().map(ToString::to_string).collect(),
        }],
        cut: None,
    }
}

fn diff(head: &str, files: Vec<FilePatch>) -> CopyDiff {
    CopyDiff {
        head: head.into(),
        count: files.len() as u32,
        files,
        uncommitted: Some(false),
        ignored: vec![".env".into(), "target/".into()],
    }
}

fn two_files() -> Vec<FilePatch> {
    vec![
        patch(
            "src/timeout.rs",
            &["-let a = 1;", "+let a = 2;", "+let b = 3;"],
        ),
        patch("src/keys.rs", &["+pub const KEY: u8 = 1;"]),
    ]
}

fn read() -> Call {
    Call::CopyDiff {
        project_id: 1,
        path: PATH.into(),
    }
}

fn merge(head: &str) -> Call {
    Call::CopyMerge {
        project_id: 1,
        path: PATH.into(),
        head: head.into(),
    }
}

type Answer = Result<serde_json::Value, RpcError>;

fn answer(wb: &Entity<Workbench>, cx: &mut VisualTestContext, call: &Call, with: Answer) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, with);
            l.send_all(next);
        });
    });
    cx.run_until_parked();
    opened(cx);
}

fn refuse(wb: &Entity<Workbench>, cx: &mut VisualTestContext, code: ErrorCode, why: &str) {
    answer(wb, cx, &merge("c0ffee"), Err(RpcError::new(code, why)));
}

fn merges(calls: &[Call]) -> Vec<&Call> {
    let is_merge = |c: &&Call| matches!(c, Call::CopyMerge { .. });
    calls.iter().filter(is_merge).collect()
}

fn presses(wb: &Entity<Workbench>, cx: &mut VisualTestContext, finds: &CopyDiff) -> Vec<Call> {
    click_on(cx, ADD);
    assert!(asks(wb, cx), "it looks before it merges");
    answer(wb, cx, &read(), Ok(json!(finds)));
    goes_out(wb, cx)
}

fn seen() -> CopyDiff {
    diff("c0ffee", two_files())
}

fn made(calls: &[Call]) -> Vec<&Call> {
    let is_made = |c: &&Call| matches!(c, Call::ViewCreate { .. });
    calls.iter().filter(is_made).collect()
}

fn list_with(change: impl Fn(&mut FolderCopy)) -> Vec<FolderCopy> {
    let mut copies = two_copies();
    change(&mut copies[0]);
    copies
}

fn open_card(
    files: Vec<FilePatch>,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    hears(&wb, cx, 1, two_copies());
    click_on(cx, "copy-pill: fix-timeout");
    goes_out(&wb, cx);
    click_on(cx, "copy-row: fix-timeout");
    opened(cx);
    assert!(!drawn(cx, POPUP), "the list closes");
    let calls = goes_out(&wb, cx);
    let [create] = made(&calls)[..] else {
        panic!("one card: {calls:?}");
    };
    let Call::ViewCreate { item, .. } = create else {
        panic!("just filtered");
    };
    let card = json!(a_view(CARD, item.clone()));
    answer(&wb, cx, create, Ok(card));
    assert!(goes_out(&wb, cx).contains(&read()), "the card asks");
    answer(&wb, cx, &read(), Ok(json!(diff("c0ffee", files))));
    (wb, cx)
}

#[gpui::test]
fn the_row_opens_the_changes_of_its_copy_file_by_file(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    all_drawn(
        cx,
        &[
            "file-head: src/timeout.rs +2 \u{2212}1",
            "file-head: src/keys.rs +1 \u{2212}0",
            ADD,
            READY,
        ],
    );
    let title = wb.read_with(cx, |t, _| {
        let card = crate::viewer::view_win(CARD);
        let card = t.scene.windows.iter().find(|w| w.id == card).unwrap();
        (card.title.clone(), card.meta.clone())
    });
    assert_eq!(title, ("fix-timeout".into(), Some("2 files".into())));

    click_on(cx, "copy-pill: fix-timeout");
    goes_out(&wb, cx);
    click_on(cx, "copy-row: fix-timeout");
    assert!(made(&goes_out(&wb, cx)).is_empty(), "it has its card");
}

#[gpui::test]
fn a_copy_without_changes_opens_nothing_and_one_whose_files_are_unknown_does(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = canvas(two_chats(), cx);
    let none = changes(copy("fix-timeout", &[1]), &[], &[]);
    hears(&wb, cx, 1, vec![none, copy("settings-field", &[20])]);
    click_on(cx, "copy-pill: fix-timeout");
    goes_out(&wb, cx);
    click_on(cx, "copy-row: fix-timeout");
    assert!(made(&goes_out(&wb, cx)).is_empty());
    assert!(drawn(cx, POPUP));
    click_on(cx, "copy-row: settings-field");
    assert_eq!(made(&goes_out(&wb, cx)).len(), 1);
}

#[gpui::test]
fn one_click_merges_once_what_was_shown_and_a_second_one_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    opened(cx);
    let at = cx.debug_bounds(ADD).expect("it can be pressed").center();
    click(cx, at);
    click(cx, at);
    let calls = goes_out(&wb, cx);
    let looks = calls.iter().filter(|c| **c == read()).count();
    assert_eq!((looks, merges(&calls).len()), (1, 0));
    assert!(drawn(cx, "copy-adding"));
    click(cx, at);
    assert!(goes_out(&wb, cx).is_empty(), "it looks already");
    answer(&wb, cx, &read(), Ok(json!(seen())));
    assert_eq!(merges(&goes_out(&wb, cx)), [&merge("c0ffee")]);
    assert!(drawn(cx, "copy-adding"));
    click(cx, at);
    assert_eq!(merges(&goes_out(&wb, cx)), Vec::<&Call>::new());

    hears(&wb, cx, 2, two_copies().split_off(1));
    assert!(
        drawn(cx, "copy-adding"),
        "the event comes before the answer"
    );
    let merged = CopyMerged {
        commit: "beef".into(),
        kept: None,
    };
    answer(&wb, cx, &merge("c0ffee"), Ok(json!(merged)));
    all_drawn(cx, &["copy-says: Added to your project"]);
    assert!(!drawn(cx, ADD) && !drawn(cx, OFF), "no button is left");
    click(cx, at);
    assert!(merges(&goes_out(&wb, cx)).is_empty());
}

#[gpui::test]
fn a_copy_that_was_merged_but_not_deleted_says_why(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    presses(&wb, cx, &seen());
    let merged = CopyMerged {
        commit: "beef".into(),
        kept: Some("no right to empty cache".into()),
    };
    answer(&wb, cx, &merge("c0ffee"), Ok(json!(merged)));
    let says = "copy-says: Added to your project. The copy is still there: no right to empty cache";
    all_drawn(cx, &[says]);
}

#[gpui::test]
fn while_a_chat_works_there_or_something_is_uncommitted_it_cannot_be_pressed(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_card(two_files(), cx);
    let works = |c: &mut FolderCopy| c.chats[0].works_now = true;
    let dirty = |c: &mut FolderCopy| c.uncommitted = Some(true);
    let cases = [
        (
            list_with(works),
            "copy-says: Permission timeouts works here",
        ),
        (list_with(dirty), "copy-says: uncommitted changes"),
        (
            list_with(|c| (works(c), dirty(c)).0),
            "copy-says: Permission timeouts works here \u{b7} uncommitted changes",
        ),
    ];
    for (at, (copies, why)) in (2..).zip(cases) {
        hears(&wb, cx, at, copies);
        all_drawn(cx, &[OFF, why]);
        assert!(!drawn(cx, ADD));
        click_on(cx, OFF);
        let calls = goes_out(&wb, cx);
        assert!(merges(&calls).is_empty(), "{why}");
        if calls.contains(&read()) {
            let dirty = CopyDiff {
                uncommitted: Some(true),
                ..seen()
            };
            answer(&wb, cx, &read(), Ok(json!(dirty)));
        }
    }
    hears(&wb, cx, 9, two_copies());
    assert!(
        asks(&wb, cx) && !drawn(cx, ADD),
        "what did they leave there?"
    );
    answer(&wb, cx, &read(), Ok(json!(seen())));
    all_drawn(cx, &[ADD, READY]);

    let mut reply = replied(4, &[]);
    reply.status = NodeStatus::Streaming;
    for node in [said(3, Some(2), Role::User, "And now?"), reply] {
        let event = Event::NodeCreated { node };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    }
    land_rows(&wb, cx);
    all_drawn(cx, &[OFF, "copy-says: Permission timeouts works here"]);
}

#[gpui::test]
fn a_copy_without_commits_has_nothing_to_add(cx: &mut TestAppContext) {
    let (_, cx) = open_card(vec![], cx);
    all_drawn(cx, &[OFF, "copy-says: nothing to add yet"]);
}

#[gpui::test]
fn a_conflict_names_its_files_a_refusal_its_reason_and_the_card_stays(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    let cases = [
        (
            ErrorCode::BadRequest,
            "nothing is merged: both sides changed src/timeout.rs",
            "copy-says: timeout.rs changed on both sides",
        ),
        (
            ErrorCode::BadRequest,
            "nothing is merged: both sides changed src/keys.rs, src/timeout.rs",
            "copy-says: keys.rs, timeout.rs changed on both sides",
        ),
        (
            ErrorCode::BadRequest,
            "nothing is merged: both sides changed else/where.rs and 2 more",
            "copy-says: nothing is merged: both sides changed else/where.rs and 2 more",
        ),
        (
            ErrorCode::Busy,
            "a command still works in /fix-timeout",
            "copy-says: a command still works in /fix-timeout",
        ),
    ];
    for (code, why, says) in cases {
        assert_eq!(merges(&presses(&wb, cx, &seen())).len(), 1, "{says}");
        refuse(&wb, cx, code, why);
        all_drawn(cx, &[says, ADD, "file-head: src/timeout.rs +2 \u{2212}1"]);
        let asks = Call::CopyList { project_id: 1 };
        assert!(goes_out(&wb, cx).contains(&asks), "what holds it back now?");
    }
}

#[gpui::test]
fn the_file_of_a_conflict_leads_to_its_change(cx: &mut TestAppContext) {
    let many: Vec<String> = (0..200).map(|i| format!("+line {i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let files = vec![
        patch("a.rs", &many),
        patch("b.rs", &["+b"]),
        patch("c.rs", &["+c"]),
    ];
    let (wb, cx) = open_card(files.clone(), cx);
    all_drawn(cx, &["file-at-top: a.rs", "diff-place-1"]);
    presses(&wb, cx, &diff("c0ffee", files));
    let why = "nothing is merged: both sides changed b.rs";
    refuse(&wb, cx, ErrorCode::BadRequest, why);
    jumps(cx, "copy-clash: b.rs");
    all_drawn(cx, &["file-at-top: b.rs", "diff-place-2"]);
    jumps(cx, "diff-next");
    all_drawn(cx, &["file-at-top: c.rs"]);
    jumps(cx, "diff-next");
    all_drawn(cx, &["file-at-top: c.rs"]);
    jumps(cx, "diff-prev");
    all_drawn(cx, &["file-at-top: b.rs"]);
}

fn jumps(cx: &mut VisualTestContext, name: &'static str) {
    let start = clerse_theme::motion::now_ms();
    clerse_theme::motion::hold_clock(start);
    click_on(cx, name);
    for later in [1000., 2000.] {
        frame_at(cx, start + later);
    }
}

fn frame_at(cx: &mut VisualTestContext, ms: f64) {
    clerse_theme::motion::hold_clock(ms);
    draw(cx);
}

#[gpui::test]
fn the_next_file_glides_to_the_top_and_two_clicks_go_two_files(cx: &mut TestAppContext) {
    let long: Vec<String> = (0..60).map(|i| format!("+line {i}")).collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    let files = ["a.rs", "b.rs", "c.rs", "d.rs"].map(|f| patch(f, &long));
    let (_wb, cx) = open_card(files.to_vec(), cx);
    clerse_theme::motion::force_on();
    let start = clerse_theme::motion::now_ms();
    clerse_theme::motion::hold_clock(start);
    draw(cx);
    let first = "file-head: a.rs +60 \u{2212}0";
    assert!(drawn(cx, first));
    click_on(cx, "diff-next");
    frame_at(cx, start + 20.);
    all_drawn(cx, &["file-at-top: a.rs"]);
    assert!(
        !drawn(cx, first),
        "on its way, its first row is out of sight"
    );
    click_on(cx, "diff-next");
    frame_at(cx, start + 1000.);
    frame_at(cx, start + 2000.);
    all_drawn(cx, &["file-at-top: c.rs", "diff-place-3"]);
}

#[gpui::test]
fn a_newer_commit_is_shown_first_and_nothing_is_merged(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    presses(&wb, cx, &seen());
    refuse(&wb, cx, ErrorCode::Conflict, "a newer commit: look again");
    let calls = goes_out(&wb, cx);
    assert!(calls.contains(&read()) && merges(&calls).is_empty());
    assert!(!drawn(cx, ADD), "not before the new changes are there");
    let newer = diff("f00d", vec![patch("src/new.rs", &["+new"])]);
    answer(&wb, cx, &read(), Ok(json!(newer)));
    all_drawn(
        cx,
        &[
            "file-head: src/new.rs +1 \u{2212}0",
            "copy-says: New changes came in. Look again, then add them.",
        ],
    );
    assert!(merges(&goes_out(&wb, cx)).is_empty(), "he clicks again");
    let newer = diff("f00d", vec![patch("src/new.rs", &["+new"])]);
    assert_eq!(merges(&presses(&wb, cx, &newer)), [&merge("f00d")]);
}

#[gpui::test]
fn when_the_folder_moved_on_the_daemons_reason_is_told(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    presses(&wb, cx, &seen());
    refuse(&wb, cx, ErrorCode::Conflict, "/w has another commit since");
    answer(&wb, cx, &read(), Ok(json!(diff("c0ffee", two_files()))));
    all_drawn(cx, &[ADD, "copy-says: /w has another commit since"]);
}

#[gpui::test]
fn what_goes_with_the_copy_is_named_before_the_click(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    let cases: [(&[&str], &str); 3] = [
        (&[], "copy-says: Deletes the copy. No undo."),
        (
            &["target/"],
            "copy-says: Deletes the copy with target/. No undo.",
        ),
        (
            &[".env", "a", "b", "c"],
            "copy-says: Deletes the copy with .env and 3 more. No undo.",
        ),
    ];
    for (ignored, says) in cases {
        let ignored = ignored.iter().map(ToString::to_string).collect();
        let diff = CopyDiff {
            ignored,
            ..diff("c0ffee", two_files())
        };
        answer(&wb, cx, &read(), Ok(json!(diff)));
        all_drawn(cx, &[says]);
    }
}

fn comes_back(wb: &Entity<Workbench>, cx: &mut VisualTestContext, copies: Vec<FolderCopy>) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_closed("gone");
            l.model.on_disconnected("gone");
        });
    });
    draw(cx);
    assert!(!drawn(cx, ADD), "nobody is there to merge it");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_connected();
            l.model.open_project(1);
            let nodes = Call::NodeList { project_id: 1 };
            l.model.on_response(&nodes, Ok(json!(two_chats())));
            let list = Call::CopyList { project_id: 1 };
            l.model.on_response(&list, Ok(json!(read_at(1, copies))));
        });
    });
    land_rows(wb, cx);
    assert!(goes_out(wb, cx).contains(&read()), "what is there now?");
}

fn lost(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    presses(wb, cx, &seen());
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.on_lost(1, &merge("c0ffee")));
    });
}

#[gpui::test]
fn after_a_lost_answer_a_copy_that_is_still_there_can_be_added_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    lost(&wb, cx);
    comes_back(&wb, cx, two_copies());
    assert!(!drawn(cx, ADD), "not before it has looked");
    answer(&wb, cx, &read(), Ok(json!(diff("c0ffee", two_files()))));
    let says = "copy-says: The connection was lost. Nothing was added yet.";
    all_drawn(cx, &[ADD, says]);
    assert_eq!(merges(&presses(&wb, cx, &seen())).len(), 1);
}

#[gpui::test]
fn after_a_lost_answer_a_copy_that_is_gone_is_not_called_added(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    lost(&wb, cx);
    comes_back(&wb, cx, two_copies().split_off(1));
    let gone = RpcError::new(ErrorCode::NotFound, "no copy is there");
    answer(&wb, cx, &read(), Err(gone));
    let says = "copy-says: The connection was lost, and the copy is gone now. \
                Look in your project whether its changes are there.";
    all_drawn(cx, &[says, "file-head: src/timeout.rs +2 \u{2212}1"]);
    assert!(!drawn(cx, ADD) && !drawn(cx, OFF));
}

#[gpui::test]
fn after_a_lost_answer_a_copy_without_changes_left_was_added(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    lost(&wb, cx);
    comes_back(&wb, cx, two_copies());
    answer(&wb, cx, &read(), Ok(json!(diff("c0ffee", vec![]))));
    let says = "copy-says: The connection was lost, but the changes are in your project. \
                The copy is still there.";
    all_drawn(cx, &[OFF, says]);
}

#[gpui::test]
fn no_card_opens_by_itself_and_one_from_before_reads_its_copy_anew(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    hears(&wb, cx, 1, list_with(|c| c.chats[0].works_now = true));
    hears(&wb, cx, 2, two_copies());
    let calls = goes_out(&wb, cx);
    assert!(made(&calls).is_empty() && !calls.contains(&read()));

    let item = serde_json::from_value(
        json!({"kind": "diff", "title": "fix-timeout", "path": PATH, "text": ""}),
    );
    let mut closed = a_view(CARD, item.unwrap());
    closed.state = ViewState::Closed;
    let list = Call::ViewList { project_id: 1 };
    answer(&wb, cx, &list, Ok(json!([closed])));
    assert!(
        !goes_out(&wb, cx).contains(&read()),
        "a closed card asks nothing"
    );
    closed.state = ViewState::Open;
    answer(&wb, cx, &list, Ok(json!([closed])));
    assert!(goes_out(&wb, cx).contains(&read()));
    let gone = RpcError::new(ErrorCode::NotFound, "no copy is there");
    answer(&wb, cx, &read(), Err(gone));
    all_drawn(cx, &["copy-says: This copy is not there any more."]);
    assert!(!goes_out(&wb, cx).contains(&read()), "asked once");
}

#[gpui::test]
fn the_branch_it_went_into_is_named_when_it_is_known(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            assert!(l.model.copy_goes_into(PATH, Some("main".into())));
        });
    });
    presses(&wb, cx, &seen());
    let merged = CopyMerged {
        commit: "beef".into(),
        kept: None,
    };
    answer(&wb, cx, &merge("c0ffee"), Ok(json!(merged)));
    all_drawn(cx, &["copy-says: Added to main"]);
}

#[gpui::test]
fn files_that_all_fit_have_no_steps_and_one_left_out_is_counted(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    assert!(!drawn(cx, "diff-place-1") && !drawn(cx, "diff-next"));
    let more = CopyDiff {
        count: 203,
        ..diff("c0ffee", two_files())
    };
    answer(&wb, cx, &read(), Ok(json!(more)));
    let meta = wb.read_with(cx, |t, _| {
        let card = crate::viewer::view_win(CARD);
        let card = t.scene.windows.iter().find(|w| w.id == card).unwrap();
        card.meta.clone()
    });
    assert_eq!(meta.as_deref(), Some("203 files"));
}

#[gpui::test]
fn a_diff_of_ten_thousand_lines_draws_only_what_is_in_sight(cx: &mut TestAppContext) {
    let many: Vec<String> = (0..10_000).map(|i| format!("+let a{i} = {i};")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let (_, cx) = open_card(vec![patch("a.rs", &many)], cx);
    draw(cx);
    assert!(cx.glyphs().len() < 20_000, "{}", cx.glyphs().len());
}

#[gpui::test]
fn the_clicks_of_a_card_leave_the_keys_in_the_message_box(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    cx.simulate_keystrokes("i");
    opened(cx);
    cx.simulate_input("go");
    let typed = box_text(&wb, cx);
    assert!(typed.ends_with("go"), "{typed}");
    click_on(cx, ADD);
    opened(cx);
    assert!(drawn(cx, "copy-adding"));
    answer(&wb, cx, &read(), Ok(json!(seen())));
    cx.simulate_input(" on");
    let merged = CopyMerged {
        commit: "beef".into(),
        kept: None,
    };
    answer(&wb, cx, &merge("c0ffee"), Ok(json!(merged)));
    cx.simulate_input(" now");
    assert_eq!(box_text(&wb, cx), format!("{typed} on now"));
}

fn add(wb: &Entity<Workbench>, cx: &mut VisualTestContext, kept: Option<&str>) {
    presses(wb, cx, &seen());
    let merged = CopyMerged {
        commit: "beef".into(),
        kept: kept.map(Into::into),
    };
    answer(wb, cx, &merge("c0ffee"), Ok(json!(merged)));
    goes_out(wb, cx);
}

fn asks(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    let calls = goes_out(wb, cx);
    assert!(merges(&calls).is_empty());
    calls.contains(&read())
}

fn not_there() -> Answer {
    Err(RpcError::new(ErrorCode::NotFound, "no copy is there"))
}

fn at_head(head: &str) -> Vec<FolderCopy> {
    list_with(|c| c.head = Some(head.into()))
}

fn newer() -> serde_json::Value {
    json!(diff("f00d", vec![patch("src/new.rs", &["+new"])]))
}

const ADDED: &str = "copy-says: Added to your project";
const NEW_FILE: &str = "file-head: src/new.rs +1 \u{2212}0";

fn can_be_added_anew(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    all_drawn(cx, &[NEW_FILE, ADD, READY]);
    assert!(!drawn(cx, "file-head: src/timeout.rs +2 \u{2212}1"));
    let newer = diff("f00d", vec![patch("src/new.rs", &["+new"])]);
    assert_eq!(merges(&presses(wb, cx, &newer)), [&merge("f00d")]);
}

#[gpui::test]
fn a_list_from_before_the_merge_does_not_offer_it_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    add(&wb, cx, None);
    hears(&wb, cx, 2, two_copies());
    assert!(asks(&wb, cx), "is it there again?");
    all_drawn(cx, &[ADDED]);
    assert!(!drawn(cx, ADD) && !drawn(cx, OFF));
    answer(&wb, cx, &read(), not_there());
    hears(&wb, cx, 3, two_copies().split_off(1));
    assert!(!asks(&wb, cx), "it is gone, as it should be");
    all_drawn(cx, &[ADDED, "file-head: src/timeout.rs +2 \u{2212}1"]);
}

#[gpui::test]
fn a_merged_copy_that_is_made_again_with_new_work_can_be_added(cx: &mut TestAppContext) {
    for is_seen_gone in [true, false] {
        let (wb, cx) = open_card(two_files(), cx);
        add(&wb, cx, None);
        if is_seen_gone {
            hears(&wb, cx, 2, two_copies().split_off(1));
            assert!(!asks(&wb, cx));
        }
        hears(&wb, cx, 3, at_head("f00d"));
        assert!(asks(&wb, cx), "seen gone: {is_seen_gone}");
        answer(&wb, cx, &read(), Ok(newer()));
        can_be_added_anew(&wb, cx);
    }
}

#[gpui::test]
fn a_merged_copy_that_is_made_again_without_new_work_has_nothing_to_add(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    add(&wb, cx, None);
    hears(&wb, cx, 2, two_copies().split_off(1));
    hears(&wb, cx, 3, two_copies());
    assert!(asks(&wb, cx));
    answer(&wb, cx, &read(), Ok(json!(diff("c0ffee", vec![]))));
    all_drawn(cx, &[OFF, "copy-says: nothing to add yet"]);
    click_on(cx, OFF);
    assert!(!asks(&wb, cx));

    hears(&wb, cx, 4, at_head("f00d"));
    assert!(asks(&wb, cx));
    answer(&wb, cx, &read(), Ok(newer()));
    can_be_added_anew(&wb, cx);
}

const KEPT: &str =
    "copy-says: Added to your project. The copy is still there: no right to empty cache";

#[gpui::test]
fn a_merged_copy_that_was_kept_says_so_until_there_is_new_work_in_it(cx: &mut TestAppContext) {
    let dirty = || list_with(|c| c.uncommitted = Some(true));
    let unknown = || list_with(|c| (c.head, c.uncommitted) = (None, None));
    for new_work in [at_head("f00d"), dirty(), unknown()] {
        let (wb, cx) = open_card(two_files(), cx);
        add(&wb, cx, Some("no right to empty cache"));
        hears(&wb, cx, 2, two_copies());
        assert!(!asks(&wb, cx), "nothing is new");
        hears(&wb, cx, 3, unknown());
        assert!(asks(&wb, cx), "nobody knows");
        answer(&wb, cx, &read(), Ok(json!(diff("c0ffee", vec![]))));
        all_drawn(cx, &[KEPT, "file-head: src/timeout.rs +2 \u{2212}1"]);

        let is_dirty = new_work[0].uncommitted == Some(true);
        hears(&wb, cx, 4, new_work);
        assert!(asks(&wb, cx));
        all_drawn(cx, &[KEPT]);
        if is_dirty {
            let uncommitted = CopyDiff {
                uncommitted: Some(true),
                ..diff("c0ffee", vec![])
            };
            answer(&wb, cx, &read(), Ok(json!(uncommitted)));
            all_drawn(cx, &[OFF, "copy-says: uncommitted changes"]);
        } else {
            answer(&wb, cx, &read(), Ok(newer()));
            can_be_added_anew(&wb, cx);
        }
    }
}

#[gpui::test]
fn a_kept_copy_that_is_gone_later_is_not_called_still_there(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    add(&wb, cx, Some("no right to empty cache"));
    hears(&wb, cx, 2, two_copies().split_off(1));
    let says =
        "copy-says: Added to your project. Deleting the copy failed: no right to empty cache";
    all_drawn(cx, &[says]);
    hears(&wb, cx, 3, two_copies());
    assert!(asks(&wb, cx), "made again, at the same commit");
    answer(&wb, cx, &read(), Ok(json!(diff("c0ffee", vec![]))));
    all_drawn(cx, &[OFF, "copy-says: nothing to add yet"]);
}

#[gpui::test]
fn a_copy_that_is_back_after_it_was_gone_can_be_added(cx: &mut TestAppContext) {
    const GONE: &str = "copy-says: This copy is not there any more.";
    for head in ["c0ffee", "f00d"] {
        let (wb, cx) = open_card(two_files(), cx);
        presses(&wb, cx, &seen());
        refuse(&wb, cx, ErrorCode::NotFound, "no copy is there");
        all_drawn(cx, &[GONE]);
        hears(&wb, cx, 2, two_copies());
        assert!(asks(&wb, cx));
        assert!(!drawn(cx, ADD), "not before it has looked");
        answer(&wb, cx, &read(), not_there());
        all_drawn(cx, &[GONE]);

        hears(&wb, cx, 3, two_copies().split_off(1));
        assert!(!asks(&wb, cx));
        hears(&wb, cx, 4, at_head(head));
        assert!(asks(&wb, cx), "{head}");
        answer(&wb, cx, &read(), Ok(json!(diff(head, two_files()))));
        all_drawn(cx, &[ADD, READY]);
        let again = diff(head, two_files());
        assert_eq!(merges(&presses(&wb, cx, &again)), [&merge(head)]);
    }
}

#[gpui::test]
fn a_reason_from_before_the_copy_was_gone_is_not_told_of_the_next_one(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.copy_goes_into(PATH, Some("main".into()));
        });
    });
    presses(&wb, cx, &seen());
    refuse(&wb, cx, ErrorCode::Busy, "a command still works there");
    hears(&wb, cx, 2, two_copies().split_off(1));
    goes_out(&wb, cx);
    hears(&wb, cx, 3, two_copies());
    assert!(asks(&wb, cx));
    hears(&wb, cx, 4, two_copies().split_off(1));
    hears(&wb, cx, 5, two_copies());
    assert!(!asks(&wb, cx), "one look at a time");
    answer(&wb, cx, &read(), Ok(json!(diff("c0ffee", two_files()))));
    assert!(asks(&wb, cx), "it may have been the one before");
    assert!(!drawn(cx, ADD));
    answer(&wb, cx, &read(), Ok(json!(diff("c0ffee", two_files()))));
    all_drawn(cx, &[ADD, READY]);
    let into = wb.read_with(cx, |t, _| {
        t.live_ref()
            .unwrap()
            .model
            .copy_card(PATH)
            .unwrap()
            .into
            .clone()
    });
    assert_eq!(into, None, "looked up again");
}

#[gpui::test]
fn after_a_reconnect_a_merged_card_looks_at_its_copy_again(cx: &mut TestAppContext) {
    for is_back in [true, false] {
        let (wb, cx) = open_card(two_files(), cx);
        add(&wb, cx, None);
        let listed = match is_back {
            true => at_head("f00d"),
            false => two_copies().split_off(1),
        };
        comes_back(&wb, cx, listed);
        if is_back {
            answer(&wb, cx, &read(), Ok(newer()));
            can_be_added_anew(&wb, cx);
        } else {
            answer(&wb, cx, &read(), not_there());
            all_drawn(cx, &[ADDED]);
        }
    }
}

#[gpui::test]
fn a_merged_card_that_is_put_away_looks_again_when_it_is_opened(cx: &mut TestAppContext) {
    for state in [ViewState::Minimised, ViewState::Closed] {
        let (wb, cx) = open_card(two_files(), cx);
        add(&wb, cx, None);
        card_is(&wb, cx, state);
        hears(&wb, cx, 2, at_head("f00d"));
        assert!(!asks(&wb, cx), "{state:?} asks nothing");
        card_is(&wb, cx, ViewState::Open);
        assert!(asks(&wb, cx), "{state:?}");
        answer(&wb, cx, &read(), Ok(newer()));
        can_be_added_anew(&wb, cx);
    }
}

#[gpui::test]
fn what_was_said_of_an_older_commit_is_not_said_of_the_next_one(cx: &mut TestAppContext) {
    for is_lost in [true, false] {
        let (wb, cx) = open_card(two_files(), cx);
        if is_lost {
            lost(&wb, cx);
            comes_back(&wb, cx, at_head("f00d"));
        } else {
            presses(&wb, cx, &seen());
            let why = "nothing is merged: both sides changed src/timeout.rs";
            refuse(&wb, cx, ErrorCode::BadRequest, why);
            all_drawn(cx, &["copy-says: timeout.rs changed on both sides"]);
            goes_out(&wb, cx);
            hears(&wb, cx, 2, at_head("f00d"));
            assert!(asks(&wb, cx));
        }
        answer(&wb, cx, &read(), Ok(newer()));
        let says = "copy-says: New changes came in. Look again, then add them.";
        all_drawn(cx, &[NEW_FILE, ADD, says]);
    }
}

fn card_is(wb: &Entity<Workbench>, cx: &mut VisualTestContext, state: ViewState) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let mut view = l.model.views[0].clone();
            view.state = state;
            l.model.apply(Event::ViewUpdated { view });
        });
    });
    land_rows(wb, cx);
}

fn with_a_database() -> CopyDiff {
    let mut diff = seen();
    diff.ignored.insert(1, "data.db".into());
    diff
}

const WITH_DATABASE: &str = "copy-says: Deletes the copy with .env and 2 more. No undo.";
const CHANGED: &str = "copy-says: Something changed since you looked. \
                       Nothing was added: look again, then add it.";
const FIRST_FILE: &str = "file-head: src/timeout.rs +2 \u{2212}1";

#[gpui::test]
fn what_a_chat_left_in_the_copy_is_named_before_the_button_is_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    hears(&wb, cx, 2, list_with(|c| c.chats[0].works_now = true));
    hears(&wb, cx, 3, list_with(|c| c.chats[0].works_now = true));
    assert!(!asks(&wb, cx), "not while it works");
    hears(&wb, cx, 4, two_copies());
    assert!(asks(&wb, cx), "the same commit, but what else?");
    all_drawn(cx, &[OFF, READY, FIRST_FILE]);
    click_on(cx, OFF);
    hears(&wb, cx, 5, two_copies());
    assert!(goes_out(&wb, cx).is_empty(), "one look at a time");
    answer(&wb, cx, &read(), Ok(json!(with_a_database())));
    all_drawn(cx, &[ADD, WITH_DATABASE]);
    hears(&wb, cx, 6, two_copies());
    assert!(!asks(&wb, cx), "once is enough");
    assert_eq!(merges(&presses(&wb, cx, &with_a_database())).len(), 1);
}

#[gpui::test]
fn a_reply_that_ends_makes_the_card_look_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    let mut reply = replied(4, &[]);
    reply.status = NodeStatus::Streaming;
    let mut ended = reply.clone();
    ended.status = NodeStatus::Done;
    for node in [said(3, Some(2), Role::User, "And now?"), reply] {
        let event = Event::NodeCreated { node };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    }
    land_rows(&wb, cx);
    all_drawn(cx, &[OFF, "copy-says: Permission timeouts works here"]);
    goes_out(&wb, cx);
    let event = Event::NodeUpdated { node: ended };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    land_rows(&wb, cx);
    assert!(asks(&wb, cx) && !drawn(cx, ADD));
    answer(&wb, cx, &read(), Ok(json!(with_a_database())));
    all_drawn(cx, &[ADD, WITH_DATABASE]);
}

#[gpui::test]
fn coming_back_to_the_window_looks_what_is_there_now(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    goes_out(&wb, cx);
    answer(&wb, cx, &read(), Ok(json!(seen())));
    all_drawn(cx, &[ADD, READY]);
    cx.deactivate_window();
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    draw(cx);
    assert!(asks(&wb, cx));
    all_drawn(cx, &[OFF, READY, FIRST_FILE]);
    answer(&wb, cx, &read(), Ok(json!(with_a_database())));
    all_drawn(cx, &[ADD, WITH_DATABASE]);
}

#[gpui::test]
fn a_card_that_was_put_away_looks_again_before_it_offers_the_button(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    card_is(&wb, cx, ViewState::Minimised);
    assert!(!asks(&wb, cx));
    card_is(&wb, cx, ViewState::Open);
    assert!(asks(&wb, cx) && !drawn(cx, ADD));
    answer(&wb, cx, &read(), Ok(json!(with_a_database())));
    all_drawn(cx, &[ADD, WITH_DATABASE]);
}

#[gpui::test]
fn a_file_put_there_after_the_last_look_is_named_and_not_deleted(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    assert!(merges(&presses(&wb, cx, &with_a_database())).is_empty());
    all_drawn(cx, &[ADD, CHANGED, WITH_DATABASE, FIRST_FILE]);
    assert!(!asks(&wb, cx), "he clicks again");
    assert_eq!(merges(&presses(&wb, cx, &with_a_database())).len(), 1);
}

#[gpui::test]
fn whatever_else_is_found_at_the_click_merges_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    let fewer = CopyDiff {
        ignored: vec![".env".into()],
        ..seen()
    };
    assert!(merges(&presses(&wb, cx, &fewer)).is_empty());
    let without = "copy-says: Deletes the copy with .env. No undo.";
    all_drawn(cx, &[ADD, CHANGED, without]);

    let unknown = CopyDiff {
        uncommitted: None,
        ..fewer
    };
    assert!(merges(&presses(&wb, cx, &unknown)).is_empty());
    let says = "copy-says: Nothing was added. Nobody can say whether everything is committed.";
    all_drawn(cx, &[ADD, says]);

    let newer = diff("f00d", vec![patch("src/new.rs", &["+new"])]);
    assert!(merges(&presses(&wb, cx, &newer)).is_empty());
    let says = "copy-says: New changes came in. Look again, then add them.";
    all_drawn(cx, &[ADD, NEW_FILE, says, READY]);

    let dirty = CopyDiff {
        uncommitted: Some(true),
        ..newer
    };
    assert!(merges(&presses(&wb, cx, &dirty)).is_empty());
    all_drawn(cx, &[OFF, "copy-says: uncommitted changes"]);
}

#[gpui::test]
fn a_look_that_fails_at_the_click_merges_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    click_on(cx, ADD);
    let failed = RpcError::new(ErrorCode::Internal, "git took too long");
    answer(&wb, cx, &read(), Err(failed));
    let calls = goes_out(&wb, cx);
    assert!(calls.contains(&read()) && merges(&calls).is_empty());
    let says = "copy-says: Nothing was added. The copy could not be read: git took too long";
    all_drawn(cx, &[ADD, says, READY]);

    click_on(cx, ADD);
    answer(&wb, cx, &read(), not_there());
    assert!(merges(&goes_out(&wb, cx)).is_empty());
    all_drawn(cx, &["copy-says: This copy is not there any more."]);
}

#[gpui::test]
fn a_connection_lost_during_the_look_merges_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    click_on(cx, ADD);
    assert!(asks(&wb, cx));
    comes_back(&wb, cx, two_copies());
    assert!(!drawn(cx, ADD) && !drawn(cx, "copy-adding"));
    answer(&wb, cx, &read(), Ok(json!(seen())));
    assert!(!asks(&wb, cx));
    let says = "copy-says: The connection was lost. Nothing was added yet.";
    all_drawn(cx, &[ADD, says, READY]);
}

#[gpui::test]
fn a_chat_that_begins_during_the_look_keeps_the_copy(cx: &mut TestAppContext) {
    for has_ended in [false, true] {
        let (wb, cx) = open_card(two_files(), cx);
        click_on(cx, ADD);
        assert!(asks(&wb, cx));
        hears(&wb, cx, 2, list_with(|c| c.chats[0].works_now = true));
        if has_ended {
            hears(&wb, cx, 3, two_copies());
        }
        answer(&wb, cx, &read(), Ok(json!(seen())));
        assert!(!drawn(cx, ADD));
        if has_ended {
            assert!(asks(&wb, cx), "what did it leave there?");
        } else {
            assert!(!asks(&wb, cx));
            all_drawn(cx, &[OFF, "copy-says: Permission timeouts works here"]);
            hears(&wb, cx, 3, two_copies());
            assert!(asks(&wb, cx));
        }
        answer(&wb, cx, &read(), Ok(json!(with_a_database())));
        all_drawn(cx, &[ADD, CHANGED, WITH_DATABASE]);
    }
}

#[gpui::test]
fn a_copy_made_again_during_the_look_is_not_merged(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    click_on(cx, ADD);
    assert!(asks(&wb, cx));
    hears(&wb, cx, 2, two_copies().split_off(1));
    hears(&wb, cx, 3, two_copies());
    answer(&wb, cx, &read(), Ok(json!(seen())));
    assert!(asks(&wb, cx));
    answer(&wb, cx, &read(), Ok(json!(seen())));
    assert!(!asks(&wb, cx));
    all_drawn(cx, &[ADD, CHANGED, READY]);
}

#[gpui::test]
fn a_card_closed_during_the_look_merges_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    click_on(cx, ADD);
    assert!(asks(&wb, cx));
    card_is(&wb, cx, ViewState::Closed);
    answer(&wb, cx, &read(), Ok(json!(seen())));
    assert!(!asks(&wb, cx));

    card_is(&wb, cx, ViewState::Open);
    assert!(asks(&wb, cx));
    card_is(&wb, cx, ViewState::Closed);
    card_is(&wb, cx, ViewState::Open);
    assert!(!asks(&wb, cx), "one look at a time");
    answer(&wb, cx, &read(), Ok(json!(seen())));
    assert!(asks(&wb, cx), "that was from before it was closed");
    assert!(!drawn(cx, ADD));
    answer(&wb, cx, &read(), Ok(json!(with_a_database())));
    all_drawn(cx, &[ADD, WITH_DATABASE]);
}

#[gpui::test]
fn what_is_deleted_is_named_beside_every_reason(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    presses(&wb, cx, &seen());
    refuse(&wb, cx, ErrorCode::Busy, "a command still works there");
    all_drawn(cx, &[ADD, "copy-says: a command still works there", READY]);
}

#[gpui::test]
fn a_branch_that_is_not_the_one_named_takes_nothing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (main, real) = (dir.path().join("w/.git"), dir.path().join("copy"));
    let of_copy = main.join("worktrees/copy");
    for folder in [&of_copy, &real] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let write = |at: PathBuf, text: String| std::fs::write(at, text).unwrap();
    write(
        real.join(".git"),
        format!("gitdir: {}\n", of_copy.display()),
    );
    write(of_copy.join("commondir"), "../..\n".into());
    let is_on = |branch| write(main.join("HEAD"), format!("ref: refs/heads/{branch}\n"));
    is_on("main");

    let path = real.display().to_string();
    let look = Call::CopyDiff {
        project_id: 1,
        path: path.clone(),
    };
    let (wb, cx) = canvas(two_chats(), cx);
    hears(&wb, cx, 1, list_with(|c| c.path.clone_from(&path)));
    let item = json!({"kind": "diff", "title": "fix-timeout", "path": path, "text": ""});
    let card = a_view(CARD, serde_json::from_value(item).unwrap());
    let list = Call::ViewList { project_id: 1 };
    answer(&wb, cx, &list, Ok(json!([card])));
    answer(&wb, cx, &look, Ok(json!(seen())));
    wb.update(cx, |t, cx| {
        t.in_front = true;
        t.look_where_copies_go(cx);
    });
    cx.run_until_parked();
    opened(cx);
    let into = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let card = t.live_ref().unwrap().model.copy_card(&path);
            card.unwrap().into.clone()
        })
    };
    assert_eq!(into(&wb, cx).as_deref(), Some("main"));

    is_on("release");
    click_on(cx, ADD);
    answer(&wb, cx, &look, Ok(json!(seen())));
    assert!(merges(&goes_out(&wb, cx)).is_empty());
    all_drawn(cx, &[ADD, CHANGED, READY]);
    assert_eq!(into(&wb, cx).as_deref(), Some("release"));
    click_on(cx, ADD);
    answer(&wb, cx, &look, Ok(json!(seen())));
    assert_eq!(merges(&goes_out(&wb, cx)).len(), 1);
}
