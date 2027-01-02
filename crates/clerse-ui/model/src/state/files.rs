//! What the user typed in the card of an `.md` file until the file has it (ADR 0036).

use std::collections::btree_map::Entry;

use super::unsent::{Made, What};
use super::*;
use clerse_protocol::{MAX_TEXT_BYTES, ViewId, ViewItem, ViewKind};
use serde::{Deserialize, Serialize};

const SAME_LINES: &str =
    "the file was changed in the same lines: what you typed is in a note of its own";
const WAITS_FOR_A_CHAT: &str = "the file was changed in the same lines: what you typed is kept until there is a chat for its note";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypedInFile {
    pub card: Made,
    pub path: FileAt,
    pub base: String,
    pub text: String,
}

/// The whole file as it was sent to be saved, and what of it was typed here.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub typed: String,
    pub whole: String,
}

#[derive(Debug)]
pub struct NotSaved {
    pub why: String,
    pub maybe: Option<Written>,
}

impl From<String> for NotSaved {
    fn from(why: String) -> NotSaved {
        NotSaved { why, maybe: None }
    }
}

#[derive(Debug, Clone)]
pub struct Typed {
    project: ProjectId,
    pub file: TypedInFile,
    is_being_saved: bool,
    maybe_written: Option<Written>,
    pub not_saved: Option<String>,
    said_in_status: Option<String>,
}

impl Typed {
    fn new(project: ProjectId, file: TypedInFile) -> Typed {
        Typed {
            project,
            file,
            is_being_saved: false,
            maybe_written: None,
            not_saved: None,
            said_in_status: None,
        }
    }
}

impl Model {
    pub fn typed_in_file(&self, card: ViewId) -> Option<&Typed> {
        self.typed_in_files.get(&card)
    }

    pub fn type_in_file(
        &mut self,
        card: ViewId,
        path: impl Into<FileAt>,
        base: &str,
        text: &str,
    ) -> Vec<Call> {
        let path = path.into();
        match self.typed_in_files.get_mut(&card) {
            Some(typed) if typed.file.path == path => {
                typed.file.text = text.into();
                return vec![];
            }
            Some(_) => {
                if let Some(of_another) = self.typed_in_files.remove(&card) {
                    self.keep_in_notes(of_another.project, &of_another.file);
                }
            }
            None => {}
        }
        if base != text
            && let Some(v) = self.views.iter().find(|v| v.id == card)
        {
            let file = TypedInFile {
                card: v.into(),
                path,
                base: base.into(),
                text: text.into(),
            };
            let typed = Typed::new(v.project_id, file);
            self.typed_in_files.insert(card, typed);
        }
        std::mem::take(&mut self.view_calls)
    }

    pub fn files_and_notes(
        &self,
        edits: Vec<(ViewId, String)>,
    ) -> (Vec<ViewId>, Vec<(ViewId, String)>) {
        let (files, notes): (Vec<_>, _) =
            (edits.into_iter()).partition(|(card, _)| self.typed_in_files.contains_key(card));
        (files.into_iter().map(|(card, _)| card).collect(), notes)
    }

    pub fn begin_save_unless_one_runs(&mut self, card: ViewId) -> Option<TypedInFile> {
        let file = self.typed_in_files.get(&card)?.file.clone();
        let mut all = self.typed_in_files.values();
        if all.any(|t| t.is_being_saved && t.file.path == file.path) {
            return None;
        }
        self.typed_in_files.get_mut(&card)?.is_being_saved = true;
        Some(file)
    }

    pub fn maybe_written(&self, card: ViewId) -> Option<Written> {
        self.typed_in_files.get(&card)?.maybe_written.clone()
    }

    pub fn may_be_written(&mut self, card: ViewId, path: &FileAt, maybe: Option<Written>) {
        if let Some(typed) = self.typed_in(card, path) {
            typed.maybe_written = maybe;
        }
    }

    fn typed_in(&mut self, card: ViewId, path: &FileAt) -> Option<&mut Typed> {
        let typed = self.typed_in_files.get_mut(&card);
        typed.filter(|t| t.file.path == *path)
    }

