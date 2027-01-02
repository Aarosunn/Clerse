use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clerse_protocol::{
    AttachmentInput, AttachmentKind, Call, ErrorCode, MachineId, Node, NodeId, ProjectId, RpcError,
    UploadId, View, ViewId, ViewItem,
};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use serde_json::Value;

use super::daemon::turn_from;
use super::{FarFile, FileAt, Model, sentence};
use crate::viewer::docked::Shows;
use crate::viewer::far::new_upload;
use crate::viewer::on_disk::live_file;
use crate::viewer::{is_docked, is_docked_on, item_call, path_up};

#[derive(Debug)]
pub struct DockedTurns {
    held: Vec<Held>,
    released: Vec<Call>,
    last_id: u64,
    cards_left: Vec<View>,
    to_do: UnboundedSender<ToDo>,
    pub work: Option<UnboundedReceiver<ToDo>>,
    to_upload: UnboundedSender<ToUpload>,
    pub uploads: Option<UnboundedReceiver<ToUpload>>,
    uploaded_again: Vec<Call>,
}

#[derive(Debug)]
pub struct ToUpload {
    pub turn: u64,
    pub machine: MachineId,
    files: Vec<AttachmentInput>,
}

impl ToUpload {
    pub fn files(self) -> impl Iterator<Item = Option<(UploadId, Arc<[u8]>)>> {
        self.files.into_iter().map(|file| {
            let bytes = match file.kind {
                AttachmentKind::Image => STANDARD.decode(&file.data).ok()?,
                _ => file.data.into_bytes(),
            };
            Some((file.upload?, bytes.into()))
        })
    }
}

#[derive(Debug)]
pub struct ToDo {
    pub turn: u64,
    pub view: ViewId,
    pub what: Work,
}

#[derive(Debug)]
pub enum Work {
    Read(PathBuf),
    ReadFar(FarFile),
    StoreBeside(ProjectId, Arc<str>),
}

#[derive(Debug)]
struct Held {
    id: u64,
    from: NodeId,
    call: Call,
    behind: Vec<Call>,
    cards: Vec<(ViewId, Step)>,
    uploads: bool,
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
        let (to_upload, uploads) = unbounded();
        DockedTurns {
            held: vec![],
            released: vec![],
            last_id: 0,
            cards_left: vec![],
            to_do,
            work: Some(work),
            to_upload,
            uploads: Some(uploads),
            uploaded_again: vec![],
        }
    }
}

impl Model {
    pub(crate) fn hold_for_docked_files(&mut self, calls: Vec<Call>) -> Vec<Call> {
        calls.into_iter().flat_map(|c| self.hold(c)).collect()
    }

