use super::*;

fn write(u: &mut Undo, req: u64, call: &Call) {
    if let [Some(t)] = u.tokens_for(std::slice::from_ref(call)).0[..] {
        u.wrote(req, t);
    }
}

fn fail(u: &mut Undo, call: &Call) {
    if let [Some(t)] = u.tokens_for(std::slice::from_ref(call)).0[..] {
        u.unwritten(t);
    }
}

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
    assert_eq!(u.undo(c).unwrap().undo, [Call::NodeRestore { node_id: 2 }]);
}

#[test]
fn a_step_without_an_answer_goes_where_the_daemon_says() {
    let c = Surface::Canvas(1);
    let deleted = |gone: bool| move |_, _| Some(!gone);
    for written in [true, false] {
        for gone in [true, false] {
            let mut u = Undo::default();
            u.push(c, del(1));
            u.push(c, del(2));
            for id in [1, 2] {
                write(&mut u, id, &Call::NodeDelete { node_id: id as i64 });
                u.answered(id, false);
            }
            let e = u.undo(c).unwrap().clone();
            u.sent(e.id(), None, &e.undo);
            if written {
                write(&mut u, 3, &e.undo[0]);
            }
            u.drop_in_flight();
            assert_eq!(u.next(c, true).unwrap().redo, del(1).redo);
            assert!(
                u.next(c, false).is_none(),
                "off the stack until it is known"
            );
            u.settle_lost(|_, _| None);
            assert!(u.next(c, false).is_none(), "nothing listed yet");
            u.settle_lost(deleted(gone));
            let (undo, redo) = if gone { (2, None) } else { (1, Some(2)) };
            assert_eq!(u.next(c, true).unwrap().redo, del(undo).redo);
            assert_eq!(
                u.next(c, false).map(|e| &e.redo),
                redo.map(|i| del(i).redo).as_ref()
            );
        }
    }
}

#[test]
fn steps_without_an_answer_keep_their_order() {
    let c = Surface::Canvas(1);
    let mut u = Undo::default();
    for id in 1..=3 {
        u.push(c, del(id));
        write(&mut u, id as u64, &Call::NodeDelete { node_id: id });
        u.answered(id as u64, false);
    }
    for _ in 0..2 {
        let e = u.undo(c).unwrap().clone();
        u.sent(e.id(), None, &e.undo);
    }
    u.drop_in_flight();
    let there = |_, thing| Some(thing == Listed::Node(3));
    let mut newer = Undo {
        lost: u.lost.clone(),
        ..Undo::default()
    };
    u.settle_lost(there);
    assert_eq!(u.next(c, false).unwrap().redo, del(3).redo);
    assert_eq!(u.undo(c).unwrap().redo, del(2).redo);
    assert_eq!(u.undo(c).unwrap().redo, del(1).redo);

    newer.ids = 3;
    newer.push(c, del(4));
    newer.settle_lost(there);
    assert!(newer.next(c, false).is_none());
    assert_eq!(newer.undo(c).unwrap().redo, del(4).redo);
    assert_eq!(newer.undo(c).unwrap().redo, del(2).redo);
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
    write(&mut u, 1, &Call::NodeDelete { node_id: 1 });
    write(&mut u, 2, &Call::NodeDelete { node_id: 2 });
    assert_eq!(u.answered(1, true).map(|k| k.kind), Some(Kind::Action));
    assert_eq!(u.answered(2, false).map(|k| k.kind), Some(Kind::Action));
    assert_eq!(u.undo(c).unwrap().redo, [Call::NodeDelete { node_id: 2 }]);
    assert!(u.undo(c).is_none(), "entry 1 is gone");
}

#[test]
fn a_canvas_keeps_sixty_entries() {
    let mut u = Undo::default();
    let c = Surface::Canvas(1);
    for i in 0..61 {
        u.push(c, del(i));
    }
    u.push(Surface::Canvas(2), del(99));
    let mut last = None;
    let mut n = 0;
    while let Some(e) = u.undo(c) {
        last = Some(e.redo.clone());
        n += 1;
    }
    assert_eq!(n, 60);
    assert_eq!(
        last.unwrap(),
        [Call::NodeDelete { node_id: 1 }],
        "0 fell off"
    );
    assert!(u.can_undo(Surface::Canvas(2)));
}

