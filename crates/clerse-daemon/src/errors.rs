use crate::data::store;
use clerse_protocol::{ErrorCode, RpcError};
use std::any::Any;
use std::fmt::Display;

pub(crate) fn bad_request(msg: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, msg)
}

pub(crate) fn not_found(msg: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::NotFound, msg)
}

pub(crate) fn internal(e: impl Display + 'static) -> RpcError {
    let full = (&e as &dyn Any).downcast_ref().is_some_and(store::is_full);
    let why = match full {
        true => "the disk is full. Free some space, then try again.".into(),
        false => e.to_string(),
    };
    RpcError::new(ErrorCode::Internal, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_is_said_in_plain_words() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("canvas.db")).unwrap();
        store.fill_disk(true);
        let long = serde_json::json!("x".repeat(20_000));
        let e = store.set_setting("global", "note", &long).unwrap_err();
        assert_eq!(
            internal(e).message,
            "the disk is full. Free some space, then try again."
        );
    }
}
