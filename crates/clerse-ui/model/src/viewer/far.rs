//! What `on_disk` does, for a file of the daemon's machine (`REMOTE.md` §7).

use std::path::Path;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clerse_protocol::{
    AttachmentId, Call, Dir, ErrorCode, FileRead, FileSaved, Hex32, MAX_IMAGE_BYTES, MachineId,
    Piece, ProjectId, RpcError, UploadId, View, ViewId, ViewItem, new_key,
};
use serde::Deserialize;

use super::lines;
use super::on_disk::{
    MAX_BYTES, NEVER_AT_REST, Page, Read, Saved, Stamp, TOO_LARGE, TRIES, WOULD_BE_TOO_LARGE,
};
use crate::chat::attach;
use crate::markdown::{Parsed, parse_file};
use crate::state::far_files::{FarLine, LARGEST, NoAnswer, What};
use crate::state::files::{NotSaved, Written};
use crate::state::{FarFile, Fetched};

const LOST: &str = "the connection was lost";

pub fn plain(why: NoAnswer) -> String {
    match why {
        NoAnswer::Lost => LOST.into(),
        NoAnswer::Refused(e) => e.message.chars().filter(|c| !c.is_control()).collect(),
    }
}

fn refused(why: &str) -> NoAnswer {
    NoAnswer::Refused(RpcError::new(ErrorCode::Unknown, why))
}

enum Found {
    Same,
    TooLarge,
    Whole { mark: String, bytes: Vec<u8> },
}

enum No {
    Changed,
    Answer(NoAnswer),
}

fn is(e: &NoAnswer, code: ErrorCode) -> bool {
    matches!(e, NoAnswer::Refused(e) if e.code == code)
}

async fn read(
    line: &FarLine,
    file: &FarFile,
    unless: Option<&str>,
    most: u64,
) -> Result<Found, NoAnswer> {
    for _ in 0..TRIES {
        match read_once(line, file, unless, most).await {
            Ok(found) => return Ok(found),
            Err(No::Changed) => {}
            Err(No::Answer(why)) => return Err(why),
        }
    }
    Err(refused(NEVER_AT_REST))
}

async fn read_once(
    line: &FarLine,
    file: &FarFile,
    unless: Option<&str>,
    most: u64,
) -> Result<Found, No> {
    let mut whole = vec![];
    let mut mark = None;
    loop {
        let piece = What::Read(Call::FileRead {
            project_id: file.project,
            path: file.path.clone(),
            from: whole.len() as u64,
            most: 0,
            mark: mark.clone(),
            unless: unless.filter(|_| mark.is_none()).map(Into::into),
        });
        let piece = match line.ask(&file.machine, piece).await {
            Ok(FileRead::Same { .. }) => return Ok(Found::Same),
            Ok(FileRead::Piece(piece)) => piece,
            Err(e) if is(&e, ErrorCode::Conflict) => return Err(No::Changed),
            Err(e) => return Err(No::Answer(e)),
        };
        let bytes = piece.piece.bytes;
        if bytes > most {
            return Ok(Found::TooLarge);
        }
        let data = STANDARD.decode(&piece.piece.data).unwrap_or_default();
        let fits = piece.piece.from == whole.len() as u64
            && mark.as_ref().is_none_or(|mark| *mark == piece.mark);
        whole.extend(data);
        let have = whole.len() as u64;
        if !fits || have > bytes || have == piece.piece.from && have < bytes {
            return Err(No::Changed);
        }
        if have == bytes {
            let mark = piece.mark;
            return Ok(Found::Whole { mark, bytes: whole });
        }
        mark = Some(piece.mark);
    }
}

fn text(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|_| "the file is not text".into())
}

pub async fn page_if_changed(line: &FarLine, file: &FarFile, seen: Option<Stamp>) -> Option<Page> {
    let text = text_if_changed(line, file, seen).await?;
    Some(Page {
        stamp_if_read: text.stamp_if_read,
        shows: text.shows.map(|text| Parsed::of(text, parse_file)),
    })
}

pub async fn text_if_changed(
    line: &FarLine,
    file: &FarFile,
    seen: Option<Stamp>,
) -> Option<Read<String>> {
    let unless = match &seen {
        Some(Stamp::Mark(mark)) => Some(mark.as_str()),
        _ => None,
    };
    match read(line, file, unless, MAX_BYTES).await {
        Ok(Found::Same) => None,
        Ok(Found::TooLarge) => Some(Read {
            stamp_if_read: None,
            shows: Err(TOO_LARGE.into()),
        }),
        Ok(Found::Whole { mark, bytes }) => Some(Read {
            stamp_if_read: Some(Stamp::Mark(mark)),
            shows: text(bytes).map(|raw| lines::without_returns(&raw)),
        }),
        Err(NoAnswer::Lost) => None,
        Err(why) => Some(Read {
            stamp_if_read: None,
            shows: Err(plain(why)),
        }),
    }
}

