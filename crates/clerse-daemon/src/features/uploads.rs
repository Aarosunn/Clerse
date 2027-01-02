//! Files on their way from a window on another machine (REMOTE.md §7).

use crate::App;
use clerse_protocol::{ClientId, RpcError, UploadId};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Owner {
    Client(ClientId),
    Connection(u64),
}

#[derive(Default)]
pub(crate) struct Uploads;

impl Uploads {
    pub(crate) fn emptied(_dir: PathBuf) -> Self {
        Self
    }

    pub(crate) fn begin(&self, _by: Owner, _id: UploadId, _bytes: u64) -> Result<u64, RpcError> {
        Ok(0)
    }

    pub(crate) fn add(
        &self,
        _by: Owner,
        _id: UploadId,
        _from: u64,
        _data: &str,
    ) -> Result<u64, RpcError> {
        Ok(0)
    }
}

pub(crate) async fn remove_old(_app: Arc<App>) {}

#[cfg(test)]
mod tests;
