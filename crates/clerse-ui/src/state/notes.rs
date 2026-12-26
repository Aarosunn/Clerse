//! What the user wrote on a card (a note's text, the steps of a list) until the daemon has it (ADR
//! 0036, "Texts on cards" and "Two windows with one card").

use super::unsent::{Made, What};
use super::*;
use clerse_protocol::{View, ViewId, ViewItem, ViewKind, ViewState};
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Debug, Clone)]
pub(crate) struct Unsaved {
    project: ProjectId,
    at: i64,
    text: String,
    known: Vec<u64>,
    waits: bool,
}

/// The other text of a note that two windows wrote, until it is in a note of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OtherText {
    note: Made,
    /// The newest card that was there before this note was asked for; none until the cards are read.
    newest: Option<ViewId>,
    stands: Vec<Made>,
    linked: Option<Made>,
    item: ViewItem,
}

#[derive(Debug, Clone)]
pub(super) struct Promised {
    project: ProjectId,
    text: OtherText,
    making: Making,
}

#[derive(Debug, Clone)]
enum Making {
    NotYet,
    Sent(Call),
    Failed(Call),
}

fn mark(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

const TWO_WINDOWS: &str =
    "this note was changed in another window too: that text is in a note of its own";
const CARD_CHANGED: &str =
    "not saved: this card was changed in another window in the meantime, please do it again";

fn card_changed(call: &Call, result: &Result<Value, RpcError>) -> Option<ViewId> {
    match (call, result) {
        (
            Call::ViewUpdate {
                view_id,
                item: Some(_),
                ..
            },
            Err(e),
        ) if e.code == ErrorCode::Conflict => Some(*view_id),
        _ => None,
    }
}

impl Model {
    pub(crate) fn wrote(&mut self, id: ViewId, text: &str) {
        if let Some(u) = self.unsaved.get_mut(&id) {
            u.text = text.into();
            return;
        }
        let Some(v) = self.views.iter().find(|v| v.id == id) else {
            return;
        };
        let was = v.item.text.as_deref().unwrap_or_default();
        if was != text {
            let new = Unsaved {
                project: v.project_id,
                at: v.created_at,
                text: text.into(),
                known: vec![mark(was)],
                waits: false,
            };
            self.unsaved.insert(id, new);
        }
    }

    pub(crate) fn note_text(&self, id: ViewId) -> Option<&str> {
        let v = self.views.iter().find(|v| v.id == id)?;
        let ours = self.unsaved.get(&id).filter(|u| u.at == v.created_at);
        ours.map(|u| u.text.as_str()).or(v.item.text.as_deref())
    }

    pub(crate) fn wrote_over(&mut self, id: ViewId, base: &str, text: &str) -> Vec<Call> {
        let other = (self.note_text(id))
            .filter(|t| *t != base && *t != text)
            .map(str::to_string);
        self.wrote(id, text);
        if let Some(other) = other
            && let Some(v) = self.views.iter().find(|v| v.id == id).cloned()
        {
            self.keep_both(&v, other);
        }
        std::mem::take(&mut self.view_calls)
    }

    pub(crate) fn saving(&mut self, id: ViewId, text: &str) {
        self.wrote(id, text);
        let here = self.views.iter().any(|v| v.id == id);
        if let Some(u) = self.unsaved.get_mut(&id) {
            u.waits = !here;
            if here {
                u.known.push(mark(text));
            }
        }
    }

    pub(super) fn after_another_card(&self, call: &Call, result: &Result<Value, RpcError>) -> bool {
        card_changed(call, result).is_some_and(|id| self.unsaved.contains_key(&id))
    }

    pub(super) fn card_refused(
        &mut self,
        call: &Call,
        result: &Result<Value, RpcError>,
        step: Option<&str>,
    ) -> Option<Vec<Call>> {
        card_changed(call, result)?;
        self.notice(match step {
            Some(what) => format!("cannot {what}: this card was changed in another window"),
            None => CARD_CHANGED.into(),
        });
        Some(self.read_cards_again(call))
    }

    pub(super) fn read_cards_again(&mut self, call: &Call) -> Vec<Call> {
        if let Call::ViewUpdate {
            view_id,
            item: Some(item),
            ..
        } = call
        {
            self.not_saved(*view_id, item.text.as_deref().unwrap_or_default());
        }
        self.project
            .map(|project_id| Call::ViewList { project_id })
            .into_iter()
            .collect()
    }

    pub(super) fn not_saved(&mut self, id: ViewId, text: &str) {
        if let Some(u) = self.unsaved.get_mut(&id)
            && u.known.contains(&mark(text))
        {
            u.waits = true;
        }
    }

    pub(super) fn with_ours(&mut self, mut v: View) -> View {
        let theirs = v.item.text.clone().unwrap_or_default();
        let Some(u) = (self.unsaved.get_mut(&v.id)).filter(|u| u.at == v.created_at) else {
            return v;
        };
        if u.text == theirs {
            self.unsaved.remove(&v.id);
            return v;
        }
        if !u.known.contains(&mark(&theirs)) {
            u.known.push(mark(&theirs));
            let has_ours = v.item.kind != ViewKind::Note
                && crate::viewer::steps_of_both(&theirs, &u.text) == theirs;
            if has_ours {
                self.unsaved.remove(&v.id);
                return v;
            }
            self.keep_both(&v, theirs);
        }
        self.lay_over(&mut v);
        v
    }

    fn lay_over(&mut self, v: &mut View) {
        let Some(u) = self.unsaved.get_mut(&v.id) else {
            return;
        };
        if v.item.kind == ViewKind::Note {
            v.item.title = crate::viewer::note_name_after(&v.item, &u.text);
        }
        v.item.text = Some(u.text.clone());
        if std::mem::take(&mut u.waits) {
            u.known.push(mark(&u.text));
            let call = crate::viewer::item_call(v.id, v.item.clone());
            self.view_calls.push(call);
        }
    }

    fn keep_both(&mut self, v: &View, other: String) {
        if v.item.kind != ViewKind::Note {
            if let Some(u) = self.unsaved.get_mut(&v.id) {
                u.text = crate::viewer::steps_of_both(&u.text, &other);
                u.waits = true;
            }
            return;
        }
        if other.trim().is_empty() {
            return;
        }
        let made = |id: NodeId| Some(self.made(id)?.1);
        let chat = v.node_id.and_then(|node| self.root_of(node));
        let section = crate::derive::kept_in(self.layout.as_ref(), v.id);
        let stands = [v.node_id, v.linked_id, chat, section, self.selected];
        let text = OtherText {
            note: v.into(),
            newest: None,
            stands: (stands.into_iter().flatten().filter_map(made)).collect(),
            linked: v.linked_id.and_then(made),
            item: ViewItem {
                title: crate::viewer::note_name(&other),
                text: Some(other),
                ..v.item.clone()
            },
        };
        self.other_texts.push(Promised {
            project: v.project_id,
            text,
            making: Making::NotYet,
        });
        let i = self.other_texts.len() - 1;
        self.ask_for_other_text(i);
        if self.views_read() {
            self.older_than_other_text(i);
        }
        self.notice(TWO_WINDOWS.into());
    }

    fn ask_for_other_text(&mut self, i: usize) {
        let Promised { project, text, .. } = &self.other_texts[i];
        if let Some(call) = self.other_text_call(*project, text) {
            self.view_calls.push(call.clone());
            self.other_texts[i].making = Making::Sent(call);
        }
    }

    fn older_than_other_text(&mut self, i: usize) {
        let Promised { text, making, .. } = &mut self.other_texts[i];
        if matches!(making, Making::Sent(_)) {
            let newest = (self.views.iter()).fold(text.note.id, |newest, v| newest.max(v.id));
            text.newest.get_or_insert(newest);
        }
    }

    fn other_text_call(&self, project_id: ProjectId, text: &OtherText) -> Option<Call> {
        let here = |made: &&Made| self.has(**made);
        Some(Call::ViewCreate {
            project_id,
            node_id: Some(text.stands.iter().find(here)?.id),
            linked_id: text.linked.as_ref().filter(here).map(|m| m.id),
            state: ViewState::Open,
            item: text.item.clone(),
        })
    }

    pub(super) fn list_views(&mut self, views: Vec<View>) {
        self.views = views;
        let ours: Vec<ViewId> = self.unsaved.keys().copied().collect();
        for id in ours {
            if let Some(i) = self.views.iter().position(|v| v.id == id) {
                self.views[i] = self.with_ours(self.views[i].clone());
            }
        }
        self.views_rev += 1;
        self.make_other_texts();
    }

    fn make_other_texts(&mut self) {
        let mut i = 0;
        while let Some(p) = self.other_texts.get(i) {
            if Some(p.project) != self.project {
                i += 1;
                continue;
            }
            if !matches!(p.making, Making::Sent(_)) {
                if let Some(note) = self.its_note(&p.text) {
                    self.other_text_made(i, note);
                    continue;
                }
                self.ask_for_other_text(i);
            }
            self.older_than_other_text(i);
            i += 1;
        }
    }

    fn its_note(&self, text: &OtherText) -> Option<ViewId> {
        let newest = self.newest_not_its_note(text)?;
        (self.views.iter())
            .find(|v| {
                v.id > newest && v.item.kind == ViewKind::Note && v.item.text == text.item.text
            })
            .map(|v| v.id)
    }

    fn other_text_made(&mut self, i: usize, note: ViewId) {
        let words = self.other_texts.remove(i).text.item.text;
        self.other_notes.push((words, note));
    }

    fn newest_not_its_note(&self, text: &OtherText) -> Option<ViewId> {
        let newest = (self.other_notes.iter())
            .filter(|(words, _)| *words == text.item.text)
            .fold(text.newest?, |newest, (_, note)| newest.max(*note));
        Some(newest)
    }

    pub(super) fn is_other_text(&self, call: &Call) -> bool {
        (self.other_texts.iter()).any(|p| match &p.making {
            Making::NotYet => false,
            Making::Sent(c) | Making::Failed(c) => c == call,
        })
    }

    pub(super) fn other_text_answered(&mut self, call: &Call, note: Option<ViewId>) {
        let sent = |p: &Promised| matches!(&p.making, Making::Sent(c) if c == call);
        let Some(i) = self.other_texts.iter().position(sent) else {
            return;
        };
        match note {
            Some(note) => self.other_text_made(i, note),
            None => self.other_texts[i].making = Making::Failed(call.clone()),
        }
    }

    pub(crate) fn views_read(&self) -> bool {
        (self.project)
            .is_some_and(|project_id| self.listed.contains(&Call::ViewList { project_id }))
    }

    pub(crate) fn card(&self, m: Made) -> Option<&View> {
        (self.views.iter()).find(|v| v.id == m.id && v.created_at == m.at)
    }

    pub(crate) fn notes_unsaved(&self) -> impl Iterator<Item = (ProjectId, What)> {
        self.unsaved.iter().map(|(&id, u)| {
            let what = What::Note {
                view: Made { id, at: u.at },
                text: u.text.clone(),
                known: u.known.clone(),
            };
            (u.project, what)
        })
    }

    pub(crate) fn other_texts_unsaved(&self) -> impl Iterator<Item = (ProjectId, What)> {
        self.other_texts.iter().map(|p| {
            let text = OtherText {
                newest: self.newest_not_its_note(&p.text),
                ..p.text.clone()
            };
            (p.project, What::OtherText(text))
        })
    }

    pub(crate) fn other_text_again(&mut self, text: OtherText) -> Vec<Call> {
        if let Some(project) = self.project
            && text.stands.iter().any(|m| self.has(*m))
        {
            self.other_texts.push(Promised {
                project,
                text,
                making: Making::NotYet,
            });
            self.make_other_texts();
        }
        std::mem::take(&mut self.view_calls)
    }

    pub(crate) fn note_again(&mut self, view: Made, text: String, known: Vec<u64>) -> Vec<Call> {
        let Some(mut v) = self.card(view).cloned() else {
            return vec![];
        };
        if v.item.text.as_ref() == Some(&text) {
            return vec![];
        }
        let more = self.unsaved.contains_key(&v.id);
        if more {
            self.keep_both(&v, text);
            self.lay_over(&mut v);
        } else {
            let new = Unsaved {
                project: v.project_id,
                at: v.created_at,
                text,
                known,
                waits: true,
            };
            self.unsaved.insert(v.id, new);
            v = self.with_ours(v);
        }
        if let Some(x) = self.views.iter_mut().find(|x| x.id == v.id) {
            *x = v;
        }
        std::mem::take(&mut self.view_calls)
    }
}
