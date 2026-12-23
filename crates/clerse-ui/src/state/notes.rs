//! What the user wrote on a card (a note's text, the steps of a list) until the daemon has it.
//!
//! The newest text wins, in this app and at the daemon: it is laid over every copy of the card
//! that comes meanwhile, and sent again after a lost connection. Text of another window that it
//! writes over goes into a card of its own; two lists become one.

use super::unsent::{Made, What};
use super::*;
use clerse_protocol::{View, ViewId, ViewItem, ViewKind, ViewState};
use std::hash::{DefaultHasher, Hash, Hasher};

/// The text of a card that the daemon has not confirmed.
#[derive(Debug, Clone)]
pub(crate) struct Unsaved {
    project: ProjectId,
    /// The card's `created_at`.
    at: i64,
    text: String,
    /// What the text was made from, and what was sent of it since ([`mark`]s): a copy of the card
    /// with one of these is only older. Any other is by another window.
    known: Vec<u64>,
    /// Nothing is on its way with it: it goes out when the daemon tells of the card next.
    waits: bool,
}

/// A text by its hash.
fn mark(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

const TWO_WINDOWS: &str =
    "this note was changed in another window too: that text is in a note of its own";

impl Model {
    /// Card `id` reads `text` in this app from now on.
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

    /// [`Self::wrote`], and it goes to the daemon now, if the card is here to be sent.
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

    /// A `view.update` with `text` did not get to the daemon, or was refused.
    pub(super) fn not_saved(&mut self, id: ViewId, text: &str) {
        if let Some(u) = self.unsaved.get_mut(&id)
            && u.known.contains(&mark(text))
        {
            u.waits = true;
        }
    }

    /// `v`, a card as the daemon has it, with the text the user wrote on it since. What has to be
    /// sent for that is in `view_calls`.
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
            // Else two windows would go on correcting each other's order.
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

    /// `v` reads what the user wrote on it, which goes out if it waits for that.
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

    /// Card `v` has unsaved text here, and `other` was written on it elsewhere.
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

    /// The cards of the open workspace, as the daemon lists them.
    pub(super) fn list_views(&mut self, views: Vec<View>) {
        self.views = views.into_iter().map(|v| self.with_ours(v)).collect();
        self.views_rev += 1;
        // A note of its own that was not made: unless it was, and only the answer was lost.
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

    /// `call`, a `view.create`, was answered: `made`, or it has to be sent again.
    pub(super) fn other_text_answered(&mut self, call: &Call, made: bool) {
        let Some(i) = self.other_texts.iter().position(|(c, _)| c == call) else {
            return;
        };
        match made {
            true => drop(self.other_texts.remove(i)),
            false => self.other_texts[i].1 = false,
        }
    }

    /// The daemon has listed the cards of the open workspace.
    pub(crate) fn views_read(&self) -> bool {
        (self.project)
            .is_some_and(|project_id| self.listed.contains(&Call::ViewList { project_id }))
    }

    /// Card `m`, if it is here and no other that got its id.
    pub(crate) fn card(&self, m: Made) -> Option<&View> {
        (self.views.iter()).find(|v| v.id == m.id && v.created_at == m.at)
    }

    /// The texts the daemon has not confirmed, with their workspaces.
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

    /// An app that ended left `text` for card `view`. The cards are read ([`Self::views_read`]).
    pub(crate) fn note_again(&mut self, view: Made, text: String, known: Vec<u64>) -> Vec<Call> {
        let Some(mut v) = self.card(view).cloned() else {
            return vec![]; // it was deleted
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