#[test]
fn the_hub_keeps_sixty_entries() {
    let mut u = Undo::default();
    for i in 0..(CAP as i64 + 1) {
        u.push(Surface::Hub, del(i));
    }
    let mut last = None;
    let mut n = 0;
    while let Some(e) = u.undo(Surface::Hub) {
        last = Some(e.redo.clone());
        n += 1;
    }
    assert_eq!(n, CAP);
    assert_eq!(
        last.unwrap(),
        [Call::NodeDelete { node_id: 1 }],
        "0 fell off"
    );
}

#[test]
fn a_refused_step_drops_its_entry() {
    let mut u = Undo::default();
    let h = Surface::Hub;
    u.push(h, del(1));
    u.push(h, del(2));
    let id = u.undo(h).unwrap().id();
    u.sent(id, None, &[Call::NodeRestore { node_id: 2 }]);
    write(&mut u, 10, &Call::NodeRestore { node_id: 2 });
    assert!(u.answered(11, true).is_none());
    assert_eq!(
        u.answered(10, true),
        Some(Carried {
            entry: id,
            kind: Kind::Step,
            local: None,
        })
    );
    assert!(!u.can_redo(h), "the refused undo is gone");
    assert_eq!(u.undo(h).unwrap().redo, [Call::NodeDelete { node_id: 1 }]);
    let id = u.redo(h).unwrap().id();
    u.sent(id, None, &[Call::NodeDelete { node_id: 1 }]);
    write(&mut u, 12, &Call::NodeDelete { node_id: 1 });
    assert!(u.answered(12, false).is_some());
    assert!(u.answered(12, true).is_none());
    assert!(u.can_undo(h));
}

#[test]
fn equal_steps_in_flight_pair_with_their_own_answers() {
    let mut u = Undo::default();
    let c = Surface::Canvas(1);
    let restore = Call::NodeRestore { node_id: 1 };
    let e = |n: i64| Entry::new(format!("e{n}"), vec![restore.clone()], vec![]);
    u.push(c, e(1));
    u.push(c, e(2));
    let e2 = u.undo(c).unwrap().id();
    u.sent(e2, None, std::slice::from_ref(&restore));
    write(&mut u, 7, &restore);
    let e1 = u.undo(c).unwrap().id();
    u.sent(e1, None, std::slice::from_ref(&restore));
    write(&mut u, 8, &restore);
    assert_eq!(u.answered(8, true).map(|k| k.entry), Some(e1));
    assert_eq!(u.answered(7, false).map(|k| k.entry), Some(e2));
    assert_eq!(u.redo(c).unwrap().label, "e2", "e1's refused undo is gone");
    assert!(u.redo(c).is_none());
}

#[test]
fn equal_actions_on_two_surfaces_pair_with_their_own_answers() {
    let mut u = Undo::default();
    let (h, c) = (Surface::Hub, Surface::Canvas(1));
    u.push(h, del(1));
    write(&mut u, 3, &Call::NodeDelete { node_id: 1 });
    u.push(c, del(1));
    write(&mut u, 4, &Call::NodeDelete { node_id: 1 });
    u.answered(4, true);
    u.answered(3, false);
    assert!(u.can_undo(h), "the Hub's archive went through");
    assert!(!u.can_undo(c), "the canvas's was refused");
}

