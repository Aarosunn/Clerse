use super::*;
use crate::data::store::{Along, Count, Kind, NewMessage, NewSchedule, Store, Thing};
use crate::drivers::event::BackgroundLine;
use crate::execution::pool::Pool;
use crate::features::{canvas_chats, missed, spawned::Spawned};
use clerse_protocol::{
    Agent, ChatInbox, Event, ItemState, MessageId, MessageState, NodeContent, Role, TurnOptions,
    When, Writer, WrittenBy,
};
use proptest::prelude::*;

const MOST: u32 = 3;

#[derive(Debug, Clone, Copy)]
enum Ends {
    Fine,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, Copy)]
enum Happens {
    Post(Writer, bool),
    Free(Ends),
    Stop,
    GoOn,
    Restart,
    Delete(usize),
}

fn happens() -> impl Strategy<Value = Happens> {
    let writer = prop_oneof![
        Just(Writer::Owner),
        Just(Writer::Chat),
        Just(Writer::Clerse)
    ];
    let ends =
        prop_oneof![6 => Just(Ends::Fine), 1 => Just(Ends::Stopped), 1 => Just(Ends::Failed)];
    prop_oneof![
        4 => (writer, any::<bool>()).prop_map(|(w, along)| {
            Happens::Post(w, along && w == Writer::Clerse)
        }),
        6 => ends.prop_map(Happens::Free),
        1 => Just(Happens::Stop),
        1 => Just(Happens::GoOn),
        1 => Just(Happens::Restart),
        1 => (0..20usize).prop_map(Happens::Delete),
    ]
}

struct Chat {
    app: Arc<App>,
    _dir: tempfile::TempDir,
    head: NodeId,
    tip: NodeId,
    posted: Vec<(MessageId, Writer, bool)>,
    removed: Vec<MessageId>,
    sent: Vec<MessageId>,
    in_row: u32,
    shut: bool,
}

impl Chat {
    fn new() -> Chat {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let done = NodeStatus::Done;
        let head = store.insert_node(project, None, Role::User, done, NodeContent::default());
        let head = head.unwrap().id;
        let most = serde_json::json!(MOST);
        (store.set_setting("global", "agent_messages_in_row", &most)).unwrap();
        Chat {
            app: App::for_test(store),
            _dir: dir,
            head,
            tip: head,
            posted: vec![],
            removed: vec![],
            sent: vec![],
            in_row: 0,
            shut: false,
        }
    }

    fn inbox(&self) -> ChatInbox {
        self.app.store.chat_inbox(self.head).unwrap()
    }

    fn post(&mut self, writer: Writer, goes_along: bool) {
        let by = WrittenBy {
            writer,
            chat: None,
            reply: None,
        };
        let new = NewMessage {
            head: self.head,
            by,
            about: None,
            text: "words",
            goes_along,
            options: &TurnOptions::default(),
            attach: &[],
            schedule: None,
        };
        let id = self.app.store.add_message(&new).unwrap();
        self.posted.push((id, writer, goes_along));
        if writer == Writer::Owner {
            self.opened();
        }
    }

    fn post_scheduled(&self) -> MessageId {
        let when = When::Once { at: 1 };
        let new = NewSchedule {
            head: self.head,
            text: "words",
            when: &when,
            zone: None,
            next_at: 1,
        };
        let schedule = self.app.store.add_schedule(&new).unwrap().id;
        let sent = self.app.store.send_schedule_now(schedule).unwrap();
        sent.expect("it is there")
    }

    fn opened(&mut self) {
        inbox::go_on(&self.app, self.head).unwrap();
        (self.in_row, self.shut) = (0, false);
    }

    fn stop(&mut self) {
        let starts = |i: &ChatInbox| i.waiting.iter().find(|m| !m.goes_along).map(|m| m.id);
        let first = starts(&self.inbox());
        inbox::stop(&self.app, Some(self.head), &[self.head]).unwrap();
        let Some(id) = first else { return };
        self.shut = true;
        assert!(
            self.inbox().paused.is_some(),
            "whatever the reply ends with"
        );
        let taken = Taken {
            head: self.head,
            id,
            along: vec![],
            counts: Count::Anew,
        };
        let may_go = inbox::may_go(&self.app, &taken).unwrap();
        assert!(!may_go, "what was taken before the stop");
    }

