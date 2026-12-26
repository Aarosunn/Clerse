//! Which chats stand on a canvas (ADR 0043). A chat counts once, with its branches and cards.

use clerse_protocol::{CanvasFull, NodeId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OnCanvas {
    pub(crate) chat: NodeId,
    pub(crate) used_at: i64,
    pub(crate) pinned: bool,
    pub(crate) busy: bool,
    pub(crate) looked_at: bool,
}

impl OnCanvas {
    fn may_leave(&self) -> bool {
        !(self.pinned || self.busy || self.looked_at)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Room {
    Made { leave: Vec<NodeId> },
    Full(CanvasFull),
}

fn why_they_stay(stay: &[OnCanvas]) -> CanvasFull {
    let mut full = CanvasFull::default();
    for c in stay {
        match c {
            c if c.busy => full.busy += 1,
            c if c.pinned => full.pinned += 1,
            _ => full.looked_at += 1,
        }
    }
    full
}

pub(crate) fn make_room(on: &[OnCanvas], comes: NodeId, most: usize) -> Room {
    if on.iter().any(|c| c.chat == comes) {
        return Room::Made { leave: vec![] };
    }
    let too_many = (on.len() + 1).saturating_sub(most);
    let (mut idle, stay): (Vec<OnCanvas>, Vec<OnCanvas>) =
        on.iter().copied().partition(OnCanvas::may_leave);
    if idle.len() < too_many {
        return Room::Full(why_they_stay(&stay));
    }
    idle.sort_by_key(|c| (c.used_at, c.chat));
    idle.truncate(too_many);
    Room::Made {
        leave: idle.into_iter().map(|c| c.chat).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::HashSet;

    const NEW: NodeId = 1000;

    fn idle(chat: NodeId, used_at: i64) -> OnCanvas {
        OnCanvas {
            chat,
            used_at,
            pinned: false,
            busy: false,
            looked_at: false,
        }
    }

    fn leave(chats: &[NodeId]) -> Room {
        let leave = chats.to_vec();
        Room::Made { leave }
    }

    #[test]
    fn a_sixth_sends_away_the_idle_one_used_longest_ago() {
        let mut on: Vec<_> = (1..=4).map(|i| idle(i, 100 - i)).collect();
        assert_eq!(make_room(&on, NEW, 5), leave(&[]), "a fifth has room");
        on.push(idle(5, 50));
        assert_eq!(make_room(&on, NEW, 5), leave(&[5]));
        on[4].pinned = true;
        assert_eq!(make_room(&on, NEW, 5), leave(&[4]));
        on[3].busy = true;
        assert_eq!(make_room(&on, NEW, 5), leave(&[3]));
        on[2].looked_at = true;
        assert_eq!(make_room(&on, NEW, 5), leave(&[2]));
    }

    #[test]
    fn a_full_canvas_says_why_nobody_can_leave() {
        let mut on: Vec<_> = (1..=5).map(|i| idle(i, i)).collect();
        on[0].looked_at = true;
        on[1].busy = true;
        (on[2].busy, on[2].pinned) = (true, true);
        (on[3].pinned, on[4].pinned) = (true, true);
        let full = CanvasFull {
            looked_at: 1,
            busy: 2,
            pinned: 2,
        };
        assert_eq!(make_room(&on, NEW, 5), Room::Full(full));
        assert_eq!(make_room(&on, 3, 5), leave(&[]), "it is there already");
    }

    #[test]
    fn a_canvas_from_before_the_limit_comes_down_to_it_with_the_next_chat() {
        let on: Vec<_> = (1..=8).map(|i| idle(i, i)).collect();
        assert_eq!(make_room(&on, 8, 5), leave(&[]));
        assert_eq!(make_room(&on, NEW, 5), leave(&[1, 2, 3, 4]));
    }

    fn canvas() -> impl Strategy<Value = Vec<OnCanvas>> {
        let chat = (0..6i64, any::<bool>(), any::<bool>(), any::<bool>());
        prop::collection::vec(chat, 0..12).prop_map(|all| {
            let chats = all.into_iter().zip(1..);
            chats
                .map(|((used_at, pinned, busy, looked_at), chat)| OnCanvas {
                    chat,
                    used_at,
                    pinned,
                    busy,
                    looked_at,
                })
                .collect()
        })
    }

    proptest! {
        #[test]
        fn only_idle_chats_leave_and_no_more_than_must(on in canvas(), most in 1..8usize) {
            let idle: HashSet<_> = on.iter().filter(|c| c.may_leave()).map(|c| c.chat).collect();
            match make_room(&on, NEW, most) {
                Room::Made { leave } => {
                    let gone: HashSet<_> = leave.iter().copied().collect();
                    prop_assert!(gone.len() == leave.len() && gone.is_subset(&idle));
                    let stay = on.len() - gone.len() + 1;
                    prop_assert!(stay <= most);
                    prop_assert!(gone.is_empty() || stay == most);
                    let used = |of: &dyn Fn(&&OnCanvas) -> bool| -> Vec<i64> {
                        on.iter().filter(|c| c.may_leave()).filter(of).map(|c| c.used_at).collect()
                    };
                    let last_gone = used(&|c| gone.contains(&c.chat)).into_iter().max();
                    let first_left = used(&|c| !gone.contains(&c.chat)).into_iter().min();
                    prop_assert!(last_gone.zip(first_left).is_none_or(|(g, l)| g <= l));
                }
                Room::Full(full) => {
                    prop_assert!(on.len() - idle.len() + 1 > most);
                    let stay = full.looked_at + full.busy + full.pinned;
                    prop_assert_eq!(stay as usize, on.len() - idle.len());
                }
            }
        }

        #[test]
        fn the_order_of_the_list_does_not_matter(
            (on, mixed) in canvas().prop_flat_map(|on| (Just(on.clone()), Just(on).prop_shuffle())),
            most in 1..8usize,
        ) {
            prop_assert_eq!(make_room(&on, NEW, most), make_room(&mixed, NEW, most));
        }

        #[test]
        fn a_chat_that_is_there_moves_nobody(on in canvas(), at in any::<prop::sample::Index>()) {
            prop_assume!(!on.is_empty());
            prop_assert_eq!(make_room(&on, at.get(&on).chat, 5), leave(&[]));
        }
    }
}
