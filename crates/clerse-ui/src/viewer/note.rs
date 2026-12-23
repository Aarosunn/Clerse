//! Working notes: the name a note takes from its text, the update that stores
//! an edit, and when edits are stored. Pure: the editor itself is `chat::note_editor`.

use std::collections::HashMap;

use clerse_protocol::{Call, View, ViewId, ViewItem, ViewKind};

use super::item_call;
use crate::state::Model;

/// Longest name taken from a note's first line (the artifact's `noteName`).
pub const NOTE_NAME_MAX: usize = 28;

/// How long the text must rest before it is stored (ms): never per keystroke.
pub const SAVE_AFTER_MS: u64 = 500;

/// A note's name: its first non-blank line, cut short; "note" while there is none.
pub fn note_name(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("");
    let name: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(NOTE_NAME_MAX)
        .collect();
    if name.is_empty() { "note".into() } else { name }
}

/// The name of note `item` once it reads `text`: its first line, as long as the name it has was made
/// from the text too. One that somebody gave it stays.
pub fn note_name_after(item: &ViewItem, text: &str) -> String {
    let was = item.text.as_deref().unwrap_or("");
    let made = [
        String::new(),
        note_name(""),
        note_name(was),
        super::note_title(was),
        crate::btw::pinned_name(was),
    ];
    if made.contains(&item.title) {
        note_name(text)
    } else {
        item.title.clone()
    }
}

/// The call that stores `text` in note View `view`, and names it after the text. `None` when the
/// View is gone or is not a note.
pub fn note_text_call(model: &Model, view: ViewId, text: &str) -> Option<Call> {
    let v: &View = model.views.iter().find(|v| v.id == view)?;
    let mut item = v.item.clone();
    if item.kind != ViewKind::Note {
        return None;
    }
    item.title = note_name_after(&item, text);
    item.text = Some(text.to_string());
    Some(item_call(view, item))
}

/// Apply `edits` to `model.views` and give the calls that store them, oldest View first.
pub fn apply_note_edits(model: &mut Model, mut edits: Vec<(ViewId, String)>) -> Vec<Call> {
    edits.sort_by_key(|(view, _)| *view);
    let mut calls = Vec::new();
    for (view, text) in edits {
        model.saving(view, &text);
        let Some(call) = note_text_call(model, view, &text) else {
            continue;
        };
        if let (
            Call::ViewUpdate {
                item: Some(item), ..
            },
            Some(v),
        ) = (&call, model.views.iter_mut().find(|v| v.id == view))
        {
            v.item = item.clone();
        }
        calls.push(call);
    }
    calls
}

/// Edited notes the daemon has not been given yet: their text and when they were last edited.
#[derive(Default)]
pub struct NoteSaves {
    /// View → (text, ms of its last edit).
    edited: HashMap<ViewId, (String, u64)>,
}

impl NoteSaves {
    /// The note now reads `text`, edited at `now` (ms): its save is `SAVE_AFTER_MS` after this.
    pub fn edit(&mut self, key: ViewId, text: String, now: u64) {
        self.edited.insert(key, (text, now));
    }

    /// Stop waiting for `key` and hand back its unsaved text (save it now).
    pub fn take(&mut self, key: ViewId) -> Option<String> {
        self.edited.remove(&key).map(|(text, _)| text)
    }

    /// The notes that have rested long enough at `now` (each is `take`n to save it).
    pub fn due(&self, now: u64) -> Vec<ViewId> {
        self.edited
            .iter()
            .filter(|(_, (_, at))| now.saturating_sub(*at) >= SAVE_AFTER_MS)
            .map(|(k, _)| *k)
            .collect()
    }

    /// Take every note that has rested long enough at `now`.
    pub fn take_due(&mut self, now: u64) -> Vec<(ViewId, String)> {
        let keys = self.due(now);
        keys.into_iter()
            .filter_map(|k| self.take(k).map(|text| (k, text)))
            .collect()
    }

    /// Take every pending note edit regardless of its timer (flush before View/project change).
    pub fn take_all(&mut self) -> Vec<(ViewId, String)> {
        self.edited
            .drain()
            .map(|(k, (text, _))| (k, text))
            .collect()
    }

    /// Remaining ms until the earliest pending edit is due, or `None` when nothing is pending.
    pub fn next_wait_ms(&self, now: u64) -> Option<u64> {
        self.edited
            .values()
            .map(|(_, at)| SAVE_AFTER_MS.saturating_sub(now.saturating_sub(*at)))
            .min()
    }

    pub fn is_empty(&self) -> bool {
        self.edited.is_empty()
    }
}
