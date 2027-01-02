use super::{DbResult, Store};
use clerse_protocol::{Hex32, Place, RunId};

pub(crate) struct Numbers {
    at: Place,
}

impl Numbers {
    pub(crate) fn begin(_store: &Store) -> DbResult<Self> {
        let run = Hex32::try_from("0".repeat(32)).expect("32 hex digits");
        let at = Place {
            run: RunId(run),
            n: 0,
        };
        Ok(Self { at })
    }

    pub(crate) fn at(&self) -> Place {
        self.at.clone()
    }

    pub(crate) fn next(&mut self, _store: &Store) -> DbResult<Option<u64>> {
        Ok(Some(self.at.n))
    }

    pub(crate) fn end(&mut self, _store: &Store) -> DbResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: u64 = 100_000;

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
            (2 * BLOCK, false),
            (BLOCK, true),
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
        let of_this_block = BLOCK - 1;
        give(&mut numbers, &store, of_this_block);
        let last = numbers.at();
        for _ in 0..2 {
            assert!(numbers.next(&store).is_err(), "none is left on the disk");
            assert_eq!(numbers.at(), last);
        }
        store.db().execute_batch("DROP TRIGGER refused").unwrap();
        give(&mut numbers, &store, 1);
    }
}
