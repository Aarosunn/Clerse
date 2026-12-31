use super::*;
use crate::data::store::Store;
use crate::features::chat::{ChatPatch, delete_branch, restore_branch, update_chat};
use crate::features::mode;
use crate::features::wipe::{unwipe, wipe};
use clerse_protocol::{
    Author, ErrorCode, ItemState, NodeContent, NodeStatus, PermissionMode, ProjectId, Role,
    TimeOfDay, Weekday, Writer,
};
use std::num::NonZeroU32;

const T: i64 = 1_700_000_000_000;
const HOUR: i64 = 60 * 60 * 1000;
const FIVE_MINUTES: i64 = 5 * 60 * 1000;
const EVERY_HOUR: When = When::Hours {
    hours: NonZeroU32::new(1).unwrap(),
};

struct Chats {
    app: Arc<App>,
    dir: tempfile::TempDir,
    project: ProjectId,
    head: NodeId,
}

impl Chats {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let app = App::for_test(store);
        let head = message(&app, project, None, NodeContent::default());
        Self {
            app,
            dir,
            project,
            head,
        }
    }

    fn add(&self, text: &str, when: When) -> ScheduleId {
        let added = add_at(&self.app, self.head, text, when, Some("UTC"), T);
        added.unwrap().id
    }

    fn waiting(&self) -> Vec<(String, Option<ScheduleId>)> {
        let waiting = self.app.store.chat_inbox(self.head).unwrap().waiting;
        assert!(waiting.iter().all(|m| m.by.writer == Writer::Owner));
        let what = |m: ChatMessage| (m.text, m.schedule_id);
        waiting.into_iter().map(what).collect()
    }

    fn times(&self, id: ScheduleId) -> Option<(Option<i64>, Option<i64>)> {
        let schedule = self.app.store.schedule(id).unwrap();
        schedule.map(|s| (s.next_at, s.missed_at))
    }

    fn takes_what_waits(&self) {
        for waits in self.app.store.chat_inbox(self.head).unwrap().waiting {
            self.app.store.remove_message(waits.id).unwrap();
        }
    }

    fn run_sql(&self, sql: &str) {
        let db = rusqlite::Connection::open(self.dir.path().join("a.db")).unwrap();
        db.execute_batch(sql).unwrap();
    }

    fn archive(&self, state: ItemState) {
        let patch = ChatPatch {
            title: None,
            tab_named: None,
            description: None,
            by: Author::Owner,
            collection: None,
            state: Some(state),
            off_canvas: None,
        };
        update_chat(&self.app, self.head, patch).unwrap();
    }
}

fn message(app: &App, project: ProjectId, after: Option<NodeId>, content: NodeContent) -> NodeId {
    let node = (app.store).insert_node(project, after, Role::User, NodeStatus::Done, content);
    node.unwrap().id
}

fn told(events: &mut tokio::sync::broadcast::Receiver<Told>) -> Vec<Vec<ScheduleId>> {
    let mut all = vec![];
    while let Ok((_, msg)) = events.try_recv() {
        if let Event::SchedulesUpdated { schedules } = &msg.event {
            all.push(schedules.iter().map(|s| s.id).collect());
        }
    }
    all
}

type Told = (ProjectId, Arc<clerse_protocol::EventMsg>);

#[test]
fn once_is_sent_at_its_time_and_not_again_when_the_clock_is_set_back() {
    let c = Chats::new();
    let id = c.add("look", When::Once { at: T + HOUR });
    assert_eq!(look(&c.app, T + HOUR - 1), Some(T + HOUR));
    assert_eq!(c.waiting(), []);
    let mut events = c.app.events.subscribe();
    assert_eq!(look(&c.app, T + HOUR), None, "no timer without a next time");
    assert_eq!(c.waiting(), [("look".into(), Some(id))]);
    assert_eq!(told(&mut events), [Vec::<ScheduleId>::new()]);
    c.takes_what_waits();
    for now in [T + HOUR, T, T + 2 * HOUR] {
        assert_eq!(look(&c.app, now), None);
        assert_eq!((c.waiting(), c.times(id)), (vec![], None));
    }
}

#[test]
fn a_repeating_one_goes_on_from_its_time_also_when_the_clock_is_set_back() {
    let c = Chats::new();
    let id = c.add("again", EVERY_HOUR);
    look(&c.app, T + HOUR + 1000);
    assert_eq!(c.waiting().len(), 1);
    c.takes_what_waits();
    for now in [T, T + HOUR, T + 2 * HOUR - 1] {
        assert_eq!(look(&c.app, now), Some(T + 2 * HOUR));
        assert_eq!(c.waiting(), []);
    }
    assert_eq!(look(&c.app, T + 2 * HOUR), Some(T + 3 * HOUR));
    assert_eq!(c.waiting(), [("again".into(), Some(id))]);
}

