//! Files on their way from a window on another machine (REMOTE.md §7).

use crate::App;
use crate::errors::{bad_request, internal};
use crate::in_time;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clerse_protocol::{ClientId, ErrorCode, RpcError, UploadId};
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::{Instant, sleep_until};

pub(crate) const MAX_PIECE: u32 = 262_144;
const MAX_EACH: u64 = 20 * 1024 * 1024;
const MAX_IN_ALL: u64 = 64 * 1024 * 1024;
const MAX_AT_ONCE: usize = 32;
const KEPT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Owner {
    Client(ClientId),
    Connection(u64),
}

impl Default for Owner {
    fn default() -> Self {
        Self::Connection(0)
    }
}

#[derive(Default)]
pub(crate) struct Uploads {
    dir: PathBuf,
    all: Mutex<HashMap<(Owner, UploadId), Upload>>,
    connections: Mutex<HashSet<u64>>,
    made: AtomicU64,
    begun: Notify,
}

struct Upload {
    path: PathBuf,
    file: File,
    bytes: u64,
    have: u64,
    last: Instant,
}

impl Drop for Upload {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.path)
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("clerse-daemon: an upload could not be removed: {e}");
        }
    }
}

fn no_upload() -> RpcError {
    RpcError::new(ErrorCode::NoUpload, "The file did not arrive whole.")
}

fn failed(e: &io::Error) -> RpcError {
    internal(match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            "the disk is full. Free some space, then try again.".into()
        }
        _ => format!("the upload could not be stored: {e}"),
    })
}

impl Uploads {
    pub(crate) fn emptied(dir: PathBuf) -> Self {
        match std::fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                eprintln!("clerse-daemon: old uploads could not be removed: {e}");
            }
            _ => {}
        }
        Self {
            dir,
            ..Self::default()
        }
    }

    pub(crate) fn owner(&self, client: Option<ClientId>) -> Owner {
        client.map_or_else(
            || {
                let nth = self.made.fetch_add(1, Ordering::Relaxed) + 1;
                in_time::lock(&self.connections).insert(nth);
                Owner::Connection(nth)
            },
            Owner::Client,
        )
    }

    pub(crate) fn begin(&self, by: Owner, id: UploadId, bytes: u64) -> Result<u64, RpcError> {
        let mut all = self.standing();
        if let Owner::Connection(nth) = &by
            && !in_time::lock(&self.connections).contains(nth)
        {
            return Err(bad_request("the connection of that upload has ended"));
        }
        let id = (by, id);
        if let Some(there) = all.get(&id) {
            return match there.bytes == bytes {
                true => Ok(there.have),
                false => Err(bad_request("that upload was begun with another size")),
            };
        }
        let in_all: u64 = all.values().map(|upload| upload.bytes).sum();
        if bytes > MAX_EACH || all.len() >= MAX_AT_ONCE || in_all + bytes > MAX_IN_ALL {
            return Err(RpcError::new(
                ErrorCode::Busy,
                format!(
                    "too much is being uploaded: at most {MAX_EACH} bytes each, {MAX_AT_ONCE} at \
                     once and {MAX_IN_ALL} bytes together"
                ),
            ));
        }
        crate::create_private_dir(&self.dir, 0o700).map_err(|e| failed(&e))?;
        let nth = self.made.fetch_add(1, Ordering::Relaxed);
        let path = self.dir.join(nth.to_string());
        let file = (OpenOptions::new().read(true).write(true).create_new(true))
            .mode(0o600)
            .open(&path)
            .map_err(|e| failed(&e))?;
        let upload = Upload {
            path,
            file,
            bytes,
            have: 0,
            last: Instant::now(),
        };
        all.insert(id, upload);
        self.begun.notify_one();
        Ok(0)
    }

    pub(crate) fn add(
        &self,
        by: Owner,
        id: UploadId,
        from: u64,
        data: &str,
    ) -> Result<u64, RpcError> {
        let data = STANDARD.decode(data);
        let data = data.map_err(|_| bad_request("data: it is not base64"))?;
        if data.len() > MAX_PIECE as usize {
            let most = MAX_PIECE;
            return Err(bad_request(format!("data: at most {most} bytes a piece")));
        }
        let mut all = self.standing();
        let upload = all.get_mut(&(by, id)).ok_or_else(no_upload)?;
        if from != upload.have {
            return Ok(upload.have);
        }
        let have = from + data.len() as u64;
        if have > upload.bytes {
            let bytes = upload.bytes;
            return Err(bad_request(format!(
                "data: the upload was begun with {bytes} bytes"
            )));
        }
        (upload.file.write_all_at(&data, from)).map_err(|e| failed(&e))?;
        (upload.have, upload.last) = (have, Instant::now());
        Ok(have)
    }

    pub(crate) fn remove(&self, by: &Owner, ids: impl IntoIterator<Item = UploadId>) {
        for id in ids {
            self.standing().remove(&(by.clone(), id));
        }
    }

    pub(crate) fn whole(
        &self,
        by: &Owner,
        ids: &[UploadId],
        most: u64,
    ) -> Result<Vec<Vec<u8>>, RpcError> {
        let all = self.standing();
        let find = |id: &UploadId| {
            let upload = all.get(&(by.clone(), id.clone()));
            upload.filter(|upload| upload.have == upload.bytes)
        };
        let found: Vec<_> = ids
            .iter()
            .map(find)
            .collect::<Option<_>>()
            .ok_or_else(no_upload)?;
        if found.iter().map(|upload| upload.bytes).sum::<u64>() > most {
            return Err(bad_request(format!("uploads over {most} bytes in all")));
        }
        let read = |upload: &Upload| {
            let mut bytes = vec![0; upload.bytes as usize];
            upload.file.read_exact_at(&mut bytes, 0)?;
            Ok(bytes)
        };
        let read: io::Result<_> = found.into_iter().map(read).collect();
        read.map_err(|e| failed(&e))
    }

    fn standing(&self) -> std::sync::MutexGuard<'_, HashMap<(Owner, UploadId), Upload>> {
        let mut all = in_time::lock(&self.all);
        all.retain(|_, upload| upload.last.elapsed() < KEPT);
        all
    }

    fn next_end(&self) -> Option<Instant> {
        self.standing()
            .values()
            .map(|upload| upload.last + KEPT)
            .min()
    }

    fn connection_ended(&self, owner: &Owner) {
        if let Owner::Connection(nth) = owner {
            in_time::lock(&self.connections).remove(nth);
            in_time::lock(&self.all).retain(|(by, _), _| by != owner);
        }
    }
}

pub(crate) struct Connected {
    pub(crate) app: Arc<App>,
    pub(crate) owner: Owner,
}

impl Drop for Connected {
    fn drop(&mut self) {
        self.app.uploads.connection_ended(&self.owner);
    }
}

pub(crate) async fn remove_old(app: Arc<App>) {
    loop {
        let begun = app.uploads.begun.notified();
        match app.uploads.next_end() {
            Some(end) => tokio::select! {
                () = sleep_until(end) => {}
                () = begun => {}
            },
            None => begun.await,
        }
    }
}

#[cfg(test)]
mod tests;
