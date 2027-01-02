use super::agent_talk::talk_is;
use super::held::answer;
use super::refused::{no_spaces, read};
use super::side::settle;
use super::*;
use crate::app::picker::Own;
use clerse_protocol::{
    ChatInbox, ChatMessage, Driver, MessageId, MessageState, Node, Pause, PermissionMode, Writer,
    WrittenBy,
};

mod edges;
mod reconnect;

pub(super) type Cx<'a> = &'a mut VisualTestContext;

pub(super) const NOTES: NodeId = 10;
pub(super) const DOCS: NodeId = 20;

pub(super) fn tell(wb: &Entity<Workbench>, cx: Cx, event: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    draw(cx);
}

pub(super) fn titled(id: NodeId, title: &str) -> Node {
    let mut n = said(id, None, Role::User, "a chat");
    n.content.title = Some(title.into());
    n
}

pub(super) fn by_chat(chat: Option<NodeId>) -> WrittenBy {
    WrittenBy {
        writer: Writer::Chat,
        chat,
        reply: None,
    }
}

pub(super) fn message(id: MessageId, chat: Option<NodeId>, text: &str) -> ChatMessage {
    ChatMessage {
        id,
        node_id: 1,
        by: by_chat(chat),
        state: MessageState::Waiting,
        text: text.into(),
        attachments: vec![],
        goes_along: false,
        created_at: 0,
        sent_as: None,
        schedule_id: None,
    }
}

pub(super) fn inbox(waiting: &[ChatMessage]) -> ChatInbox {
    ChatInbox {
        node_id: 1,
        project_id: 1,
        receives: true,
        paused: None,
        error: None,
        asks_about: None,
        in_row: 0,
        waiting: waiting.to_vec(),
    }
}

pub(super) fn two() -> [ChatMessage; 2] {
    [
        message(7, Some(NOTES), "The release notes are done\nand more"),
        message(8, Some(DOCS), "Please look at the docs"),
    ]
}

pub(super) fn now(wb: &Entity<Workbench>, cx: Cx, inbox: ChatInbox) {
    tell(wb, cx, Event::ChatInboxUpdated { inbox });
    advance_chats(cx, 1.);
}

pub(super) fn look_at_chat(wb: &Entity<Workbench>, cx: Cx) {
    wb.update(cx, |t, cx| {
        let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap().rect;
        t.camera.zoom = 0.8;
        t.camera.pan = point(300. - chat.x * 0.8, 100. - chat.y * 0.8);
        cx.notify();
    });
    draw(cx);
}

fn of_this_chat(cx: Cx, name: &str) -> gpui::Bounds<Pixels> {
    let mut all = cx.pressables().into_iter();
    let found = all.find(|p| p.0 == name);
    found.unwrap_or_else(|| panic!("{name} is drawn")).1
}

pub(super) fn three_chats(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    for node in [titled(NOTES, "Release notes"), titled(DOCS, "Docs")] {
        tell(&wb, cx, Event::NodeCreated { node });
    }
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(2));
        l.dirty = true;
    });
    settle(&wb, cx);
    look_at_chat(&wb, cx);
    sent(&wb, cx);
    (wb, cx)
}

pub(super) fn says(cx: Cx, name: &str) -> Option<String> {
    let at = sel(name.to_owned());
    cx.debug_bounds(at).map(|_| read(cx, at).concat())
}

pub(super) fn says_so(cx: Cx, name: &str, words: &str) {
    assert_eq!(says(cx, name), Some(no_spaces(words)), "{name}");
}

pub(super) fn is_there(cx: Cx, name: &str) -> bool {
    cx.debug_bounds(sel(name.to_owned())).is_some()
}

fn selected(wb: &Entity<Workbench>, cx: Cx) -> Option<WinId> {
    wb.read_with(cx, |t, _| t.scene.selected)
}