#[test]
fn more_than_five_minutes_late_is_missed() {
    for (late, is_missed) in [(FIVE_MINUTES, false), (FIVE_MINUTES + 1, true)] {
        let c = Chats::new();
        let once = c.add("once", When::Once { at: T + HOUR });
        let often = c.add("often", EVERY_HOUR);
        look(&c.app, T + HOUR + late);
        assert_eq!(c.waiting().is_empty(), is_missed, "{late}");
        let missed = is_missed.then_some(T + HOUR);
        assert_eq!(c.times(once), missed.map(|at| (None, Some(at))));
        assert_eq!(c.times(often), Some((Some(T + 2 * HOUR), missed)));
    }
}

#[test]
fn off_over_three_times_is_one_missed_and_then_the_next() {
    let c = Chats::new();
    let id = c.add("again", EVERY_HOUR);
    c.app.store.miss_all_due(T + HOUR - 1).unwrap();
    assert_eq!(c.times(id), Some((Some(T + HOUR), None)), "not due yet");
    c.app.store.miss_all_due(T + 3 * HOUR).unwrap();
    assert_eq!(c.times(id), Some((Some(T + 4 * HOUR), Some(T + HOUR))));
    look(&c.app, T + 3 * HOUR);
    assert_eq!(
        c.waiting(),
        [],
        "nothing by itself, however short it was off"
    );
    look(&c.app, T + 4 * HOUR);
    assert_eq!(c.waiting(), [("again".into(), Some(id))]);
    assert_eq!(c.times(id), Some((Some(T + 5 * HOUR), None)));
}

#[test]
fn a_repeating_one_never_piles_up() {
    let c = Chats::new();
    let id = c.add("again", EVERY_HOUR);
    let other = c.add("another", EVERY_HOUR);
    let both = [("again".into(), Some(id)), ("another".into(), Some(other))];
    look(&c.app, T + HOUR);
    look(&c.app, T + 2 * HOUR);
    assert_eq!(c.waiting(), both);
    c.app.store.miss_all_due(T + 5 * HOUR).unwrap();
    let left_out = Some((Some(T + 6 * HOUR), None));
    assert_eq!(c.times(id), left_out, "it still waits, so it is not missed");
    let refused = send(&c.app, id).unwrap_err();
    assert!(refused.message.contains("still waits"), "{refused:?}");
    c.takes_what_waits();
    look(&c.app, T + 6 * HOUR);
    assert_eq!(c.waiting(), both);
}

#[test]
fn due_while_the_chat_replies_waits_and_is_not_missed() {
    let c = Chats::new();
    let _replies = c.app.claim_turn(Some(c.head), 1).unwrap();
    let id = c.add("look", When::Once { at: T + HOUR });
    look(&c.app, T + HOUR);
    assert_eq!((c.waiting().len(), c.times(id)), (1, None));
}

#[test]
fn what_breaks_off_between_the_message_and_the_next_time_leaves_neither() {
    for write in [
        "INSERT ON messages",
        "UPDATE ON schedules",
        "DELETE ON schedules",
    ] {
        let c = Chats::new();
        let when = match write {
            "DELETE ON schedules" => When::Once { at: T + HOUR },
            _ => EVERY_HOUR,
        };
        let id = c.add("look", when);
        let before = c.times(id);
        c.run_sql(&format!(
            "CREATE TRIGGER refused BEFORE {write} BEGIN SELECT RAISE(ABORT, 'full'); END"
        ));
        let now = T + HOUR;
        assert_eq!(look(&c.app, now), Some(now + LONGEST_SLEEP_MS), "{write}");
        assert_eq!((c.waiting(), c.times(id)), (vec![], before), "{write}");
        c.run_sql("DROP TRIGGER refused");
        look(&c.app, now + LONGEST_SLEEP_MS);
        look(&c.app, now + LONGEST_SLEEP_MS);
        assert_eq!(c.waiting().len(), 1, "{write}");
        assert_ne!(c.times(id), before, "{write}");
    }
}