/// `before`: a text whose save was sent and never answered. If the file has it, what was typed on
/// it is no change of another.
pub async fn save(
    line: &FarLine,
    file: &FarFile,
    base: &str,
    typed: &str,
    before: Option<Written>,
) -> Result<Saved, NotSaved> {
    let mut sent = before;
    let no = |why: String, sent: &Option<Written>| NotSaved {
        why,
        maybe: sent.clone(),
    };
    for _ in 0..TRIES {
        let (mark, raw) = match read(line, file, None, MAX_BYTES).await {
            Ok(Found::Whole { mark, bytes }) => match text(bytes) {
                Ok(raw) => (mark, raw),
                Err(why) => return Err(no(why, &sent)),
            },
            Ok(Found::TooLarge | Found::Same) => return Err(no(TOO_LARGE.into(), &sent)),
            Err(why) => return Err(no(plain(why), &sent)),
        };
        let theirs = lines::without_returns(&raw);
        let saved = |mark, text, is_typed_in_it| Saved {
            stamp: Stamp::Mark(mark),
            text: Parsed::of(text, parse_file),
            is_typed_in_it,
        };
        let arrived = sent.as_ref().filter(|sent| sent.whole == theirs);
        let base = arrived.map_or(base, |sent| sent.typed.as_str());
        let Some(both) = lines::merge(base, typed, &theirs) else {
            return Ok(saved(mark, theirs, false));
        };
        if both == theirs {
            return Ok(saved(mark, both, true));
        }
        let new = lines::with_line_ends_of(&raw, &both);
        if new.len() as u64 > MAX_BYTES {
            return Err(no(WOULD_BE_TOO_LARGE.into(), &sent));
        }
        let id = new_upload();
        match upload(line, &file.machine, &id, new.into_bytes().into()).await {
            Ok(()) => {}
            Err(e) if is(&e, ErrorCode::NoUpload) => continue,
            Err(e) => return Err(no(plain(e), &sent)),
        }
        sent = Some(Written {
            typed: typed.into(),
            whole: both.clone(),
        });
        let save = What::Call(Call::FileSave {
            project_id: file.project,
            path: file.path.clone(),
            upload: id,
            mark,
        });
        match line.ask(&file.machine, save).await {
            Ok(FileSaved { mark }) => return Ok(saved(mark, both, true)),
            Err(NoAnswer::Refused(e))
                if matches!(
                    e.code,
                    ErrorCode::Conflict | ErrorCode::NoUpload | ErrorCode::Unsure
                ) => {}
            Err(e) => return Err(no(plain(e), &sent)),
        }
    }
    Err(no(NEVER_AT_REST.into(), &sent))
}

pub fn new_upload() -> UploadId {
    let digits = new_key().expect("/dev/urandom is there");
    UploadId(Hex32::try_from(digits[..32].to_owned()).expect("a key is made of hex digits"))
}

#[derive(Deserialize)]
struct Have {
    have: u64,
}

pub async fn upload(
    line: &FarLine,
    machine: &MachineId,
    upload: &UploadId,
    bytes: Arc<[u8]>,
) -> Result<(), NoAnswer> {
    for _ in 0..TRIES {
        match upload_once(line, machine, upload, &bytes).await {
            Err(e) if is(&e, ErrorCode::NoUpload) => {}
            done => return done,
        }
    }
    upload_once(line, machine, upload, &bytes).await
}

async fn upload_once(
    line: &FarLine,
    machine: &MachineId,
    upload: &UploadId,
    bytes: &Arc<[u8]>,
) -> Result<(), NoAnswer> {
    let begin = What::Call(Call::UploadBegin {
        upload: upload.clone(),
        bytes: bytes.len() as u64,
    });
    let Have { mut have } = line.ask(machine, begin).await?;
    while have < bytes.len() as u64 {
        let piece = What::Upload {
            upload: upload.clone(),
            bytes: bytes.clone(),
            from: have as usize,
        };
        let was = std::mem::replace(&mut have, line.ask::<Have>(machine, piece).await?.have);
        if have == was {
            return Err(refused("the upload does not go on"));
        }
    }
    Ok(())
}

pub async fn folders(
    line: &FarLine,
    machine: &MachineId,
    path: Option<String>,
) -> Result<Dir, String> {
    let list = What::Call(Call::DirList {
        path,
        hidden: false,
    });
    line.ask(machine, list).await.map_err(plain)
}