#[gpui::test]
fn what_waits_from_other_chats_stands_above_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let boxed = of_this_chat(cx, "composer-send");
    now(&wb, cx, inbox(&two()));
    says_so(cx, "waits-from-7", "Release notes");
    says_so(cx, "waits-text-7", "The release notes are done");
    says_so(cx, "waits-from-8", "Docs");
    says_so(cx, "waits-text-8", "Please look at the docs");
    let still = of_this_chat(cx, "composer-send");
    assert_eq!(still, boxed, "the box does not move");

    click_on(cx, "waits-cut-7");
    assert_eq!(goes_out(&wb, cx), [Call::MessageDelete { message_id: 7 }]);
    now(&wb, cx, inbox(&two()[1..]));
    assert!(!is_there(cx, "waits-from-7"));
    assert!(is_there(cx, "waits-from-8"));
    now(&wb, cx, inbox(&[]));
    assert!(!is_there(cx, "waits-1"));
}

#[gpui::test]
fn more_than_two_open_with_a_click(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let all: Vec<_> = (1..=5)
        .map(|id| message(id, Some(NOTES), &format!("Part {id}")))
        .collect();
    now(&wb, cx, inbox(&all));
    let shown = |cx: Cx| -> Vec<i64> {
        let there = |id: &i64| is_there(cx, &format!("waits-text-{id}"));
        (1..=5).filter(there).collect()
    };
    assert_eq!(shown(cx), [1, 2]);
    says_so(cx, "waits-more-1", "3 more");
    click_on(cx, "waits-more-1");
    advance_chats(cx, 1.);
    assert_eq!(shown(cx), [1, 2, 3, 4, 5]);
    says_so(cx, "waits-more-1", "Less");
}

#[gpui::test]
fn a_paused_chat_says_why_it_stands_still(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let failed = "the last reply failed. The usage limit is reached";
    for (pause, words) in [
        (Pause::Row, "10 messages without you"),
        (Pause::Stopped, "you pressed Stop"),
        (Pause::Failed, failed),
        (Pause::Restart, "Clerse was restarted"),
    ] {
        let paused = ChatInbox {
            paused: Some(pause),
            error: (pause == Pause::Failed).then(|| "The usage limit is reached".into()),
            in_row: 10,
            ..inbox(&two())
        };
        now(&wb, cx, paused);
        says_so(cx, "waits-halt-1", &format!("Paused: {words}"));
        assert!(is_there(cx, "waits-from-7"));
        click_on(cx, "waits-go-on-1");
        assert_eq!(goes_out(&wb, cx), [Call::MessageGoOn { node_id: 1 }]);
    }
    now(&wb, cx, inbox(&two()));
    assert!(!is_there(cx, "waits-halt-1"));
}

pub(super) fn sent_message(id: NodeId, parent: NodeId, by: Option<WrittenBy>) -> Node {
    let mut n = said(id, Some(parent), Role::User, "Please look at the docs");
    n.content.written_by = by;
    n
}

#[gpui::test]
fn a_message_of_another_chat_has_the_name_of_that_chat(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    talk_is(&wb, cx, "off");
    for node in [
        sent_message(3, 2, by_chat(Some(DOCS)).into()),
        sent_message(4, 3, None),
    ] {
        tell(&wb, cx, Event::NodeCreated { node });
    }
    settle(&wb, cx);
    says_so(cx, "msg-from-3", "Docs");
    assert!(!is_there(cx, "msg-from-4"), "his own has none");
    let mut node = titled(DOCS, "Manual");
    node.content.text = "a chat".into();
    tell(&wb, cx, Event::NodeUpdated { node });
    says_so(cx, "msg-from-3", "Manual");
    click_on(cx, "msg-from-3");
    assert_eq!(selected(&wb, cx), Some(DOCS as WinId));
}