#[test]
fn calls_that_get_no_answer_give_up_their_steps() {
    let mut u = Undo::default();
    let c = Surface::Canvas(1);
    u.push(c, del(1));
    u.push(c, del(2));
    write(&mut u, 1, &Call::NodeDelete { node_id: 1 });
    fail(&mut u, &Call::NodeDelete { node_id: 2 });
    u.lost(1);
    assert!(u.answered(1, true).is_none(), "nothing left in flight");
    let e = u.undo(c).unwrap();
    assert_eq!(
        e.redo,
        [Call::NodeDelete { node_id: 1 }],
        "the unwritten action left, the lost one stays"
    );
    let id = e.id();
    u.sent(id, None, &[Call::NodeRestore { node_id: 1 }]);
    fail(&mut u, &Call::NodeRestore { node_id: 1 });
    assert!(!u.can_redo(c), "the unwritten undo is dropped");
    u.push(c, del(2));
    write(&mut u, 2, &Call::NodeDelete { node_id: 2 });
    let id = u.undo(c).unwrap().id();
    u.sent(id, None, &[Call::NodeRestore { node_id: 2 }]);
    write(&mut u, 3, &Call::NodeRestore { node_id: 2 });
    u.lost(3);
    assert!(!u.can_redo(c) && !u.can_undo(c), "the lost undo is dropped");
    u.push(c, del(3));
    write(&mut u, 4, &Call::NodeDelete { node_id: 3 });
    let id = u.undo(c).unwrap().id();
    u.sent(id, None, &[Call::NodeRestore { node_id: 3 }]);
    u.drop_in_flight();
    assert!(!u.can_redo(c));
    assert!(
        u.answered_unsent(&Call::NodeRestore { node_id: 3 }, true)
            .is_none()
    );
    u.push(c, del(4));
    write(&mut u, 5, &Call::NodeDelete { node_id: 4 });
    u.push(c, del(5));
    u.drop_in_flight();
    assert_eq!(u.undo(c).unwrap().redo, [Call::NodeDelete { node_id: 4 }]);
    assert!(u.undo(c).is_none(), "the unwritten delete of 5 left");
}

#[test]
fn an_action_written_in_part_keeps_its_entry() {
    let mut u = Undo::default();
    let c = Surface::Canvas(1);
    let two = |a, b| {
        Entry::new(
            "delete branches",
            vec![
                Call::NodeRestore { node_id: a },
                Call::NodeRestore { node_id: b },
            ],
            vec![
                Call::NodeDelete { node_id: a },
                Call::NodeDelete { node_id: b },
            ],
        )
    };
    u.push(c, two(1, 2));
    write(&mut u, 1, &Call::NodeDelete { node_id: 1 });
    fail(&mut u, &Call::NodeDelete { node_id: 2 });
    assert!(u.can_undo(c), "delete 1 happened: the entry stays");
    u.push(c, two(3, 4));
    fail(&mut u, &Call::NodeDelete { node_id: 3 });
    fail(&mut u, &Call::NodeDelete { node_id: 4 });
    assert_eq!(
        u.undo(c).unwrap().redo[0],
        Call::NodeDelete { node_id: 1 },
        "nothing of 3 / 4 happened: that entry left"
    );
    u.push(c, two(5, 6));
    write(&mut u, 2, &Call::NodeDelete { node_id: 5 });
    u.drop_in_flight();
    assert_eq!(u.undo(c).unwrap().redo[0], Call::NodeDelete { node_id: 5 });
}

#[test]
fn an_action_that_waited_to_be_written_keeps_its_entry_only_if_part_of_it_arrived() {
    let c = Surface::Canvas(1);
    let [first, second] = [1, 2].map(|id| Call::NodeDelete { node_id: id });
    let back = [1, 2].map(|id| Call::NodeRestore { node_id: id });
    for (answered, lost, stays) in [
        (false, false, false),
        (true, false, true),
        (false, true, true),
    ] {
        let mut u = Undo::default();
        let both = vec![first.clone(), second.clone()];
        u.push(c, Entry::new("delete branches", back.to_vec(), both));
        write(&mut u, 1, &first);
        write(&mut u, 2, &second);
        match (answered, lost) {
            (true, _) => drop(u.answered(1, false)),
            (_, true) => u.lost(1),
            _ => u.never_written(1),
        }
        u.never_written(2);
        assert_eq!(u.can_undo(c), stays, "{answered} {lost}");
    }
}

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
    write(&mut u, 1, &delete);
    u.push(h, del(9));
    let deleted = u.answered(1, false).unwrap().entry;
    u.amend(deleted, vec![restore(vec![1, 4])]);
    u.undo(h);
    assert_eq!(u.undo(h).unwrap().undo, [restore(vec![1, 4])]);
    u.amend(deleted, vec![restore(vec![4])]);
    u.redo(h);
    assert_eq!(u.undo(h).unwrap().undo, [restore(vec![4])]);
    u.amend(99, vec![]);
    assert_eq!(u.redo(h).unwrap().undo, [restore(vec![4])]);
}

