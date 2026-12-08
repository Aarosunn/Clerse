//! Undo / redo (V010-SPEC 3): one stack per surface; `u` undoes the newest action of the focused
//! surface, `ctrl-r` redoes it. An entry is data: the daemon calls that take the action back and
//! the ones that do it again (soft deletes and their restores, `chat.canvas`, `canvas.set` with the
//! layout before / after a move). Ids survive a soft delete, so an entry stays valid after any
//! number of undo / redo rounds. Pure: the model sends what `undo` / `redo` hand back.

use clerse_protocol::{Call, ProjectId};
use std::collections::HashMap;

/// Where an action happened. The canvas has one stack per workspace (each has its own canvas).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Surface {
    Canvas(ProjectId),
    Hub,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// For the status line ("undid <label>") or the Hub's toast ("Undid: <label>").
    pub label: String,
    pub undo: Vec<Call>,
    pub redo: Vec<Call>,
    /// Given by [`Undo::push`]: which entry an undo or redo in flight belongs to.
    id: u64,
}

impl Entry {
    pub fn new(label: impl Into<String>, undo: Vec<Call>, redo: Vec<Call>) -> Self {
        Entry {
            label: label.into(),
            undo,
            redo,
            id: 0,
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }
}

/// Entries kept per canvas; the oldest fall off.
const CAP: usize = 100;
/// Entries the Hub keeps (menu.js `hubPush`: 60).
pub const HUB_CAP: usize = 60;

fn cap(s: Surface) -> usize {
    match s {
        Surface::Hub => HUB_CAP,
        Surface::Canvas(_) => CAP,
    }
}

#[derive(Debug, Default)]
struct Stack {
    done: Vec<Entry>,
    undone: Vec<Entry>,
}

#[derive(Debug, Default)]
pub struct Undo {
    stacks: HashMap<Surface, Stack>,
    /// The last id given.
    ids: u64,
    /// Calls an undo or redo sent, with their entry's id, until the daemon answers them
    /// ([`Undo::sent`], [`Undo::settle`]).
    in_flight: Vec<(Call, u64)>,
}

impl Undo {
    /// A new action: it is the next to undo, and the redo list is void.
    pub fn push(&mut self, s: Surface, mut e: Entry) {
        self.ids += 1;
        e.id = self.ids;
        let st = self.stacks.entry(s).or_default();
        st.undone.clear();
        st.done.push(e);
        if st.done.len() > cap(s) {
            st.done.remove(0);
        }
    }

    /// `calls` went out as the undo or redo of entry `id` (as sent: the caller may have
    /// rewritten the entry's calls).
    pub fn sent(&mut self, id: u64, calls: &[Call]) {
        self.in_flight.extend(calls.iter().map(|c| (c.clone(), id)));
    }

    /// The daemon answered `call`. Returns whether it was an undo or a redo ([`Undo::sent`]); if
    /// it was and the daemon `refused` it, its entry is dropped from either list: the step did
    /// not happen, and taking it back or doing it again would act on a state that is not there.
    pub fn settle(&mut self, call: &Call, refused: bool) -> bool {
        let Some(i) = self.in_flight.iter().position(|(c, _)| c == call) else {
            return false;
        };
        let (_, id) = self.in_flight.remove(i);
        if refused {
            for st in self.stacks.values_mut() {
                st.done.retain(|e| e.id != id);
                st.undone.retain(|e| e.id != id);
            }
        }
        true
    }

    /// No call in flight will be answered (the socket closed): each undo or redo still waiting
    /// is settled as refused ([`Undo::settle`]), as it may or may not have happened.
    pub fn drop_in_flight(&mut self) {
        while let Some((call, _)) = self.in_flight.first().cloned() {
            self.settle(&call, true);
        }
    }

    /// Take back the newest action of `s`; the caller sends `entry.undo`.
    pub fn undo(&mut self, s: Surface) -> Option<&Entry> {
        let st = self.stacks.get_mut(&s)?;
        let e = st.done.pop()?;
        st.undone.push(e);
        st.undone.last()
    }

    /// Do the newest undone action of `s` again; the caller sends `entry.redo`.
    pub fn redo(&mut self, s: Surface) -> Option<&Entry> {
        let st = self.stacks.get_mut(&s)?;
        let e = st.undone.pop()?;
        st.done.push(e);
        st.done.last()
    }

    /// The daemon refused `call`: drop the newest entry (on any surface) that `call` did, so `u`
    /// does not take back an action that never happened.
    pub fn forget(&mut self, call: &Call) {
        for st in self.stacks.values_mut() {
            if let Some(i) = st.done.iter().rposition(|e| e.redo.contains(call)) {
                st.done.remove(i);
                return;
            }
        }
    }

    /// The daemon's answer to `call` says what taking it back needs (`collection.delete` answers
    /// with the workspaces it moved): it becomes the undo of the newest entry `call` did, on any
    /// surface, taken back or not.
    pub fn amend(&mut self, call: &Call, undo: Vec<Call>) {
        for st in self.stacks.values_mut() {
            let mut entries = st.done.iter_mut().rev().chain(st.undone.iter_mut().rev());
            if let Some(e) = entries.find(|e| e.redo.contains(call)) {
                e.undo = undo;
                return;
            }
        }
    }

    pub fn can_undo(&self, s: Surface) -> bool {
        self.stacks.get(&s).is_some_and(|st| !st.done.is_empty())
    }