#[test]
fn one_that_fails_does_not_hold_up_the_others() {
    let c = Chats::new();
    let broken = c.add("broken", When::Once { at: T + 1 });
    let fine = c.add("fine", When::Once { at: T + 2 });
    c.run_sql(&format!(
        "UPDATE schedules SET when_json = '?' WHERE id = {broken}"
    ));
    assert_eq!(look(&c.app, T + 2), Some(T + 2 + LONGEST_SLEEP_MS));
    assert_eq!(c.waiting(), [("fine".into(), Some(fine))]);
}

#[test]
fn a_zone_that_is_gone_stops_it_as_missed_and_the_user_can_still_send_it() {
    let c = Chats::new();
    let time = TimeOfDay { hour: 9, minute: 0 };
    let id = c.add("daily", When::Daily { time });
    let due = c.times(id).unwrap().0.unwrap();
    c.run_sql("UPDATE schedules SET zone = 'Gone/Away'");
    assert_eq!(look(&c.app, due), None);
    assert_eq!(
        (c.waiting(), c.times(id)),
        (vec![], Some((None, Some(due))))
    );
    send(&c.app, id).unwrap();
    assert_eq!((c.waiting().len(), c.times(id)), (1, None));
}

#[test]
fn the_user_sends_one_now() {
    let c = Chats::new();
    let once = c.add("once", When::Once { at: T + HOUR });
    let often = c.add("often", EVERY_HOUR);
    assert_eq!(send(&c.app, once).unwrap().schedule_id, Some(once));
    assert_eq!(c.times(once), None, "it is sent");
    c.app.store.miss_all_due(T + HOUR).unwrap();
    let next = Some(T + 2 * HOUR);
    assert_eq!(c.times(often), Some((next, Some(T + HOUR))));
    send(&c.app, often).unwrap();
    assert_eq!(c.times(often), Some((next, None)));
    assert_eq!(c.waiting().len(), 2);
}

fn set_state_of_folder(c: &Chats, state: ItemState) {
    let set = (c.app.store).update_project(c.project, None, Some(state), None, None);
    set.unwrap().unwrap();
}

#[test]
fn in_an_archived_chat_or_folder_nothing_is_set_or_sent_and_what_was_due_is_missed() {
    for with_folder in [false, true] {
        let set = |c: &Chats, state| match with_folder {
            true => set_state_of_folder(c, state),
            false => c.archive(state),
        };
        let c = Chats::new();
        let id = c.add("look", When::Once { at: T + HOUR });
        set(&c, ItemState::Archived);
        assert_eq!(list(&c.app).unwrap().len(), 1, "the user can still see it");
        for now in [T, T + HOUR] {
            assert_eq!(look(&c.app, now), None, "no timer");
            assert_eq!(c.times(id), Some((Some(T + HOUR), None)));
        }
        let new = add_at(&c.app, c.head, "new", EVERY_HOUR, None, T);
        for refused in [new.map(drop), send(&c.app, id).map(drop)] {
            assert!(refused.unwrap_err().message.contains("archived"));
        }
        set(&c, ItemState::Active);
        look(&c.app, T + 2 * HOUR);
        assert_eq!(c.times(id), Some((None, Some(T + HOUR))));
        assert_eq!(c.waiting(), []);
        set(&c, ItemState::Archived);
        delete(&c.app, id).unwrap();
    }
}

fn branch(c: &Chats) -> NodeId {
    let content = NodeContent {
        branch_head: true,
        ..Default::default()
    };
    let head = message(&c.app, c.project, Some(c.head), content);
    mode::ensure_window_head(&c.app.store, head, PermissionMode::Auto).unwrap();
    head
}

#[tokio::test]
async fn a_deleted_or_wiped_chat_sends_nothing_and_undo_brings_its_schedules_back() {
    for is_wiped in [false, true] {
        let mut c = Chats::new();
        if !is_wiped {
            c.head = branch(&c);
        }
        let id = c.add("look", When::Once { at: T + HOUR });
        let mut events = c.app.events.subscribe();
        let wiped = match is_wiped {
            true => Some(wipe(&c.app, c.head, true).unwrap().wipe_id),
            false => {
                delete_branch(&c.app, c.head).await.unwrap();
                None
            }
        };
        assert_eq!(list(&c.app).unwrap(), []);
        for now in [T, T + HOUR] {
            assert_eq!(look(&c.app, now), None, "no timer");
        }
        assert_eq!(c.times(id), Some((Some(T + HOUR), None)));
        for refused in [send(&c.app, id).map(drop), delete(&c.app, id)] {
            assert_eq!(refused.unwrap_err().code, ErrorCode::NotFound);
        }
        let changed = c.app.inbox_changed.notified();
        match wiped {
            Some(wipe) => unwipe(&c.app, wipe).unwrap(),
            None => drop(restore_branch(&c.app, c.head).await.unwrap()),
        }
        changed.await;
        assert_eq!(told(&mut events), [vec![], vec![id]], "wiped: {is_wiped}");
        look(&c.app, T + HOUR + 1000);
        assert_eq!(c.waiting(), [("look".into(), Some(id))]);
    }
}