#[test]
fn an_equal_call_without_a_token_never_takes_an_entrys_place() {
    let mut u = Undo::default();
    let c = Surface::Canvas(1);
    let set = Call::CanvasSet {
        project_id: 1,
        layout: CanvasLayout::default(),
        seen: None,
    };
    u.push(c, Entry::new("move", vec![set.clone()], vec![]));
    let id = u.undo(c).unwrap().id();
    u.sent(id, None, std::slice::from_ref(&set));
    let (tokens, left) = u.tokens_for(std::slice::from_ref(&set));
    assert!(left.is_empty());
    let step = tokens[0].unwrap();
    u.wrote(6, step);
    assert!(u.answered(5, true).is_none(), "the save carries nothing");
    assert!(u.can_redo(c), "its refusal leaves the step");
    assert_eq!(u.answered(6, true).map(|k| k.entry), Some(id));
    assert!(!u.can_redo(c), "the step's own refusal drops it");
}

#[test]
fn a_batch_pairs_handed_out_calls_in_order_and_leaves_the_rest() {
    let mut u = Undo::default();
    let c = Surface::Canvas(1);
    u.push(c, del(1));
    u.push(c, del(2));
    let other = Call::NodeDelete { node_id: 9 };
    let batch = [other.clone(), Call::NodeDelete { node_id: 2 }, other];
    let (tokens, left) = u.tokens_for(&batch);
    assert_eq!(tokens.iter().filter(|t| t.is_some()).count(), 1);
    assert!(tokens[1].is_some(), "the delete of 2 is the handed-out one");
    assert_eq!(left.len(), 1, "the delete of 1 is not in the batch");
    u.skipped(left[0]);
    u.wrote(1, tokens[1].unwrap());
    assert!(u.answered(1, true).is_some());
    assert_eq!(u.undo(c).unwrap().redo, [Call::NodeDelete { node_id: 1 }]);
    assert!(u.undo(c).is_none());
}

#[test]
fn a_card_opened_since_stays_in_its_window() {
    use clerse_protocol::{Card, SectionLayout, TileTree, ViewsWindow};
    let window = |id, cards: &[i64]| ViewsWindow {
        id,
        cards: cards.iter().copied().map(Card::View).collect(),
        tree: cards.first().map(|c| TileTree::Leaf(Card::View(*c))),
        ..Default::default()
    };
    let section = |chat_w: f64, windows: Vec<ViewsWindow>| {
        let home = crate::canvas::section::Home::new((860., 900.), false);
        SectionLayout {
            chat_w,
            windows,
            ..home.layout(1, (0., 0.))
        }
    };
    let canvas = |s: SectionLayout| CanvasLayout {
        sections: vec![s],
        ..Default::default()
    };
    let cards = |l: &CanvasLayout| -> Vec<(i64, Vec<i64>)> {
        (l.sections[0].windows.iter())
            .map(|w| (w.id, w.cards.iter().filter_map(|c| c.view()).collect()))
            .collect()
    };
    let before = canvas(section(400., vec![window(1, &[1]), window(2, &[2])]));
    let after = canvas(section(500., vec![window(1, &[1]), window(2, &[2])]));
    let p = Placements::between(1, &before, &after);
    let now = canvas(section(500., vec![window(1, &[1]), window(2, &[2, 3])]));
    assert_eq!(
        cards(&p.applied(&now, true)),
        [(1, vec![1]), (2, vec![2, 3])]
    );
    let now = canvas(section(
        500.,
        vec![window(1, &[1]), window(2, &[]), window(3, &[2, 4])],
    ));
    assert_eq!(
        cards(&p.applied(&now, true)),
        [(1, vec![1]), (2, vec![2]), (3, vec![4])]
    );
}

#[test]
fn an_unrelated_step_leaves_the_tab_that_shows() {
    use clerse_protocol::{SectionLayout, ViewsStack, ViewsWindow};
    let canvas = |chat_w: f64, shown: i64| {
        let home = crate::canvas::section::Home::new((860., 900.), false);
        let window = |id| ViewsWindow {
            id,
            used: 1 + u64::from(id == shown),
            ..Default::default()
        };
        CanvasLayout {
            sections: vec![SectionLayout {
                chat_w,
                windows: vec![window(1), window(2)],
                stacks: vec![ViewsStack {
                    tabs: vec![1, 2],
                    shown,
                }],
                ..home.layout(1, (0., 0.))
            }],
            ..Default::default()
        }
    };
    let gutter = Placements::between(1, &canvas(400., 1), &canvas(500., 1));
    let now = canvas(500., 2);
    assert_eq!(gutter.applied(&now, true), canvas(400., 2));
    assert_eq!(gutter.applied(&canvas(400., 2), false), now);
    let tab = Placements::between(1, &canvas(400., 1), &canvas(500., 2));
    assert_eq!(tab.applied(&now, true), canvas(400., 1));
}

