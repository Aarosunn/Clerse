use std::collections::HashMap;

use clerse_protocol::{Call, View, ViewId, ViewItem, ViewKind};

use super::item_call;
use crate::state::Model;

pub(super) const NOTE_NAME_MAX: usize = 28;

pub const SAVE_AFTER_MS: u64 = 500;

pub fn note_name(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("");
    let name: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(NOTE_NAME_MAX)
        .collect();
    if name.is_empty() { "note".into() } else { name }
}

pub fn note_name_after(item: &ViewItem, text: &str) -> String {
    let was = item.text.as_deref().unwrap_or("");
    let made = [
        String::new(),
        note_name(""),
        note_name(was),
        super::note_title(was),
        crate::btw::words::pinned_name(was),
    ];
    if made.contains(&item.title) {
        note_name(text)
    } else {
        item.title.clone()
    }
}

pub(super) fn note_text_call(model: &Model, view: ViewId, text: &str) -> Option<Call> {
    let v: &View = model.views.iter().find(|v| v.id == view)?;
    let mut item = v.item.clone();
    if item.kind != ViewKind::Note {
        return None;
    }
    item.title = note_name_after(&item, text);
    item.text = Some(text.to_string());
    Some(item_call(view, item))
}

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

#[derive(Default)]
pub struct NoteSaves {
    edited: HashMap<ViewId, (String, u64)>,
}

impl NoteSaves {
    pub fn edit(&mut self, key: ViewId, text: String, now: u64) {
        self.edited.insert(key, (text, now));
    }

    pub(crate) fn try_later(&mut self, key: ViewId, text: String, due_at: u64) {
        let edited_at = due_at.saturating_sub(SAVE_AFTER_MS);
        self.edited.entry(key).or_insert((text, edited_at));
    }

    pub fn take(&mut self, key: ViewId) -> Option<String> {
        self.edited.remove(&key).map(|(text, _)| text)
    }

    pub fn due(&self, now: u64) -> Vec<ViewId> {
        self.edited
            .iter()
            .filter(|(_, (_, at))| now.saturating_sub(*at) >= SAVE_AFTER_MS)
            .map(|(k, _)| *k)
            .collect()
    }

    pub fn take_due(&mut self, now: u64) -> Vec<(ViewId, String)> {
        let keys = self.due(now);
        keys.into_iter()
            .filter_map(|k| self.take(k).map(|text| (k, text)))
            .collect()
    }

    pub fn take_all(&mut self) -> Vec<(ViewId, String)> {
        self.edited
            .drain()
            .map(|(k, (text, _))| (k, text))
            .collect()
    }

    pub fn next_wait_ms(&self, now: u64) -> Option<u64> {
        self.edited
            .values()
            .map(|(_, at)| (at + SAVE_AFTER_MS).saturating_sub(now))
            .min()
    }

    pub fn is_empty(&self) -> bool {
        self.edited.is_empty()
    }
}
