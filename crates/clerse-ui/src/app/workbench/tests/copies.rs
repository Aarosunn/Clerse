use super::*;
use crate::app::ui_state::Menu;
use clerse_protocol::{
    ChatInbox, ChatMessage, ChatRepos, CopyChat, CopyFile, CopyFiles, FolderCopy, MessageState,
    Node, ProjectCopies, Repo, ToolCall, Writer, WrittenBy,
};

const PILL: &str = "copy-pill";
const POPUP: &str = "copies-popup";
const LINE: &str = "same-file: timeout.rs is also changed in settings-field by Settings page";
const OTHER_LINE: &str =
    "same-file: timeout.rs is also changed in fix-timeout by Permission timeouts";

fn edit(path: &str) -> ToolCall {
    serde_json::from_value(json!({
        "id": path, "name": "Edit", "kind": "edit", "result": "ok",
        "input": {"file_path": path, "old_string": "a", "new_string": "b"},
    }))
    .unwrap()
}

fn replied(id: NodeId, edits: &[&str]) -> Node {
    let mut reply = said(id, Some(id - 1), Role::Assistant, "Done.");
    reply.content.tools = edits.iter().map(|path| edit(path)).collect();
    reply
}

fn titled(id: NodeId, title: &str) -> Node {
    let mut first = said(id, None, Role::User, "Go on");
    first.content.title = Some(title.into());
    first
}

fn two_chats() -> Vec<Node> {
    vec![
        titled(1, "Permission timeouts"),
        replied(2, &["/fix-timeout/src/timeout.rs"]),
        titled(20, "Settings page"),
        replied(21, &["/settings-field/src/timeout.rs"]),
    ]
}

fn worker(node_id: NodeId) -> CopyChat {
    CopyChat {
        node_id,
        project_id: 1,
        works_now: false,
    }
}

fn copy(branch: &str, chats: &[NodeId]) -> FolderCopy {
    FolderCopy {
        path: format!("/{branch}"),
        branch: Some(branch.into()),
        head: Some("c0ffee".into()),
        chats: chats.iter().copied().map(worker).collect(),
        ahead: Some(3),
        uncommitted: Some(false),
        files: None,
        gone: false,
        locked: false,
        doing: None,
    }
}

fn changes(copy: FolderCopy, files: &[&str], also_in: &[&str]) -> FolderCopy {
    let also_in: Vec<String> = also_in.iter().map(|b| format!("/{b}")).collect();
    let listed = files.iter().map(|path| CopyFile {
        path: path.to_string(),
        also_in: also_in.clone(),
    });
    FolderCopy {
        files: Some(CopyFiles {
            count: files.len() as u32,
            listed: listed.collect(),
        }),
        ..copy
    }
}

fn two_copies() -> Vec<FolderCopy> {
    let own = changes(copy("fix-timeout", &[1]), &["a.rs", "b.rs"], &[]);
    vec![own, copy("settings-field", &[20])]
}

fn same_file() -> Vec<FolderCopy> {
    let [a, b] = ["fix-timeout", "settings-field"];
    vec![
        changes(copy(a, &[1]), &["src/timeout.rs"], &[b]),
        changes(copy(b, &[20]), &["src/timeout.rs"], &[a]),
    ]
}

fn read_at(read_at: i64, copies: Vec<FolderCopy>) -> ProjectCopies {
    ProjectCopies {
        project_id: 1,
        read_at,
        copies,
    }
}

fn hears(wb: &Entity<Workbench>, cx: &mut VisualTestContext, at: i64, copies: Vec<FolderCopy>) {
    let event = Event::CopiesUpdated(read_at(at, copies));
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    land_rows(wb, cx);
}

fn canvas(
    nodes: Vec<Node>,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(clerse_theme::fonts::register);
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let repo = Repo {
        path: "/w".into(),
        there: true,
        not_linked: None,
    };
    let lists: Vec<ChatRepos> = (nodes.iter().filter(|n| n.parent_id.is_none()))
        .map(|n| ChatRepos {
            chat_id: n.id,
            repos: vec![repo.clone()],
        })
        .collect();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.on_response(&Call::RepoList { project_id: 1 }, Ok(json!(lists)));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    wb.update(cx, |t, cx| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.4;
        t.camera.pan = point(200., 100.);
        cx.notify();
    });
    land_rows(&wb, cx);
    sent(&wb, cx);
    (wb, cx)
}

