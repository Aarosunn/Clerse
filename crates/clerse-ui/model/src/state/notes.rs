//! What the user wrote on a card (a note's text, the steps of a list) until the daemon has it (ADR
//! 0036, "Texts on cards" and "Two windows with one card").

use super::unsent::{Made, What};
use super::*;
use crate::undo::{Carried, Kind};
use clerse_protocol::{View, ViewId, ViewItem, ViewKind, ViewState};
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Debug, Clone)]
pub(crate) struct Unsaved {
    project: ProjectId,
    at: i64,
    text: String,
    known: Vec<u64>,
    on_daemon: u64,
    waits: bool,
}

/// The other text of a note that two windows wrote, until it is in a note of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OtherText {
    note: Made,
    stands: Vec<Made>,
    linked: Option<Made>,
    item: ViewItem,
    asked: Option<Asked>,
}

/// The `view.create` of an `OtherText` that may have reached the daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Asked {
    node: Option<NodeId>,
    linked: Option<NodeId>,
    newest_card_before: Option<ViewId>,
    made_for_others: Vec<Made>,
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
const WAITS_FOR_A_CHAT: &str = "this note was changed in another window too: that text is kept until there is a chat for its note";
const CARD_CHANGED: &str =
    "not saved: this card was changed in another window in the meantime, please do it again";

