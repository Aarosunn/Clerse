use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use clerse_protocol::{Call, ErrorCode, Node, NodeId, ProjectId, RpcError, View, ViewId, ViewItem};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use serde_json::Value;

use super::daemon::turn_from;
use super::{Model, sentence};
use crate::viewer::docked::Shows;
use crate::viewer::on_disk::live_file;
use crate::viewer::{is_docked, is_docked_on, item_call, path_up};

#[derive(Debug)]
pub(crate) struct DockedTurns {
    held: Vec<Held>,
    released: Vec<Call>,
    last_id: u64,
    cards_left: Vec<View>,
    to_do: UnboundedSender<ToDo>,
    pub(crate) work: Option<UnboundedReceiver<ToDo>>,
}

#[derive(Debug)]
pub(crate) struct ToDo {
    pub turn: u64,
    pub view: ViewId,
    pub what: Work,
}

#[derive(Debug)]
pub(crate) enum Work {
    Read(PathBuf),
    StoreBeside(ProjectId, Arc<str>),
}

#[derive(Debug)]
struct Held {
    id: u64,
    from: NodeId,
    call: Call,
    behind: Vec<Call>,
    cards: Vec<(ViewId, Step)>,
}

#[derive(Debug, Clone)]
enum Step {
    Reads,
    Stores(Box<Call>, Shows),
    StoresBeside,
}

impl Default for DockedTurns {
    fn default() -> Self {
        let (to_do, work) = unbounded();
        DockedTurns {
            held: vec![],
            released: vec![],
            last_id: 0,
            cards_left: vec![],
            to_do,
            work: Some(work),
        }
    }
}

impl Model {
    pub(crate) fn hold_for_docked_files(&mut self, calls: Vec<Call>) -> Vec<Call> {
        calls.into_iter().flat_map(|c| self.hold(c)).collect()
    }

    fn hold(&mut self, call: Call) -> Vec<Call> {
        let released = &mut self.docked_turns.released;
        if let Some(i) = released.iter().position(|c| *c == call) {
            return vec![released.remove(i)];
        }
        if !self.connected {
            return vec![call];
        }
        let Some(from) = self.keeps_its_turn_at(&call) else {
            return vec![call];
        };
        let held = self.docked_turns.held.iter();
        if let Some(i) = held.map(|h| h.from).position(|n| self.one_window(n, from)) {
            self.docked_turns.held[i].behind.push(call);
            return vec![];
        }
        let brings = matches!(
            call,
            Call::TurnSend { .. } | Call::AsideBranch { .. } | Call::ShellTell { .. }
        );
        let cards = match brings {
            true => self.docked_files_on(from),
            false => vec![],
        };
        if cards.is_empty() {
            return vec![call];
        }
        self.docked_turns.last_id += 1;
        let turn = self.docked_turns.last_id;
        self.docked_turns.held.push(Held {
            id: turn,
            from,
            call,
            behind: vec![],
            cards: cards.iter().map(|(v, ..)| (*v, Step::Reads)).collect(),
        });
        let mut calls = vec![];
        for (view, path, shows) in cards {
            let what = Work::Read(path);
            let asked = shows == Shows::NothingYet
                && (self.docked_turns.to_do)
                    .unbounded_send(ToDo { turn, view, what })
                    .is_ok();
            if !asked {
                calls.extend(self.docked_file_read(turn, view, shows));
            }
        }
        self.hold_for_docked_files(calls)
    }

    fn keeps_its_turn_at(&self, call: &Call) -> Option<NodeId> {
        match call {
            Call::ChatSetMode { node_id, .. } | Call::ChatClear { node_id } => Some(*node_id),
            _ => self.waits_at(call),
        }
    }

    fn docked_files_on(&self, from: NodeId) -> Vec<(ViewId, PathBuf, Shows)> {
        let Some(project) = self.any_node(from).map(|n| n.project_id) else {
            return vec![];
        };
        let left = self.menu_nodes.get(&project).into_iter().flatten();
        let left: HashMap<NodeId, &Node> = left.map(|n| (n.id, n)).collect();
        let node = |id| self.message(id).or_else(|| left.get(&id).copied());
        let path = path_up(node, from);
        self.cards_of(project)
            .filter(|v| is_docked_on(&path, v))
            .filter_map(|v| Some((v.id, live_file(self, v)?, self.shown_on_card(v))))
            .collect()
    }

    fn cards_of(&self, project: ProjectId) -> impl Iterator<Item = &View> {
        let all = self.views.iter().chain(&self.docked_turns.cards_left);
        all.filter(move |v| v.project_id == project)
    }

    pub(super) fn leave_docked_cards(&mut self) {
        let views = std::mem::take(&mut self.views).into_iter();
        let left: Vec<_> = views
            .filter(|v| is_docked(v) && live_file(self, v).is_some())
            .collect();
        self.docked_turns.cards_left.extend(left);
    }

    pub(super) fn docked_cards_listed(&mut self) {
        let open = self.project;
        (self.docked_turns.cards_left).retain(|v| Some(v.project_id) != open);
    }

    pub(super) fn card_left_changed(&mut self, now: View) {
        let mut left = self.docked_turns.cards_left.iter_mut();
        if let Some(v) = left.find(|v| v.id == now.id) {
            *v = now;
        }
    }

