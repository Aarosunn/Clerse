//! What the user wrote on a card (a note's text, the steps of a list) until the daemon has it (ADR
//! 0036, "Texts on cards" and "Two windows with one card").

use super::unsent::{Made, What};
use super::*;
use clerse_protocol::{View, ViewId, ViewItem, ViewKind, ViewState};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Debug, Clone)]
pub(crate) struct Unsaved {
    project: ProjectId,
    at: i64,
    text: String,
    known: Vec<u64>,
    waits: bool,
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
        let here = |id: &NodeId| self.index_of(*id).is_some();
        let call = Call::ViewCreate {
            project_id: v.project_id,
            node_id: v.node_id.filter(here),
            linked_id: v.linked_id.filter(here),
            state: ViewState::Open,
            item: ViewItem {
                title: crate::viewer::note_name(&other),
                text: Some(other),
                ..v.item.clone()
            },
        };
        self.other_texts.push((call.clone(), true));
        self.view_calls.push(call);
        self.notice(TWO_WINDOWS.into());
    }

    pub(super) fn list_views(&mut self, views: Vec<View>) {
        self.views = views.into_iter().map(|v| self.with_ours(v)).collect();
        self.views_rev += 1;
        self.make_other_texts();
    }

    fn make_other_texts(&mut self) {
        let (views, open) = (&self.views, self.project);
        let calls = &mut self.view_calls;
        self.other_texts.retain_mut(|(call, out)| {
            let Call::ViewCreate {
                project_id, item, ..
            } = call
            else {
                return false;
            };
            if *out || Some(*project_id) != open {
                return true;
            }
            let there = views.iter().any(|v| v.item.text == item.text);
            if !there {
                *out = true;
                calls.push(call.clone());
            }
            !there
        });
    }

    pub(super) fn other_text_answered(&mut self, call: &Call, made: bool) {
        let Some(i) = self.other_texts.iter().position(|(c, _)| c == call) else {
            return;
        };
        match made {
            true => drop(self.other_texts.remove(i)),
            false => self.other_texts[i].1 = false,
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
        self.other_texts.iter().filter_map(|(call, _)| {
            let Call::ViewCreate {
                project_id,
                node_id,
                linked_id,
                item,
                ..
            } = call
            else {
                return None;
            };
            let made = |id: Option<NodeId>| Some(self.made(id?)?.1);
            let what = What::OtherText {
                node: made(*node_id),
                linked: made(*linked_id),
                item: item.clone(),
            };
            Some((*project_id, what))
        })
    }

    pub(crate) fn other_text_again(
        &mut self,
        node: Option<Made>,
        linked: Option<Made>,
        item: ViewItem,
    ) -> Vec<Call> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        let here = |made: Option<Made>| made.filter(|m| self.has(*m)).map(|m| m.id);
        let call = Call::ViewCreate {
            project_id,
            node_id: here(node),
            linked_id: here(linked),
            state: ViewState::Open,
            item,
        };
        self.other_texts.push((call, false));
        self.make_other_texts();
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
