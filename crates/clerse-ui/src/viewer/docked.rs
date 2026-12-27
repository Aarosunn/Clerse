use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use clerse_protocol::ViewId;

use super::is_docked;
use super::on_disk::{Found, Stamp, live_file, text_if_changed};
use crate::state::Model;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Shows {
    #[default]
    NothingYet,
    WhatItHeld,
    File(Arc<str>),
}

#[derive(Debug, Clone, Default)]
pub struct DrawnFiles(Rc<RefCell<HashMap<ViewId, Drawn>>>);

#[derive(Debug)]
struct Drawn {
    while_drawn: Weak<()>,
    shows: Shows,
}

impl DrawnFiles {
    pub fn show(&self, view: ViewId, while_drawn: Weak<()>, shows: Shows) {
        let drawn = Drawn { while_drawn, shows };
        self.0.borrow_mut().insert(view, drawn);
    }

    pub(crate) fn of(&self, view: ViewId) -> Shows {
        let drawn = self.0.borrow();
        let now = drawn.get(&view);
        let now = now.filter(|d| d.while_drawn.strong_count() > 0);
        now.map_or_default(|d| d.shows.clone())
    }
}

#[derive(Debug, Default)]
pub struct DockedFiles {
    pub drawn: DrawnFiles,
    known: HashMap<ViewId, Known>,
}

#[derive(Debug)]
struct Known {
    stamp: Option<Stamp>,
    shows: Shows,
}

pub struct Look {
    view: ViewId,
    path: PathBuf,
    seen: Option<Stamp>,
}

pub struct Read {
    view: ViewId,
    known: Known,
}

impl Look {
    pub fn read(self) -> Option<Read> {
        let found = text_if_changed(&self.path, self.seen)?;
        Some(Read {
            view: self.view,
            known: Known {
                stamp: found.stamp_if_read,
                shows: shown_by(&found),
            },
        })
    }
}

pub fn file_now(path: &Path) -> Shows {
    text_if_changed(path, None).map_or_default(|found| shown_by(&found))
}

pub fn shown_by(found: &Found<String>) -> Shows {
    match &found.shows {
        Ok(text) => Shows::File(cut_as_the_daemon_does(text)),
        Err(_) => Shows::WhatItHeld,
    }
}

fn cut_as_the_daemon_does(text: &str) -> Arc<str> {
    let most = clerse_protocol::MAX_TEXT_BYTES as usize;
    if text.len() <= most {
        return text.into();
    }
    let mark = format!("\n{}", clerse_protocol::CUT_MARK);
    let end = text.floor_char_boundary(most - mark.len());
    format!("{}{mark}", &text[..end]).into()
}

impl Model {
    pub fn docked_files_to_read(&mut self) -> Vec<Look> {
        let mut known = std::mem::take(&mut self.docked_files.known);
        let docked = self.views.iter().filter(|v| is_docked(v));
        let looks = docked.filter_map(|v| {
            let (path, known) = (live_file(self, v)?, known.remove_entry(&v.id));
            let look = Look {
                view: v.id,
                path,
                seen: known.as_ref().and_then(|(_, k)| k.stamp),
            };
            Some((look, known))
        });
        let (looks, still): (Vec<_>, Vec<_>) = looks.unzip();
        self.docked_files.known = still.into_iter().flatten().collect();
        looks
    }

    pub fn docked_files_read(&mut self, reads: Vec<Read>) -> bool {
        let mut changed = false;
        for Read { view, known } in reads {
            changed |= self.docked_text(view) != known.shows.text();
            self.docked_files.known.insert(view, known);
        }
        changed
    }

    pub(crate) fn docked_text(&self, view: ViewId) -> Option<&Arc<str>> {
        self.docked_files.known.get(&view)?.shows.text()
    }
}

impl Shows {
    pub fn text(&self) -> Option<&Arc<str>> {
        match self {
            Shows::File(text) => Some(text),
            Shows::NothingYet | Shows::WhatItHeld => None,
        }
    }
}
