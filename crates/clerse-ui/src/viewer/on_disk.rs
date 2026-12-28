use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clerse_protocol::{View, ViewKind};

use crate::canvas::scene::CodeLang;
use crate::markdown::{Blocks, parse_file};
use crate::state::Model;

const MAX_BYTES: u64 = 1024 * 1024;

pub fn live_file(model: &Model, v: &View) -> Option<PathBuf> {
    let path = v.item.path.as_deref()?;
    if v.item.kind != ViewKind::File || CodeLang::of_path(path) != CodeLang::Markdown {
        return None;
    }
    let project = model.projects.iter().find(|p| p.id == v.project_id);
    let folder = project.map_or("", |p| &p.path);
    let path = Path::new(folder).join(path);
    path.is_absolute().then_some(path)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stamp {
    len: u64,
    modified: SystemTime,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub stamp_if_read: Option<Stamp>,
    pub shows: Result<Blocks, String>,
}

pub fn page_if_changed(path: &Path, seen: Option<Stamp>) -> Option<Page> {
    read_if_new(path, seen).unwrap_or_else(|e| {
        let why = match e.kind() {
            ErrorKind::NotFound => "the file is gone".into(),
            _ => format!("the file could not be read: {e}"),
        };
        Some(Page {
            stamp_if_read: None,
            shows: Err(why),
        })
    })
}

fn read_if_new(path: &Path, seen: Option<Stamp>) -> io::Result<Option<Page>> {
    let meta = std::fs::metadata(path)?;
    let stamp = Stamp {
        len: meta.len(),
        modified: meta.modified()?,
    };
    if seen == Some(stamp) {
        return Ok(None);
    }
    let shows = if !meta.is_file() {
        Err("it is not a file".into())
    } else {
        match read_up_to(MAX_BYTES, path)? {
            None => Err("the file is larger than 1 MiB".into()),
            Some(bytes) => match String::from_utf8(bytes) {
                Ok(text) => Ok(parse_file(&text).into()),
                Err(_) => Err("the file is not text".into()),
            },
        }
    };
    Ok(Some(Page {
        stamp_if_read: Some(stamp),
        shows,
    }))
}

fn read_up_to(most: u64, path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = vec![];
    File::open(path)?.take(most + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= most).then_some(bytes))
}