    fn free(&mut self, ends: Ends) {
        let before = self.inbox();
        match look(&self.app, self.head).unwrap() {
            Next::Nothing => {
                let starts = before.waiting.iter().any(|m| !m.goes_along);
                assert!(!starts || before.paused.is_some(), "it could go");
            }
            Next::Pause(pause, _) => {
                assert_eq!(pause == Pause::Row, !self.shut && self.in_row == MOST);
                assert_eq!(self.inbox().paused, Some(pause));
                assert_eq!(look(&self.app, self.head).unwrap(), Next::Nothing);
            }
            Next::Take { id, along, counts } => {
                assert!(!self.shut, "taken after a stop, a failure or a start");
                self.check_order(&before, id);
                self.in_row = match counts {
                    Count::OneMore => self.in_row + 1,
                    Count::Anew => 0,
                    Count::Stays => self.in_row,
                };
                assert!(self.in_row <= MOST);
                self.sent.extend(std::iter::once(&id).chain(&along));
                self.reply(
                    Taken {
                        head: self.head,
                        id,
                        along,
                        counts,
                    },
                    ends,
                );
            }
        }
    }

    fn check_order(&self, before: &ChatInbox, id: MessageId) {
        let writer = |id| self.posted.iter().find(|p| p.0 == id).unwrap().1;
        let starts = before.waiting.iter().filter(|m| !m.goes_along);
        for other in starts.filter(|m| m.id != id) {
            let owner = |w| w == Writer::Owner;
            let (this, other_is) = (owner(writer(id)), owner(other.by.writer));
            assert!(this && !other_is || this == other_is && id < other.id);
        }
    }

    fn reply(&mut self, taken: Taken, ends: Ends) {
        let along = Along {
            taken: Some(&taken),
            ..Default::default()
        };
        let (project, none) = (self.inbox().project_id, NodeContent::default);
        let store = &self.app.store;
        let (_, mut reply) = store
            .insert_turn(1, project, Some(self.tip), none(), none(), along)
            .unwrap();
        let again = Along {
            taken: Some(&taken),
            ..Default::default()
        };
        let twice = store.insert_turn(1, project, Some(self.tip), none(), none(), again);
        assert!(twice.is_err(), "a message is sent once");
        (reply.status, reply.content.end) = match ends {
            Ends::Fine => (NodeStatus::Done, Some(EndReason::Completed)),
            Ends::Stopped => (NodeStatus::Error, Some(EndReason::Cancelled)),
            Ends::Failed => (NodeStatus::Error, Some(EndReason::Auth)),
        };
        store.save_node(&reply).unwrap();
        self.shut = !matches!(ends, Ends::Fine);
        self.tip = reply.id;
    }

    fn delete(&mut self, at: usize) {
        let Some(&(id, ..)) = self.posted.get(at) else {
            return;
        };
        let waits = !self.sent.contains(&id) && !self.removed.contains(&id);
        assert_eq!(inbox::delete(&self.app, id).is_ok(), waits);
        if waits {
            self.removed.push(id);
        }
    }

