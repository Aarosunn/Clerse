//! What a window on another machine asks for because it cannot look at this disk (REMOTE.md §6, §7).

use crate::App;
use crate::errors::{bad_request, internal};
use crate::features::uploads::{MAX_PIECE, Owner};
use crate::features::{files, pictures};
use crate::in_time::{Late, in_place};
use clerse_protocol::{Call, ErrorCode, FileSaved, ProjectId, RpcError, Uploaded};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const AT_ONCE: usize = 32;

pub(crate) struct Far {
    pub(crate) looking: Late,
    pub(crate) saving: Late,
    pub(crate) copies: Mutex<HashMap<ProjectId, (Instant, Vec<PathBuf>)>>,
    places: Arc<Semaphore>,
}

impl Default for Far {
    fn default() -> Self {
        Self {
            looking: Late::default(),
            saving: Late::default(),
            copies: Mutex::default(),
            places: Arc::new(Semaphore::new(AT_ONCE)),
        }
    }
}

impl Far {
    pub(crate) fn place(&self) -> Result<OwnedSemaphorePermit, RpcError> {
        self.places.clone().try_acquire_owned().map_err(|_| {
            let why = format!("{AT_ONCE} files are being read or written: wait for an answer");
            RpcError::new(ErrorCode::Busy, why)
        })
    }
}

fn check_most(most: u32) -> Result<(), RpcError> {
    match (1..=MAX_PIECE).contains(&most) {
        true => Ok(()),
        false => Err(bad_request(format!("most must be 1 to {MAX_PIECE}"))),
    }
}

pub(crate) async fn carry_out(app: Arc<App>, by: Owner, call: Call) -> Result<Value, RpcError> {
    let have = |have| json!(Uploaded { have });
    match call {
        Call::DirList { path, hidden } => {
            let dir = files::dirs::list(&app, path, hidden).await?;
            serde_json::to_value(dir).map_err(internal)
        }
        Call::FileRead {
            project_id,
            path,
            from,
            most,
            mark,
            unless,
        } => {
            check_most(most)?;
            let part = files::Part {
                from,
                most,
                mark,
                unless,
            };
            let read = files::read(&app, project_id, &path, part).await?;
            serde_json::to_value(read).map_err(internal)
        }
        Call::FileSave {
            project_id,
            path,
            upload,
            mark,
        } => {
            let mark = files::save(&app, project_id, &path, (by, upload), mark).await?;
            Ok(json!(FileSaved { mark }))
        }
        Call::UploadBegin { upload, bytes } => {
            in_place(|| app.uploads.begin(by, upload, bytes)).map(have)
        }
        Call::UploadPiece { upload, from, data } => {
            in_place(|| app.uploads.add(by, upload, from, &data)).map(have)
        }
        Call::UploadDrop { upload } => {
            in_place(|| app.uploads.remove(&by, [upload]));
            Ok(Value::Null)
        }
        Call::PictureRead {
            view_id,
            attachment_id,
            from,
            most,
        } => {
            check_most(most)?;
            let read = in_place(|| pictures::read(&app, view_id, attachment_id, from, most))?;
            Ok(json!(read))
        }
        _ => Err(internal("this call is carried out elsewhere")),
    }
}
