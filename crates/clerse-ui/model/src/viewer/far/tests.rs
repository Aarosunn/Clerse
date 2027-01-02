use std::collections::HashMap;

use clerse_protocol::Can;
use futures::FutureExt;
use futures::future::BoxFuture;
use serde_json::{Value, json};

use super::*;
use crate::app::client::remote::Met;
use crate::state::Model;
use crate::state::far_files::FarLine;
use crate::state::tests::model;

const A: &str = "/srv/a.md";

fn machine() -> MachineId {
    MachineId(Hex32::try_from("a".repeat(32)).unwrap())
}

fn file() -> FarFile {
    FarFile {
        machine: machine(),
        project: 1,
        path: A.into(),
    }
}

/// Answers as `REMOTE.md` §7 says, from memory. The mark of a file is its text.
#[derive(Default)]
struct Server {
    files: HashMap<String, Vec<u8>>,
    uploads: HashMap<UploadId, (usize, Vec<u8>)>,
    saves: usize,
    lose_after_save: bool,
    forget_uploads: usize,
    changes: Vec<&'static str>,
}

impl Server {
    fn with(text: &str) -> Server {
        Server {
            files: [(A.into(), text.into())].into(),
            ..Server::default()
        }
    }

    fn has(&self) -> String {
        String::from_utf8(self.files[A].clone()).unwrap()
    }

    fn answer(&mut self, call: &Call) -> Result<Value, RpcError> {
        let no = |code, why: &str| Err(RpcError::new(code, why));
        match call {
            Call::FileRead {
                path,
                from,
                most,
                mark,
                unless,
                ..
            } => {
                let Some(bytes) = self.files.get(path) else {
                    return no(ErrorCode::NotFound, "the file is gone");
                };
                let now = format!("{bytes:?}");
                if unless.as_ref() == Some(&now) {
                    return Ok(json!({"same": true}));
                }
                if mark.as_ref().is_some_and(|mark| *mark != now) {
                    return no(ErrorCode::Conflict, "the file changed");
                }
                let rest = &bytes[*from as usize..];
                let part = STANDARD.encode(&rest[..rest.len().min(*most as usize)]);
                Ok(
                    json!({"path": path, "bytes": bytes.len(), "from": from, "data": part, "mark": now}),
                )
            }
            Call::UploadBegin { upload, bytes } => {
                let new = || (*bytes as usize, vec![]);
                let kept = self.uploads.entry(upload.clone()).or_insert_with(new);
                Ok(json!({"have": kept.1.len()}))
            }
            Call::UploadPiece { upload, from, data } => {
                let kept = &mut self.uploads.get_mut(upload).unwrap().1;
                assert_eq!(*from, kept.len() as u64);
                kept.extend(STANDARD.decode(data).unwrap());
                Ok(json!({"have": kept.len()}))
            }
            Call::FileSave {
                path, upload, mark, ..
            } => {
                self.saves += 1;
                let (size, new) = self.uploads.remove(upload).unwrap();
                if self.forget_uploads > 0 {
                    self.forget_uploads -= 1;
                    return no(ErrorCode::NoUpload, "The file did not arrive whole.");
                }
                assert_eq!(size, new.len());
                if let Some(theirs) = self.changes.pop() {
                    self.files.insert(path.clone(), theirs.into());
                }
                if format!("{:?}", self.files[path]) != *mark {
                    return no(ErrorCode::Conflict, "the file changed");
                }
                self.files.insert(path.clone(), new);
                Ok(json!({"mark": format!("{:?}", self.files[path])}))
            }
            other => panic!("{other:?}"),
        }
    }
}

fn far_model() -> (Model, FarLine) {
    let mut m = model();
    m.is_of_far_machine("Server");
    m.meet(&Met {
        machine: machine(),
        can: vec![Can::Files],
        at: None,
        clock_ahead: 0,
    });
    let line = m.far_line();
    (m, line)
}