    pub fn file_has(&mut self, card: ViewId, path: impl Into<FileAt>, sent: String) {
        let Some(typed) = self.typed_in(card, &path.into()) else {
            return;
        };
        if typed.file.text == sent {
            return self.nothing_unsaved_in(card);
        }
        typed.is_being_saved = false;
        typed.maybe_written = None;
        typed.not_saved = None;
        typed.file.base = sent;
    }

    pub fn file_not_saved(&mut self, card: ViewId, path: impl Into<FileAt>, why: String) {
        let Some(typed) = self.typed_in(card, &path.into()) else {
            return;
        };
        if typed.file.text == typed.file.base {
            return self.nothing_unsaved_in(card);
        }
        typed.is_being_saved = false;
        typed.not_saved = Some(why);
    }

    fn nothing_unsaved_in(&mut self, card: ViewId) {
        let typed = self.typed_in_files.remove(&card);
        self.unsay(typed.and_then(|t| t.said_in_status));
    }

    pub(super) fn unsay(&mut self, line: Option<String>) {
        if line.is_some_and(|line| line == self.status) {
            self.status.clear();
        }
    }

    pub fn say_what_no_card_shows(&mut self, card: ViewId, is_card_shown: bool) {
        let Some(typed) = self.typed_in_files.get_mut(&card) else {
            return;
        };
        let name = typed.file.path.name();
        let line = (typed.not_saved.as_ref())
            .filter(|_| !is_card_shown)
            .map(|why| format!("what you typed in {name} is not saved, it is tried again: {why}"));
        let said = std::mem::replace(&mut typed.said_in_status, line.clone());
        match line {
            Some(line) if said.as_ref() != Some(&line) => self.notice(line),
            Some(_) => {}
            None => self.unsay(said),
        }
    }

    pub fn same_lines_in_file(
        &mut self,
        card: ViewId,
        path: impl Into<FileAt>,
        sent: &str,
    ) -> Vec<Call> {
        let has_cards_of = self.project.filter(|_| self.views_read());
        let Some(typed) = self.typed_in(card, &path.into()) else {
            return vec![];
        };
        typed.is_being_saved = false;
        typed.not_saved = None;
        if typed.file.text == sent
            && has_cards_of == Some(typed.project)
            && let Some(typed) = self.typed_in_files.remove(&card)
        {
            self.keep_in_notes(typed.project, &typed.file);
        }
        std::mem::take(&mut self.view_calls)
    }

    fn keep_in_notes(&mut self, project: ProjectId, file: &TypedInFile) {
        if file.text.trim().is_empty() {
            let name = file.path.name();
            return self.notice(format!(
                "{name} keeps its text: your change to it is not saved"
            ));
        }
        let card = self.card(file.card).cloned();
        let mut has_a_chat = true;
        let mut rest = &*file.text;
        while !rest.trim().is_empty() {
            let most = usize::try_from(MAX_TEXT_BYTES).unwrap_or(usize::MAX);
            let (text, more) = rest.split_at(rest.floor_char_boundary(most));
            rest = more;
            let note = ViewItem {
                kind: ViewKind::Note,
                title: crate::viewer::note_name(text),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: Some(text.into()),
                media_type: None,
                data: None,
                versions: vec![],
                data_bytes: None,
            };
            has_a_chat &= self.note_beside(project, file.card, card.as_ref(), note);
        }
        self.notice(match has_a_chat {
            true => SAME_LINES.into(),
            false => WAITS_FOR_A_CHAT.into(),
        });
    }

    pub fn files_unsaved(&self) -> impl Iterator<Item = (ProjectId, What)> {
        (self.typed_in_files.values()).map(|t| (t.project, What::File(t.file.clone())))
    }

    pub fn type_in_file_again(&mut self, file: TypedInFile) -> Vec<Call> {
        let Some(project) = self.project else {
            return vec![];
        };
        let is_of_this_daemon = match &file.path {
            FileAt::Here(_) => self.is_of_this_machine(),
            FileAt::Far(far) => *self.machine() == MachineKey::Far(far.machine.clone()),
        };
        match self.typed_in_files.entry(file.card.id) {
            Entry::Vacant(_) if !is_of_this_daemon => self.keep_in_notes(project, &file),
            Entry::Vacant(e) => drop(e.insert(Typed::new(project, file))),
            Entry::Occupied(_) => self.keep_in_notes(project, &file),
        }
        std::mem::take(&mut self.view_calls)
    }
}