#[tokio::test]
async fn no_window_is_told_when_a_chat_without_schedules_goes() {
    let c = Chats::new();
    c.add("look", EVERY_HOUR);
    let other = branch(&c);
    let mut events = c.app.events.subscribe();
    delete_branch(&c.app, other).await.unwrap();
    restore_branch(&c.app, other).await.unwrap();
    assert_eq!(told(&mut events), Vec::<Vec<ScheduleId>>::new());
}

#[test]
fn a_time_that_cannot_come_is_refused_and_nothing_is_stored() {
    let c = Chats::new();
    let time = |hour, minute| TimeOfDay { hour, minute };
    let nine = time(9, 0);
    let day = Weekday::Unknown;
    let utc = Some("UTC");
    for (text, when, zone, why) in [
        ("look", When::Once { at: T }, utc, "is over"),
        ("look", When::Unknown, utc, "does not know"),
        (
            "look",
            When::Weekly { day, time: nine },
            utc,
            "does not know",
        ),
        ("look", When::Daily { time: time(24, 0) }, utc, "hour"),
        ("look", When::Weekdays { time: time(9, 60) }, utc, "minute"),
        ("look", When::Daily { time: nine }, None, "time zone"),
        (" \n", EVERY_HOUR, utc, "empty"),
    ] {
        let refused = add_at(&c.app, c.head, text, when, zone, T).unwrap_err();
        assert_eq!(refused.code, ErrorCode::BadRequest, "{when:?}");
        assert!(refused.message.contains(why), "{when:?}: {refused:?}");
    }
    let nowhere = add_at(&c.app, 99, "look", EVERY_HOUR, utc, T).unwrap_err();
    assert_eq!(nowhere.code, ErrorCode::NotFound);
    assert_eq!(list(&c.app).unwrap(), []);
}

#[test]
fn a_local_time_keeps_the_zone_it_was_set_in() {
    let c = Chats::new();
    let time = TimeOfDay { hour: 9, minute: 0 };
    let set = |when, zone| add_at(&c.app, c.head, "look", when, Some(zone), T).unwrap();
    let there = set(When::Daily { time }, "Asia/Tokyo");
    let here = set(When::Daily { time }, "Europe/Berlin");
    assert_eq!(there.zone.as_deref(), Some("Asia/Tokyo"));
    let (nine_there, nine_here) = (there.next_at.unwrap(), here.next_at.unwrap());
    assert_eq!((nine_here - nine_there).rem_euclid(24 * HOUR), 8 * HOUR);
    look(&c.app, nine_there);
    assert_eq!(
        c.times(there.id),
        Some((Some(nine_there + 24 * HOUR), None))
    );
    assert_eq!(set(EVERY_HOUR, "Asia/Tokyo").zone, None);
}

#[test]
fn the_log_of_events_keeps_no_text_of_a_schedule() {
    let c = Chats::new();
    c.add("quittenbaum", EVERY_HOUR);
    let db = rusqlite::Connection::open(c.dir.path().join("a.db")).unwrap();
    let logged = "SELECT group_concat(payload_json) FROM events WHERE kind = 'schedules_updated'";
    let logged: String = db.query_row(logged, [], |r| r.get(0)).unwrap();
    assert!(!logged.contains("quittenbaum"), "{logged}");
}

#[tokio::test(start_paused = true)]
async fn the_timer_sends_each_at_its_time_and_hears_of_a_new_one() {
    let c = Chats::new();
    let start = Instant::now();
    let since = move || start.elapsed().as_millis() as i64;
    tokio::spawn(run(c.app.clone(), move || T + since()));
    let sent = async |c: &Chats| {
        let mut events = c.app.events.subscribe();
        loop {
            let (_, msg) = events.recv().await.unwrap();
            if let Event::ChatInboxUpdated { inbox } = &msg.event {
                return (inbox.waiting.last().unwrap().text.clone(), since());
            }
        }
    };
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_millis(500)).await;
    c.add("in an hour", When::Once { at: T + HOUR });
    c.add("sooner", When::Once { at: T + 90_000 });
    assert_eq!(sent(&c).await, ("sooner".into(), 90_000));
    assert_eq!(sent(&c).await, ("in an hour".into(), HOUR));
}