#[gpui::test]
fn in_auto_stands_only_where_the_chat_is_in_bypass(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    talk_is(&wb, cx, "off");
    let node = sent_message(3, 2, by_chat(Some(DOCS)).into());
    tell(&wb, cx, Event::NodeCreated { node });
    for (mode, in_auto) in [
        (PermissionMode::Auto, false),
        (PermissionMode::Bypass, true),
        (PermissionMode::Auto, false),
    ] {
        let event = Event::ChatModeUpdated {
            node_id: 1,
            mode,
            bypass_cli: Some(Driver::Claude),
        };
        tell(&wb, cx, event);
        settle(&wb, cx);
        let words = says(cx, "msg-auto-3");
        let auto = no_spaces("in Auto: written by another chat");
        assert_eq!(words, in_auto.then_some(auto), "{mode:?}");
    }
}

const FROM_CHATS: &str = "Messages from other chats";

fn last_in_menu(wb: &Entity<Workbench>, cx: Cx) -> (&'static str, Option<&'static str>) {
    wb.read_with(cx, |t, _| {
        let (_, rows, _) = t.controls.menu(1, &Own::first("")).unwrap();
        let last = rows.last().unwrap();
        (last.label, last.hint)
    })
}

#[gpui::test]
fn messages_of_other_chats_are_switched_in_the_menu_of_the_chat(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    for (receives, hint) in [(true, "on"), (false, "off")] {
        let inbox = ChatInbox {
            receives,
            ..inbox(&[])
        };
        now(&wb, cx, inbox);
        if receives {
            let plus = of_this_chat(cx, "composer-attach");
            click(cx, plus.center());
        }
        opened(cx);
        assert_eq!(last_in_menu(&wb, cx), (FROM_CHATS, Some(hint)));
        click_on(cx, "popover-row-4");
        let on = !receives;
        let asked = Call::MessageReceive { node_id: 1, on };
        assert_eq!(goes_out(&wb, cx), [asked]);
        assert!(is_there(cx, "popover-row-4"), "the menu stays open");
    }
}

#[gpui::test]
fn a_chat_that_is_gone_says_so_and_leads_nowhere(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    talk_is(&wb, cx, "off");
    let gone = "a chat that is gone";
    let node = sent_message(3, 2, by_chat(None).into());
    tell(&wb, cx, Event::NodeCreated { node });
    now(
        &wb,
        cx,
        inbox(&[message(7, None, "Done"), two()[1].clone()]),
    );
    says_so(cx, "msg-from-3", gone);
    says_so(cx, "waits-from-7", gone);
    says_so(cx, "waits-from-8", "Docs");
    tell(&wb, cx, Event::NodeDeleted { node_id: DOCS });
    says_so(cx, "waits-from-8", gone);
    for name in ["msg-from-3", "waits-from-7", "waits-from-8"] {
        click_on(cx, name);
        assert_eq!(selected(&wb, cx), Some(1), "{name}");
    }
    click_on(cx, "waits-cut-7");
    assert_eq!(goes_out(&wb, cx), [Call::MessageDelete { message_id: 7 }]);
}

#[gpui::test]
fn a_chat_asks_about_its_folder_before_what_waits_goes_out(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let driver = Driver::Claude;
    let path = "/w".to_owned();
    let asks = ChatInbox {
        asks_about: Some(clerse_protocol::FolderAsked { driver, path }),
        ..inbox(&two())
    };
    now(&wb, cx, asks);
    let read = Call::FolderGet {
        project_id: 1,
        path: Some("/w".into()),
        driver,
    };
    assert_eq!(goes_out(&wb, cx), std::slice::from_ref(&read));
    let found = json!([{"kind": "hook", "file": ".claude/settings.json", "name": "Stop",
                        "text": "make lint"}]);
    let record = json!({"project_id": 1, "seen": "ab", "files": [".claude/settings.json"],
                        "found": found, "problems": []});
    answer(&wb, cx, &read, Ok(record));
    advance_chats(cx, 1.);
    assert!(is_there(cx, "folder-yes-1"));
    assert!(is_there(cx, "waits-from-7"), "what waits stays there");
    assert!(!is_there(cx, "waits-halt-1"), "no word of a failed reply");
    click_on(cx, "folder-yes-1");
    let calls = goes_out(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::FolderAnswer { path: Some(p), .. }] if p == "/w"),
        "{calls:?}"
    );
}
