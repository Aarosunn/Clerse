use super::*;
use crate::canvas::changes::ChangedFiles;
use crate::derive::changed_files;
use crate::viewer::{create_call, cut};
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
    press: Press,
    coming: bool,
    gone: bool,
    missed_in_list: bool,
    chat_worked: bool,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Press {
    #[default]
    No,
    Looks(ViewId),
    Looked(ViewId),
    LooksWhereItGoes(ViewId),
    Merges,
}

impl Press {
    fn can_be_taken_back_in(self) -> Option<ViewId> {
        match self {
            Self::Looks(card) | Self::Looked(card) | Self::LooksWhereItGoes(card) => Some(card),
            Self::No | Self::Merges => None,
        }
    }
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

#[derive(Default, Clone, PartialEq)]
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
    Changed,
    UnknownIfCommitted,
    NotRead(String),
    LostBefore,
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
    LooksAgain,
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

impl Shown {
    fn deletes_the_same_as(&self, diff: &CopyDiff) -> bool {
        let known = self.ignored.iter().map(AsRef::as_ref);
        self.head == diff.head
            && self.all_ignored_known == all_known(diff)
            && known.eq(diff.ignored.iter().map(String::as_str))
    }
}

fn all_known(diff: &CopyDiff) -> bool {
    diff.ignored.len() < MOST_IGNORED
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
            all_ignored_known: all_known(&diff),
            head: diff.head,
            files: ChangedFiles {
                files: changed_files(&diff.files),
                left_out,
            },
            ignored: diff.ignored.into_iter().map(SharedString::from).collect(),
        });
    }

    fn is_pressed(&self) -> bool {
        self.press != Press::No
    }

    fn is_read_now(&self) -> bool {
        matches!(self.read, Reading::Asked | Reading::Overtaken)
    }

    fn is_settled(&self) -> bool {
        self.gone || self.merged.is_some()
    }

    fn lets_go(&mut self, why: Note) {
        self.press = Press::No;
        self.note = Some(why);
    }

    fn starts_afresh(&mut self) {
        let was_pressed = self.is_pressed();
        self.looks_again();
        *self = Self {
            coming: self.coming,
            read: std::mem::take(&mut self.read),
            note: was_pressed.then_some(Note::Changed),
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
        let merges = self.press == Press::Merges;
        if !merges && self.missed_in_list {
            self.starts_afresh();
        }
        self.chat_worked |= copy.chats.iter().any(|chat| chat.works_now);
        let was_uncommitted = self.uncommitted;
        self.uncommitted = copy.uncommitted.unwrap_or(self.uncommitted);
        if self.is_pressed() {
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
        let is_clean_now = was_uncommitted && !self.uncommitted;
        if failed || (may_be_solved && moved || is_clean_now) && self.read == Reading::Done {
            self.read = Reading::Wanted;
        }
    }

    fn answered(&mut self, result: &Result<Value, RpcError>) {
        if self.read == Reading::Overtaken {
            self.read = Reading::Wanted;
            return;
        }
        self.read = Reading::Done;
        let was_pressed = matches!(self.press, Press::Looks(_));
        match result {
            Err(e) if was_pressed && e.code != ErrorCode::NotFound => {
                self.lets_go(Note::NotRead(e.message.clone()));
            }
            Ok(value) => match parse::<CopyDiff>(value.clone()) {
                Some(diff) => self.reads(diff),
                None => {
                    self.press = Press::No;
                    self.read = Reading::Failed("its changes are not readable".into());
                }
            },
            Err(e) if e.code == ErrorCode::NotFound => {
                self.press = Press::No;
                self.gone = self.merged.is_none();
            }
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
        if self.is_settled() {
            self.starts_afresh();
        }
        if let Press::Looks(card) = self.press {
            let shown = self.shown.as_ref();
            let is_same = shown.is_some_and(|shown| shown.deletes_the_same_as(&diff));
            match diff.uncommitted {
                Some(false) if is_same => self.press = Press::Looked(card),
                None if is_same => self.lets_go(Note::UnknownIfCommitted),
                _ => self.lets_go(Note::Changed),
            }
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
        for card in self.0.values_mut() {
            (card.press, card.coming) = (Press::No, false);
        }
        self.keep(|_| false);
    }

    fn keep(&mut self, is_kept: impl Fn(&str) -> bool) {
        self.0.retain(|path, card| {
            if is_kept(path) || card.press == Press::Merges || card.coming {
                return true;
            }
            card.starts_afresh();
            card.note = None;
            card.is_read_now()
        });
    }

    pub(super) fn connection_lost(&mut self) {
        for card in self.0.values_mut() {
            card.read = Reading::Wanted;
            card.coming = false;
            if card.is_pressed() && card.press != Press::Merges {
                card.lets_go(Note::LostBefore);
            }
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
        data_bytes: None,
    }
}

impl Model {
    pub(crate) fn cards_of_copies(&self) -> impl Iterator<Item = (&str, &View)> {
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

    pub(crate) fn new_copy_card(&mut self, chat: NodeId, path: &str) -> Vec<Call> {
        let copy = self.copies().find(|copy| copy.path == path);
        let branch = copy.map(crate::derive::branch_of);
        let (Some(project_id), Some(branch), true) = (self.project, branch, self.connected) else {
            return vec![];
        };
        let card = self.copy_cards.0.entry(path.to_owned()).or_default();
        if std::mem::replace(&mut card.coming, true) {
            return vec![];
        }
        let item = copy_item(&branch, path);
        vec![create_call(project_id, chat, None, item)]
    }

    pub(crate) fn copies_to_read(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project.filter(|_| self.connected) else {
            return vec![];
        };
        let kept: HashSet<String> = (self.cards_of_copies())
            .filter(|(_, v)| v.state != ViewState::Closed)
            .map(|(path, _)| path.to_owned())
            .collect();
        self.take_back_what_was_closed();
        self.copy_cards.keep(|path| kept.contains(path));
        if kept.is_empty() {
            return vec![];
        }
        let works: HashSet<String> = (self.copies())
            .filter(|copy| kept.contains(&copy.path))
            .filter(|copy| copy.chats.iter().any(|chat| self.works_now(chat)))
            .map(|copy| copy.path.clone())
            .collect();
        let open: HashSet<String> = self.open_copy_cards().into_iter().collect();
        let mut calls = vec![];
        for path in kept {
            let (works, is_open) = (works.contains(&path), open.contains(&path));
            let card = self.copy_cards.0.entry(path.clone()).or_default();
            card.chat_worked |= works;
            if card.is_pressed() {
                continue;
            }
            if !is_open || !works && std::mem::take(&mut card.chat_worked) {
                card.looks_again();
            }
            let may_ask = is_open && (!works || card.shown.is_none() || card.is_settled());
            if card.read == Reading::Wanted && may_ask {
                card.read = Reading::Asked;
                calls.push(Call::CopyDiff { project_id, path });
            }
        }
        calls
    }

    fn take_back_what_was_closed(&mut self) {
        let closed = |card: &ViewId| {
            let view = self.views.iter().find(|v| v.id == *card);
            view.is_none_or(|v| v.state == ViewState::Closed)
        };
        for card in self.copy_cards.0.values_mut() {
            if card.press.can_be_taken_back_in().filter(closed).is_some() {
                card.press = Press::No;
                card.looks_again();
            }
        }
    }

    pub(crate) fn look_at_copies_again(&mut self) {
        for path in self.open_copy_cards() {
            if let Some(card) = self.copy_cards.0.get_mut(&path)
                && !card.is_pressed()
            {
                card.looks_again();
            }
        }
    }

    pub(crate) fn copies_going_in(&mut self) -> Vec<String> {
        let mut going = vec![];
        for (path, card) in &mut self.copy_cards.0 {
            if let Press::Looked(view) = card.press {
                card.press = Press::LooksWhereItGoes(view);
                going.push(path.clone());
            }
        }
        going
    }

    pub(crate) fn merge_copy(&mut self, path: &str, into: Option<Option<String>>) -> Vec<Call> {
        if let Some(into) = into {
            self.copy_goes_into(path, into);
        }
        let is_free = self.held_back(path).is_empty();
        let is_listed = self.copies().any(|copy| copy.path == path);
        let Some(project_id) = self.project.filter(|_| self.connected) else {
            return vec![];
        };
        let Some(card) = self.copy_cards.0.get_mut(path) else {
            return vec![];
        };
        if !matches!(card.press, Press::LooksWhereItGoes(_)) {
            return vec![];
        }
        let is_ready = is_free && is_listed && !card.chat_worked && !card.is_empty();
        let head = card.shown.as_ref().map(|shown| shown.head.clone());
        let Some(head) = head.filter(|_| is_ready) else {
            card.lets_go(Note::Changed);
            return vec![];
        };
        card.press = Press::Merges;
        vec![Call::CopyMerge {
            project_id,
            path: path.to_owned(),
            head,
        }]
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
                let card = card.filter(|card| card.press == Press::Merges);
                match (result, card) {
                    (Ok(value), Some(card)) => {
                        card.press = Press::No;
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
                    (Err(e), Some(card)) => {
                        card.press = Press::No;
                        if !has_card {
                            return None;
                        }
                        card.refused(e);
                    }
                    (Err(_), None) => return None,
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
        card.lets_go(Note::Lost { head: head.clone() });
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
        card.press = Press::Looks(view);
        card.read = Reading::Asked;
        card.note = None;
        vec![Call::CopyDiff { project_id, path }]
    }

    pub(crate) fn copy_goes_into(&mut self, path: &str, branch: Option<String>) -> bool {
        let Some(card) = self.copy_cards.0.get_mut(path) else {
            return false;
        };
        let is_fixed = card.merged.is_some() || card.press == Press::Merges;
        let changed = !is_fixed && card.into != branch;
        if changed {
            if card.is_pressed() && card.into.is_some() {
                card.lets_go(Note::Changed);
            }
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

    fn held_back(&self, path: &str) -> Vec<HeldBack<'_>> {
        let copy = self.copies().find(|copy| copy.path == path);
        let chats = copy.iter().flat_map(|copy| &copy.chats);
        let works = chats.filter(|chat| self.works_now(chat)).take(1);
        let mut why: Vec<HeldBack> = works.map(HeldBack::Works).collect();
        why.extend(copy.and_then(|copy| copy.doing).map(HeldBack::Doing));
        if self.copy_card(path).is_some_and(|card| card.uncommitted) {
            why.push(HeldBack::Uncommitted);
        }
        why
    }

    pub(crate) fn copy_stands(&self, path: &str) -> CopyStands<'_> {
        let Some(card) = self.copy_card(path) else {
            return CopyStands::HeldBack(vec![HeldBack::Reading]);
        };
        if card.is_pressed() {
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
        let mut why = self.held_back(path);
        if why.is_empty() {
            let unsure = matches!(card.note, Some(Note::Lost { .. } | Note::Outdated(_)));
            let keeps_its_words = card.shown.is_some() && !card.is_empty() && !unsure;
            match &card.read {
                Reading::Done if card.chat_worked && keeps_its_words => {
                    return CopyStands::LooksAgain;
                }
                Reading::Failed(no) => why.push(HeldBack::NotRead(no)),
                Reading::Done if !card.is_empty() => return CopyStands::Ready,
                Reading::Done if card.lost_at_this_head() => why.push(HeldBack::AddedAlready),
                Reading::Done => why.push(HeldBack::Nothing),
                _ if keeps_its_words => return CopyStands::LooksAgain,
                Reading::Wanted | Reading::Asked | Reading::Overtaken => {
                    why.push(HeldBack::Reading);
                }
            }
        }
        CopyStands::HeldBack(why)
    }
}
