use super::*;
use crate::data::store::{AccountRow, Store};
use crate::features::chat::{ChatPatch, delete_branch, restore_branch, update_chat};
use crate::features::mode;
use crate::features::wipe::{unwipe, wipe};
use clerse_protocol::{
    AccountId, AccountUsage, Author, ChatInbox, Driver, EndReason, ErrorCode, ItemState,
    NodeContent, NodeStatus, Pause, PermissionMode, ProjectId, Role, TimeOfDay, UsageWindow,
    Weekday, Writer,
};
use serde_json::json;
use std::num::NonZeroU32;

const T: i64 = 1_700_000_000_000;
const HOUR: i64 = 60 * 60 * 1000;
const MINUTE: i64 = 60 * 1000;
const FIVE_MINUTES: i64 = 5 * MINUTE;
const AFTER_RESET: i64 = 5 * 1000;
const NAMED: AccountId = 1;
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

    fn limits(&self, account_id: AccountId, windows: &[(f64, Option<i64>)]) {
        let window = |(i, &(used, resets_at)): (usize, &(f64, Option<i64>))| UsageWindow {
            id: i.to_string(),
            label: i.to_string(),
            group: None,
            used,
            resets_at,
        };
        let usage = AccountUsage {
            account_id,
            windows: windows.iter().enumerate().map(window).collect(),
            received_at: T,
            refresh_failed: false,
        };
        self.app.store.save_usage_limits(&usage).unwrap();
    }

    fn other_account(&self) -> AccountId {
        let other = AccountRow {
            id: 0,
            driver: Driver::Claude,
            name: "Second".into(),
            bin: None,
            config_dir: Some("/second".into()),
        };
        self.app.store.add_account(&other).unwrap()
    }

    fn reply(&self, account: AccountId, after: NodeId, end: EndReason) -> NodeId {
        let content = NodeContent {
            end: Some(end),
            error: Some("it failed".into()),
            ..Default::default()
        };
        let (role, status) = (Role::Assistant, NodeStatus::Error);
        let reply = (self.app.store).insert_node_as(
            Some(account),
            self.project,
            Some(after),
            role,
            status,
            content,
        );
        reply.unwrap().id
    }

    fn inbox(&self) -> ChatInbox {
        self.app.store.chat_inbox(self.head).unwrap()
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

fn when_limit_resets(account: AccountId) -> When {
    serde_json::from_value(json!({"kind": "limit", "account_id": account})).unwrap()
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
        "INSERT ON inboxes",
        "UPDATE ON inboxes",
    ] {
        let c = Chats::new();
        c.limits(NAMED, &[(1.0, Some(T + HOUR - AFTER_RESET))]);
        c.reply(NAMED, c.head, EndReason::RateLimited);
        (c.app.store.pause_inbox(c.head, Pause::Failed, None)).unwrap();
        let when = match write {
            "DELETE ON schedules" => When::Once { at: T + HOUR },
            "INSERT ON inboxes" | "UPDATE ON inboxes" => when_limit_resets(NAMED),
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
        ("look", when_limit_resets(NAMED), utc, "is used up"),
    ] {
        let refused = add_at(&c.app, c.head, text, when, zone, T).unwrap_err();
        assert_eq!(refused.code, ErrorCode::BadRequest, "{when:?}");
        assert!(refused.message.contains(why), "{when:?}: {refused:?}");
    }
    let nowhere = add_at(&c.app, 99, "look", EVERY_HOUR, utc, T).unwrap_err();
    assert_eq!(nowhere.code, ErrorCode::NotFound);
    let limit = |account| add_at(&c.app, c.head, "look", when_limit_resets(account), utc, T);
    for (windows, why) in [
        (vec![], "no limit of this account is used up"),
        (vec![(0.99, Some(T + HOUR))], "no limit of this account"),
        (vec![(1.0, Some(T))], "no limit of this account"),
        (vec![(1.0, None)], "not said when"),
        (vec![(1.0, None), (1.0, Some(T + HOUR))], "not said when"),
    ] {
        c.limits(NAMED, &windows);
        let refused = limit(NAMED).unwrap_err();
        assert_eq!(refused.code, ErrorCode::BadRequest, "{windows:?}");
        assert!(refused.message.contains(why), "{windows:?}: {refused:?}");
    }
    let nobody = limit(99).unwrap_err();
    assert_eq!(nobody.code, ErrorCode::NotFound);
    assert!(nobody.message.contains("no account 99"), "{nobody:?}");
    assert_eq!(list(&c.app).unwrap(), []);
}

#[test]
fn a_limit_is_waited_for_until_the_last_reset() {
    let c = Chats::new();
    let (first, last) = (T + HOUR, T + 2 * HOUR);
    c.limits(
        NAMED,
        &[
            (1.0, Some(first)),
            (1.2, Some(last)),
            (0.99, Some(T + 3 * HOUR)),
            (1.0, Some(T - 1)),
            (0.5, None),
        ],
    );
    let id = c.add("go on", when_limit_resets(NAMED));
    let at = last + AFTER_RESET;
    assert_eq!(c.times(id), Some((Some(at), None)));
    for early in [first + AFTER_RESET, last, at - 1] {
        assert_eq!(look(&c.app, early), Some(at));
        assert_eq!(c.waiting(), []);
    }
    assert_eq!(look(&c.app, at), None);
    assert_eq!(c.waiting(), [("go on".into(), Some(id))]);
    assert_eq!(c.times(id), None, "it is sent once");
}

#[test]
fn a_limit_that_still_holds_puts_it_off() {
    let c = Chats::new();
    c.limits(NAMED, &[(1.0, Some(T + HOUR))]);
    let id = c.add("go on", when_limit_resets(NAMED));
    let mut events = c.app.events.subscribe();
    let mut now = T + HOUR + AFTER_RESET;
    for (window, next) in [
        ((1.0, Some(T + 3 * HOUR)), T + 3 * HOUR + AFTER_RESET),
        (
            (1.0, Some(T + 3 * HOUR + AFTER_RESET + 1)),
            T + 3 * HOUR + AFTER_RESET + MINUTE,
        ),
        ((1.0, None), T + 3 * HOUR + AFTER_RESET + 2 * MINUTE),
    ] {
        c.limits(NAMED, &[window]);
        assert_eq!(look(&c.app, now), Some(next), "{window:?}");
        assert_eq!(
            (c.waiting(), c.times(id)),
            (vec![], Some((Some(next), None)))
        );
        assert_eq!(told(&mut events), [[id]], "every window hears the new time");
        assert_eq!(look(&c.app, next - 1), Some(next), "one look a minute");
        now = next;
    }
    c.limits(NAMED, &[(0.0, Some(now + HOUR))]);
    look(&c.app, now);
    assert_eq!(c.waiting(), [("go on".into(), Some(id))]);
}

#[test]
fn the_account_the_chat_is_on_by_now_has_to_be_free_too() {
    let picks = NodeContent {
        permission_mode: Some(PermissionMode::Auto),
        ..Default::default()
    };
    for (what, moved, picks) in [
        ("moved, without picks", true, NodeContent::default()),
        ("moved, with picks", true, picks),
        (
            "another account, not of this chat",
            false,
            NodeContent::default(),
        ),
    ] {
        let c = Chats::new();
        c.limits(NAMED, &[(1.0, Some(T + HOUR))]);
        let id = c.add("go on", when_limit_resets(NAMED));
        let other = c.other_account();
        let account = if moved { other } else { NAMED };
        let (role, done) = (Role::User, NodeStatus::Done);
        let has_picks = picks.permission_mode.is_some();
        let sent =
            (c.app.store).insert_node_as(Some(account), c.project, Some(c.head), role, done, picks);
        if has_picks {
            c.reply(NAMED, sent.unwrap().id, EndReason::ApiError);
        }
        c.limits(other, &[(1.0, Some(T + 2 * HOUR))]);
        look(&c.app, T + HOUR + AFTER_RESET);
        let put_off = Some((Some(T + 2 * HOUR + AFTER_RESET), None));
        assert_eq!(c.times(id), put_off.filter(|_| moved), "{what}");
        c.limits(NAMED, &[(1.0, Some(T + 3 * HOUR))]);
        look(&c.app, T + 2 * HOUR + AFTER_RESET);
        let named_again = Some((Some(T + 3 * HOUR + AFTER_RESET), None));
        assert_eq!(c.times(id), named_again.filter(|_| moved), "{what}");
        look(&c.app, T + 3 * HOUR + AFTER_RESET);
        assert_eq!(c.waiting(), [("go on".into(), Some(id))], "{what}");
    }
}

#[test]
fn a_limit_that_reset_while_nobody_could_send_is_missed() {
    let due = T + HOUR + AFTER_RESET;
    for was_off in [true, false] {
        let c = Chats::new();
        c.limits(NAMED, &[(1.0, Some(T + HOUR))]);
        let id = c.add("go on", when_limit_resets(NAMED));
        c.limits(NAMED, &[(1.0, Some(T + 9 * HOUR))]);
        match was_off {
            true => c.app.store.miss_all_due(due).unwrap(),
            false => drop(look(&c.app, due + FIVE_MINUTES + 1)),
        }
        assert_eq!(c.times(id), Some((None, Some(due))), "off: {was_off}");
        assert_eq!(look(&c.app, T + 10 * HOUR), None);
        assert_eq!(c.waiting(), []);
        send(&c.app, id).unwrap();
        assert_eq!((c.waiting().len(), c.times(id)), (1, None));
    }
}

#[test]
fn only_the_pause_of_this_limit_opens() {
    use EndReason::{ApiError, RateLimited};
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum But {
        Nothing,
        OtherAccount,
        FromTheTerminal,
        PassedOver,
        ByTheClock,
        ByTheUser,
    }
    for (paused, end, but, opens) in [
        (Some(Pause::Failed), RateLimited, But::Nothing, true),
        (None, RateLimited, But::Nothing, true),
        (Some(Pause::Stopped), RateLimited, But::Nothing, false),
        (Some(Pause::Row), RateLimited, But::Nothing, false),
        (Some(Pause::Restart), RateLimited, But::Nothing, false),
        (Some(Pause::Failed), ApiError, But::Nothing, false),
        (None, ApiError, But::Nothing, false),
        (Some(Pause::Failed), RateLimited, But::OtherAccount, false),
        (
            Some(Pause::Failed),
            RateLimited,
            But::FromTheTerminal,
            false,
        ),
        (Some(Pause::Failed), RateLimited, But::PassedOver, false),
        (Some(Pause::Failed), RateLimited, But::ByTheClock, false),
        (Some(Pause::Failed), RateLimited, But::ByTheUser, false),
    ] {
        let what = format!("{paused:?}, {end:?}, {but:?}");
        let c = Chats::new();
        c.limits(NAMED, &[(1.0, Some(T + HOUR))]);
        let when = match but {
            But::ByTheClock => When::Once { at: T + HOUR },
            _ => when_limit_resets(NAMED),
        };
        let id = c.add("go on", when);
        let account = match but {
            But::OtherAccount => c.other_account(),
            _ => NAMED,
        };
        let reply = c.reply(account, c.head, end);
        if but == But::FromTheTerminal {
            let read_there = |reply: &mut clerse_protocol::Node| {
                reply.content.from_session_file = true;
                Ok::<(), ()>(())
            };
            c.app.store.patch_node(reply, read_there).unwrap();
        }
        if but == But::PassedOver {
            c.app.store.open_inbox(c.head, Some(reply)).unwrap();
        }
        if let Some(pause) = paused {
            let why = Some("it failed");
            c.app.store.pause_inbox(c.head, pause, why).unwrap();
        }
        c.run_sql(&format!(
            "INSERT INTO inboxes (window_head, in_row) VALUES ({}, 10)
             ON CONFLICT (window_head) DO UPDATE SET in_row = 10",
            c.head
        ));
        let before = c.inbox();
        let passed_before = c.app.store.inbox_opened_after(c.head).unwrap();
        match but {
            But::ByTheUser => drop(send(&c.app, id).unwrap()),
            _ => drop(look(&c.app, T + HOUR + AFTER_RESET)),
        }
        assert_eq!(c.waiting(), [("go on".into(), Some(id))], "{what}");
        let after = c.inbox();
        let left = match opens {
            true => (None, None, 10),
            false => (before.paused, before.error, 10),
        };
        assert_eq!((after.paused, after.error, after.in_row), left, "{what}");
        let passed = c.app.store.inbox_opened_after(c.head).unwrap();
        let expected = if opens { Some(reply) } else { passed_before };
        assert_eq!(passed, expected, "{what}");
    }
}

#[test]
fn a_changed_one_is_the_same_with_new_words_and_a_new_time() {
    let c = Chats::new();
    let id = c.add("look", When::Once { at: T + HOUR });
    c.app.store.miss_all_due(T + HOUR).unwrap();
    assert_eq!(c.times(id), Some((None, Some(T + HOUR))));
    let mut events = c.app.events.subscribe();
    let now = T + 2 * HOUR;
    let daily = When::Daily {
        time: TimeOfDay { hour: 9, minute: 0 },
    };
    for (when, zone, next_at) in [
        (When::Once { at: now + HOUR }, None, now + HOUR),
        (EVERY_HOUR, None, now + HOUR),
        (daily, Some("UTC"), 1_700_038_800_000),
        (When::Once { at: now + MINUTE }, None, now + MINUTE),
    ] {
        let changed = change_at(&c.app, id, " other ", when, Some("UTC"), now).unwrap();
        assert_eq!((changed.id, changed.node_id), (id, c.head));
        assert_eq!((&*changed.text, changed.when), (" other ", when));
        assert_eq!(changed.zone.as_deref(), zone);
        assert_eq!(c.times(id), Some((Some(next_at), None)), "{when:?}");
        assert_eq!(list(&c.app).unwrap(), [changed], "never both");
        assert_eq!(told(&mut events), [[id]]);
    }
    look(&c.app, now + MINUTE);
    assert_eq!(c.waiting(), [(" other ".into(), Some(id))]);
}

#[test]
fn a_change_that_is_refused_leaves_the_old_one() {
    let c = Chats::new();
    let id = c.add("look", When::Once { at: T + HOUR });
    let before = list(&c.app).unwrap();
    let mut events = c.app.events.subscribe();
    let later = When::Once { at: T + 2 * HOUR };
    for (text, when, zone, code) in [
        (" ", later, Some("UTC"), ErrorCode::BadRequest),
        (
            "new",
            When::Once { at: T },
            Some("UTC"),
            ErrorCode::BadRequest,
        ),
        ("new", When::Unknown, Some("UTC"), ErrorCode::BadRequest),
        (
            "new",
            When::Daily {
                time: TimeOfDay { hour: 9, minute: 0 },
            },
            None,
            ErrorCode::BadRequest,
        ),
        (
            "new",
            when_limit_resets(NAMED),
            Some("UTC"),
            ErrorCode::BadRequest,
        ),
        (
            "new",
            when_limit_resets(99),
            Some("UTC"),
            ErrorCode::NotFound,
        ),
    ] {
        let refused = change_at(&c.app, id, text, when, zone, T).unwrap_err();
        assert_eq!(refused.code, code, "{refused:?}");
    }
    c.run_sql(
        "CREATE TRIGGER breaks BEFORE UPDATE ON schedules
         BEGIN SELECT RAISE(ABORT, 'broken'); END;",
    );
    let broken = change_at(&c.app, id, "new", later, Some("UTC"), T).unwrap_err();
    assert!(broken.message.contains("broken"), "{broken:?}");
    c.run_sql("DROP TRIGGER breaks;");
    assert_eq!(list(&c.app).unwrap(), before);
    c.archive(ItemState::Archived);
    let refused = change_at(&c.app, id, "new", later, Some("UTC"), T).unwrap_err();
    assert!(refused.message.contains("archived"), "{refused:?}");
    c.archive(ItemState::Active);
    assert_eq!(list(&c.app).unwrap(), before);
    assert!(told(&mut events).iter().all(|ids| *ids == [id]));
}

#[test]
fn one_whose_last_message_still_waits_cannot_be_changed() {
    let c = Chats::new();
    c.limits(NAMED, &[(1., Some(T + 3 * HOUR))]);
    let id = c.add("old words", EVERY_HOUR);
    look(&c.app, T + HOUR);
    let (before, now) = (list(&c.app).unwrap(), T + HOUR + MINUTE);
    let once = When::Once { at: now + MINUTE };
    let change = |when| change_at(&c.app, id, "new words", when, Some("UTC"), now);
    for when in [once, when_limit_resets(NAMED), EVERY_HOUR] {
        let refused = change(when).unwrap_err();
        assert_eq!(refused.code, ErrorCode::BadRequest, "{when:?}");
        assert!(refused.message.contains("still waits"), "{refused:?}");
        assert_eq!(list(&c.app).unwrap(), before, "{when:?}");
    }
    assert_eq!(c.waiting(), [("old words".into(), Some(id))]);
    c.takes_what_waits();
    change(once).unwrap();
    look(&c.app, now + MINUTE);
    assert_eq!(c.waiting(), [("new words".into(), Some(id))]);
}

#[test]
fn one_that_went_out_cannot_be_changed_and_is_not_set_again() {
    let c = Chats::new();
    let id = c.add("look", When::Once { at: T + HOUR });
    look(&c.app, T + HOUR);
    let sent = [("look".into(), Some(id))];
    for when in [When::Once { at: T + 3 * HOUR }, When::Once { at: T }] {
        let gone = change_at(&c.app, id, "new", when, Some("UTC"), T + HOUR).unwrap_err();
        assert_eq!(gone.code, ErrorCode::NotFound, "{when:?}: {gone:?}");
        assert_eq!(
            (list(&c.app).unwrap(), c.waiting()),
            (vec![], sent.to_vec())
        );
    }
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
