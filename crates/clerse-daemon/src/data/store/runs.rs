use super::{DbResult, Store};
use clerse_protocol::{Hex32, Place, RunId};
use rusqlite::{named_params, params};

const TAKEN_AT_ONCE: u64 = 100_000;

pub(crate) struct Numbers {
    at: Place,
    up_to: u64,
    has_ended: bool,
}

impl Numbers {
    pub(crate) fn begin(store: &Store) -> DbResult<Self> {
        let begin = "INSERT INTO event_runs (run, first_n, up_to)
                     SELECT lower(hex(randomblob(16))), n, n + :more
                     FROM (SELECT coalesce(max(coalesce(last_n, up_to)), 0) + 1 AS n
                           FROM event_runs)
                     RETURNING run, first_n, up_to";
        let more = named_params! {":more": (TAKEN_AT_ONCE - 1) as i64};
        store.db().query_row(begin, more, |r| {
            let run = Hex32::try_from(r.get::<_, String>(0)?).expect("16 bytes in hex");
            Ok(Self {
                at: Place {
                    run: RunId(run),
                    n: r.get::<_, i64>(1)? as u64,
                },
                up_to: r.get::<_, i64>(2)? as u64,
                has_ended: false,
            })
        })
    }

    pub(crate) fn at(&self) -> Place {
        self.at.clone()
    }

    pub(crate) fn next(&mut self, store: &Store) -> DbResult<Option<u64>> {
        if self.has_ended {
            return Ok(None);
        }
        if self.at.n == self.up_to {
            self.store_in(store, "up_to", self.up_to + TAKEN_AT_ONCE)?;
            self.up_to += TAKEN_AT_ONCE;
        }
        self.at.n += 1;
        Ok(Some(self.at.n))
    }

    pub(crate) fn end(&mut self, store: &Store) -> DbResult<()> {
        self.has_ended = true;
        self.store_in(store, "last_n", self.at.n)
    }

    fn store_in(&self, store: &Store, column: &str, n: u64) -> DbResult<()> {
        let set = format!("UPDATE event_runs SET {column} = ?2 WHERE run = ?1");
        let run = String::from(self.at.run.0.clone());
        store.db().execute(&set, params![run, n as i64])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(dir: &tempfile::TempDir) -> Store {
        Store::open(&dir.path().join("runs.db")).unwrap()
    }

    fn give(numbers: &mut Numbers, store: &Store, count: u64) {
        for _ in 0..count {
            let before = numbers.at().n;
            assert_eq!(numbers.next(store).unwrap(), Some(before + 1));
            assert_eq!(numbers.at().n, before + 1);
        }
    }

    #[test]
    fn a_new_run_goes_on_above_all_numbers_after_an_end_and_after_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let mut last: Option<Place> = None;
        for (count, ends) in [
            (3, true),
            (0, true),
            (3, false),
            (0, false),
            (2 * TAKEN_AT_ONCE, false),
            (TAKEN_AT_ONCE, true),
            (1, true),
        ] {
            let store = open(&dir);
            let mut numbers = Numbers::begin(&store).unwrap();
            let first = numbers.at();
            if let Some(last) = &last {
                assert_ne!(first.run, last.run);
                assert!(first.n > last.n, "{first:?} after {last:?}");
            }
            give(&mut numbers, &store, count);
            last = Some(numbers.at());
            if ends {
                numbers.end(&store).unwrap();
                assert_eq!(numbers.next(&store).unwrap(), None, "it has ended");
            }
        }
    }

    #[test]
    fn an_orderly_end_leaves_no_gap_and_keeps_every_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut ended: Vec<(String, u64, u64)> = vec![];
        for count in [2, 5] {
            let store = open(&dir);
            let mut numbers = Numbers::begin(&store).unwrap();
            let first = numbers.at().n;
            if let Some((.., last)) = ended.last() {
                assert_eq!(first, last + 1);
            }
            give(&mut numbers, &store, count);
            let Place { run, n } = numbers.at();
            numbers.end(&store).unwrap();
            ended.push((String::from(run.0), first, n));
        }
        let store = open(&dir);
        let db = store.db();
        let mut kept = db
            .prepare("SELECT run, first_n, last_n FROM event_runs ORDER BY first_n")
            .unwrap();
        let kept = kept.query_map([], |r| {
            let n = |i| r.get::<_, i64>(i).map(|n| n as u64);
            Ok((r.get(0)?, n(1)?, n(2)?))
        });
        assert_eq!(kept.unwrap().map(Result::unwrap).collect::<Vec<_>>(), ended);
    }

    #[test]
    fn a_number_is_given_only_once_the_disk_knows_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let mut numbers = Numbers::begin(&store).unwrap();
        let refuse = "CREATE TRIGGER refused BEFORE UPDATE ON event_runs
                      BEGIN SELECT RAISE(ABORT, 'no room'); END";
        store.db().execute_batch(refuse).unwrap();
        let of_this_block = TAKEN_AT_ONCE - 1;
        give(&mut numbers, &store, of_this_block);
        let last = numbers.at();
        for _ in 0..2 {
            assert!(numbers.next(&store).is_err(), "none is left on the disk");
            assert_eq!(numbers.at(), last);
        }
        store.db().execute_batch("DROP TRIGGER refused").unwrap();
        give(&mut numbers, &store, 1);
    }

    fn floor(store: &Store) -> u64 {
        let floor = store.get_setting("global", "events_floor").unwrap();
        floor.and_then(|n| n.as_u64()).unwrap_or(0)
    }

    #[test]
    fn places_from_before_a_crash_are_too_old_and_those_before_an_orderly_end_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let mut wanted = 0;
        for ends in [true, true, false, true, false, false] {
            let store = open(&dir);
            let mut numbers = Numbers::begin(&store).unwrap();
            assert_eq!(floor(&store), wanted);
            give(&mut numbers, &store, 3);
            match ends {
                true => numbers.end(&store).unwrap(),
                false => wanted = numbers.up_to,
            }
        }
    }

    #[test]
    fn after_a_migration_every_place_from_before_is_too_old() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let mut numbers = Numbers::begin(&store).unwrap();
        give(&mut numbers, &store, 3);
        let last = numbers.at().n;
        numbers.end(&store).unwrap();
        drop(store);
        let newer = [super::super::MIGRATIONS, &["SELECT 1;"]].concat();
        for _ in 0..2 {
            let store = Store::open_with(&dir.path().join("runs.db"), &newer).unwrap();
            assert_eq!(floor(&store), last, "also if it ends before its run begins");
        }
    }
}
