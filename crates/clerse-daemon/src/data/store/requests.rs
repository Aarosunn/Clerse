use super::{DbResult, Store};
use clerse_protocol::{ErrorCode, Place};
use std::io;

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