    pub fn can_redo(&self, s: Surface) -> bool {
        self.stacks.get(&s).is_some_and(|st| !st.undone.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn del(id: i64) -> Entry {
        Entry::new(
            "delete branch",
            vec![Call::NodeRestore { node_id: id }],
            vec![Call::NodeDelete { node_id: id }],
        )
    }

    #[test]
    fn undo_and_redo_walk_one_surface_in_order() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        assert!(u.undo(c).is_none() && u.redo(c).is_none());
        u.push(c, del(1));
        u.push(c, del(2));
        assert_eq!(u.undo(c).unwrap().undo, [Call::NodeRestore { node_id: 2 }]);
        assert_eq!(u.undo(c).unwrap().undo, [Call::NodeRestore { node_id: 1 }]);
        assert!(u.undo(c).is_none(), "nothing left");
        assert_eq!(u.redo(c).unwrap().redo, [Call::NodeDelete { node_id: 1 }]);
        assert_eq!(u.redo(c).unwrap().redo, [Call::NodeDelete { node_id: 2 }]);
        assert!(u.redo(c).is_none());
        // Undo after redo sends the restore again: the ids are the same (soft delete).
        assert_eq!(u.undo(c).unwrap().undo, [Call::NodeRestore { node_id: 2 }]);
    }

    #[test]
    fn surfaces_and_workspaces_have_their_own_stacks() {
        let mut u = Undo::default();
        u.push(Surface::Canvas(1), del(1));
        u.push(Surface::Hub, del(9));
        assert!(u.undo(Surface::Canvas(2)).is_none(), "another workspace");
        assert_eq!(
            u.undo(Surface::Hub).unwrap().redo,
            [Call::NodeDelete { node_id: 9 }]
        );
        assert!(u.can_undo(Surface::Canvas(1)));
    }

    #[test]
    fn a_new_action_voids_redo_and_the_stack_is_capped() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        u.push(c, del(1));
        u.undo(c);
        assert!(u.can_redo(c));
        u.push(c, del(2));
        assert!(!u.can_redo(c), "redo is void after a new action");
        for i in 0..(CAP as i64 + 5) {
            u.push(c, del(i));
        }
        let mut n = 0;
        while u.undo(c).is_some() {
            n += 1;
        }
        assert_eq!(n, CAP);
    }

    #[test]
    fn a_refused_call_forgets_its_entry() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        u.push(c, del(1));
        u.push(c, del(2));
        u.forget(&Call::NodeDelete { node_id: 1 });
        assert_eq!(u.undo(c).unwrap().redo, [Call::NodeDelete { node_id: 2 }]);
        assert!(u.undo(c).is_none(), "entry 1 is gone");
    }

    /// H8b: the Hub keeps 60 (menu.js `hubPush`), the oldest dropped; a canvas keeps its own
    /// [`CAP`].
    #[test]
    fn the_hub_keeps_sixty_entries() {
        let mut u = Undo::default();
        for i in 0..(HUB_CAP as i64 + 1) {
            u.push(Surface::Hub, del(i));
        }
        let mut last = None;
        let mut n = 0;
        while let Some(e) = u.undo(Surface::Hub) {
            last = Some(e.redo.clone());
            n += 1;
        }
        assert_eq!(n, HUB_CAP);
        assert_eq!(
            last.unwrap(),
            [Call::NodeDelete { node_id: 1 }],
            "0 fell off"
        );
    }

    /// H8b: an undo or redo the daemon refuses drops its entry, from whichever list it is in;
    /// one it answers keeps it. A call no step sent is not a step.
    #[test]
    fn a_refused_step_drops_its_entry() {
        let mut u = Undo::default();
        let h = Surface::Hub;
        u.push(h, del(1));
        u.push(h, del(2));
        let id = u.undo(h).unwrap().id();
        u.sent(id, &[Call::NodeRestore { node_id: 2 }]);
        assert!(!u.settle(&Call::NodeRestore { node_id: 7 }, true));
        assert!(u.settle(&Call::NodeRestore { node_id: 2 }, true));
        assert!(!u.can_redo(h), "the refused undo is gone");
        assert_eq!(u.undo(h).unwrap().redo, [Call::NodeDelete { node_id: 1 }]);
        // A redo answered: the entry stays, and its call is no longer in flight.
        let id = u.redo(h).unwrap().id();
        u.sent(id, &[Call::NodeDelete { node_id: 1 }]);
        assert!(u.settle(&Call::NodeDelete { node_id: 1 }, false));
        assert!(!u.settle(&Call::NodeDelete { node_id: 1 }, true));
        assert!(u.can_undo(h));
    }

    /// H2b review: the daemon's answer can say what the undo must send (`collection.delete`
    /// answers with the workspaces it moved); it replaces the entry's undo, taken back or not.
    #[test]
    fn an_answer_amends_the_undo_of_the_entry_its_call_did() {
        let mut u = Undo::default();
        let h = Surface::Hub;
        let restore = |ids: Vec<i64>| Call::CollectionRestore {
            collection_id: 2,
            project_ids: ids,
        };
        let delete = Call::CollectionDelete { collection_id: 2 };
        u.push(
            h,
            Entry::new("delete", vec![restore(vec![1])], vec![delete.clone()]),
        );
        u.push(h, del(9));
        u.amend(&delete, vec![restore(vec![1, 4])]);
        u.undo(h);
        assert_eq!(u.undo(h).unwrap().undo, [restore(vec![1, 4])]);
        // Already taken back (the answer came after `u`): the redo's next undo has it.
        u.amend(&delete, vec![restore(vec![4])]);
        u.redo(h);
        assert_eq!(u.undo(h).unwrap().undo, [restore(vec![4])]);
        // A call no entry did changes nothing.
        u.amend(&Call::CollectionDelete { collection_id: 7 }, vec![]);
        assert_eq!(u.redo(h).unwrap().undo, [restore(vec![4])]);
    }
}
