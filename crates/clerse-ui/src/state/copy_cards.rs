use super::*;
use crate::canvas::changes::ChangedFiles;
use crate::derive::changed_files;
use crate::viewer::{create_call, cut, state_call};
use clerse_protocol::{
    CopyChat, CopyDiff, CopyDoing, CopyMerged, FolderCopy, View, ViewItem, ViewKind, ViewState,
};
use gpui::SharedString;
use std::sync::Arc;

const LONGEST_TITLE: usize = 200;
const MOST_IGNORED: usize = 200;
const BOTH_CHANGED: &str = "nothing is merged: both sides changed ";

#[derive(Default)]
pub(super) struct CopyCards(HashMap<String, CopyCard>);

#[derive(Default)]
pub(crate) struct CopyCard {
    pub(crate) shown: Option<Shown>,
    pub(crate) uncommitted: bool,
    pub(crate) note: Option<Note>,
    pub(crate) into: Option<String>,
    merged: Option<Merged>,
    read: Reading,
    merging: bool,
    coming: bool,
    gone: bool,
    missed_in_list: bool,
}

struct Merged {
    head: String,
    answer: CopyMerged,
}

impl Merged {
    fn is_all_there_is(&self, head: Option<&String>, uncommitted: Option<bool>) -> bool {
        self.answer.kept.is_some() && head == Some(&self.head) && uncommitted == Some(false)
    }
}

pub(crate) struct Shown {
    head: String,
    pub(crate) files: ChangedFiles,
    pub(crate) ignored: Arc<[SharedString]>,
    pub(crate) all_ignored_known: bool,
}

