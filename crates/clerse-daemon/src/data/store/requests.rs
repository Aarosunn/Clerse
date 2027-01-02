use super::{DbResult, Store, enum_from_row, enum_str, now_ms, settings::set_setting_on, to_json};
use clerse_protocol::{ErrorCode, MachineId, Place};
use rusqlite::Error::FromSqlConversionFailure;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io;
use std::sync::Arc;

const KEPT_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const KEPT_AT_MOST: i64 = 100_000;
const TOO_OLD: &str = "SELECT max(n) FROM requests INDEXED BY requests_by_time WHERE at < ?1";
const FLOOR: &str = "requests_floor";
const SECRET: &str = "requests_secret";
const MACHINE: &str = "machine_id";

pub(crate) fn is_kept_by_clerse(key: &str) -> bool {
    [FLOOR, SECRET, MACHINE].contains(&key)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub id: u64,
    pub method: String,
    pub what: [u8; 32],
}

#[derive(Debug)]
pub(crate) struct Noted {
    pub asked: Asked,
    pub n: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Known {
    New,
    Begun,
    Done(Vec<i64>),
    Refused(ErrorCode),
    Dropped,
    AnotherRequest,
    TooLongAgo,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum State {
    Begun,
    Done,
    Refused,
    Dropped,
}

tokio::task_local! {
    static AT_WORK: Arc<Noted>;
}

pub(crate) fn while_at<T>(noted: &Arc<Noted>, work: impl FnOnce() -> T) -> T {
    AT_WORK.sync_scope(noted.clone(), work)
}

pub(crate) fn still_at<F: Future>(work: F) -> impl Future<Output = F::Output> {
    let noted = AT_WORK.try_with(Arc::clone).ok();
    async move {
        match noted {
            Some(noted) => AT_WORK.scope(noted, work).await,
            None => work.await,
        }
    }
}

pub(super) fn done_on(db: &Connection, methods: &[&str], made: &[i64]) -> DbResult<()> {
    let noted = AT_WORK.try_with(Arc::clone).ok();
    match noted.filter(|n| methods.contains(&n.asked.method.as_str())) {
        Some(noted) => note_on(db, &noted, State::Done, None, made),
        None => Ok(()),
    }
}

fn note_on(
    db: &Connection,
    noted: &Noted,
    state: State,
    code: Option<ErrorCode>,
    made: &[i64],
) -> DbResult<()> {
    let Noted { asked, n } = noted;
    let now = now_ms();
    let written = db.execute(
        "INSERT INTO requests (id, method, what, state, code, made, n, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (id) DO UPDATE
         SET state = excluded.state, code = excluded.code, made = excluded.made
         WHERE state = 'begun'",
        params![
            asked.id as i64,
            asked.method,
            asked.what,
            enum_str(&state),
            code.as_ref().map(enum_str),
            (!made.is_empty()).then(|| to_json(&made)),
            *n as i64,
            now
        ],
    )?;
    match written {
        0 => Ok(()),
        _ => forget_old_on(db, now),
    }
}

fn forget_old_on(db: &Connection, now: i64) -> DbResult<()> {
    let too_old: Option<i64> = db.query_row(TOO_OLD, [now - KEPT_MS], |r| r.get(0))?;
    let too_many = "SELECT n FROM requests ORDER BY n DESC LIMIT 1 OFFSET ?1";
    let too_many = db.query_row(too_many, [KEPT_AT_MOST], |r| r.get(0));
    let Some(up_to) = too_old.max(too_many.optional()?) else {
        return Ok(());
    };
    db.execute("DELETE FROM requests WHERE n <= ?1", [up_to])?;
    let floor = floor_on(db)?.max(up_to);
    set_setting_on(db, "global", FLOOR, &json!(floor))
}

fn floor_on(db: &Connection) -> DbResult<i64> {
    let floor = "SELECT value_json FROM settings WHERE scope = 'global' AND key = ?1";
    let floor: Option<String> = db.query_row(floor, [FLOOR], |r| r.get(0)).optional()?;
    Ok(floor.and_then(|n| n.parse().ok()).unwrap_or(0))
}

impl Store {
    pub(super) fn in_one<T>(&self, change: impl FnOnce(&Connection) -> DbResult<T>) -> DbResult<T> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let changed = change(&tx)?;
        tx.commit()?;
        Ok(changed)
    }

    pub(crate) fn requests_secret(&self) -> DbResult<String> {
        self.made_once(SECRET, 32)
    }

    pub(crate) fn machine_id(&self) -> DbResult<MachineId> {
        let id = self.made_once(MACHINE, 16)?;
        serde_json::from_str(&id).map_err(|e| FromSqlConversionFailure(0, Type::Text, e.into()))
    }

    fn made_once(&self, key: &str, bytes: u32) -> DbResult<String> {
        let there = "SELECT value_json FROM settings WHERE scope = 'global' AND key = ?1";
        let new = "INSERT INTO settings (scope, key, value_json)
                   VALUES ('global', ?1, json_quote(lower(hex(randomblob(?2)))))
                   RETURNING value_json";
        let db = self.db();
        match db.query_row(there, [key], |r| r.get(0)).optional()? {
            Some(there) => Ok(there),
            None => db.query_row(new, params![key, bytes], |r| r.get(0)),
        }
    }

    pub(crate) fn known_request(&self, asked: &Asked, since: &Place) -> DbResult<Known> {
        let db = self.db();
        let row = db
            .query_row(
                "SELECT method, what, state, code, made FROM requests WHERE id = ?1",
                [asked.id as i64],
                |r| {
                    let is_it = asked.method == r.get::<_, String>(0)?
                        && asked.what == r.get::<_, [u8; 32]>(1)?;
                    if !is_it {
                        return Ok(Known::AnotherRequest);
                    }
                    Ok(match enum_from_row(r, 2)? {
                        State::Begun => Known::Begun,
                        State::Dropped => Known::Dropped,
                        State::Refused => Known::Refused(enum_from_row(r, 3)?),
                        State::Done => {
                            let made: Option<String> = r.get(4)?;
                            let made = made.and_then(|ids| serde_json::from_str(&ids).ok());
                            Known::Done(made.unwrap_or_default())
                        }
                    })
                },
            )
            .optional()?;
        if let Some(known) = row {
            return Ok(known);
        }
        let run = String::from(since.run.0.clone());
        let is_known = "SELECT EXISTS (SELECT 1 FROM event_runs WHERE run = ?1)";
        let is_known: bool = db.query_row(is_known, [run], |r| r.get(0))?;
        let floor = floor_on(&db)?;
        let is_kept = i64::try_from(since.n).is_ok_and(|n| n > floor);
        Ok(match is_known && is_kept {
            true => Known::New,
            false => Known::TooLongAgo,
        })
    }

    pub(crate) fn note_begun(&self, noted: &Noted) -> io::Result<()> {
        self.note(noted, State::Begun, None, &[])
            .map_err(io::Error::other)?;
        let synced = std::fs::File::open(self.log_file()).and_then(|log| log.sync_data());
        if synced.is_err() {
            self.note_not_begun(noted).map_err(io::Error::other)?;
        }
        synced
    }

    pub(crate) fn note_not_begun(&self, noted: &Noted) -> DbResult<()> {
        let begun = "DELETE FROM requests WHERE id = ?1 AND state = 'begun'";
        self.db().execute(begun, [noted.asked.id as i64])?;
        Ok(())
    }

    pub(crate) fn note_done(&self, noted: &Noted, made: &[i64]) -> DbResult<()> {
        self.note(noted, State::Done, None, made)
    }

    pub(crate) fn note_refused(&self, noted: &Noted, code: ErrorCode) -> DbResult<()> {
        self.note(noted, State::Refused, Some(code), &[])
    }

    pub(crate) fn note_dropped(&self, noted: &Noted) -> DbResult<()> {
        self.note(noted, State::Dropped, None, &[])
    }

    fn note(
        &self,
        noted: &Noted,
        state: State,
        code: Option<ErrorCode>,
        made: &[i64],
    ) -> DbResult<()> {
        self.in_one(|db| note_on(db, noted, state, code, made))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Numbers;
    use rusqlite::StatementStatus::VmStep;

    fn asked(id: u64) -> Asked {
        let (method, what) = ("collection.add".into(), [7; 32]);
        Asked { id, method, what }
    }

    fn note(store: &Store, numbers: &mut Numbers, id: u64) -> (Place, u64) {
        let since = numbers.at();
        let n = numbers.next(store).unwrap().unwrap();
        let asked = asked(id);
        store.note_done(&Noted { asked, n }, &[]).unwrap();
        (since, n)
    }

    fn opened(dir: &tempfile::TempDir) -> (Store, Numbers) {
        let store = Store::open(&dir.path().join("requests.db")).unwrap();
        let numbers = Numbers::begin(&store).unwrap();
        (store, numbers)
    }

    #[test]
    fn after_thirty_days_it_is_gone_and_unsure_and_never_new() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut numbers) = opened(&dir);
        let (old, _) = note(&store, &mut numbers, 1);
        let (young, _) = note(&store, &mut numbers, 2);
        let age = "UPDATE requests SET at = ?2 WHERE id = ?1";
        let now = now_ms();
        for (id, age_ms) in [(1, KEPT_MS + 1000), (2, KEPT_MS - 60_000)] {
            store.db().execute(age, [id, now - age_ms]).unwrap();
        }
        note(&store, &mut numbers, 3);
        let known = |id, since| store.known_request(&asked(id), since).unwrap();
        assert_eq!(known(1, &old), Known::TooLongAgo);
        assert_eq!(known(2, &young), Known::Done(vec![]));
        assert_eq!(known(4, &numbers.at()), Known::New);
    }

