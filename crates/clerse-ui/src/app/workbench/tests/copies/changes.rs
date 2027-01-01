use super::*;
use clerse_protocol::{
    CopyDiff, CopyMerged, ErrorCode, FileChange, FilePatch, NodeStatus, PatchHunk, RpcError,
    ViewState,
};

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
    assert_eq!(merges(&calls), [&merge("c0ffee")]);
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
    click_on(cx, ADD);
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
        assert!(merges(&goes_out(&wb, cx)).is_empty(), "{why}");
    }
    hears(&wb, cx, 9, two_copies());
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
        click_on(cx, ADD);
        assert_eq!(merges(&goes_out(&wb, cx)).len(), 1, "{says}");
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
    let (wb, cx) = open_card(files, cx);
    all_drawn(cx, &["file-at-top: a.rs", "diff-place-1"]);
    click_on(cx, ADD);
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
    let top = |cx: &mut VisualTestContext| {
        cx.debug_bounds("file-head: a.rs +60 \u{2212}0")
            .map(|b| f32::from(b.top()))
    };
    let first = top(cx).unwrap();
    click_on(cx, "diff-next");
    frame_at(cx, start + 20.);
    all_drawn(cx, &["file-at-top: a.rs"]);
    let moved = first - top(cx).unwrap();
    assert!(moved > 0. && moved < 600., "on its way: {moved}");
    click_on(cx, "diff-next");
    frame_at(cx, start + 1000.);
    frame_at(cx, start + 2000.);
    all_drawn(cx, &["file-at-top: c.rs", "diff-place-3"]);
}

#[gpui::test]
fn a_newer_commit_is_shown_first_and_nothing_is_merged(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    click_on(cx, ADD);
    goes_out(&wb, cx);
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
    click_on(cx, ADD);
    assert_eq!(merges(&goes_out(&wb, cx)), [&merge("f00d")]);
}

#[gpui::test]
fn when_the_folder_moved_on_the_daemons_reason_is_told(cx: &mut TestAppContext) {
    let (wb, cx) = open_card(two_files(), cx);
    click_on(cx, ADD);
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
    click_on(cx, ADD);
    goes_out(wb, cx);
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
    click_on(cx, ADD);
    assert_eq!(merges(&goes_out(&wb, cx)).len(), 1);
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
    click_on(cx, ADD);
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
    cx.simulate_input(" on");
    let merged = CopyMerged {
        commit: "beef".into(),
        kept: None,
    };
    answer(&wb, cx, &merge("c0ffee"), Ok(json!(merged)));
    cx.simulate_input(" now");
    assert_eq!(box_text(&wb, cx), format!("{typed} on now"));
}