#[test]
fn a_window_of_the_other_kind_with_the_same_number_keeps_its_cards() {
    use clerse_protocol::{Card, SectionLayout, ViewsWindow};
    let window = |id, cards: &[Card]| ViewsWindow {
        id,
        cards: cards.to_vec(),
        ..Default::default()
    };
    let canvas = |windows: &[ViewsWindow]| {
        let home = crate::canvas::section::Home::new((860., 900.), false);
        CanvasLayout {
            sections: vec![SectionLayout {
                windows: windows.to_vec(),
                ..home.layout(1, (0., 0.))
            }],
            ..Default::default()
        }
    };
    let (view, terminal) = (Card::View, |terminal| Card::Terminal { terminal });
    let before = canvas(&[window(1, &[view(1)])]);
    let after = canvas(&[window(1, &[view(1)]), window(2, &[view(3)])]);
    let own = Placements::between(1, &before, &after);
    let theirs = canvas(&[
        window(1, &[view(1)]),
        window(2, &[terminal(3), terminal(4)]),
    ]);
    let both = canvas(&[
        window(1, &[view(1)]),
        window(2, &[view(3)]),
        window(3, &[terminal(3), terminal(4)]),
    ]);
    assert_eq!(own.applied(&theirs, false), both);

    let same_kind = canvas(&[window(1, &[view(1)]), window(2, &[view(4)])]);
    let together = canvas(&[window(1, &[view(1)]), window(2, &[view(3), view(4)])]);
    assert_eq!(own.applied(&same_kind, false), together, "as before");
}

#[test]
fn undo_brings_a_terminal_back_to_its_section_and_leaves_view_3() {
    use clerse_protocol::{Card, SectionLayout, ViewsWindow};
    let window = |id, card| ViewsWindow {
        id,
        cards: vec![card],
        ..Default::default()
    };
    let canvas = |windows: Vec<ViewsWindow>| {
        let home = crate::canvas::section::Home::new((860., 900.), false);
        CanvasLayout {
            sections: vec![SectionLayout {
                windows,
                ..home.layout(1, (0., 0.))
            }],
            ..Default::default()
        }
    };
    let (view, terminal) = (
        window(1, Card::View(3)),
        window(2, Card::Terminal { terminal: 3 }),
    );
    let (with, without) = (canvas(vec![view.clone(), terminal]), canvas(vec![view]));
    let step = Placements::between(1, &with, &without);
    assert_eq!(step.applied(&without, true), with);
    assert_eq!(step.applied(&with, false), without);
}

#[test]
fn a_shell_opened_since_stands_once_in_the_window_an_undo_would_take() {
    use clerse_protocol::{Card, SectionLayout, ViewsWindow};
    let window = |id, cards: &[i64]| ViewsWindow {
        id,
        cards: (cards.iter())
            .map(|&terminal| Card::Terminal { terminal })
            .collect(),
        ..Default::default()
    };
    let canvas = |windows: [&[ViewsWindow]; 2]| {
        let home = crate::canvas::section::Home::new((860., 900.), false);
        let section = |(root, windows): (i64, &[ViewsWindow])| SectionLayout {
            windows: windows.to_vec(),
            ..home.layout(root, (0., 0.))
        };
        CanvasLayout {
            sections: [1, 2].into_iter().zip(windows).map(section).collect(),
            ..Default::default()
        }
    };
    let before = canvas([&[window(1, &[1, 2])], &[]]);
    let after = canvas([&[window(1, &[2])], &[window(1, &[1])]]);
    let step = Placements::between(1, &before, &after);
    for since in [&[3][..], &[3, 4, 5]] {
        let now = canvas([&[window(1, &[2])], &[window(1, &[&[1], since].concat())]]);
        let back = canvas([&[window(1, &[1, 2])], &[window(1, since)]]);
        assert_eq!(step.applied(&now, true), back);
        assert_eq!(step.applied(&back, false), now);
    }
}
