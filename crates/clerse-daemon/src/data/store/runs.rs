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