    fn check(&self) {
        let store = &self.app.store;
        let waiting: Vec<_> = self.inbox().waiting.iter().map(|m| m.id).collect();
        for (id, ..) in &self.posted {
            let is = [&waiting, &self.sent, &self.removed].map(|l| l.contains(id));
            assert_eq!(is.iter().filter(|in_it| **in_it).count(), 1, "{id}: {is:?}");
            let kept = store.message(*id).unwrap().unwrap().0;
            assert_eq!(kept.sent_as.is_some(), kept.state == MessageState::Sent);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn in_every_order_each_message_is_sent_once_and_only_when_it_may(
        all in proptest::collection::vec(happens(), 1..40)
    ) {
        let mut chat = Chat::new();
        for now in all {
            match now {
                Happens::Post(writer, along) => chat.post(writer, along),
                Happens::Free(ends) => chat.free(ends),
                Happens::Stop => chat.stop(),
                Happens::GoOn => chat.opened(),
                Happens::Delete(at) => chat.delete(at),
                Happens::Restart => {
                    chat.app.store.pause_waiting_inboxes().unwrap();
                    chat.shut |= chat.inbox().paused.is_some();
                }
            }
            chat.check();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_to_a_chat_that_left_waits_until_another_can_leave() {
    let mut chat = Chat::new();
    let (app, head) = (chat.app.clone(), chat.head);
    let one = serde_json::json!(1);
    (app.store.set_setting("global", "max_canvas_chats", &one)).unwrap();
    let project = app.store.get_node(head).unwrap().unwrap().project_id;
    canvas_chats::set_off(&app, head, true).unwrap();
    let draft = NodeStatus::Draft;
    let other = (app.store).insert_node(project, None, Role::User, draft, NodeContent::default());
    let other = other.unwrap().id;
    canvas_chats::pin(&app, other, true).unwrap();
    chat.post(Writer::Owner, false);
    let mut a_turn_ended = std::pin::pin!(app.turn_ended.notified());
    a_turn_ended.as_mut().enable();
    try_next(&app, head, false);
    let inbox = chat.inbox();
    assert_eq!((inbox.paused, inbox.waiting.len()), (None, 1));
    let tried_a_turn = tokio::time::timeout(std::time::Duration::ZERO, a_turn_ended).await;
    assert!(tried_a_turn.is_err(), "it would look again without end");

    let changed = app.inbox_changed.notified();
    canvas_chats::pin(&app, other, false).unwrap();
    changed.await;
    assert!(canvas_chats::may_come(&app, head).unwrap());

    let mut looks = canvas_chats::Looks::default();
    canvas_chats::show(&app, project, other, &mut looks).unwrap();
    assert!(!canvas_chats::may_come(&app, head).unwrap());
    let changed = app.inbox_changed.notified();
    drop(looks);
    changed.await;
    assert!(canvas_chats::may_come(&app, head).unwrap());
}

#[tokio::test]
async fn a_reply_that_ended_badly_in_the_terminal_holds_no_message_back() {
    for ends in [Ends::Stopped, Ends::Failed] {
        for in_the_terminal in [true, false] {
            let mut chat = Chat::new();
            chat.post(Writer::Clerse, false);
            chat.free(ends);
            chat.post(Writer::Clerse, false);
            if in_the_terminal {
                let read_there = |reply: &mut Node| {
                    reply.content.from_session_file = true;
                    Ok::<(), ()>(())
                };
                chat.app.store.patch_node(chat.tip, read_there).unwrap();
            }
            let next = look(&chat.app, chat.head).unwrap();
            let goes = matches!(next, Next::Take { .. });
            assert_eq!(goes, in_the_terminal, "{ends:?}: {next:?}");
        }
    }
}

#[test]
fn a_message_with_a_time_goes_first_and_leaves_the_count_as_it_is() {
    let mut chat = Chat::new();
    for _ in 0..MOST {
        chat.post(Writer::Chat, false);
        chat.free(Ends::Fine);
    }
    assert_eq!(chat.inbox().in_row, MOST);
    let scheduled = chat.post_scheduled();
    chat.posted.push((scheduled, Writer::Owner, false));
    chat.free(Ends::Fine);
    assert!(chat.sent.contains(&scheduled));
    assert_eq!(chat.inbox().in_row, MOST);
    chat.post(Writer::Chat, false);
    let row = Next::Pause(Pause::Row, None);
    assert_eq!(look(&chat.app, chat.head).unwrap(), row);
    chat.post_scheduled();
    assert_eq!(chat.inbox().paused, Some(Pause::Row), "it opens nothing");
}

#[test]
fn in_an_archived_folder_a_message_with_a_time_waits_and_the_users_goes() {
    let mut chat = Chat::new();
    chat.post_scheduled();
    let (store, project) = (&chat.app.store, chat.inbox().project_id);
    let set = |state| store.update_project(project, None, Some(state), None, None);
    set(ItemState::Archived).unwrap().unwrap();
    assert_eq!(look(&chat.app, chat.head).unwrap(), Next::Nothing);
    chat.post(Writer::Owner, false);
    let users = chat.posted[0].0;
    let next = look(&chat.app, chat.head).unwrap();
    assert!(matches!(next, Next::Take { id, .. } if id == users));
}

#[test]
fn nothing_is_sent_or_held_in_a_wiped_chat() {
    for ends in [Ends::Fine, Ends::Failed] {
        let mut chat = Chat::new();
        chat.post(Writer::Clerse, false);
        chat.free(ends);
        chat.post(Writer::Clerse, false);
        let before = chat.inbox();
        assert_eq!((before.paused, before.waiting.len()), (None, 1));
        chat.app.store.wipe(chat.head, 1).unwrap().unwrap();
        assert_eq!(look(&chat.app, chat.head).unwrap(), Next::Nothing);
        let refused = RpcError::new(ErrorCode::NotFound, "it is wiped");
        failed(&chat.app, chat.head, &refused).unwrap();
        assert_eq!(chat.inbox(), before, "{ends:?}");
    }
}

#[test]
fn the_notes_of_clerse_that_wait_go_in_one_reply_and_count_once() {
    let (owner, chat, clerse) = (Writer::Owner, Writer::Chat, Writer::Clerse);
    for (waits, id, along) in [
        (vec![clerse, chat, clerse, clerse], 1, vec![3, 4]),
        (vec![chat, clerse, clerse], 1, vec![]),
        (vec![clerse, clerse, owner], 3, vec![]),
        (vec![clerse], 1, vec![]),
    ] {
        let waits: Vec<_> = (1..)
            .zip(waits)
            .map(|(id, writer)| Waits {
                id,
                writer,
                goes_along: false,
                is_of_command: false,
                is_scheduled: false,
            })
            .collect();
        let from_the_user = waits[id as usize - 1].writer == owner;
        let taken = Next::Take {
            id,
            along,
            counts: match from_the_user {
                true => Count::Anew,
                false => Count::OneMore,
            },
        };
        let next_after = |in_row| next(None, in_row, &waits, LastReply::Fine, MOST);
        assert_eq!(next_after(MOST - 1), taken, "{waits:?}");
        let at_the_most = match from_the_user {
            true => taken,
            false => Next::Pause(Pause::Row, None),
        };
        assert_eq!(next_after(MOST), at_the_most, "{waits:?}");
    }
}

#[tokio::test]
async fn a_note_whose_result_is_collected_on_its_way_is_not_sent() {
    for collected in [0, 1] {
        let mut chat = Chat::new();
        chat.post(Writer::Owner, false);
        chat.free(Ends::Fine);
        let (store, project) = (&chat.app.store, chat.inbox().project_id);
        let mut helpers = vec![];
        for call in ["a", "b"] {
            let helper = Agent {
                account_id: Some(1),
                ..Agent::started(project, chat.tip, call, 1)
            };
            let none = NodeContent::default;
            let (helper, _, mut reply) = store.insert_agent(&helper, none(), none()).unwrap();
            reply.status = NodeStatus::Done;
            Spawned::new(helper.clone(), false).follow(&chat.app, &reply, "/p".as_ref());
            helpers.push(helper);
        }
        let taken = match look(&chat.app, chat.head).unwrap() {
            Next::Take { id, along, counts } => Taken {
                head: chat.head,
                id,
                along,
                counts,
            },
            other => panic!("{other:?}"),
        };
        let notes = [taken.id, taken.along[0]];
        assert_eq!(taken.along.len(), 1);
        assert!(inbox::may_go(&chat.app, &taken).unwrap());
        store.give(&[&helpers[collected]], chat.tip).unwrap();
        assert!(!inbox::may_go(&chat.app, &taken).unwrap());

        let next = look(&chat.app, chat.head).unwrap();
        let left = notes[1 - collected];
        assert!(
            matches!(next, Next::Take { id, .. } if id == left),
            "{next:?}"
        );
        let kept = store.message(notes[collected]).unwrap().unwrap().0;
        assert_eq!(kept.state, MessageState::Removed);
    }
}

#[test]
fn a_note_about_a_command_goes_with_no_other() {
    let note = |id, is_of_command| Waits {
        id,
        writer: Writer::Clerse,
        goes_along: false,
        is_of_command,
        is_scheduled: false,
    };
    for (waits, along) in [
        (vec![note(1, false), note(2, true), note(3, false)], vec![3]),
        (vec![note(1, true), note(2, true), note(3, false)], vec![3]),
    ] {
        let taken = Next::Take {
            id: 1,
            along,
            counts: Count::OneMore,
        };
        assert_eq!(next(None, 0, &waits, LastReply::Fine, MOST), taken);
    }
}

#[tokio::test(start_paused = true)]
async fn the_users_message_right_after_a_reply_goes_before_the_notes_of_clerse() {
    let mut chat = Chat::new();
    chat.post(Writer::Clerse, false);
    let (app, head) = (chat.app.clone(), chat.head);
    let goes = || matches!(look(&app, head).unwrap(), Next::Take { .. });
    assert!(goes(), "no reply has just ended");
    drop(app.claim_turn(Some(head), 1).unwrap());
    tokio::time::advance(USER_FIRST / 2).await;
    assert!(!goes(), "the user may be sending");

    drop(app.claim_turn(Some(head), 1).unwrap());
    tokio::time::advance(USER_FIRST / 2).await;
    assert!(!goes(), "anew after each reply");
    chat.post(Writer::Owner, false);
    let users = chat.posted[1].0;
    let next = look(&app, head).unwrap();
    assert!(matches!(next, Next::Take { id, .. } if id == users));
    chat.delete(1);
    tokio::time::advance(USER_FIRST / 2).await;
    assert!(goes());
}

#[tokio::test]
async fn a_note_about_a_command_waits_while_the_cli_may_tell_it_itself() {
    let chat = Chat::new();
    let (app, head) = (chat.app.clone(), chat.head);
    let mut running = crate::features::shells::Running::new(&app, 1);
    let task = "b1".to_owned();
    let shell = Some(("toolu_b1".to_owned(), "Wait".to_owned()));
    let begun = BackgroundLine::Started {
        task: task.clone(),
        shell,
    };
    running.on_line(begun, head, &[], true);
    let ended = BackgroundLine::Ended {
        task,
        status: clerse_protocol::ShellStatus::Done,
        exit_code: Some(0),
        output: None,
    };
    running.on_line(ended, head, &[], true);
    let goes = || matches!(look(&app, head).unwrap(), Next::Take { .. });
    assert!(goes());

    let changed = app.inbox_changed.notified();
    let settling = Pool::settling(&app, head);
    assert!(!goes(), "its reply settles");
    drop(settling);
    changed.await;
    assert!(goes());

    let project = chat.inbox().project_id;
    let none = NodeContent::default();
    let other = (app.store).insert_node(project, None, Role::User, NodeStatus::Done, none);
    let elsewhere = Pool::settling(&app, other.unwrap().id);
    assert!(goes(), "that is another chat");
    drop(elsewhere);
}

struct Asking {
    chat: Chat,
    heard: tokio::sync::broadcast::Receiver<(i64, Arc<crate::EventMsg>)>,
    repos: [String; 2],
    _dir: tempfile::TempDir,
}

impl Asking {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut chat = Chat::new();
        let repos = ["a", "b"].map(|name| {
            let repo = dir.path().canonicalize().unwrap().join(name);
            std::fs::create_dir(&repo).unwrap();
            std::fs::write(repo.join(".mcp.json"), "{}").unwrap();
            let repo = repo.to_str().unwrap().to_owned();
            chat.app.store.add_repo(chat.head, &repo).unwrap();
            repo
        });
        chat.post(Writer::Chat, false);
        let heard = chat.app.events.subscribe();
        Asking {
            chat,
            heard,
            repos,
            _dir: dir,
        }
    }

    fn told(&mut self, was_answered: bool) -> Vec<Option<String>> {
        try_next(&self.chat.app, self.chat.head, was_answered);
        let mut told = vec![];
        while let Ok((_, msg)) = self.heard.try_recv() {
            if let Event::ChatInboxUpdated { inbox } = &msg.event {
                assert_eq!((inbox.paused, inbox.waiting.len()), (None, 1));
                told.push(inbox.asks_about.as_ref().map(|asked| asked.path.clone()));
            }
        }
        told
    }

    fn says(&self) -> Option<String> {
        let inbox = inbox::get(&self.chat.app, self.chat.head).unwrap();
        inbox.asks_about.map(|asked| asked.path)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_about_a_folder_is_told_once_and_starts_no_turn() {
    let mut asking = Asking::new();
    let [a, b] = asking.repos.clone();
    let app = asking.chat.app.clone();
    let mut a_turn_ended = std::pin::pin!(app.turn_ended.notified());
    a_turn_ended.as_mut().enable();
    assert_eq!(asking.told(false), [Some(a.clone())]);
    assert_eq!(asking.told(false), [], "nothing new");
    assert_eq!(asking.told(true), [Some(a.clone())], "the answer was late");
    let changed = app.inbox_changed.notified();
    crate::features::repos::remove(&app, asking.chat.head, &a).unwrap();
    changed.await;
    assert_eq!(asking.told(false), [Some(b)], "the next folder");
    let tried_a_turn = tokio::time::timeout(std::time::Duration::ZERO, a_turn_ended).await;
    assert!(tried_a_turn.is_err(), "it would look again without end");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_message_that_could_go_asks_about_its_folder() {
    let mut asking = Asking::new();
    let (app, head) = (asking.chat.app.clone(), asking.chat.head);
    let a = Some(asking.repos[0].clone());
    let running = app.claim_turn(Some(head), 9).unwrap();
    assert_eq!(asking.told(false), []);
    assert_eq!(asking.says(), None, "a reply runs there");
    drop(running);
    assert_eq!(asking.told(false), std::slice::from_ref(&a));
    let all = inbox::waiting(&app).unwrap();
    assert_eq!(
        all[0].asks_about.as_ref().map(|asked| &asked.path),
        a.as_ref()
    );

    inbox::stop(&app, Some(head), &[head]).unwrap();
    assert_eq!(asking.says(), None, "he pressed Stop");
    inbox::go_on(&app, head).unwrap();
    try_next(&app, head, false);
    assert_eq!(asking.says(), a);
    let message = asking.chat.inbox().waiting[0].id;
    inbox::delete(&app, message).unwrap();
    assert_eq!(asking.says(), None, "nothing waits");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wiped_chat_asks_no_more_in_any_window() {
    let mut asking = Asking::new();
    let (app, head) = (asking.chat.app.clone(), asking.chat.head);
    let a = Some(asking.repos[0].clone());
    assert_eq!(asking.told(false), [a]);
    inbox::only_these_ask(&app, &[head]);
    assert!(asking.heard.try_recv().is_err(), "it still waits");
    inbox::only_these_ask(&app, &[]);
    let (_, told) = asking.heard.try_recv().unwrap();
    assert!(
        matches!(&told.event, Event::ChatInboxUpdated { inbox }
            if inbox.node_id == head && inbox.asks_about.is_none()),
        "{told:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_comes_back_is_told_which_folder_the_chat_asks_about() {
    let mut asking = Asking::new();
    let (app, head) = (asking.chat.app.clone(), asking.chat.head);
    assert_eq!(asking.told(false).len(), 1);
    let missed = missed::as_it_is(&app, Thing::of(Kind::ChatInbox, head)).unwrap();
    let missed: Vec<_> = missed.into_iter().map(|msg| msg.event).collect();
    let inbox = inbox::get(&app, head).unwrap();
    assert!(inbox.asks_about.is_some());
    assert_eq!(missed, [Event::ChatInboxUpdated { inbox }]);
}