fn drawn(cx: &mut VisualTestContext, name: &str) -> bool {
    draw(cx);
    cx.debug_bounds(sel(name.into())).is_some()
}

fn all_drawn(cx: &mut VisualTestContext, names: &[&str]) {
    for name in names {
        assert!(drawn(cx, name), "{name}");
    }
}

fn lines_in(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> usize {
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == win).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!("a chat");
        };
        let says = |it: &&Item| format!("{it:?}").contains("SameFile");
        items.iter().filter(says).count()
    })
}

#[gpui::test]
fn two_chats_in_two_copies_each_name_their_own_and_the_list_has_both(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    hears(&wb, cx, 1, two_copies());
    all_drawn(cx, &["copy-pill: fix-timeout", "copy-pill: settings-field"]);

    click_on(cx, "copy-pill: fix-timeout");
    all_drawn(
        cx,
        &[
            "copies-heading: See what a copy changed",
            "copy-row: fix-timeout",
            "copy-row: settings-field",
            "copy-chat: this chat",
            "copy-chat: Settings page",
            "copy-files: 2 files",
        ],
    );
    let asks = Call::CopyList { project_id: 1 };
    assert!(goes_out(&wb, cx).contains(&asks), "opening asks anew");

    click_on(cx, "copy-chat: Settings page");
    opened(cx);
    assert!(!drawn(cx, POPUP), "a click on a row closes the list");
    assert_ne!(wb.read_with(cx, |t, _| t.scene.selected), Some(20));
}

#[gpui::test]
fn the_same_file_in_two_copies_is_one_line_in_each_chat_once(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    hears(&wb, cx, 1, same_file());
    all_drawn(cx, &[LINE, OTHER_LINE]);
    for (chat, next) in [(1, 3), (20, 22)] {
        assert_eq!(lines_in(&wb, cx, chat), 1);
        let file = match chat {
            1 => "/fix-timeout/src/timeout.rs",
            _ => "/settings-field/src/timeout.rs",
        };
        for made in [
            said(next, Some(next - 1), Role::User, "And now?"),
            replied(next + 1, &[file]),
        ] {
            let event = Event::NodeCreated { node: made };
            incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
        }
    }
    hears(&wb, cx, 2, same_file());
    assert_eq!([1, 20].map(|chat| lines_in(&wb, cx, chat)), [1, 1]);
    click_on(cx, "same-file-chat: Settings page");
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(20));
}

#[gpui::test]
fn without_copies_the_drawing_is_the_one_from_before_node_by_node(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    draw(cx);
    let before = cx.scene();
    hears(&wb, cx, 1, same_file());
    assert_ne!(cx.scene(), before, "copies are seen");
    hears(&wb, cx, 2, vec![]);
    assert_eq!(cx.scene(), before);
}

#[gpui::test]
fn after_a_reconnect_the_same_is_drawn(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    hears(&wb, cx, 900, same_file());
    all_drawn(cx, &["copy-pill: fix-timeout", LINE]);
    let asked = wb.update_in(cx, |t, w, cx| {
        let mut asked = vec![];
        t.with_live(w, cx, |l| {
            l.model.on_disconnected("gone");
            l.model.on_connected();
            asked = l.model.open_project(1);
            l.model
                .on_response(&Call::NodeList { project_id: 1 }, Ok(json!(two_chats())));
            let other_clock = json!(read_at(5, same_file()));
            l.model
                .on_response(&Call::CopyList { project_id: 1 }, Ok(other_clock));
        });
        asked
    });
    assert!(
        asked.contains(&Call::CopyList { project_id: 1 }),
        "{asked:?}"
    );
    land_rows(&wb, cx);
    all_drawn(cx, &["copy-pill: fix-timeout", "copy-pill: settings-field"]);
    assert_eq!([1, 20].map(|chat| lines_in(&wb, cx, chat)), [1, 1]);
    hears(&wb, cx, 4, vec![]);
    assert!(drawn(cx, PILL), "an older answer changes nothing");
}