fn run<T>(m: &mut Model, server: &mut Server, mut job: BoxFuture<'_, T>) -> T {
    let mut next = 0;
    loop {
        if let Some(done) = job.as_mut().now_or_never() {
            return done;
        }
        let asked = m.far_files.work.as_mut().unwrap().try_recv();
        let mut calls = m.far_job(asked.expect("it waits for an answer"));
        while let Some(call) = calls.pop() {
            next += 1;
            let said = server.answer(&call);
            if server.lose_after_save && matches!(call, Call::FileSave { .. }) {
                server.lose_after_save = false;
                m.on_lost(next, &call);
                continue;
            }
            calls.extend(m.on_answer(next, &call, said));
        }
    }
}

fn saves(
    server: &mut Server,
    base: &str,
    typed: &str,
    before: Option<Written>,
) -> Result<Saved, NotSaved> {
    let (mut m, line) = far_model();
    let file = file();
    run(
        &mut m,
        server,
        save(&line, &file, base, typed, before).boxed(),
    )
}

#[test]
fn a_file_is_read_whole_in_pieces_and_again_only_when_it_changed() {
    let text = "a line of it\n".repeat(20_000);
    let mut server = Server::with(&text);
    let (mut m, line) = far_model();
    let file = file();
    let mut look = |server: &mut Server, seen| {
        let look = text_if_changed(&line, &file, seen);
        run(&mut m, server, look.boxed())
    };
    let read = look(&mut server, None).unwrap();
    assert!(read.shows == Ok(text));
    let stamp = read.stamp_if_read;
    assert!(look(&mut server, stamp.clone()).is_none());
    server.files.insert(A.into(), "new".into());
    assert_eq!(look(&mut server, stamp).unwrap().shows, Ok("new".into()));
}

#[test]
fn a_file_changed_just_before_the_save_is_merged_and_not_overwritten() {
    let mut server = Server::with("one\n\ntwo");
    server.changes = vec!["ONE\n\ntwo"];
    let saved = saves(&mut server, "one\n\ntwo", "one\n\ntwo!", None).unwrap();
    assert!(saved.is_typed_in_it);
    assert_eq!(server.has(), "ONE\n\ntwo!");
    server.changes = vec!["theirs"];
    let saved = saves(&mut server, "ONE\n\ntwo!", "ONE\n\ntwo!!", None).unwrap();
    assert!(!saved.is_typed_in_it);
    assert_eq!(server.has(), "theirs");
}

#[test]
fn an_upload_that_the_server_forgot_goes_again_before_the_save() {
    let mut server = Server::with("one");
    server.forget_uploads = 1;
    saves(&mut server, "one", "two", None).unwrap();
    assert_eq!((server.has().as_str(), server.saves), ("two", 2));
}

#[test]
fn a_save_whose_answer_was_lost_is_no_change_of_another() {
    let mut server = Server::with("one");
    server.lose_after_save = true;
    let lost = saves(&mut server, "one", "one two", None).unwrap_err();
    assert_eq!(server.has(), "one two", "it did arrive");
    let saved = saves(&mut server, "one", "one three", lost.maybe).unwrap();
    assert!(saved.is_typed_in_it);
    assert_eq!(server.has(), "one three");
}

#[test]
fn a_save_that_was_lost_overwrites_no_change_made_after_it() {
    let mut server = Server::with("one");
    server.lose_after_save = true;
    let lost = saves(&mut server, "one", "one two", None).unwrap_err();
    server.files.insert(A.into(), "theirs".into());
    let saved = saves(&mut server, "one", "one three", lost.maybe).unwrap();
    assert!(!saved.is_typed_in_it);
    assert_eq!(server.has(), "theirs");
}

#[test]
fn a_card_of_another_machine_gets_no_path_of_this_one_and_no_large_picture() {
    let folder = tempfile::tempdir().unwrap();
    let note = folder.path().join("note.md");
    std::fs::write(&note, "text").unwrap();
    let is_named = |is_far| super::super::picked_item(&note, is_far).unwrap().path;
    assert_eq!(is_named(false).as_deref(), note.to_str());
    assert_eq!(is_named(true), None);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.resize(LARGEST as usize + 3, 0);
    let picture = folder.path().join("large.png");
    std::fs::write(&picture, png).unwrap();
    assert!(super::super::picked_item(&picture, false).is_ok());
    let why = super::super::picked_item(&picture, true).unwrap_err();
    assert!(why.starts_with("large.png is over 256 KB"), "{why}");
}
