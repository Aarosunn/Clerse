//! The answers a request can fail with.

use clerse_protocol::{ErrorCode, RpcError};

pub(crate) fn bad_request(msg: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, msg)
}

pub(crate) fn not_found(msg: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::NotFound, msg)
}

pub fn internal(e: impl std::fmt::Display) -> RpcError {
    let mut why = e.to_string();
    // SQLite's words for SQLITE_FULL say neither which of the two it is nor what to do.
    if why == "database or disk is full" {
        why = "the disk is full. Free some space, then try again.".into();
    }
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