#[gpui::test]
fn a_chat_that_is_gone_says_so_in_the_list_and_leads_nowhere(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    let old = copy("old-names", &[99]);
    hears(&wb, cx, 1, vec![copy("fix-timeout", &[1]), old]);
    click_on(cx, "copy-pill: fix-timeout");
    all_drawn(
        cx,
        &["copy-row: old-names", "copy-chat: a chat that is gone"],
    );
    click_on(cx, "copy-chat: a chat that is gone");
    opened(cx);
    assert!(!drawn(cx, POPUP));
    let calls = goes_out(&wb, cx);
    let made = |c: &Call| matches!(c, Call::ViewCreate { .. });
    assert!(calls.iter().any(made), "{calls:?}");
}

#[gpui::test]
fn a_chat_that_works_in_the_folder_itself_has_no_pill(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    hears(&wb, cx, 1, vec![copy("settings-field", &[20])]);
    let pills = wb.read_with(cx, |t, _| {
        let has = |w: &Win| match &w.body {
            Body::Thread {
                composer: Composer::Full { copies, .. },
                ..
            } => copies.is_some(),
            _ => false,
        };
        [1, 20].map(|id| t.scene.windows.iter().any(|w| w.id == id && has(w)))
    });
    assert_eq!(pills, [false, true]);
}

fn waits_in_the_first_chat() -> Event {
    let by = WrittenBy {
        writer: Writer::Chat,
        chat: Some(20),
        reply: None,
    };
    let message = |id| ChatMessage {
        id,
        node_id: 1,
        by,
        state: MessageState::Waiting,
        text: "The field is there".into(),
        attachments: vec![],
        goes_along: false,
        created_at: 0,
        sent_as: None,
        schedule_id: None,
    };
    let inbox = ChatInbox {
        node_id: 1,
        project_id: 1,
        receives: true,
        paused: None,
        error: None,
        asks_about: None,
        in_row: 0,
        waiting: vec![message(7), message(8)],
    };
    Event::ChatInboxUpdated { inbox }
}

#[gpui::test]
fn the_list_opens_over_what_waits_and_its_rows_take_the_click(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    hears(&wb, cx, 1, same_file());
    let waits = waits_in_the_first_chat();
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(waits)));
    land_rows(&wb, cx);
    advance_chats(cx, 1.);
    all_drawn(cx, &[LINE, "copy-pill: fix-timeout", "waits-from-7"]);

    click_on(cx, "copy-pill: fix-timeout");
    opened(cx);
    let list = cx.debug_bounds("copies-popup").unwrap();
    let waits = cx.debug_bounds("waits-text-8").unwrap();
    assert!(list.intersects(&waits), "both are at the same place");
    sent(&wb, cx);
    click_on(cx, "copy-chat: Settings page");
    opened(cx);
    assert!(!drawn(cx, POPUP));
    assert_ne!(wb.read_with(cx, |t, _| t.scene.selected), Some(20));
    let calls = goes_out(&wb, cx);
    let to_messages = calls
        .iter()
        .any(|c| matches!(c, Call::MessageDelete { .. }));
    assert!(!to_messages, "{calls:?}");
}

fn branch(id: NodeId, from: NodeId) -> Node {
    let mut head = said(id, Some(from), Role::User, "Try it here");
    head.content.branch_head = true;
    head
}