    pub(crate) fn docked_file_read(&mut self, turn: u64, view: ViewId, shows: Shows) -> Vec<Call> {
        let Some(i) = self.docked_turns.held.iter().position(|h| h.id == turn) else {
            return vec![];
        };
        let mut cards = self.views.iter().chain(&self.docked_turns.cards_left);
        let new = cards.find(|v| v.id == view).and_then(|v| {
            let text = shows.text().map(ToString::to_string);
            (text.is_some() && text != v.item.text).then(|| ViewItem {
                text,
                tool_use_id: None,
                ..v.item.clone()
            })
        });
        let Some(item) = new else {
            return self.docked_card_done(i, view);
        };
        let update = item_call(view, item);
        self.docked_step(i, view, Step::Stores(Box::new(update.clone()), shows));
        vec![update]
    }

    pub(crate) fn docked_file_late(&mut self, turn: u64, view: ViewId) -> Vec<Call> {
        let mut cards = self.views.iter().chain(&self.docked_turns.cards_left);
        let card = cards.find(|v| v.id == view);
        let last = card.and_then(|v| self.docked_text(v));
        let shows = last.map_or(Shows::WhatItHeld, Shows::File);
        self.docked_file_read(turn, view, shows)
    }

    fn docked_step(&mut self, i: usize, view: ViewId, step: Step) {
        let mut cards = self.docked_turns.held[i].cards.iter_mut();
        if let Some(card) = cards.find(|(v, _)| *v == view) {
            card.1 = step;
        }
    }

    fn docked_card_done(&mut self, i: usize, view: ViewId) -> Vec<Call> {
        let turns = &mut self.docked_turns;
        turns.held[i].cards.retain(|(v, _)| *v != view);
        if !turns.held[i].cards.is_empty() {
            return vec![];
        }
        let Held { call, behind, .. } = turns.held.remove(i);
        turns.released.push(call.clone());
        std::iter::once(call).chain(behind).collect()
    }

    fn docked_store_of(&self, call: &Call) -> Option<(usize, ViewId, Shows)> {
        let shows = |step: &Step| match step {
            Step::Stores(update, shows) if **update == *call => Some(shows.clone()),
            _ => None,
        };
        let mut held = self.docked_turns.held.iter().enumerate();
        held.find_map(|(i, h)| {
            let mut cards = h.cards.iter();
            cards.find_map(|(view, step)| Some((i, *view, shows(step)?)))
        })
    }

    pub(super) fn is_for_a_docked_turn(&self, call: &Call) -> bool {
        self.docked_store_of(call).is_some()
    }

    pub(super) fn docked_card_answered(&mut self, call: &Call) -> Vec<Call> {
        match self.docked_store_of(call) {
            Some((i, view, _)) => self.docked_card_done(i, view),
            None => vec![],
        }
    }

    pub(super) fn docked_card_refused(
        &mut self,
        call: &Call,
        result: &Result<Value, RpcError>,
    ) -> Option<Vec<Call>> {
        let e = result.as_ref().err()?;
        let (i, view, shows) = self.docked_store_of(call)?;
        Some(match e.code {
            ErrorCode::Conflict => self.store_beside(i, view, &shows),
            ErrorCode::NotFound => self.docked_card_done(i, view),
            _ => self.docked_card_not_stored(i, &e.message),
        })
    }

    fn store_beside(&mut self, i: usize, view: ViewId, shows: &Shows) -> Vec<Call> {
        let mut cards = self.views.iter().chain(&self.docked_turns.cards_left);
        let project = cards.find(|v| v.id == view).map(|v| v.project_id);
        let (Some(project), Some(text)) = (project, shows.text()) else {
            return self.docked_card_done(i, view);
        };
        let turn = self.docked_turns.held[i].id;
        let what = Work::StoreBeside(project, text.clone());
        self.docked_step(i, view, Step::StoresBeside);
        match (self.docked_turns.to_do).unbounded_send(ToDo { turn, view, what }) {
            Ok(()) => vec![],
            Err(e) => self.docked_card_not_stored(i, &e.to_string()),
        }
    }

    pub(crate) fn docked_card_stored_beside(
        &mut self,
        turn: u64,
        view: ViewId,
        stored: Result<(), String>,
    ) -> Vec<Call> {
        let Some(i) = self.docked_turns.held.iter().position(|h| h.id == turn) else {
            return vec![];
        };
        match stored {
            Ok(()) => self.docked_card_done(i, view),
            Err(why) => self.docked_card_not_stored(i, &why),
        }
    }

    fn docked_card_not_stored(&mut self, i: usize, why: &str) -> Vec<Call> {
        self.notice(sentence(why));
        let Held { call, behind, .. } = self.docked_turns.held.remove(i);
        let (turns, rest): (Vec<_>, Vec<_>) =
            (behind.into_iter()).partition(|c| turn_from(c).is_some());
        self.give_back(std::iter::once(call).chain(turns).collect());
        rest
    }

    pub(super) fn docked_turns_lost(&mut self) {
        for h in std::mem::take(&mut self.docked_turns.held) {
            for call in std::iter::once(h.call).chain(h.behind) {
                self.lost_click(&call, false);
                self.on_send_failed(&call);
            }
        }
    }

    pub(super) fn docked_turns_kept(&self) -> impl Iterator<Item = &Call> {
        let held = self.docked_turns.held.iter();
        held.flat_map(|h| std::iter::once(&h.call).chain(&h.behind))
    }

    pub(super) fn turn_reads_cards(&self, at: NodeId) -> bool {
        let mut held = self.docked_turns.held.iter();
        held.any(|h| self.one_window(h.from, at))
    }
}
