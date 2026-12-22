//! What file, output and diff cards show, kept from one derive to the next. A derive runs for each
//! streamed piece and each second of a running turn, and a card can hold thousands of lines.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use clerse_protocol::{ToolCall, View, ViewId, ViewItem, ViewKind};

use super::{Shown, uses_of};
use crate::state::Model;

/// A card's window and what it was made from: an equal item and equal calls make an equal card.
#[derive(Debug, Clone)]
struct Kept {
    item: ViewItem,
    uses: Vec<ToolCall>,
    shown: Shown,
}

/// The cards last derived, by View. One that is found keeps its lines' `Arc`, so whoever compares
/// them with those of the frame before reads none of them.
#[derive(Debug, Clone, Default)]
pub struct Bodies {
    kept: RefCell<HashMap<ViewId, Kept>>,
    /// Those asked for since the last [`sweep`](Self::sweep).
    asked: RefCell<HashSet<ViewId>>,
}

/// A cache says nothing about the state it is in.
impl PartialEq for Bodies {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Bodies {
    /// What View `v` shows: as kept, else as `make` gives it.
    pub fn of(&self, model: &Model, v: &View, make: impl FnOnce() -> Shown) -> Shown {
        // The others hold no lines.
        if !matches!(
            v.item.kind,
            ViewKind::File | ViewKind::Output | ViewKind::Diff
        ) {
            return make();
        }
        self.asked.borrow_mut().insert(v.id);
        // None: the message that made it is gone, which the card then says.
        let uses = uses_of(model, &v.item, v.call.as_ref()).unwrap_or_default();
        if let Some(k) = self.kept.borrow().get(&v.id)
            && k.item == v.item
            && k.uses.iter().eq(uses.iter().copied())
        {
            return k.shown.clone();
        }
        let shown = make();
        let kept = Kept {
            item: v.item.clone(),
            uses: uses.into_iter().cloned().collect(),
            shown: shown.clone(),
        };
        self.kept.borrow_mut().insert(v.id, kept);
        shown
    }

    /// Drops the cards nothing asked for since the last sweep.
    pub fn sweep(&self) {
        let asked = std::mem::take(&mut *self.asked.borrow_mut());
        self.kept.borrow_mut().retain(|id, _| asked.contains(id));
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.kept.borrow().len()
    }
}