fn also_edited_in(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> Option<WinId> {
    wb.read_with(cx, |t, _| {
        let window = t.scene.windows.iter().find(|w| w.id == win).unwrap();
        let Body::Thread { items, .. } = &window.body else {
            panic!("a chat")
        };
        let edit = items.iter().find_map(|it| match it {
            Item::Tool(row) => Some(row),
            _ => None,
        });
        edit.unwrap().also.as_ref().map(|also| also.win)
    })
}

#[gpui::test]
fn two_windows_in_one_copy_still_warn_of_each_other_beside_the_line(cx: &mut TestAppContext) {
    let mut nodes = two_chats();
    nodes.extend([branch(3, 2), replied(4, &["/fix-timeout/src/timeout.rs"])]);
    let (wb, cx) = canvas(nodes, cx);
    assert_eq!(
        [1, 3].map(|w| also_edited_in(&wb, cx, w)),
        [Some(3), Some(1)]
    );
    let mut copies = same_file();
    copies[0].chats.push(worker(3));
    hears(&wb, cx, 1, copies);
    assert_eq!([1, 3, 20].map(|w| lines_in(&wb, cx, w)), [1, 1, 1]);
    assert_eq!(
        [1, 3].map(|w| also_edited_in(&wb, cx, w)),
        [Some(3), Some(1)]
    );
}

#[gpui::test]
fn only_a_chat_that_the_line_is_about_is_not_named_again(cx: &mut TestAppContext) {
    let (ours, theirs) = (
        "/fix-timeout/src/timeout.rs",
        "/settings-field/src/timeout.rs",
    );
    let nodes = vec![
        titled(1, "Settings page"),
        replied(2, &[ours]),
        replied(3, &[theirs]),
        titled(20, "Permission timeouts"),
        replied(21, &[ours]),
    ];
    let mut copies = same_file();
    copies[0].chats = [1, 20].map(worker).to_vec();
    copies[1].chats = vec![worker(1)];
    let (wb, cx) = canvas(nodes, cx);
    assert_eq!(also_edited_in(&wb, cx, 20), Some(1));
    hears(&wb, cx, 1, copies.clone());
    assert_eq!(also_edited_in(&wb, cx, 20), None, "the line says it");

    for node in [branch(22, 21), replied(23, &[ours])] {
        let event = Event::NodeCreated { node };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    }
    copies[0].chats.push(worker(22));
    hears(&wb, cx, 2, copies);
    assert_eq!(also_edited_in(&wb, cx, 20), Some(22), "behind chat 1");
}

fn docked(mut head: Node) -> Node {
    head.content.docked = true;
    head
}

fn other_version_of_the_first_message(id: NodeId) -> Node {
    let mut head = branch(id, 1);
    (head.parent_id, head.content.branch_of) = (None, Some(1));
    docked(head)
}

fn flip_to_the_branch(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    click_on(cx, "att-1-0-next");
    land_rows(wb, cx);
    assert_eq!(line_shown(wb, cx), 3);
}

fn line_shown(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> WinId {
    draw(cx);
    wb.read_with(cx, |t, _| t.live_ref().unwrap().line_in(1))
}

fn own_copy(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> Option<String> {
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == win).unwrap();
        match &w.body {
            Body::Thread {
                composer: Composer::Full { copies, .. },
                ..
            } => copies.as_ref().map(|copies| copies.own.to_string()),
            _ => None,
        }
    })
}

#[gpui::test]
fn a_docked_branch_names_the_chats_own_line_and_a_click_leads_there(cx: &mut TestAppContext) {
    let theirs = "/settings-field/src/timeout.rs";
    for head in [other_version_of_the_first_message(3), docked(branch(3, 2))] {
        for click_at in [
            "copy-chat: Permission timeouts",
            "same-file-chat: Permission timeouts",
        ] {
            let mut nodes = two_chats();
            nodes.truncate(2);
            nodes.extend([head.clone(), replied(4, &[theirs])]);
            let mut copies = same_file();
            copies[1].chats = vec![worker(3)];
            let (wb, cx) = canvas(nodes, cx);
            hears(&wb, cx, 1, copies);
            flip_to_the_branch(&wb, cx);
            assert_eq!(lines_in(&wb, cx, 1), 1);
            all_drawn(cx, &[OTHER_LINE, "copy-pill: settings-field"]);
            cx.simulate_keystrokes("i");
            cx.simulate_input("for the branch");

            click_on(cx, "copy-pill: settings-field");
            all_drawn(
                cx,
                &["copy-chat: this chat", "copy-chat: Permission timeouts"],
            );
            cx.simulate_keystrokes("escape");
            if click_at.starts_with("same-file") {
                click_on(cx, click_at);
            } else {
                wb.update(cx, |t, cx| t.go_to_worker(1, cx));
            }
            opened(cx);
            assert!(!drawn(cx, POPUP));
            assert_eq!(line_shown(&wb, cx), 1, "{click_at}");
            assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
            assert_eq!(box_text(&wb, cx), "", "the draft stays with the branch");
            let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
            assert_eq!(status, "", "nothing says that the branch is shown");
            assert_eq!(own_copy(&wb, cx, 1), Some("fix-timeout".into()));

            flip_to_the_branch(&wb, cx);
            assert_eq!(box_text(&wb, cx), "for the branch");
        }
    }
}

