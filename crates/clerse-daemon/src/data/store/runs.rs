use super::changes::{floor_on, note_on, raise_floor_on};
use super::{Change, DbResult, Store, Thing, now_ms};
use clerse_protocol::{CatchUp, Hex32, Place, ProjectId, RunId};
use rusqlite::{Connection, named_params, params};
use std::collections::HashMap;

const TAKEN_AT_ONCE: u64 = 100_000;

pub(crate) struct Numbers {
    at: Place,
    up_to: u64,
    has_ended: bool,
    floor: u64,
    running: HashMap<Thing, (ProjectId, u64)>,
}

impl Numbers {
    pub(crate) fn begin(store: &Store) -> DbResult<Self> {
        let begin = "INSERT INTO event_runs (run, first_n, up_to)
                     SELECT lower(hex(randomblob(16))), n, n + :more
                     FROM (SELECT coalesce(max(coalesce(last_n, up_to)), 0) + 1 AS n
                           FROM event_runs)
                     RETURNING run, first_n, up_to";
        let more = named_params! {":more": (TAKEN_AT_ONCE - 1) as i64};
        let crashed =
            "SELECT coalesce(max(up_to) FILTER (WHERE last_n IS NULL), 0) FROM event_runs";
        let mut db = store.db();
        let tx = db.transaction()?;
        let crashed: i64 = tx.query_row(crashed, [], |r| r.get(0))?;
        raise_floor_on(&tx, crashed as u64)?;
        let floor = floor_on(&tx)?;
        let numbers = tx.query_row(begin, more, |r| {
            let run = Hex32::try_from(r.get::<_, String>(0)?).expect("16 bytes in hex");
            Ok(Self {
                at: Place {
                    run: RunId(run),
                    n: r.get::<_, i64>(1)? as u64,
                },
                up_to: r.get::<_, i64>(2)? as u64,
                has_ended: false,
                floor,
                running: HashMap::new(),
            })
        })?;
        tx.commit()?;
        Ok(numbers)
    }

    pub(crate) fn at(&self) -> Place {
        self.at.clone()
    }

    pub(crate) fn next(&mut self, store: &Store) -> DbResult<Option<u64>> {
        if self.has_ended {
            return Ok(None);
        }
        if self.at.n == self.up_to {
            self.store_in(&store.db(), "up_to", self.up_to + TAKEN_AT_ONCE)?;
            self.up_to += TAKEN_AT_ONCE;
        }
        self.at.n += 1;
        Ok(Some(self.at.n))
    }

    pub(crate) fn end(&mut self, store: &Store) -> DbResult<()> {
        self.has_ended = true;
        let mut db = store.db();
        let tx = db.transaction()?;
        for (thing, (project, n)) in &self.running {
            note_on(&tx, (*thing, *project), *n, now_ms())?;
        }
        raise_floor_on(&tx, self.floor)?;
        self.store_in(&tx, "last_n", self.at.n)?;
        tx.commit()
    }

    pub(crate) fn give(&mut self, store: &Store, change: Change) -> Option<u64> {
        let (lost_up_to, given, done) = match self.next(store) {
            Ok(Some(n)) => (n - 1, Some(n), self.note(store, change, n)),
            Ok(None) => (self.at.n, None, self.changed_after_the_end(store, &change)),
            Err(e) => (self.at.n, None, Err(e)),
        };
        if let Err(e) = done {
            eprintln!("clerse-daemon: clients will read anew, a change is not noted: {e}");
            self.floor = self.floor.max(lost_up_to);
        }
        given
    }

    pub(crate) fn lose_places(&mut self) {
        self.floor = self.at.n;
    }

    fn note(&mut self, store: &Store, change: Change, n: u64) -> DbResult<()> {
        match change {
            Change::Nothing => {}
            Change::Running(thing, project) => {
                self.running.insert(thing, (project, n));
            }
            Change::Stored(things) => {
                let mut db = store.db();
                let tx = db.transaction()?;
                for thing in &things {
                    note_on(&tx, *thing, n, now_ms())?;
                }
                tx.commit()?;
                for (thing, _) in &things {
                    self.running.remove(thing);
                }
            }
        }
        Ok(())
    }

    fn changed_after_the_end(&self, store: &Store, change: &Change) -> DbResult<()> {
        if matches!(change, Change::Stored(_)) {
            let run = String::from(self.at.run.0.clone());
            let reopen = "UPDATE event_runs SET last_n = NULL WHERE run = ?1";
            store.db().execute(reopen, [run])?;
        }
        Ok(())
    }

    pub(crate) fn drop_long_gone(&mut self, store: &Store, before: i64) -> DbResult<()> {
        if let Some(n) = store.drop_long_gone(before)? {
            self.floor = self.floor.max(n);
        }
        Ok(())
    }

    pub(crate) fn is_good(&self, store: &Store, place: &Place) -> DbResult<CatchUp> {
        let last = match place.run == self.at.run {
            true => Some((0, self.at.n)),
            false => store.numbers_of_run(&place.run)?,
        };
        Ok(match last {
            Some((_, last)) if place.n > last => CatchUp::Other,
            None => CatchUp::Other,
            Some(_) if place.n <= self.floor => CatchUp::Old,
            Some(_) => CatchUp::Missed,
        })
    }

    pub(crate) fn changed_since(
        &self,
        store: &Store,
        project: ProjectId,
        after: u64,
        most: usize,
    ) -> DbResult<Vec<(Thing, u64)>> {
        let stored = store.changed_since(project, after, most)?;
        let running = (self.running.iter())
            .filter(|(_, (of, n))| *of == project && *n > after)
            .map(|(thing, (_, n))| (*thing, *n));
        let mut all: HashMap<Thing, u64> = stored.into_iter().collect();
        all.extend(running);
        Ok(all.into_iter().collect())
    }

    fn store_in(&self, db: &Connection, column: &str, n: u64) -> DbResult<()> {
        let set = format!("UPDATE event_runs SET {column} = ?2 WHERE run = ?1");
        let run = String::from(self.at.run.0.clone());
        db.execute(&set, params![run, n as i64])?;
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
