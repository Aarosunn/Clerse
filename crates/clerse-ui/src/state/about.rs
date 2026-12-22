//! A chat's description row (artifact `.cdesc`): saving what the owner typed, and "Let Claude
//! write it". The daemon enforces who may overwrite what (ADR 0014); this decides what to send.

use super::*;

/// The most characters a description holds (artifact `const MAX = 200`).
pub const DESCRIPTION_MAX: usize = 200;

/// What typing `typed` in the description field changes: the trimmed text cut to
/// [`DESCRIPTION_MAX`] characters, unless it is what is stored already (`None`: send nothing).
pub fn edited(stored: &str, typed: &str) -> Option<String> {
    let text: String = typed.trim().chars().take(DESCRIPTION_MAX).collect();
    let text = text.trim_end();
    (text != stored).then(|| text.to_owned())
}

impl Model {
    /// The description stored on chat root `root` ("" when it has none).
    pub fn description_of(&self, root: NodeId) -> &str {
        self.nodes
            .iter()
            .find(|n| n.id == root)
            .and_then(|n| n.content.description.as_deref())
            .unwrap_or_default()
    }

    /// A `chat.describe` for chat `root` is out and has not answered.
    pub fn rewriting(&self, root: NodeId) -> bool {
        self.describing.contains(&root)
    }

    /// The description field was closed with `typed`: the owner's `chat.update`, unless nothing
    /// changed. Offline it is not sent (nothing is kept for later).
    pub fn save_description(&mut self, root: NodeId, typed: &str) -> Vec<Call> {
        let Some(text) = edited(self.description_of(root), typed) else {
            return vec![];
        };
        if !self.connected {
            self.status = "not connected — description not saved".into();
            return vec![];
        }
        vec![Call::ChatUpdate {
            node_id: root,
            title: None,
            tab_named: None,
            description: Some(text),
            by: clerse_protocol::Author::Owner,
            collection: None,
            state: None,
        }]
    }

    /// "Let Claude write it": ask the daemon for a description of chat `root`. Nothing changes
    /// on screen but the note "Claude will rewrite" until it answers.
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

    /// The daemon refused `chat.describe` for `root`: the stored text stays as it is.
    pub(super) fn describe_refused(&mut self, root: NodeId, e: &RpcError) {
        self.describing.remove(&root);
        if e.code == ErrorCode::Busy {
            self.notice(format!("description kept as it is: {}", e.message));
        } else {
            self.refused(&Call::ChatDescribe { node_id: root }, e);
        }
    }
}
