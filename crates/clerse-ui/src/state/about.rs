//! A chat's description row: saving what the owner typed, and "Let Claude write it" (ADR 0014).

use super::*;

pub const DESCRIPTION_MAX: usize = 200;

pub(super) fn edited(stored: &str, typed: &str) -> Option<String> {
    let text: String = typed.trim().chars().take(DESCRIPTION_MAX).collect();
    let text = text.trim_end();
    (text != stored).then(|| text.to_owned())
}

fn about_call(root: NodeId, text: String) -> Call {
    Call::ChatUpdate {
        node_id: root,
        title: None,
        tab_named: None,
        description: Some(text),
        by: clerse_protocol::Author::Owner,
        collection: None,
        state: None,
    }
}

impl Model {
    pub fn description_of(&self, root: NodeId) -> &str {
        self.nodes
            .iter()
            .find(|n| n.id == root)
            .and_then(|n| n.content.description.as_deref())
            .unwrap_or_default()
    }

    pub(crate) fn heads_chat(&self, node: NodeId) -> bool {
        (self.index_of(node)).is_some_and(|i| self.nodes[i].is_chat())
    }

    pub(crate) fn description_confirmed(&self, root: NodeId) -> Option<String> {
        (!self.abouts.contains_key(&root)).then(|| self.description_of(root).to_owned())
    }

    pub(crate) fn owner_described_since(&self, root: NodeId, typed_on: &str, typed: &str) -> bool {
        let stored = self.description_of(root);
        let by = (self.index_of(root)).and_then(|i| self.nodes[i].content.described_by);
        by == Some(clerse_protocol::Author::Owner)
            && stored != typed_on
            && edited(stored, typed).is_some()
    }

    pub fn rewriting(&self, root: NodeId) -> bool {
        self.describing.contains(&root)
    }

    pub fn save_description(&mut self, root: NodeId, typed: &str) -> Vec<Call> {
        let Some(text) = edited(self.description_of(root), typed) else {
            return vec![];
        };
        if !self.connected {
            self.status = "not connected — description not saved".into();
            return vec![];
        }
        self.abouts.insert(root, (text.clone(), false));
        vec![about_call(root, text)]
    }

    pub(super) fn about_saved(&mut self, root: NodeId, text: &str) {
        if self.abouts.get(&root).is_some_and(|(t, _)| t == text) {
            self.abouts.remove(&root);
        }
    }

    pub(super) fn about_not_saved(&mut self, root: NodeId, text: &str) {
        if let Some((_, again)) = self.abouts.get_mut(&root).filter(|(t, _)| t == text) {
            *again = true;
        }
    }

    pub(super) fn abouts_again(&mut self) -> Vec<Call> {
        let mut all = std::mem::take(&mut self.abouts);
        let mut calls = vec![];
        all.retain(|&root, (text, again)| {
            if !*again || self.index_of(root).is_none() {
                return true;
            }
            if self.description_of(root) == text {
                return false;
            }
            *again = false;
            calls.push(about_call(root, text.clone()));
            true
        });
        self.abouts = all;
        calls
    }

    pub(crate) fn abouts_unsaved(&self) -> impl Iterator<Item = (NodeId, &str)> {
        self.abouts.iter().map(|(&root, (t, _))| (root, t.as_str()))
    }

    pub fn describe(&mut self, root: NodeId) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        if let Some(why) = self.lacks(root, Lack::Asides) {
            self.notice(why);
            return vec![];
        }
        if !self.describing.insert(root) {
            return vec![];
        }
        vec![Call::ChatDescribe { node_id: root }]
    }

    pub(super) fn describe_refused(&mut self, root: NodeId, e: &RpcError) {
        self.describing.remove(&root);
        if e.code == ErrorCode::Busy {
            self.notice(format!("description kept as it is: {}", e.message));
        } else {
            self.refused(&Call::ChatDescribe { node_id: root }, e);
        }
    }
}
