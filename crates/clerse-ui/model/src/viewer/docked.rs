use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use clerse_protocol::{View, ViewId};

use super::far;
use super::is_docked;
use super::on_disk::{Read, Stamp, live_file, text_if_changed};
use crate::state::far_files::{self, FarLine};
use crate::state::{FarFile, FileAt, Model};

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

impl Drawn {
    fn is_drawn(&self) -> bool {
        self.while_drawn.strong_count() > 0
    }
}

impl DrawnFiles {
    pub fn show(&self, view: ViewId, while_drawn: Weak<()>, shows: Shows) {
        let drawn = Drawn { while_drawn, shows };
        let mut files = self.0.borrow_mut();
        files.insert(view, drawn);
        files.retain(|_, drawn| drawn.is_drawn());
    }

    pub(crate) fn of(&self, view: ViewId) -> Shows {
        let drawn = self.0.borrow();
        let now = drawn.get(&view);
        let now = now.filter(|d| d.is_drawn());
        now.map_or_default(|d| d.shows.clone())
    }
}

#[derive(Debug, Default)]
pub struct DockedFiles {
    pub drawn: DrawnFiles,
    known: HashMap<ViewId, Known>,
    counted: Vec<(ViewId, Option<Arc<str>>)>,
}

impl DockedFiles {
    pub(crate) fn counted(&self, view: ViewId) -> Option<&Arc<str>> {
        (self.counted.iter().find(|(v, _)| *v == view)?.1).as_ref()
    }
}

#[derive(Debug)]
pub struct Known {
    stamp: Option<Stamp>,
    shows: Shows,
}

pub struct Look {
    view: ViewId,
    file: FileAt,
    seen: Option<Stamp>,
}

impl Look {
    pub async fn read(self, line: &FarLine) -> Option<(ViewId, Known)> {
        let found = match &self.file {
            FileAt::Here(path) => text_if_changed(path, self.seen),
            FileAt::Far(file) => far::text_if_changed(line, file, self.seen).await,
        }?;
        let known = Known {
            shows: shown_by(&found),
            stamp: found.stamp_if_read,
        };
        Some((self.view, known))
    }
}

pub fn file_now(path: &Path) -> Shows {
    text_if_changed(path, None).map_or_default(|read| shown_by(&read))
}

pub async fn far_file_now(line: &FarLine, file: &FarFile) -> Shows {
    let read = far::text_if_changed(line, file, None).await;
    read.map_or_default(|read| shown_by(&read))
}

fn shown_by(read: &Read<String>) -> Shows {
    match &read.shows {
        Ok(text) => Shows::file(text),
        Err(_) => Shows::WhatItHeld,
    }
}

impl Model {
    pub fn docked_files_to_read(&mut self) -> Vec<Look> {
        let now = clerse_theme::motion::now();
        let far_is_due = self.far_files.is_due(far_files::Look::DockedFiles, now);
        let mut known = std::mem::take(&mut self.docked_files.known);
        let docked = self.views.iter().filter(|v| is_docked(v));
        let looks = docked.filter_map(|v| {
            let (file, known) = (live_file(self, v)?, known.remove_entry(&v.id));
            let is_due = far_is_due || matches!(file, FileAt::Here(_));
            let look = is_due.then(|| Look {
                view: v.id,
                file,
                seen: known.as_ref().and_then(|(_, k)| k.stamp.clone()),
            });
            Some((look, known))
        });
        let (looks, still): (Vec<_>, Vec<_>) = looks.unzip();
        self.docked_files.known = still.into_iter().flatten().collect();
        looks.into_iter().flatten().collect()
    }

    pub fn docked_files_read(&mut self, reads: Vec<(ViewId, Known)>) -> bool {
        self.docked_files.known.extend(reads);
        let docked = self.views.iter().filter(|v| is_docked(v));
        let texts: Vec<_> = docked.map(|v| (v.id, self.docked_text(v))).collect();
        let mut now = texts.iter();
        let changed = now.any(|text| !self.docked_files.counted.contains(text));
        self.docked_files.counted = texts;
        changed
    }

    pub(crate) fn shown_on_card(&self, v: &View) -> Shows {
        let typed = self.typed_in_file(v.id).map(|t| &t.file);
        match typed.filter(|t| live_file(self, v).as_ref() == Some(&t.path)) {
            Some(typed) => Shows::file(&typed.text),
            None => self.docked_files.drawn.of(v.id),
        }
    }

    pub(crate) fn docked_text(&self, v: &View) -> Option<Arc<str>> {
        let known = || Some(self.docked_files.known.get(&v.id)?.shows.clone());
        match self.shown_on_card(v) {
            Shows::NothingYet => known()?.text().cloned(),
            shows => shows.text().cloned(),
        }
    }
}

impl Shows {
    pub fn file(text: &str) -> Shows {
        let most = clerse_protocol::MAX_TEXT_BYTES as usize;
        if text.len() <= most {
            return Shows::File(text.into());
        }
        let mark = format!("\n{}", clerse_protocol::CUT_MARK);
        let end = text.floor_char_boundary(most - mark.len());
        Shows::File(format!("{}{mark}", &text[..end]).into())
    }

    pub fn text(&self) -> Option<&Arc<str>> {
        match self {
            Shows::File(text) => Some(text),
            Shows::NothingYet | Shows::WhatItHeld => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showing_markdown_releases_text_of_cards_no_longer_drawn() {
        let files = DrawnFiles::default();
        let first = Rc::new(());
        let second = Rc::new(());
        files.show(1, Rc::downgrade(&first), Shows::file("# First card"));
        files.show(2, Rc::downgrade(&second), Shows::file("# Second card"));
        assert_eq!(files.0.borrow().len(), 2);

        drop(first);
        files.show(2, Rc::downgrade(&second), Shows::file("# Updated card"));

        assert_eq!(files.0.borrow().len(), 1);
        assert_eq!(files.of(1), Shows::NothingYet);
        assert_eq!(files.of(2), Shows::file("# Updated card"));
    }
}
