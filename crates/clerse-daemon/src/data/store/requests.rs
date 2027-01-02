use super::{DbResult, Store};
use clerse_protocol::{ErrorCode, Place};
use std::io;

#[cfg(test)]
use super::now_ms;
#[cfg(test)]
use rusqlite::params;

#[cfg(test)]
const KEPT_MS: i64 = 30 * 24 * 60 * 60 * 1000;
#[cfg(test)]
const KEPT_AT_MOST: i64 = 100_000;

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

impl Store {
    pub(crate) fn known_request(&self, _: &Asked, _: &Place) -> DbResult<Known> {
        Ok(Known::New)
    }

    pub(crate) fn note_begun(&self, _: &Noted) -> io::Result<()> {
        Ok(())
    }

    pub(crate) fn note_done(&self, _: &Noted, _: &[i64]) -> DbResult<()> {
        Ok(())
    }

    pub(crate) fn note_refused(&self, _: &Noted, _: ErrorCode) -> DbResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Numbers;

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
}