#[gpui::test]
fn a_docked_branch_without_a_copy_keeps_the_line_at_the_reply_it_shares(cx: &mut TestAppContext) {
    let mut nodes = two_chats();
    nodes.extend([docked(branch(3, 2)), replied(4, &[])]);
    let (wb, cx) = canvas(nodes, cx);
    hears(&wb, cx, 1, same_file());
    flip_to_the_branch(&wb, cx);
    assert!(drawn(cx, LINE));
    assert_eq!(own_copy(&wb, cx, 1), None);
}

fn open_menu(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<Menu> {
    draw(cx);
    wb.read_with(cx, |t, _| t.controls.open.map(|(menu, _)| menu))
}

#[gpui::test]
fn when_its_own_copy_goes_the_list_closes_and_the_chat_takes_clicks_and_keys(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = canvas(two_chats(), cx);
    hears(&wb, cx, 1, two_copies());
    cx.simulate_keystrokes("i");
    opened(cx);
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
    cx.simulate_input("go");
    assert_eq!(box_text(&wb, cx), "go");
    click_on(cx, "copy-pill: fix-timeout");
    opened(cx);
    assert_eq!(open_menu(&wb, cx), Some(Menu::Copies));
    hears(&wb, cx, 2, vec![copy("settings-field", &[20])]);
    assert!(!drawn(cx, POPUP));
    assert!(
        drawn(cx, "copy-pill: settings-field"),
        "the other copy stays"
    );

    cx.simulate_input(" on");
    assert_eq!(box_text(&wb, cx), "go on");
    let ask = Event::ControlRequest(permission("r", 1));
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(ask)));
    super::cards::pause(&wb, cx);
    let allow = super::requests::decision_of(&wb, cx, "r", "y");
    sent(&wb, cx);
    click_on(cx, allow);
    let calls = goes_out(&wb, cx);
    let answers = |c: &Call| matches!(c, Call::PermissionRespond { .. });
    assert!(calls.iter().any(answers), "{calls:?}");
    assert_eq!(open_menu(&wb, cx), None);
}

#[gpui::test]
fn when_its_chat_goes_or_folds_the_list_closes(cx: &mut TestAppContext) {
    for folds in [false, true] {
        let (wb, cx) = canvas(two_chats(), cx);
        hears(&wb, cx, 1, two_copies());
        click_on(cx, "copy-pill: fix-timeout");
        assert_eq!(open_menu(&wb, cx), Some(Menu::Copies));
        if folds {
            wb.update(cx, |t, cx| {
                let l = t.live_mut().unwrap();
                l.ui.folded_chats.insert(1);
                l.dirty = true;
                cx.notify();
            });
        } else {
            let gone = Event::NodeDeleted { node_id: 1 };
            incoming(&wb, cx, Incoming::msg(ServerMsg::event(gone)));
        }
        land_rows(&wb, cx);
        assert_eq!(open_menu(&wb, cx), None, "folds: {folds}");
        opened(cx);
        assert!(!drawn(cx, POPUP));
    }
}

fn goes_by_number(wb: &Entity<Workbench>, cx: &mut VisualTestContext, number: u8) -> Camera {
    click_on(cx, sel(format!("rail-chat-{number}")));
    advance_chats(cx, 1.);
    wb.read_with(cx, |t, _| t.target_camera())
}

fn goes_to_worker_of(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    row: &'static str,
    chat: NodeId,
) -> Camera {
    assert!(drawn(cx, row), "the list names it: {row}");
    wb.update(cx, |t, cx| t.go_to_worker(chat, cx));
    advance_chats(cx, 1.);
    wb.read_with(cx, |t, _| t.target_camera())
}

