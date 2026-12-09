//! Working notes (V010-SPEC 4): the name a note tab takes from its text, the update that stores
//! an edit, and when edits are stored. Pure: the editor itself is `chat::note_editor`.

use std::collections::{BTreeMap, HashMap};

use clerse_protocol::{Call, View, ViewId, ViewKind};

use super::tabs_call;
use crate::state::Model;

/// Longest tab name taken from a note's first line (the artifact's `noteName`).
pub const NOTE_NAME_MAX: usize = 28;

/// How long the text must rest before it is stored (ms): never per keystroke.
pub const SAVE_AFTER_MS: u64 = 500;

/// A note tab's name: its first non-blank line, cut short; "note" while there is none.
pub fn note_name(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("");
    let name: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(NOTE_NAME_MAX)
        .collect();
    if name.is_empty() { "note".into() } else { name }
}

/// The call that stores `text` in tab `tab` of `view`, and names the tab after it. `None` when
/// the View or tab is gone or the tab is not a note. The tab list goes whole (as every tab
/// edit does), taken from the model's copy.
pub fn note_text_call(model: &Model, view: ViewId, tab: usize, text: &str) -> Option<Call> {
    let v: &View = model.views.iter().find(|v| v.id == view)?;
    let mut tabs = v.tabs.clone();
    let t = tabs.get_mut(tab).filter(|t| t.kind == ViewKind::Note)?;
    t.text = Some(text.to_string());
    t.title = note_name(text);
    Some(tabs_call(view, tabs))
}

/// Apply `edits` (`(view, tab) -> text`) to `model.views`, merging multiple note tabs of the same
/// View into a single `view.update` call so neither overwrites the other.
pub fn apply_note_edits(model: &mut Model, edits: Vec<((ViewId, usize), String)>) -> Vec<Call> {
    let mut by_view: BTreeMap<ViewId, Vec<(usize, String)>> = BTreeMap::new();
    for ((view, tab), text) in edits {
        by_view.entry(view).or_default().push((tab, text));
    }
    let mut calls = Vec::new();
    for (view, tab_edits) in by_view {
        let Some(v) = model.views.iter_mut().find(|v| v.id == view) else {
            continue;
        };
        let mut changed = false;
        for (tab, text) in tab_edits {
            if let Some(t) = v.tabs.get_mut(tab).filter(|t| t.kind == ViewKind::Note) {
                t.title = note_name(&text);
                t.text = Some(text);
                changed = true;
            }
        }
        if changed {
            calls.push(tabs_call(view, v.tabs.clone()));
        }
    }
    calls
}

/// Edited notes the daemon has not been given yet: their text and when they were last edited.
#[derive(Default)]
pub struct NoteSaves {
    /// (View, tab index) → (text, ms of its last edit).
    edited: HashMap<(ViewId, usize), (String, u64)>,
}

impl NoteSaves {
    /// The note now reads `text`, edited at `now` (ms): its save is `SAVE_AFTER_MS` after this.
    pub fn edit(&mut self, key: (ViewId, usize), text: String, now: u64) {
        self.edited.insert(key, (text, now));
    }

    /// Stop waiting for `key` and hand back its unsaved text (save it now).
    pub fn take(&mut self, key: (ViewId, usize)) -> Option<String> {
        self.edited.remove(&key).map(|(text, _)| text)
    }

    /// The notes that have rested long enough at `now` (each is `take`n to save it).
    pub fn due(&self, now: u64) -> Vec<(ViewId, usize)> {
        self.edited
            .iter()
            .filter(|(_, (_, at))| now.saturating_sub(*at) >= SAVE_AFTER_MS)
            .map(|(k, _)| *k)
            .collect()
    }

    /// Take every note that has rested long enough at `now`.
    pub fn take_due(&mut self, now: u64) -> Vec<((ViewId, usize), String)> {
        let keys = self.due(now);
        keys.into_iter()
            .filter_map(|k| self.take(k).map(|text| (k, text)))
            .collect()
    }

    /// Take every pending note edit regardless of its timer (flush before View/tab/project change).
    pub fn take_all(&mut self) -> Vec<((ViewId, usize), String)> {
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
