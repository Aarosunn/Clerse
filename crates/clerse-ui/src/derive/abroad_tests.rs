//! Cards that stand in another chat's section (`fixtures::sections::card_abroad`): chat 10 holds
//! card 1 of a branch of chat 1 and card 2 of chat 20, which is closed.

use clerse_protocol::{Event, ViewId};

use super::*;
use crate::fixtures::sections::{ABROAD_NOW, card_abroad};

fn run(m: &Model, ui: &UiState) -> Derived {
    let d = derive(m, ui, ABROAD_NOW);
    d.scene.validate().unwrap();
    d
}

/// The chat in whose section card `v` is drawn, its grey words, and whether it is lit.
fn card(d: &Derived, v: ViewId) -> Option<(NodeId, Option<String>, bool)> {
    let w = (d.scene.windows.iter()).find(|w| w.id == viewer::view_win(v))?;
    let s = d.sections.iter().find(|s| Some(s.id) == w.section)?;
    Some((s.layout.root, w.meta.clone(), w.own))
}

fn change(m: &mut Model, id: NodeId, f: impl Fn(&mut Node)) {
    f(m.nodes.iter_mut().find(|n| n.id == id).unwrap());
}

#[test]
fn a_card_stands_where_the_stored_section_has_it() {
    let (m, ui) = card_abroad();
    let d = run(&m, &ui);
    let at = [1, 2, 3].map(|v| card(&d, v).unwrap().0);
    assert_eq!(at, [10, 10, 10]);
    let first = d.sections.iter().find(|s| s.layout.root == 1).unwrap();
    assert!(first.open.views.is_empty() && first.layout.windows.is_empty());
    // Minimised, the branch takes its cards along only out of its own chat's section.
    let mut ui = ui;
    ui.parked.insert(3);
    assert_eq!(card(&run(&m, &ui), 1).unwrap().0, 10);
}

#[test]
fn a_card_abroad_names_its_chat_and_branch() {
    let (mut m, mut ui) = card_abroad();
    let grey = |d: &Derived, v| card(d, v).unwrap().1;
    let d = run(&m, &ui);
    let branch = d.view_owners[&1].branch.clone().unwrap();
    let from = |s: &str| Some(s.to_string());
    let of_branch = from(&format!("Fix the retry timeout. / {branch}"));
    assert_eq!(grey(&d, 1), of_branch);
    assert_eq!(grey(&d, 2), from("Old plan (closed)"));
    assert_eq!(grey(&d, 3), None, "its own chat's");
    // The owner is deleted, the branch first: the card stays and still says whose it was.
    ui.view_owners = d.view_owners;
    m.apply(Event::NodeDeleted { node_id: 3 });
    let gone = from(&format!("Fix the retry timeout. / {branch} (deleted)"));
    assert_eq!(grey(&run(&m, &ui), 1), gone);
    m.apply(Event::NodeDeleted { node_id: 1 });
    m.apply(Event::NodeDeleted { node_id: 20 });
    let d = run(&m, &ui);
    let gone = from(&format!("Fix the retry timeout. (deleted) / {branch}"));
    assert_eq!(
        (grey(&d, 1), grey(&d, 2)),
        (gone, from("Old plan (deleted)"))
    );
}

#[test]
fn a_card_is_lit_while_its_owner_is_selected() {
    let (mut m, ui) = card_abroad();
    let lit = |m: &Model| [1, 2, 3].map(|v| card(&run(m, &ui), v).unwrap().2);
    assert_eq!(lit(&m), [true, false, false], "the branch");
    m.select(Some(11));
    assert_eq!(lit(&m), [false, false, true], "the chat it stands in");
}

#[test]
fn the_lists_of_both_chats_have_it() {
    let (m, ui) = card_abroad();
    let d = run(&m, &ui);
    let rows = |owner| -> Vec<(ViewId, String)> {
        let rows = viewer::collection(&m, &d.win_of_node, &d.sections, owner);
        rows.iter().map(|r| (r.view, r.says())).collect()
    };
    let there = vec![(1, "Write the release notes. \u{b7} open".to_string())];
    assert_eq!((rows(1), rows(3)), (there.clone(), there));
    let open = |v| (v, "open".to_string());
    assert_eq!(rows(10), [open(1), open(2), open(3)]);
}

#[test]
fn a_card_goes_and_comes_with_the_chat_it_stands_in() {
    let (mut m, ui) = card_abroad();
    change(&mut m, 10, |n| n.content.off_canvas = true);
    let d = run(&m, &ui);
    assert_eq!([1, 2, 3].map(|v| card(&d, v)), [None, None, None]);
    let list = viewer::collection(&m, &d.win_of_node, &d.sections, 1);
    assert_eq!(list[0].says(), "Write the release notes. \u{b7} open");
    change(&mut m, 10, |n| n.content.off_canvas = false);
    assert_eq!(card(&run(&m, &ui), 1).unwrap().0, 10);
}

#[test]
fn a_card_goes_back_to_its_owner_when_that_chat_is_deleted() {
    let (mut m, ui) = card_abroad();
    m.apply(Event::NodeDeleted { node_id: 10 });
    let d = run(&m, &ui);
    let (at, grey, _) = card(&d, 1).unwrap();
    assert_eq!((at, grey), (1, d.view_owners[&1].branch.clone()));
    assert_eq!(card(&d, 2), None, "that one is closed");
}
