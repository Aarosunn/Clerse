use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use clerse_protocol::{ToolCall, View, ViewId, ViewItem, ViewKind};

use super::{Shown, uses_of, whole_of};
use crate::state::Model;

#[derive(Debug, Clone)]
struct Kept {
    item: ViewItem,
    uses: Vec<ToolCall>,
    whole: Option<Arc<str>>,
    shown: Shown,
}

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
        let uses = uses_of(model, &v.item, &v.calls).unwrap_or_default();
        let whole = whole_of(model, &v.item);
        if let Some(k) = self.kept.borrow().get(&v.id)
            && k.item == v.item
            && k.uses.iter().eq(uses.iter().copied())
            && k.whole.as_ref().map(Arc::as_ptr) == whole.map(Arc::as_ptr)
        {
            return k.shown.clone();
        }
        let shown = make();
        let kept = Kept {
            item: v.item.clone(),
            uses: uses.into_iter().cloned().collect(),
            whole: whole.cloned(),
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