pub async fn file_item(line: &FarLine, file: &FarFile) -> Result<ViewItem, String> {
    let path = Path::new(&file.path);
    let name = attach::name_of(path);
    let most = attach::limit_of(path);
    match read(line, file, None, most.min(u64::from(LARGEST))).await {
        Ok(Found::Whole { bytes, .. }) => {
            let read = attach::input_of(path, bytes).map_err(String::from)?;
            Ok(super::item_of_file(read, Some(file.path.clone())))
        }
        Ok(_) if most > u64::from(LARGEST) => Err(super::too_large_for_a_far_card(&name)),
        Ok(_) => Err(attach::too_big(&name, most)),
        Err(why) => Err(format!("{name}: {}", plain(why))),
    }
}

/// As `store_text_on_its_own_connection`, over the one line there is.
pub async fn store_text(
    line: &FarLine,
    machine: &MachineId,
    project_id: ProjectId,
    view_id: ViewId,
    text: &str,
) -> Result<(), String> {
    for _ in 0..TRIES {
        let list = What::Call(Call::ViewList { project_id });
        let views: Vec<View> = line.ask(machine, list).await.map_err(plain)?;
        let Some(card) = views.into_iter().find(|v| v.id == view_id) else {
            return Ok(());
        };
        let item = ViewItem {
            text: Some(text.into()),
            tool_use_id: None,
            ..card.item
        };
        let store = What::Call(super::item_call(view_id, item));
        match line.ask::<serde_json::Value>(machine, store).await {
            Ok(_) => return Ok(()),
            Err(e) if is(&e, ErrorCode::NotFound) => return Ok(()),
            Err(e) if is(&e, ErrorCode::Conflict) => {}
            Err(e) => return Err(plain(e)),
        }
    }
    Err("another window keeps changing a docked card".into())
}

#[derive(Debug, Clone, Copy)]
pub enum PictureOf {
    Message(AttachmentId),
    Card(ViewId),
}

pub async fn picture(line: &FarLine, machine: &MachineId, of: PictureOf) -> Fetched {
    let (view_id, attachment_id) = match of {
        PictureOf::Message(id) => (None, Some(id)),
        PictureOf::Card(id) => (Some(id), None),
    };
    let mut whole = vec![];
    loop {
        let from = whole.len() as u64;
        let piece = What::Read(Call::PictureRead {
            view_id,
            attachment_id,
            from,
            most: 0,
        });
        let piece: Piece = match line.ask(machine, piece).await {
            Ok(piece) => piece,
            Err(NoAnswer::Lost) => return Fetched::Lost,
            Err(e) if is(&e, ErrorCode::NotFound) => return Fetched::Gone,
            Err(NoAnswer::Refused(_)) => return Fetched::Refused,
        };
        let data = STANDARD.decode(&piece.data).unwrap_or_default();
        let is_last = from + data.len() as u64 == piece.bytes;
        if piece.from != from || data.is_empty() && !is_last || piece.bytes > MAX_IMAGE_BYTES {
            return Fetched::Refused;
        }
        whole.extend(data);
        if is_last {
            return Fetched::Data(STANDARD.encode(whole));
        }
    }
}

async fn named_in(line: &FarLine, file: &FarFile, label: &str) -> Option<FarFile> {
    let text = small_text(line, file).await?;
    let to = text.trim_end().strip_prefix(label)?;
    Some(beside(file, to))
}

fn beside(file: &FarFile, name: &str) -> FarFile {
    let folder = Path::new(&file.path).parent().unwrap_or(Path::new(""));
    at(file, &folder.join(name))
}

fn at(file: &FarFile, path: &Path) -> FarFile {
    FarFile {
        path: path.to_string_lossy().into_owned(),
        ..file.clone()
    }
}

async fn small_text(line: &FarLine, file: &FarFile) -> Option<String> {
    match read(line, file, None, u64::from(LARGEST)).await {
        Ok(Found::Whole { bytes, .. }) => String::from_utf8(bytes).ok(),
        _ => None,
    }
}

pub async fn branch_of_main_folder(line: &FarLine, copy: &FarFile) -> Option<Option<String>> {
    let in_folder = |folder: &FarFile, name: &str| at(folder, &Path::new(&folder.path).join(name));
    let of_copy = named_in(line, &in_folder(copy, ".git"), "gitdir: ").await?;
    let of_main = named_in(line, &in_folder(&of_copy, "commondir"), "").await?;
    let head = small_text(line, &in_folder(&of_main, "HEAD")).await?;
    let branch = head.trim_end().strip_prefix("ref: refs/heads/");
    Some(branch.map(str::to_owned))
}

#[cfg(test)]
mod tests;
