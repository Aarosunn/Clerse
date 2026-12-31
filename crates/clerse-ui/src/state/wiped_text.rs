use super::erase::Parts;
use super::unsent::{Made, Unsent};
use super::*;
use clerse_protocol::{ChatNodes, WaitingWipe};
use serde::Deserialize;

const LOOK_AGAIN_MS: u64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Waits,
    Nodes,
    NotFound,
    Back,
}

#[derive(Debug)]
struct Text {
    parts: Parts,
    erase_at: i64,
    stage: Stage,
    is_kept: bool,
}

#[derive(Default)]
pub(super) struct WipedText {
    of: HashMap<NodeId, Text>,
    asked: Option<u64>,
    changed: bool,
}

impl WipedText {
    pub(super) fn connection_lost(&mut self) {
        self.asked = None;
        for text in self.of.values_mut() {
            if matches!(text.stage, Stage::Nodes | Stage::NotFound) {
                text.stage = Stage::Waits;
            }
        }
    }

    pub(super) fn list_failed(&mut self) {
        for text in self.of.values_mut() {
            if text.stage == Stage::NotFound {
                text.stage = Stage::Waits;
            }
        }
    }

    pub(super) fn chat_is_back(&mut self, chat: NodeId) {
        if let Some(text) = self.of.get_mut(&chat) {
            text.stage = Stage::Back;
            self.changed = true;
        }
    }

    pub(super) fn is_forgotten(&mut self, gone: &Parts) {
        self.of.retain(|chat, _| !gone.has(*chat));
    }
}

fn stage_after(look: &Result<Value, RpcError>, chat: NodeId, made: Option<i64>) -> Stage {
    let nodes = match look {
        Err(e) if e.code == ErrorCode::NotFound => return Stage::NotFound,
        Err(_) => return Stage::Waits,
        Ok(value) => ChatNodes::deserialize(value).map(|chat| chat.nodes),
    };
    let first = nodes.unwrap_or_default().into_iter().find(|n| n.id == chat);
    match first {
        Some(n) if made.is_none_or(|at| at == n.created_at) => Stage::Back,
        Some(_) => Stage::NotFound,
        None => Stage::Waits,
    }
}

impl Model {
    pub(super) fn text_waits_with(&mut self, project: ProjectId, chat: NodeId) {
        let mut parts = self.parts_of(project, chat, false);
        parts.sent.clear();
        let texts = &mut self.erasing.texts;
        let was = texts.of.remove(&chat);
        let is_kept = was.as_ref().is_some_and(|text| text.is_kept);
        for (node, at) in was.into_iter().flat_map(|text| text.parts.made) {
            let known = parts.made.entry(node).or_default();
            *known = known.or(at);
        }
        let text = Text {
            parts,
            erase_at: 0,
            stage: Stage::Waits,
            is_kept,
        };
        texts.of.insert(chat, text);
        texts.changed = true;
    }

    pub(crate) fn learn_text_of_wiped(&mut self, found: &[Unsent]) {
        for u in found {
            let (Some(chat), Some(project), Some(node)) = (u.wiped, u.project, u.node) else {
                continue;
            };
            let of = &self.erasing.texts.of;
            if of.get(&chat.id).is_none_or(|t| t.stage == Stage::Back) {
                self.text_waits_with(project.id, chat.id);
            }
            if let Some(text) = self.erasing.texts.of.get_mut(&chat.id) {
                let made = [chat, node].map(|m| (m.id, Some(m.at)));
                text.parts.made.extend(made);
            }
            self.ask_for_wipes_again();
        }
    }

    pub(crate) fn mark_text_of_wiped(&mut self, all: &mut [Unsent]) {
        let mut texts = std::mem::take(&mut self.erasing.texts.of);
        for text in texts.values_mut() {
            text.is_kept = false;
        }
        let mut wiped: Vec<_> = (texts.iter_mut())
            .filter(|(chat, text)| text.stage != Stage::Back && self.index_of(**chat).is_none())
            .collect();
        for u in all {
            u.wiped = None;
            let of = wiped.iter_mut().find(|(_, text)| text.parts.has_text(u));
            let Some((chat, text)) = of else { continue };
            text.is_kept = true;
            let own = u.node.filter(|n| n.id == **chat).map(|n| n.at);
            let at = text.parts.made.get(chat).copied().flatten().or(own);
            u.wiped = at.map(|at| Made { id: **chat, at });
        }
        self.erasing.texts.of = texts;
    }

    pub(crate) fn take_text_marks_changed(&mut self) -> bool {
        std::mem::take(&mut self.erasing.texts.changed)
    }

    pub(crate) fn wiped_text_request(&mut self, now_ms: u64, unix_ms: i64) -> Option<Call> {
        let texts = self.erasing.texts.of.values();
        let kept = texts.filter(|t| t.is_kept && t.stage != Stage::Back);
        let earliest = kept.map(|t| t.erase_at).min()?;
        if !self.listens() {
            return None;
        }
        if let Some(call) = self.wipes_request() {
            self.erasing.texts.asked = Some(now_ms);
            return Some(call);
        }
        let asked = *self.erasing.texts.asked.get_or_insert(now_ms);
        if earliest > unix_ms || now_ms < asked + LOOK_AGAIN_MS {
            return None;
        }
        self.erasing.texts.asked = Some(now_ms);
        Some(self.list_for_a_check())
    }

    pub(super) fn wiped_text_listed(&mut self, waiting: &[WaitingWipe]) {
        for w in waiting {
            let of = &self.erasing.texts.of;
            if of.get(&w.node_id).is_none_or(|t| t.stage == Stage::Back) {
                self.text_waits_with(w.project_id, w.node_id);
            }
            if let Some(text) = self.erasing.texts.of.get_mut(&w.node_id) {
                (text.stage, text.erase_at) = (Stage::Waits, w.erase_at);
            }
        }
        let waits = |chat: NodeId| waiting.iter().any(|w| w.node_id == chat);
        let mut texts = std::mem::take(&mut self.erasing.texts.of);
        texts.retain(|chat, text| text.is_kept || text.stage == Stage::Back || waits(*chat));
        for (&node_id, text) in texts.iter_mut().filter(|(chat, _)| !waits(**chat)) {
            if self.index_of(node_id).is_some() {
                text.stage = Stage::Back;
            } else if text.stage == Stage::Waits {
                text.stage = Stage::Nodes;
                self.view_calls.push(Call::ChatNodes { node_id });
            }
        }
        let is_erased =
            |chat: &NodeId, text: &mut Text| text.stage == Stage::NotFound && !waits(*chat);
        let erased: Vec<_> = texts.extract_if(is_erased).collect();
        self.erasing.texts.of = texts;
        for (chat, mut text) in erased {
            self.add_deleted(&mut text.parts, chat);
            self.forget(text.parts);
        }
    }

    pub(super) fn wiped_text_looked_up(&mut self, chat: NodeId, look: &Result<Value, RpcError>) {
        let text = self.erasing.texts.of.get_mut(&chat);
        let Some(text) = text.filter(|t| t.stage == Stage::Nodes) else {
            return;
        };
        let made = text.parts.made.get(&chat).copied().flatten();
        match stage_after(look, chat, made) {
            Stage::Back => self.erasing.texts.chat_is_back(chat),
            stage => {
                text.stage = stage;
                if stage == Stage::NotFound {
                    let list = self.list_for_a_check();
                    self.view_calls.push(list);
                }
            }
        }
    }
}