    fn hold(&mut self, mut call: Call) -> Vec<Call> {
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
        let files = self.files_to_upload(&mut call);
        if cards.is_empty() && files.is_none() {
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
            uploads: files.is_some(),
        });
        if let Some((machine, files)) = files {
            let all = ToUpload {
                turn,
                machine,
                files,
            };
            drop(self.docked_turns.to_upload.unbounded_send(all));
        }
        let mut calls = vec![];
        for (view, file, shows) in cards {
            let what = match file {
                FileAt::Here(path) => Work::Read(path),
                FileAt::Far(file) => Work::ReadFar(file),
            };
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

    fn files_to_upload(&self, call: &mut Call) -> Option<(MachineId, Vec<AttachmentInput>)> {
        let machine = self.far_machine()?.clone();
        let Call::TurnSend { attachments, .. } = call else {
            return None;
        };
        for file in &mut *attachments {
            file.upload.get_or_insert_with(new_upload);
        }
        (!attachments.is_empty()).then(|| (machine, attachments.clone()))
    }

    pub fn files_uploaded(&mut self, turn: u64, done: Result<(), String>) -> Vec<Call> {
        let Some(i) = self.docked_turns.held.iter().position(|h| h.id == turn) else {
            return vec![];
        };
        match done {
            Ok(()) => {
                self.docked_turns.held[i].uploads = false;
                self.goes_when_ready(i)
            }
            Err(why) => self.docked_card_not_stored(i, &why),
        }
    }

    /// The daemon kept no upload of a message any more: they go once more, then the message.
    pub(super) fn upload_again(
        &mut self,
        req: u64,
        call: &Call,
        said: &Result<Value, RpcError>,
    ) -> Option<Vec<Call>> {
        let again = &mut self.docked_turns.uploaded_again;
        let was_again = again.iter().position(|c| c == call);
        if let Some(i) = was_again {
            again.remove(i);
        }
        let is_gone = matches!(said, Err(e) if e.code == ErrorCode::NoUpload);
        if !is_gone || was_again.is_some() || turn_from(call).is_none() {
            return None;
        }
        again.push(call.clone());
        self.undo.goes_again(req);
        self.turn_answered(call);
        Some(self.hold(call.clone()))
    }

    fn keeps_its_turn_at(&self, call: &Call) -> Option<NodeId> {
        match call {
            Call::ChatSetMode { node_id, .. } | Call::ChatClear { node_id } => Some(*node_id),
            _ => self.waits_at(call),
        }
    }

    fn docked_files_on(&self, from: NodeId) -> Vec<(ViewId, FileAt, Shows)> {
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
        let views = std::mem::take(&mut self.views);
        let current_ids: HashSet<_> = views.iter().map(|v| v.id).collect();
        self.docked_turns
            .cards_left
            .retain(|v| !current_ids.contains(&v.id));
        let left: Vec<_> = views
            .into_iter()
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

    pub fn docked_file_read(&mut self, turn: u64, view: ViewId, shows: Shows) -> Vec<Call> {
        let Some(i) = self.docked_turns.held.iter().position(|h| h.id == turn) else {
            return vec![];
        };
        let mut cards = self.views.iter().chain(&self.docked_turns.cards_left);
        let card = cards.find(|v| v.id == view).filter(|v| is_docked(v));
        let new = card.and_then(|v| {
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

    pub fn docked_file_late(&mut self, turn: u64, view: ViewId) -> Vec<Call> {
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
        self.docked_turns.held[i].cards.retain(|(v, _)| *v != view);
        self.goes_when_ready(i)
    }

    fn goes_when_ready(&mut self, i: usize) -> Vec<Call> {
        let turns = &mut self.docked_turns;
        if !turns.held[i].cards.is_empty() || turns.held[i].uploads {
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

    pub fn docked_card_stored_beside(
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

    pub(super) fn docked_turns_forget(&mut self, gone: &super::erase::Parts) {
        self.docked_turns.held.retain(|h| !gone.has(h.from));
    }

    pub(super) fn docked_turns_lost(&mut self) {
        self.docked_turns.uploaded_again.clear();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{model, project};
    use clerse_protocol::{Event, ViewKind, ViewState};

    #[test]
    fn a_send_skips_a_card_undocked_or_closed_while_its_file_is_read() {
        let send = Call::TurnSend {
            node_id: 1,
            prompt: "continue".into(),
            options: Default::default(),
            attachments: vec![],
            goes_on: true,
        };
        let docked = View {
            id: 7,
            project_id: 1,
            node_id: None,
            linked_id: Some(1),
            state: ViewState::Minimised,
            item: ViewItem {
                kind: ViewKind::File,
                title: "notes.md".into(),
                node_id: None,
                tool_use_id: None,
                path: Some("notes.md".into()),
                text: Some("saved text".into()),
                media_type: None,
                data: None,
                versions: vec![],
                data_bytes: None,
            },
            place: None,
            calls: vec![],
            plan: vec![],
            created_at: 0,
            updated_at: 0,
        };
        let switches: &[(&[ProjectId], &[ProjectId])] =
            &[(&[], &[]), (&[2], &[]), (&[2, 1], &[]), (&[2, 1], &[2])];
        for &(before, after) in switches {
            for (state, linked_id) in [(ViewState::Open, None), (ViewState::Closed, Some(1))] {
                let mut m = model();
                m.projects.push(project(2, "b"));
                m.apply(Event::ViewUpdated {
                    view: docked.clone(),
                });
                assert_eq!(m.hold_for_docked_files(vec![send.clone()]), []);
                let work = m.docked_turns.work.as_mut().unwrap().try_recv().unwrap();
                assert_eq!(work.view, docked.id);
                assert!(matches!(work.what, Work::Read(path) if path.ends_with("notes.md")));

                for &project in before {
                    m.open_project(project);
                }
                m.apply(Event::ViewUpdated {
                    view: View {
                        state,
                        linked_id,
                        ..docked.clone()
                    },
                });
                for &project in after {
                    m.open_project(project);
                }
                let calls = m.docked_file_read(work.turn, work.view, Shows::file("read text"));
                assert_eq!(
                    calls.as_slice(),
                    std::slice::from_ref(&send),
                    "state {state:?}, workspace switches before update {before:?}, after {after:?}"
                );
                assert_eq!(
                    m.hold_for_docked_files(calls).as_slice(),
                    std::slice::from_ref(&send)
                );
            }
        }
    }
}
