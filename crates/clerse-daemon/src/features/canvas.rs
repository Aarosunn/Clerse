use clerse_protocol::{CanvasChat, CanvasFull, MAX_CANVAS_CHATS, NodeId};
use std::cmp::Reverse;

const MIDDLE: u8 = 0;
pub(crate) const PLACES: [u8; MAX_CANVAS_CHATS] = [MIDDLE, 1, 2, 3, 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Middle {
    Stays,
    Takes(NodeId),
    LastUsedIfNoChatHasAPlace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Arranged {
    pub(crate) stand: Vec<CanvasChat>,
    pub(crate) off: Vec<NodeId>,
}

pub(crate) fn arrange(chats: &[CanvasChat], middle: Middle, most: usize) -> Arranged {
    let (mut stand, mut come): (Vec<_>, Vec<_>) =
        chats.iter().copied().partition(|c| c.place.is_some());
    come.sort_by_key(|c| Reverse((c.pinned, c.used_at, c.chat_id)));
    let room = most.saturating_sub(stand.len()).min(come.len());
    let off = come.split_off(room);
    come.sort_by_key(|c| Reverse((c.used_at, c.chat_id)));
    let middle = match middle {
        Middle::Stays => None,
        Middle::Takes(chat) => Some(chat),
        Middle::LastUsedIfNoChatHasAPlace if stand.is_empty() => come.first().map(|c| c.chat_id),
        Middle::LastUsedIfNoChatHasAPlace => None,
    };
    for mut chat in come {
        let mut places = PLACES;
        if middle != Some(chat.chat_id) {
            places.rotate_left(1);
        }
        let is_free = |place: &u8| stand.iter().all(|c| c.place != Some(*place));
        chat.place = places.into_iter().find(is_free);
        let is_free = |number: &u8| stand.iter().all(|c| c.number != Some(*number));
        chat.number = (1..=PLACES.len() as u8).find(is_free);
        stand.push(chat);
    }
    if let Some(at) = stand.iter().position(|c| middle == Some(c.chat_id)) {
        let left = stand[at].place;
        for chat in &mut stand {
            if chat.place == Some(MIDDLE) {
                chat.place = left;
            }
        }
        stand[at].place = Some(MIDDLE);
    }
    let off = off.into_iter().map(|c| c.chat_id).collect();
    Arranged { stand, off }
}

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

    fn stands(chat: NodeId, used_at: i64, spot: Option<(u8, u8)>) -> CanvasChat {
        CanvasChat {
            chat_id: chat,
            folder_id: 1,
            pinned: false,
            used_at,
            number: spot.map(|s| s.0),
            place: spot.map(|s| s.1),
        }
    }

    fn arranged(chats: &[CanvasChat], middle: Middle, most: usize) -> Vec<(NodeId, u8, u8)> {
        let stand = arrange(chats, middle, most).stand.into_iter();
        let mut all: Vec<_> = stand
            .map(|c| (c.chat_id, c.number.unwrap(), c.place.unwrap()))
            .collect();
        all.sort_unstable();
        all
    }

    #[test]
    fn a_newcomer_goes_to_an_arm_or_sends_the_middle_one_there() {
        let old = [
            stands(1, 1, Some((1, 0))),
            stands(2, 2, Some((3, 2))),
            stands(3, 3, None),
        ];
        let there = arranged(&old, Middle::Stays, 5);
        assert_eq!(there, [(1, 1, 0), (2, 3, 2), (3, 2, 1)]);
        let there = arranged(&old, Middle::Takes(3), 5);
        assert_eq!(there, [(1, 1, 1), (2, 3, 2), (3, 2, 0)]);
        let there = arranged(&old[1..], Middle::Takes(3), 5);
        assert_eq!(there, [(2, 3, 2), (3, 1, 0)], "the middle is empty");
        let there = arranged(&old[1..], Middle::LastUsedIfNoChatHasAPlace, 5);
        assert_eq!(there, [(2, 3, 2), (3, 1, 1)], "and stays so");
        let there = arranged(&old, Middle::Takes(99), 5);
        assert_eq!(there, [(1, 1, 0), (2, 3, 2), (3, 2, 1)], "nobody is 99");

        let mut arms: Vec<_> = (1..=4).map(|n| stands(n.into(), 1, Some((n, n)))).collect();
        arms.push(stands(5, 5, None));
        assert_eq!(arranged(&arms, Middle::Stays, 5)[4], (5, 5, 0));
    }

    #[test]
    fn without_room_the_pinned_and_the_last_used_get_the_places() {
        let mut new: Vec<_> = (1..=4).map(|n| stands(n, n, None)).collect();
        new[0].pinned = true;
        let first = Middle::LastUsedIfNoChatHasAPlace;
        assert_eq!(arranged(&new, first, 3), [(1, 3, 2), (3, 2, 1), (4, 1, 0)]);
        assert_eq!(arrange(&new, first, 3).off, [2]);
    }

    fn standing() -> impl Strategy<Value = Vec<CanvasChat>> {
        let spots = (
            Just([1, 2, 3, 4, 5]).prop_shuffle(),
            Just(PLACES).prop_shuffle(),
        );
        let chats = prop::collection::vec((0..6i64, any::<bool>(), any::<bool>()), 0..9);
        (spots, chats).prop_map(|((numbers, places), chats)| {
            let mut free = numbers.into_iter().zip(places);
            let chats = chats.into_iter().zip(1..);
            chats
                .map(|((used_at, pinned, has_spot), chat)| CanvasChat {
                    pinned,
                    ..stands(chat, used_at, free.next().filter(|_| has_spot))
                })
                .collect()
        })
    }

    fn middles() -> impl Strategy<Value = Middle> {
        prop_oneof![
            Just(Middle::Stays),
            (1..10i64).prop_map(Middle::Takes),
            Just(Middle::LastUsedIfNoChatHasAPlace),
        ]
    }

    proptest! {
        #[test]
        fn whoever_has_a_place_stays_and_only_the_middle_is_swapped(
            chats in standing(), middle in middles(), most in 1..=5usize,
        ) {
            let Arranged { stand, off } = arrange(&chats, middle, most);
            let had: Vec<_> = chats.iter().filter(|c| c.place.is_some()).collect();
            prop_assert_eq!(stand.len() + off.len(), chats.len());
            prop_assert_eq!(stand.len(), had.len().max(most.min(chats.len())));
            let numbers: HashSet<_> = stand.iter().map(|c| c.number.unwrap()).collect();
            let places: HashSet<_> = stand.iter().map(|c| c.place.unwrap()).collect();
            prop_assert!(numbers.len() == stand.len() && places.len() == stand.len());
            prop_assert!(numbers.iter().all(|n| (1..=5).contains(n)));
            let mut moved = 0;
            for was in had {
                let now = stand.iter().find(|c| c.chat_id == was.chat_id);
                prop_assert_eq!(now.map(|c| c.number), Some(was.number));
                moved += usize::from(now.is_some_and(|c| c.place != was.place));
            }
            prop_assert!(moved <= 2);
            match middle {
                Middle::Takes(chat) => {
                    let taken = stand.iter().find(|c| c.chat_id == chat);
                    prop_assert!(taken.is_none_or(|c| c.place == Some(MIDDLE)));
                    prop_assert!(taken.is_some() || moved == 0);
                }
                _ => prop_assert_eq!(moved, 0),
            }
        }
    }
}
