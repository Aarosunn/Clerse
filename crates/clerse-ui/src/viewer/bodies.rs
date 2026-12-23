use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use clerse_protocol::{ToolCall, View, ViewId, ViewItem, ViewKind};

use super::{Shown, uses_of};
use crate::state::Model;

#[derive(Debug, Clone)]
struct Kept {
    item: ViewItem,
    uses: Vec<ToolCall>,
    shown: Shown,
}

/// The cards last derived, by View. A card found here keeps its lines' `Arc`, so that comparing it
/// with the frame before reads no line.
#[derive(Debug, Clone, Default)]
pub struct Bodies {
    kept: RefCell<HashMap<ViewId, Kept>>,
    asked: RefCell<HashSet<ViewId>>,
}

impl PartialEq for Bodies {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Bodies {
    pub fn of(&self, model: &Model, v: &View, make: impl FnOnce() -> Shown) -> Shown {
        if !matches!(
            v.item.kind,
            ViewKind::File | ViewKind::Output | ViewKind::Diff
        ) {
            return make();
        }
        self.asked.borrow_mut().insert(v.id);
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

    pub fn sweep(&self) {
        let asked = std::mem::take(&mut *self.asked.borrow_mut());
        self.kept.borrow_mut().retain(|id, _| asked.contains(id));
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.kept.borrow().len()
    }
}