    #[test]
    fn no_more_than_a_hundred_thousand_are_kept_and_the_oldest_is_unsure() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut numbers) = opened(&dir);
        let (first, n) = note(&store, &mut numbers, 1);
        let (second, _) = note(&store, &mut numbers, 2);
        let fill = "WITH RECURSIVE i(i) AS (SELECT 3 UNION ALL SELECT i + 1 FROM i WHERE i < ?1)
                    INSERT INTO requests (id, method, what, state, n, at)
                    SELECT i, 'collection.add', zeroblob(32), 'done', ?2 + i, ?3 FROM i";
        let many = params![KEPT_AT_MOST, n as i64, now_ms()];
        store.db().execute(fill, many).unwrap();
        let count = || {
            let all = "SELECT count(*) FROM requests";
            store
                .db()
                .query_row(all, [], |r| r.get::<_, i64>(0))
                .unwrap()
        };
        assert_eq!(count(), KEPT_AT_MOST);
        let last = Noted {
            asked: asked(u64::MAX),
            n: n + 2 * KEPT_AT_MOST as u64,
        };
        store.note_done(&last, &[]).unwrap();
        assert_eq!(count(), KEPT_AT_MOST);
        let known = |id, since| store.known_request(&asked(id), since).unwrap();
        assert_eq!(known(1, &first), Known::TooLongAgo);
        assert_eq!(known(2, &second), Known::Done(vec![]));
        assert_eq!(known(u64::MAX, &first), Known::Done(vec![]));
    }

    #[test]
    fn what_is_done_is_not_made_refused_later() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut numbers) = opened(&dir);
        let since = numbers.at();
        let n = numbers.next(&store).unwrap().unwrap();
        let noted = Noted { asked: asked(1), n };
        store.note_begun(&noted).unwrap();
        let known = || store.known_request(&noted.asked, &since).unwrap();
        assert_eq!(known(), Known::Begun);
        store.note_done(&noted, &[4]).unwrap();
        store.note_refused(&noted, ErrorCode::Busy).unwrap();
        assert_eq!(known(), Known::Done(vec![4]));
    }

    #[test]
    fn looking_for_old_requests_costs_the_same_however_many_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = opened(&dir);
        let db = store.db();
        let steps_with = |kept: i64| {
            let fill = "WITH RECURSIVE i(i) AS
                          (SELECT (SELECT count(*) + 1 FROM requests)
                           UNION ALL SELECT i + 1 FROM i WHERE i < ?1)
                        INSERT INTO requests (id, method, what, state, n, at)
                        SELECT i, 'collection.add', zeroblob(32), 'done', i, ?2 FROM i";
            db.execute(fill, [kept, now_ms()]).unwrap();
            let all = "SELECT count(*) FROM requests";
            let all: i64 = db.query_row(all, [], |r| r.get(0)).unwrap();
            assert_eq!(all, kept);
            let mut look = db.prepare(TOO_OLD).unwrap();
            let found: Option<i64> = look.query_row([now_ms() - KEPT_MS], |r| r.get(0)).unwrap();
            assert_eq!(found, None);
            look.get_status(VmStep)
        };
        let (few, many) = (steps_with(1_000), steps_with(50_000));
        assert!(
            few.max(many) < 100 && few.abs_diff(many) <= 5,
            "the look must search requests_by_time, not read every row: \
             {few} steps with 1,000 rows, {many} with 50,000"
        );
    }

    #[test]
    fn a_note_that_changes_nothing_forgets_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut numbers) = opened(&dir);
        let since = numbers.at();
        let n = numbers.next(&store).unwrap().unwrap();
        let noted = Noted { asked: asked(1), n };
        store.note_done(&noted, &[4]).unwrap();
        let age = "UPDATE requests SET at = ?1";
        store
            .db()
            .execute(age, [now_ms() - KEPT_MS - 1000])
            .unwrap();
        let known = || store.known_request(&noted.asked, &since).unwrap();
        store.note_done(&noted, &[4]).unwrap();
        assert_eq!(known(), Known::Done(vec![4]));
        note(&store, &mut numbers, 2);
        assert_eq!(known(), Known::TooLongAgo);
    }
}