fn goes_by(wb: &Entity<Workbench>, cx: &mut VisualTestContext, name: &'static str) -> Camera {
    click_on(cx, name);
    advance_chats(cx, 1.);
    wb.read_with(cx, |t, _| t.target_camera())
}

#[gpui::test]
fn the_list_and_the_line_put_a_chat_where_its_number_does(cx: &mut TestAppContext) {
    for size in [(1600., 1000.), (896., 561.)] {
        let (wb, cx) = canvas(two_chats(), cx);
        cx.simulate_resize(gpui::size(px(size.0), px(size.1)));
        super::plus::stand(&wb, cx, &[(1, 0), (20, 1)]);
        hears(&wb, cx, 1, same_file());
        let second = goes_by_number(&wb, cx, 2);
        let first = goes_by_number(&wb, cx, 1);
        assert_ne!(first, second);

        click_on(cx, "copy-pill: fix-timeout");
        assert_eq!(
            goes_to_worker_of(&wb, cx, "copy-chat: Settings page", 20),
            second
        );
        let line = "same-file-chat: Permission timeouts";
        assert_eq!(goes_by(&wb, cx, line), first, "{size:?}");
        let line = "same-file-chat: Settings page";
        assert_eq!(goes_by(&wb, cx, line), second, "{size:?}");
    }
}

#[gpui::test]
fn from_full_screen_the_line_puts_a_chat_where_its_number_does(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(two_chats(), cx);
    super::plus::stand(&wb, cx, &[(1, 0), (20, 1)]);
    hears(&wb, cx, 1, same_file());
    let second = goes_by_number(&wb, cx, 2);
    goes_by_number(&wb, cx, 1);
    wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
    advance_chats(cx, 1.);
    let line = "same-file-chat: Settings page";
    assert_eq!(goes_by(&wb, cx, line), second);
    assert!(!wb.read_with(cx, |t, _| t.scene.is_expanded()));
}

#[gpui::test]
fn a_file_also_edited_in_another_chat_puts_it_where_its_number_does(cx: &mut TestAppContext) {
    let ours = "/fix-timeout/src/timeout.rs";
    let nodes = vec![
        titled(1, "Settings page"),
        replied(2, &[ours]),
        titled(20, "Permission timeouts"),
        replied(21, &[ours]),
    ];
    let (wb, cx) = canvas(nodes, cx);
    super::plus::stand(&wb, cx, &[(1, 0), (20, 1)]);
    let second = goes_by_number(&wb, cx, 2);
    goes_by_number(&wb, cx, 1);
    let row = wb.read_with(cx, |t, _| {
        let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &chat.body else {
            panic!("a chat")
        };
        items.iter().position(|it| matches!(it, Item::Tool(_)))
    });
    let also = sel(format!("also-1-{}-0", row.unwrap()));
    assert_eq!(goes_by(&wb, cx, also), second);
}

#[gpui::test]
fn from_all_chats_the_list_goes_to_a_branch_of_the_same_chat_and_stays_there(
    cx: &mut TestAppContext,
) {
    let mut nodes = two_chats();
    nodes.extend([branch(3, 2), replied(4, &["/third/src/timeout.rs"])]);
    let (wb, cx) = canvas(nodes, cx);
    super::plus::stand(&wb, cx, &[(1, 0), (20, 1)]);
    hears(
        &wb,
        cx,
        1,
        vec![copy("fix-timeout", &[1]), copy("third", &[3])],
    );
    goes_by_number(&wb, cx, 1);
    click_on(cx, "minimap-open");
    let all = goes_by(&wb, cx, "see-all");
    assert!(wb.read_with(cx, |t, _| t.sees_all()));
    wb.update(cx, |t, cx| t.go_to_worker(3, cx));
    advance_chats(cx, 1.);
    let (seen, holds) = wb.read_with(cx, |t, _| (t.target_camera(), t.sees_all()));
    assert!(!holds && seen != all, "{seen:?} {all:?}");
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(3));
}