pub(super) fn card_changed(call: &Call, result: &Result<Value, RpcError>) -> Option<ViewId> {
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
                on_daemon: mark(was),
                waits: false,
            };
            self.unsaved.insert(id, new);
        }
    }

    pub fn note_text(&self, id: ViewId) -> Option<&str> {
        let v = self.views.iter().find(|v| v.id == id)?;
        let ours = self.unsaved.get(&id).filter(|u| u.at == v.created_at);
        ours.map(|u| u.text.as_str()).or(v.item.text.as_deref())
    }

    pub fn wrote_over(&mut self, id: ViewId, base: &str, text: &str) -> Vec<Call> {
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

    pub(super) fn card_refused(
        &mut self,
        call: &Call,
        result: &Result<Value, RpcError>,
        carried: Option<&Carried>,
    ) -> Option<Vec<Call>> {
        let id = card_changed(call, result)?;
        let answer_of_figure = self.figure_not_stored(call);
        match carried {
            Some(k) if k.kind == Kind::Action && !answer_of_figure => {
                self.cards_again.entry(id).or_insert(k.entry);
            }
            Some(Carried {
                kind: Kind::Step, ..
            })
            | None
                if self.unsaved.contains_key(&id) => {}
            _ => {
                if let Some(k) = carried {
                    self.undo.refuse(k);
                }
                let step = self.undo.take_refused();
                if !answer_of_figure {
                    self.notice(match step {
                        Some(what) => {
                            format!("cannot {what}: this card was changed in another window")
                        }
                        None => CARD_CHANGED.into(),
                    });
                }
            }
        }
        Some(self.read_cards_again(call))
    }

    fn change_cards_again(&mut self) {
        for (id, since) in std::mem::take(&mut self.cards_again) {
            let Some(now) = (self.views.iter().find(|v| v.id == id)).map(|v| v.item.clone()) else {
                self.undo.drop_card_changes(id, since);
                self.notice(CARD_CHANGED.into());
                continue;
            };
            let text = now.text.clone().unwrap_or_default();
            let calls = self.undo.change_card_again(id, since, now);
            if !calls.is_empty() {
                self.saving(id, &text);
            }
            self.view_calls.extend(calls);
        }
    }

    fn read_cards_again(&mut self, call: &Call) -> Vec<Call> {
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
        u.on_daemon = mark(&theirs);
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
        let item = ViewItem {
            title: crate::viewer::note_name(&other),
            text: Some(other),
            ..v.item.clone()
        };
        let has_a_chat = self.note_beside(v.project_id, v.into(), Some(v), item);
        self.notice(match has_a_chat {
            true => TWO_WINDOWS.into(),
            false => WAITS_FOR_A_CHAT.into(),
        });
    }

    pub(super) fn note_beside(
        &mut self,
        project: ProjectId,
        card: Made,
        still_there: Option<&View>,
        item: ViewItem,
    ) -> bool {
        let made = |id: NodeId| Some(self.made(id)?.1);
        let node = still_there.and_then(|v| v.node_id);
        let linked = still_there.and_then(|v| v.linked_id);
        let chat = node.and_then(|node| self.root_of(node));
        let section = crate::derive::kept_in(self.layout.as_ref(), card.id);
        let stands = [node, linked, chat, section, self.selected];
        let text = OtherText {
            note: card,
            stands: (stands.into_iter().flatten().filter_map(made)).collect(),
            linked: linked.and_then(made),
            item,
            asked: None,
        };
        self.other_texts.push(Promised {
            project,
            text,
            making: Making::NotYet,
        });
        let i = self.other_texts.len() - 1;
        let has_a_chat = self.ask_for_other_text(i);
        if self.views_read() {
            self.older_than_other_text(i);
        }
        has_a_chat
    }

    fn chat_for(&self, project: ProjectId, text: &OtherText) -> Option<NodeId> {
        if !text.stands.is_empty() {
            return Some(text.stands.iter().find(|m| self.has(**m))?.id);
        }
        let open = self.chat_roots().into_iter().map(|n| n.id);
        open.max().filter(|_| self.project == Some(project))
    }

    pub(super) fn ask_for_texts_that_had_no_chat(&mut self) {
        let waits = |p: &Promised| {
            Some(p.project) == self.project
                && p.text.stands.is_empty()
                && matches!(p.making, Making::NotYet)
        };
        let first = self.other_texts.iter().position(waits);
        if let Some(i) = first.filter(|_| self.views_read())
            && self.ask_for_other_text(i)
        {
            self.older_than_other_text(self.other_texts.len() - 1);
            self.ask_for_texts_that_had_no_chat();
        }
    }

    fn ask_for_other_text(&mut self, i: usize) -> bool {
        let Promised { project, text, .. } = &self.other_texts[i];
        let Some(node) = self.chat_for(*project, text) else {
            return false;
        };
        let linked = text.linked.filter(|m| self.has(*m));
        let asked = Asked {
            node: Some(node),
            linked: linked.map(|m| m.id),
            newest_card_before: None,
            made_for_others: vec![],
        };
        let call = Call::ViewCreate {
            project_id: *project,
            node_id: asked.node,
            linked_id: asked.linked,
            state: ViewState::Open,
            item: text.item.clone(),
        };
        self.view_calls.push(call.clone());
        let mut last_sent = self.other_texts.remove(i);
        last_sent.text.asked = Some(asked);
        last_sent.making = Making::Sent(call);
        self.other_texts.push(last_sent);
        true
    }

    fn older_than_other_text(&mut self, i: usize) {
        let Promised { text, making, .. } = &mut self.other_texts[i];
        if let (Making::Sent(_), Some(asked)) = (making, &mut text.asked) {
            let newest = (self.views.iter()).fold(text.note.id, |newest, v| newest.max(v.id));
            asked.newest_card_before.get_or_insert(newest);
        }
    }

    pub(super) fn list_views(&mut self, views: Vec<View>) {
        views.iter().for_each(|v| self.card_seen(v));
        self.views = views.into_iter().map(|v| self.with_picture(v)).collect();
        self.docked_cards_listed();
        let ours: Vec<ViewId> = self.unsaved.keys().copied().collect();
        for id in ours {
            if let Some(i) = self.views.iter().position(|v| v.id == id) {
                self.views[i] = self.with_ours(self.views[i].clone());
            }
        }
        self.views_rev += 1;
        self.figures_read();
        self.make_other_texts();
        self.change_cards_again();
    }

    pub(super) fn cards_differ(&self) -> bool {
        let mut others = self.other_texts.iter();
        !self.unsaved.is_empty()
            || !self.cards_again.is_empty()
            || others.any(|p| Some(p.project) == self.project)
    }

    pub(super) fn views_stand(&mut self) {
        for i in 0..self.views.len() {
            self.card_seen(&self.views[i].clone());
        }
        self.docked_cards_listed();
        self.figures_read();
    }

    fn make_other_texts(&mut self) {
        let mut i = 0;
        while let Some(p) = self.other_texts.get(i) {
            if Some(p.project) != self.project {
                i += 1;
                continue;
            }
            if !matches!(p.making, Making::Sent(_)) {
                if let Some(note) = self.its_note(&p.text).map(Made::from) {
                    self.other_text_made(i, note);
                    continue;
                }
                let is_last_now = self.ask_for_other_text(i);
                if is_last_now {
                    continue;
                }
            }
            self.older_than_other_text(i);
            i += 1;
        }
    }

    fn its_note(&self, text: &OtherText) -> Option<&View> {
        let asked = text.asked.as_ref()?;
        let newest = asked.newest_card_before?;
        let words = mark(text.item.text.as_deref().unwrap_or_default());
        self.views.iter().find(|v| {
            v.id > newest
                && v.item.kind == ViewKind::Note
                && (v.node_id, v.linked_id) == (asked.node, asked.linked)
                && self.on_daemon(v) == words
                && !self.other_notes.contains(&Made::from(*v))
        })
    }

    fn on_daemon(&self, v: &View) -> u64 {
        let ours = (self.unsaved.get(&v.id)).filter(|u| u.at == v.created_at);
        let shown = || mark(v.item.text.as_deref().unwrap_or_default());
        ours.map_or_else(shown, |u| u.on_daemon)
    }

    fn other_text_made(&mut self, i: usize, note: Made) {
        self.other_texts.remove(i);
        self.other_notes.push(note);
    }

    pub(super) fn is_other_text(&self, call: &Call) -> bool {
        (self.other_texts.iter()).any(|p| match &p.making {
            Making::NotYet => false,
            Making::Sent(c) | Making::Failed(c) => c == call,
        })
    }

    fn sent_other_texts(&self, call: &Call) -> impl DoubleEndedIterator<Item = usize> {
        let sent =
            move |i: &usize| matches!(&self.other_texts[*i].making, Making::Sent(c) if c == call);
        (0..self.other_texts.len()).filter(sent)
    }

    pub(super) fn other_text_answered(&mut self, call: &Call, note: Made) {
        let first = self.sent_other_texts(call).next();
        if let Some(i) = first {
            self.other_text_made(i, note);
        }
    }

    pub(super) fn other_text_lost(&mut self, call: &Call) {
        let first = self.sent_other_texts(call).next();
        if let Some(i) = first {
            self.other_texts[i].making = Making::Failed(call.clone());
        }
    }

    pub(super) fn other_text_refused(&mut self, call: &Call) {
        let first = self.sent_other_texts(call).next();
        self.other_text_not_made(first, call);
    }

    pub(super) fn other_text_never_sent(&mut self, call: &Call) {
        let last = self.sent_other_texts(call).next_back();
        self.other_text_not_made(last, call);
    }

    fn other_text_not_made(&mut self, i: Option<usize>, call: &Call) {
        if let Some(i) = i {
            self.other_texts[i].text.asked = None;
            self.other_texts[i].making = Making::Failed(call.clone());
        }
    }

    pub fn views_read(&self) -> bool {
        (self.project)
            .is_some_and(|project_id| self.listed.contains(&Call::ViewList { project_id }))
    }

    pub fn card(&self, m: Made) -> Option<&View> {
        (self.views.iter()).find(|v| v.id == m.id && v.created_at == m.at)
    }

    pub fn notes_unsaved(&self) -> impl Iterator<Item = (ProjectId, What)> {
        self.unsaved.iter().map(|(&id, u)| {
            let what = What::Note {
                view: Made { id, at: u.at },
                text: u.text.clone(),
                known: u.known.clone(),
            };
            (u.project, what)
        })
    }

    pub fn other_texts_unsaved(&self) -> impl Iterator<Item = (ProjectId, What)> {
        self.other_texts.iter().map(|p| {
            let mut text = p.text.clone();
            if let Some(asked) = &mut text.asked {
                asked.made_for_others = self.other_notes.clone();
            }
            (p.project, What::OtherText(text))
        })
    }

    pub fn other_text_again(&mut self, mut text: OtherText) -> Vec<Call> {
        if let Some(project) = self.project
            && (text.stands.is_empty() || self.chat_for(project, &text).is_some())
        {
            let asked = text.asked.iter_mut();
            for note in asked.flat_map(|a| std::mem::take(&mut a.made_for_others)) {
                if !self.other_notes.contains(&note) {
                    self.other_notes.push(note);
                }
            }
            self.other_texts.push(Promised {
                project,
                text,
                making: Making::NotYet,
            });
            self.make_other_texts();
        }
        std::mem::take(&mut self.view_calls)
    }

    pub fn note_again(&mut self, view: Made, text: String, known: Vec<u64>) -> Vec<Call> {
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
                on_daemon: mark(v.item.text.as_deref().unwrap_or_default()),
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
