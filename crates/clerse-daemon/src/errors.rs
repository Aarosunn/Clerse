//! The answers a request can fail with.

use clerse_protocol::{ErrorCode, RpcError};

pub(crate) fn bad_request(msg: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, msg)
}

pub(crate) fn not_found(msg: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::NotFound, msg)
}

pub fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, e.to_string())
}