#[gpui::test]
fn a_docked_branch_comes_to_where_the_number_of_its_chat_does(cx: &mut TestAppContext) {
    let theirs = "/third/src/timeout.rs";
    for mut head in [other_version_of_the_first_message(3), docked(branch(3, 2))] {
        head.content.title = Some("Third way".into());
        let mut nodes = two_chats();
        nodes.extend([head, replied(4, &[theirs])]);
        let (wb, cx) = canvas(nodes, cx);
        super::plus::stand(&wb, cx, &[(1, 0), (20, 1)]);
        let [third, settings] = ["third", "settings-field"];
        let in_third = changes(copy(third, &[3]), &["src/timeout.rs"], &[settings]);
        let in_settings = changes(copy(settings, &[20]), &["src/timeout.rs"], &[third]);
        hears(&wb, cx, 1, vec![in_third, in_settings]);
        let first = goes_by_number(&wb, cx, 1);
        goes_by_number(&wb, cx, 2);

        click_on(cx, "copy-pill: settings-field");
        assert_eq!(goes_to_worker_of(&wb, cx, "copy-chat: Third way", 3), first);
        assert_eq!(line_shown(&wb, cx), 3);

        goes_by_number(&wb, cx, 2);
        assert_eq!(goes_by(&wb, cx, "same-file-chat: Third way"), first);
    }
}

fn comes_from_another_workspace(
    cx: &mut TestAppContext,
    theirs: Vec<Node>,
    worker: NodeId,
    row: &'static str,
) {
    let (wb, cx) = canvas(two_chats(), cx);
    let theirs: Vec<Node> = theirs
        .into_iter()
        .map(|node| Node {
            project_id: 2,
            ..node
        })
        .collect();
    let answer = |cx: &mut VisualTestContext, call: Call, with: serde_json::Value| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.on_response(&call, Ok(with));
            });
        });
        draw(cx);
    };
    wb.update(cx, |t, _| {
        let projects = &mut t.live_mut().unwrap().model.projects;
        projects.push(Project {
            id: 2,
            ..projects[0].clone()
        });
    });
    let nodes = Call::NodeList { project_id: 2 };
    answer(cx, nodes.clone(), json!(theirs));
    let mut there = copy("settings-field", &[worker]);
    there.chats[0].project_id = 2;
    hears(&wb, cx, 1, vec![copy("fix-timeout", &[1]), there]);
    click_on(cx, "copy-pill: fix-timeout");
    goes_to_worker_of(&wb, cx, row, worker);
    draw(cx);
    let chats = clerse_protocol::CanvasChats {
        project_id: 2,
        chats: vec![clerse_protocol::CanvasChat {
            chat_id: 30,
            folder_id: 2,
            pinned: false,
            used_at: 0,
            number: Some(1),
            place: Some(0),
        }],
    };
    answer(cx, Call::CanvasChats { project_id: 2 }, json!(chats));
    answer(cx, nodes, json!(theirs));
    let layout = clerse_protocol::CanvasLayout {
        camera: Some(clerse_protocol::Camera {
            x: -500.,
            y: -700.,
            zoom: 0.8,
        }),
        ..Default::default()
    };
    answer(cx, Call::CanvasGet { project_id: 2 }, json!(layout));
    advance_chats(cx, 1.);
    let came = wb.read_with(cx, |t, _| t.target_camera());

    assert_eq!(goes_by_number(&wb, cx, 1), came);
}

#[gpui::test]
fn a_chat_of_another_workspace_comes_to_the_middle_when_it_is_loaded(cx: &mut TestAppContext) {
    let theirs = vec![titled(30, "Settings page"), replied(31, &[])];
    comes_from_another_workspace(cx, theirs, 30, "copy-chat: Settings page");
}

#[gpui::test]
fn a_docked_branch_of_another_workspace_comes_to_the_middle_too(cx: &mut TestAppContext) {
    let mut head = docked(branch(32, 31));
    head.content.title = Some("Third way".into());
    let theirs = vec![
        titled(30, "Settings page"),
        replied(31, &[]),
        head,
        replied(33, &[]),
    ];
    comes_from_another_workspace(cx, theirs, 32, "copy-chat: Third way");
}

mod changes;