#[derive(Default, PartialEq)]
enum Reading {
    #[default]
    Wanted,
    Asked,
    Overtaken,
    Done,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Note {
    Newer,
    ChangedOnBothSides(Vec<usize>),
    Refused(String),
    Lost { head: String },
    Outdated(String),
}

pub(crate) enum HeldBack<'a> {
    Works(&'a CopyChat),
    Uncommitted,
    Nothing,
    AddedAlready,
    Doing(CopyDoing),
    NotConnected,
    Reading,
    NotRead(&'a str),
}

pub(crate) enum CopyStands<'a> {
    Merging,
    Merged(&'a CopyMerged),
    Gone,
    HeldBack(Vec<HeldBack<'a>>),
    Ready,
}

impl Note {
    fn holds_back(&self) -> bool {
        matches!(
            self,
            Self::Refused(_) | Self::ChangedOnBothSides(_) | Self::Lost { .. }
        )
    }
}

impl CopyCard {
    fn is_empty(&self) -> bool {
        (self.shown.as_ref()).is_some_and(|shown| shown.files.files.is_empty())
    }

    fn lost_at_this_head(&self) -> bool {
        match (&self.note, &self.shown) {
            (Some(Note::Lost { head }), Some(shown)) => *head == shown.head,
            _ => false,
        }
    }

    fn show(&mut self, diff: CopyDiff) {
        let moved = (self.shown.as_ref()).is_some_and(|shown| shown.head != diff.head);
        self.note = self.note.take().and_then(|note| match note {
            _ if moved => Some(Note::Newer),
            Note::Outdated(why) => Some(Note::Refused(why)),
            Note::ChangedOnBothSides(_) => None,
            same => Some(same),
        });
        let left_out = (diff.count as usize).saturating_sub(diff.files.len());
        self.uncommitted = diff.uncommitted.unwrap_or(self.uncommitted);
        self.read = Reading::Done;
        self.shown = Some(Shown {
            head: diff.head,
            files: ChangedFiles {
                files: changed_files(&diff.files),
                left_out,
            },
            all_ignored_known: diff.ignored.len() < MOST_IGNORED,
            ignored: diff.ignored.into_iter().map(SharedString::from).collect(),
        });
    }

    fn starts_afresh(&mut self) {
        self.looks_again();
        *self = Self {
            coming: self.coming,
            read: std::mem::take(&mut self.read),
            ..Self::default()
        };
    }

    fn looks_again(&mut self) {
        self.read = match self.read {
            Reading::Asked | Reading::Overtaken => Reading::Overtaken,
            _ => Reading::Wanted,
        };
    }

    fn listed(&mut self, copy: Option<&FolderCopy>) {
        let Some(copy) = copy else {
            self.missed_in_list = true;
            return;
        };
        if !self.merging && self.missed_in_list {
            self.starts_afresh();
        }
        self.uncommitted = copy.uncommitted.unwrap_or(self.uncommitted);
        if self.merging {
            return;
        }
        if let Some(merged) = &self.merged {
            if !merged.is_all_there_is(copy.head.as_ref(), copy.uncommitted) {
                self.looks_again();
            }
            return;
        }
        if self.gone {
            self.looks_again();
            return;
        }
        let moved = (self.shown.as_ref().zip(copy.head.as_ref()))
            .is_some_and(|(shown, head)| shown.head != *head);
        let may_be_solved = self.is_empty() || self.note.as_ref().is_some_and(Note::holds_back);
        let failed = matches!(self.read, Reading::Failed(_));
        if failed || may_be_solved && moved && self.read == Reading::Done {
            self.read = Reading::Wanted;
        }
    }

    fn answered(&mut self, result: &Result<Value, RpcError>) {
        if self.read == Reading::Overtaken {
            self.read = Reading::Wanted;
            return;
        }
        self.read = Reading::Done;
        match result {
            Ok(value) => match parse::<CopyDiff>(value.clone()) {
                Some(diff) => self.reads(diff),
                None => self.read = Reading::Failed("its changes are not readable".into()),
            },
            Err(e) if e.code == ErrorCode::NotFound => self.gone = self.merged.is_none(),
            Err(e) => self.read = Reading::Failed(e.message.clone()),
        }
    }

    fn reads(&mut self, diff: CopyDiff) {
        if let Some(merged) = &self.merged {
            let uncommitted = Some(diff.uncommitted.unwrap_or(false));
            if merged.is_all_there_is(Some(&diff.head), uncommitted) {
                return;
            }
        }
        if self.gone || self.merged.is_some() {
            self.starts_afresh();
        }
        self.show(diff);
    }

    fn refused(&mut self, e: &RpcError) {
        let shown = self.shown.as_ref();
        let clash = || {
            let names = e.message.strip_prefix(BOTH_CHANGED)?;
            let files = &shown?.files.files;
            let of = |name| files.iter().position(|f| f.path.as_ref() == name);
            names.split(", ").map(of).collect::<Option<Vec<_>>>()
        };
        self.note = Some(match e.code {
            ErrorCode::NotFound => {
                self.gone = true;
                return;
            }
            ErrorCode::Conflict => {
                self.read = Reading::Wanted;
                Note::Outdated(e.message.clone())
            }
            _ => clash().map_or_else(
                || Note::Refused(e.message.clone()),
                Note::ChangedOnBothSides,
            ),
        });
    }
}

impl CopyCards {
    pub(super) fn leave_canvas(&mut self) {
        self.0.clear();
    }

    pub(super) fn connection_lost(&mut self) {
        for card in self.0.values_mut() {
            card.read = Reading::Wanted;
            card.coming = false;
        }
    }

    pub(super) fn listed(&mut self, copies: &[FolderCopy]) {
        for (path, card) in &mut self.0 {
            let listed = copies.iter().find(|copy| copy.path == *path && !copy.gone);
            card.listed(listed);
        }
    }

    pub(super) fn any(&self) -> bool {
        !self.0.is_empty()
    }
}

pub(crate) fn copy_shown_in(item: &ViewItem) -> Option<&str> {
    let only_a_path = item.kind == ViewKind::Diff && item.tool_use_id.is_none();
    item.path.as_deref().filter(|_| only_a_path)
}

fn copy_item(branch: &str, path: &str) -> ViewItem {
    ViewItem {
        kind: ViewKind::Diff,
        title: cut(branch, LONGEST_TITLE),
        node_id: None,
        tool_use_id: None,
        path: Some(path.into()),
        text: None,
        media_type: None,
        data: None,
        versions: vec![],
    }
}

impl Model {
    fn cards_of_copies(&self) -> impl Iterator<Item = (&str, &View)> {
        (self.views.iter()).filter_map(|v| Some((copy_shown_in(&v.item)?, v)))
    }

    pub(crate) fn copy_card(&self, path: &str) -> Option<&CopyCard> {
        self.copy_cards.0.get(path)
    }

    pub(crate) fn open_copy_cards(&self) -> Vec<String> {
        let open = |(_, v): &(&str, &View)| v.state == ViewState::Open;
        let cards = self.cards_of_copies().filter(open);
        cards.map(|(path, _)| path.to_owned()).collect()
    }

    pub(crate) fn open_copy(&mut self, chat: NodeId, path: &str) -> (Option<ViewId>, Vec<Call>) {
        let held = self.cards_of_copies().find(|(of, _)| *of == path);
        if let Some((_, v)) = held {
            let calls = match v.state {
                ViewState::Open => vec![],
                _ => vec![state_call(v.id, ViewState::Open)],
            };
            return (Some(v.id), calls);
        }
        let copy = self.copies().find(|copy| copy.path == path);
        let branch = copy.map(crate::derive::branch_of);
        let (Some(project_id), Some(branch), true) = (self.project, branch, self.connected) else {
            return (None, vec![]);
        };
        let card = self.copy_cards.0.entry(path.to_owned()).or_default();
        if std::mem::replace(&mut card.coming, true) {
            return (None, vec![]);
        }
        let item = copy_item(&branch, path);
        (None, vec![create_call(project_id, chat, None, item)])
    }

    pub(crate) fn copies_to_read(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project.filter(|_| self.connected) else {
            return vec![];
        };
        let kept: HashSet<String> = (self.cards_of_copies())
            .filter(|(_, v)| v.state != ViewState::Closed)
            .map(|(path, _)| path.to_owned())
            .collect();
        (self.copy_cards.0).retain(|path, card| kept.contains(path) || card.merging || card.coming);
        let mut calls = vec![];
        for path in self.open_copy_cards() {
            let card = self.copy_cards.0.entry(path.clone()).or_default();
            if card.read == Reading::Wanted && !card.merging {
                card.read = Reading::Asked;
                calls.push(Call::CopyDiff { project_id, path });
            }
        }
        calls
    }

    pub(super) fn copy_answered(
        &mut self,
        call: &Call,
        result: &Result<Value, RpcError>,
    ) -> Option<Vec<Call>> {
        match call {
            Call::ViewCreate { item, .. } => {
                let path = copy_shown_in(item)?;
                self.copy_cards.0.get_mut(path)?.coming = false;
                None
            }
            Call::CopyDiff { path, .. } => {
                let Some(card) = self.copy_cards.0.get_mut(path) else {
                    return Some(vec![]);
                };
                card.answered(result);
                Some(vec![])
            }
            Call::CopyMerge { path, head, .. } => {
                let has_card = (self.cards_of_copies())
                    .any(|(of, v)| of == path && v.state != ViewState::Closed);
                let card = self.copy_cards.0.get_mut(path);
                let card = card.and_then(|card| std::mem::take(&mut card.merging).then_some(card));
                match (result, card) {
                    (Ok(value), Some(card)) => {
                        let answer = parse::<CopyMerged>(value.clone());
                        card.merged = Some(Merged {
                            head: head.clone(),
                            answer: answer.unwrap_or_else(|| CopyMerged {
                                commit: String::new(),
                                kept: None,
                            }),
                        });
                        return Some(vec![]);
                    }
                    (Ok(_), None) => return Some(vec![]),
                    (Err(e), Some(card)) if has_card => card.refused(e),
                    (Err(_), _) => return None,
                }
                Some(self.copies_request().into_iter().collect())
            }
            _ => None,
        }
    }

    pub(super) fn copy_merge_lost(&mut self, call: &Call) -> bool {
        let Call::CopyMerge { path, head, .. } = call else {
            return false;
        };
        let Some(card) = self.copy_cards.0.get_mut(path) else {
            return false;
        };
        card.merging = false;
        card.note = Some(Note::Lost { head: head.clone() });
        true
    }

    pub(crate) fn add_copy(&mut self, view: ViewId) -> Vec<Call> {
        let of_view = self.cards_of_copies().find(|(_, v)| v.id == view);
        let Some(path) = of_view.map(|(path, _)| path.to_owned()) else {
            return vec![];
        };
        let ready = matches!(self.copy_stands(&path), CopyStands::Ready);
        let (Some(project_id), true) = (self.project, ready) else {
            return vec![];
        };
        let Some(card) = self.copy_cards.0.get_mut(&path) else {
            return vec![];
        };
        let Some(head) = card.shown.as_ref().map(|shown| shown.head.clone()) else {
            return vec![];
        };
        card.merging = true;
        card.note = None;
        vec![Call::CopyMerge {
            project_id,
            path,
            head,
        }]
    }

    pub(crate) fn copy_goes_into(&mut self, path: &str, branch: Option<String>) -> bool {
        let Some(card) = self.copy_cards.0.get_mut(path) else {
            return false;
        };
        let changed = card.merged.is_none() && card.into != branch;
        if changed {
            card.into = branch;
        }
        changed
    }

    fn line_head(&self, reply: NodeId) -> NodeId {
        let mut at = self.in_chat(reply);
        while let Some(n) = self.message(at).filter(|n| !n.content.branch_head) {
            let Some(parent) = n.parent_id else { break };
            at = parent;
        }
        at
    }

    fn works_now(&self, chat: &CopyChat) -> bool {
        let mut replies = (self.nodes.iter()).filter(|n| n.status == NodeStatus::Streaming);
        chat.works_now || replies.any(|n| self.line_head(n.id) == chat.node_id)
    }

    pub(crate) fn copy_stands(&self, path: &str) -> CopyStands<'_> {
        let Some(card) = self.copy_card(path) else {
            return CopyStands::HeldBack(vec![HeldBack::Reading]);
        };
        if card.merging {
            return CopyStands::Merging;
        }
        if let Some(merged) = &card.merged {
            return CopyStands::Merged(&merged.answer);
        }
        let copy = self.copies().find(|copy| copy.path == path);
        if card.gone || copy.is_none() && self.copies_are_read() {
            return CopyStands::Gone;
        }
        if !self.connected {
            return CopyStands::HeldBack(vec![HeldBack::NotConnected]);
        }
        let chats = copy.iter().flat_map(|copy| &copy.chats);
        let works = chats.filter(|chat| self.works_now(chat)).take(1);
        let mut why: Vec<HeldBack> = works.map(HeldBack::Works).collect();
        why.extend(copy.and_then(|copy| copy.doing).map(HeldBack::Doing));
        if card.uncommitted {
            why.push(HeldBack::Uncommitted);
        }
        if why.is_empty() {
            match &card.read {
                Reading::Failed(no) => why.push(HeldBack::NotRead(no)),
                Reading::Done if !card.is_empty() => return CopyStands::Ready,
                Reading::Done if card.lost_at_this_head() => why.push(HeldBack::AddedAlready),
                Reading::Done => why.push(HeldBack::Nothing),
                Reading::Wanted | Reading::Asked | Reading::Overtaken => {
                    why.push(HeldBack::Reading);
                }
            }
        }
        CopyStands::HeldBack(why)
    }
}
