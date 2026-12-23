use super::*;
use clerse_protocol::{ItemState, ProjectPatch};

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(&dir.path().join("c.db")).unwrap();
    (dir, s)
}

fn names(s: &Store) -> Vec<String> {
    s.list_collections()
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect()
}

fn add(s: &Store, name: &str) -> CollectionId {
    s.add_collection(name).unwrap().unwrap().id
}

/// Live rows: the Inbox at 0, positions 0..n-1 in list order, names unique.
fn assert_well_formed(s: &Store) {
    let list = s.list_collections().unwrap();
    assert_eq!((list[0].id, list[0].name.as_str()), (INBOX, "Inbox"));
    for (i, c) in list.iter().enumerate() {
        assert_eq!(c.position as usize, i, "{list:?}");
    }
    let mut seen: Vec<&str> = list.iter().map(|c| c.name.as_str()).collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), list.len(), "{list:?}");
}

#[test]
fn the_inbox_is_first_and_new_collections_go_last_even_empty() {
    let (_d, s) = store();
    assert_eq!(
        s.list_collections().unwrap(),
        [Collection {
            id: INBOX,
            name: "Inbox".into(),
            position: 0
        }]
    );
    let work = s.add_collection("Work").unwrap().unwrap();
    assert_eq!((work.id, work.position), (2, 1));
    add(&s, "School");
    assert_eq!(names(&s), ["Inbox", "Work", "School"]);
    assert_well_formed(&s);
}

#[test]
fn an_exact_name_is_taken_but_case_counts() {
    let (_d, s) = store();
    add(&s, "Work");
    assert_eq!(s.add_collection("Work").unwrap(), Err(Refusal::NameTaken));
    assert_eq!(s.add_collection("Inbox").unwrap(), Err(Refusal::NameTaken));
    add(&s, "work");
    assert_eq!(names(&s), ["Inbox", "Work", "work"]);
}

#[test]
fn move_shifts_the_ones_between_and_never_touches_the_inbox() {
    let (_d, s) = store();
    let (a, _b, c) = (add(&s, "A"), add(&s, "B"), add(&s, "C"));
    let (moved, did) = s.move_collection(c, 1).unwrap().unwrap();
    assert_eq!((moved.id, moved.position, did), (c, 1, true));
    assert_eq!(names(&s), ["Inbox", "C", "A", "B"]);
    s.move_collection(c, 3).unwrap().unwrap();
    assert_eq!(names(&s), ["Inbox", "A", "B", "C"]);
    s.move_collection(a, 2).unwrap().unwrap();
    assert_eq!(names(&s), ["Inbox", "B", "A", "C"]);
    assert_well_formed(&s);
    // Already there: nothing to do.
    assert!(!s.move_collection(a, 2).unwrap().unwrap().1);
    // Refusals change nothing.
    assert_eq!(
        s.move_collection(INBOX, 2).unwrap(),
        Err(Refusal::InboxLocked)
    );
    assert_eq!(s.move_collection(a, 0).unwrap(), Err(Refusal::InboxLocked));
    assert_eq!(s.move_collection(a, 4).unwrap(), Err(Refusal::PastTheEnd));
    assert_eq!(
        s.move_collection(99, 1).unwrap(),
        Err(Refusal::NoCollection(99))
    );
    assert_eq!(names(&s), ["Inbox", "B", "A", "C"]);
}

#[test]
fn delete_moves_every_workspace_to_the_inbox_and_restore_moves_them_back() {
    let (_d, s) = store();
    let (work, school) = (add(&s, "Work"), add(&s, "School"));
    let p: Vec<ProjectId> = (1..=4)
        .map(|i| s.add_project(&format!("/p{i}"), "p").unwrap().id)
        .collect();
    for (pid, c) in [(p[0], work), (p[1], work), (p[2], school)] {
        s.update_project(pid, Some(c), None).unwrap().unwrap();
    }
    // An archived workspace moves too, and stays archived.
    s.update_project(p[1], None, Some(ItemState::Archived))
        .unwrap()
        .unwrap();

    let moved = s.delete_collection(work).unwrap().unwrap();
    let got: Vec<_> = moved
        .iter()
        .map(|m| (m.id, m.collection_id, m.state))
        .collect();
    assert_eq!(
        got,
        [
            (p[0], INBOX, ItemState::Active),
            (p[1], INBOX, ItemState::Archived)
        ]
    );
    assert_eq!(names(&s), ["Inbox", "School"]);
    assert_well_formed(&s);
    assert_eq!(
        s.delete_collection(work).unwrap(),
        Err(Refusal::NoCollection(work))
    );
    assert_eq!(
        s.delete_collection(INBOX).unwrap(),
        Err(Refusal::InboxLocked)
    );
    // A deleted collection takes no workspace and no move.
    assert_eq!(
        s.update_project(p[3], Some(work), None).unwrap(),
        Err(Refusal::NoCollection(work))
    );
    assert_eq!(
        s.move_collection(work, 1).unwrap(),
        Err(Refusal::NoCollection(work))
    );

    // Restore: same id, old place, the workspaces back (p[3] was never in it, but the caller
    // may list any workspace; one already in it does not count as moved).
    let (c, moved) = s.restore_collection(work, &[p[0], p[1]]).unwrap().unwrap();
    assert_eq!((c.id, c.name.as_str(), c.position), (work, "Work", 1));
    let moved: Vec<_> = moved
        .unwrap()
        .iter()
        .map(|m| (m.id, m.collection_id))
        .collect();
    assert_eq!(moved, [(p[0], work), (p[1], work)]);
    assert_eq!(names(&s), ["Inbox", "Work", "School"]);
    assert_eq!(
        s.get_project(p[1]).unwrap().unwrap().state,
        ItemState::Archived
    );
    // Not deleted: a no-op that moves nothing.
    let (c, moved) = s.restore_collection(work, &[p[3]]).unwrap().unwrap();
    assert_eq!((c.position, moved), (1, None));
    assert_eq!(s.get_project(p[3]).unwrap().unwrap().collection_id, INBOX);
    assert_eq!(
        s.restore_collection(99, &[]).unwrap(),
        Err(Refusal::NoCollection(99))
    );
}

#[test]
fn restore_goes_after_its_old_neighbour_and_refuses_a_taken_name() {
    let (_d, s) = store();
    let (_a, b, c) = (add(&s, "A"), add(&s, "B"), add(&s, "C"));
    s.delete_collection(c).unwrap().unwrap();
    s.delete_collection(b).unwrap().unwrap();
    assert_eq!(names(&s), ["Inbox", "A"]);
    // C was at 3 and followed B, which is deleted, and A: it comes back after A, last.
    assert_eq!(s.restore_collection(c, &[]).unwrap().unwrap().0.position, 2);
    assert_eq!(names(&s), ["Inbox", "A", "C"]);
    // A new "B" took the deleted one's name: restoring the old one is refused, and so is a
    // restore that names an unknown workspace; both leave it deleted.
    add(&s, "B");
    assert_eq!(
        s.restore_collection(b, &[]).unwrap(),
        Err(Refusal::NameTaken)
    );
    let (_d2, s2) = store();
    let x = add(&s2, "X");
    s2.delete_collection(x).unwrap().unwrap();
    assert_eq!(
        s2.restore_collection(x, &[42]).unwrap(),
        Err(Refusal::NoProject(42))
    );
    assert_eq!(names(&s2), ["Inbox"]);
    assert_eq!(names(&s), ["Inbox", "A", "C", "B"]);
    assert_well_formed(&s);
}

#[test]
fn update_project_moves_a_workspace_and_says_whether_it_changed() {
    let (_d, s) = store();
    let work = add(&s, "Work");
    let p = s.add_project("/p", "p").unwrap();
    assert_eq!(p.collection_id, INBOX);
    let (q, changed) = s.update_project(p.id, Some(work), None).unwrap().unwrap();
    assert_eq!((q.collection_id, changed), (work, true));
    assert_eq!(s.get_project(p.id).unwrap().unwrap().collection_id, work);
    let (_, changed) = s.update_project(p.id, Some(work), None).unwrap().unwrap();
    assert!(!changed, "same collection");
    assert_eq!(
        s.update_project(p.id, Some(99), None).unwrap(),
        Err(Refusal::NoCollection(99))
    );
    assert_eq!(
        s.update_project(42, None, None).unwrap(),
        Err(Refusal::NoProject(42))
    );
}

/// H8a: the Hub's New files a new workspace in the viewed collection; a path that is a
/// workspace already keeps the collection it has, archived or not (its restore is the
/// caller's).
#[test]
fn add_project_in_files_only_a_new_workspace() {
    let (_d, s) = store();
    let work = add(&s, "Work");
    let p = s.add_project_in("/p", "p", work).unwrap().unwrap();
    assert_eq!(p.collection_id, work);
    assert_eq!(s.get_project(p.id).unwrap().unwrap(), p);
    let old = s.add_project("/old", "old").unwrap();
    s.update_project(old.id, None, Some(ItemState::Archived))
        .unwrap()
        .unwrap();
    let again = s.add_project_in("/old", "old", work).unwrap().unwrap();
    assert_eq!(
        (again.id, again.collection_id, again.state),
        (old.id, INBOX, ItemState::Archived)
    );
    // Unknown or deleted: refused, and nothing is added. An existing path is still answered.
    let gone = add(&s, "Gone");
    s.delete_collection(gone).unwrap().unwrap();
    for c in [gone, 99] {
        assert_eq!(
            s.add_project_in("/q", "q", c).unwrap(),
            Err(Refusal::NoCollection(c))
        );
    }
    assert_eq!(s.list_projects().unwrap().len(), 2);
    assert_eq!(s.add_project_in("/p", "p", 99).unwrap(), Ok(p));
}

/// H5: what a send in an archived canvas does to it (`start::begin_turn`): back to active in
/// the collection it had; an active one does not change (so no `project_updated`).
#[test]
fn restoring_an_archived_workspace_keeps_its_collection() {
    let (_d, s) = store();
    let work = add(&s, "Work");
    let p = s.add_project("/p", "p").unwrap().id;
    s.update_project(p, Some(work), Some(ItemState::Archived))
        .unwrap()
        .unwrap();
    let restore = |s: &Store| {
        let (q, changed) = s
            .update_project(p, None, Some(ItemState::Active))
            .unwrap()
            .unwrap();
        (q.collection_id, q.state, changed)
    };
    assert_eq!(restore(&s), (work, ItemState::Active, true));
    assert_eq!(
        restore(&s),
        (work, ItemState::Active, false),
        "already active"
    );
}

/// H4a: the Hub's marked canvases move or archive together. A refusal anywhere in the list
/// leaves every workspace as it was; otherwise each says whether it changed.
#[test]
fn update_projects_changes_all_or_nothing() {
    let (_d, s) = store();
    let work = add(&s, "Work");
    let p: Vec<ProjectId> = (1..=3)
        .map(|i| s.add_project(&format!("/p{i}"), "p").unwrap().id)
        .collect();
    let patch = |project_id, collection_id, state| ProjectPatch {
        project_id,
        collection_id,
        state,
    };
    let now = |s: &Store| -> Vec<(CollectionId, ItemState)> {
        p.iter()
            .map(|&id| {
                let q = s.get_project(id).unwrap().unwrap();
                (q.collection_id, q.state)
            })
            .collect()
    };
    let before = now(&s);
    // The last one names a collection that does not exist: the first two stay put too.
    let refused = s
        .update_projects(&[
            patch(p[0], Some(work), None),
            patch(p[1], None, Some(ItemState::Archived)),
            patch(p[2], Some(99), None),
        ])
        .unwrap();
    assert_eq!(refused, Err(Refusal::NoCollection(99)));
    let unknown = s
        .update_projects(&[patch(p[0], Some(work), None), patch(42, None, None)])
        .unwrap();
    assert_eq!(unknown, Err(Refusal::NoProject(42)));
    assert_eq!(now(&s), before);
    let done = s
        .update_projects(&[
            patch(p[0], Some(work), None),
            patch(p[1], Some(INBOX), Some(ItemState::Archived)),
            patch(p[2], Some(INBOX), None),
        ])
        .unwrap()
        .unwrap();
    let changed: Vec<(ProjectId, bool)> = done.iter().map(|(q, c)| (q.id, *c)).collect();
    assert_eq!(changed, [(p[0], true), (p[1], true), (p[2], false)]);
    assert_eq!(
        now(&s),
        [
            (work, ItemState::Active),
            (INBOX, ItemState::Archived),
            (INBOX, ItemState::Active)
        ]
    );
    assert_eq!(done[1].0, s.get_project(p[1]).unwrap().unwrap());
}

/// Review fix 1: a workspace filed somewhere else since the delete stays where it was put.
#[test]
fn restore_moves_back_only_the_workspaces_still_in_the_inbox() {
    let (_d, s) = store();
    let (work, school) = (add(&s, "Work"), add(&s, "School"));
    let p: Vec<ProjectId> = (1..=3)
        .map(|i| s.add_project(&format!("/p{i}"), "p").unwrap().id)
        .collect();
    for &pid in &p {
        s.update_project(pid, Some(work), None).unwrap().unwrap();
    }
    let moved: Vec<ProjectId> = s
        .delete_collection(work)
        .unwrap()
        .unwrap()
        .iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(moved, p);
    s.update_project(p[1], Some(school), None).unwrap().unwrap();
    let (_, back) = s.restore_collection(work, &moved).unwrap().unwrap();
    let back: Vec<ProjectId> = back.unwrap().iter().map(|m| m.id).collect();
    assert_eq!(back, [p[0], p[2]]);
    let now: Vec<CollectionId> = p
        .iter()
        .map(|&id| s.get_project(id).unwrap().unwrap().collection_id)
        .collect();
    assert_eq!(now, [work, school, work]);
}

/// Review fix 2: undo need not go in reverse order. A deleted collection keeps its place in
/// the order of every row, so it comes back between the neighbours it had; a move takes only
/// the moved collection out of that order.
#[test]
fn a_restore_lands_between_its_old_neighbours_in_any_order() {
    let (_d, s) = store();
    let [a, b, c, d] = ["A", "B", "C", "D"].map(|n| add(&s, n));
    s.delete_collection(b).unwrap().unwrap();
    s.delete_collection(c).unwrap().unwrap();
    assert_eq!(names(&s), ["Inbox", "A", "D"]);
    // B first (not the last deleted), then C.
    assert_eq!(s.restore_collection(b, &[]).unwrap().unwrap().0.position, 2);
    assert_eq!(names(&s), ["Inbox", "A", "B", "D"]);
    assert_eq!(s.restore_collection(c, &[]).unwrap().unwrap().0.position, 3);
    assert_eq!(names(&s), ["Inbox", "A", "B", "C", "D"]);
    // A moves away while B is deleted: B comes back before C, not after A.
    s.delete_collection(b).unwrap().unwrap();
    s.move_collection(a, 3).unwrap().unwrap();
    assert_eq!(names(&s), ["Inbox", "C", "D", "A"]);
    assert_eq!(s.restore_collection(b, &[]).unwrap().unwrap().0.position, 1);
    assert_eq!(names(&s), ["Inbox", "B", "C", "D", "A"]);
    // D moves up past a deleted C: C stays after B.
    s.delete_collection(c).unwrap().unwrap();
    s.move_collection(d, 1).unwrap().unwrap();
    assert_eq!(names(&s), ["Inbox", "D", "B", "A"]);
    s.restore_collection(c, &[]).unwrap().unwrap();
    assert_eq!(names(&s), ["Inbox", "D", "B", "C", "A"]);
    assert_well_formed(&s);
}

/// Every row, deleted ones too, in the store's order, with whether it is deleted. Checks that
/// the order key is 0, 1, 2 ... with no gaps.
fn all_rows(s: &Store) -> Vec<(CollectionId, bool)> {
    let db = s.db();
    let rows: Vec<(CollectionId, bool, u32)> = db
        .prepare(
            "SELECT id, deleted_at IS NOT NULL, sort_order FROM collections ORDER BY sort_order",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<DbResult<_>>()
        .unwrap();
    for (i, r) in rows.iter().enumerate() {
        assert_eq!(r.2 as usize, i, "{rows:?}");
    }
    rows.into_iter().map(|(id, d, _)| (id, d)).collect()
}

/// Review fix 8: any sequence of changes, refused or not, does what a plain model of the rules
/// does. The model is every row in order (deleted ones keep their place), where each
/// workspace is, and what each delete moved; restores pick any deleted collection.
#[test]
fn any_sequence_of_changes_matches_a_model_of_the_rules() {
    use std::collections::HashMap;
    let (_d, s) = store();
    let projects: Vec<ProjectId> = (0..4)
        .map(|i| s.add_project(&format!("/w{i}"), "w").unwrap().id)
        .collect();
    // (id, name, deleted), in order.
    let mut rows: Vec<(CollectionId, String, bool)> = vec![(INBOX, "Inbox".into(), false)];
    let mut filed: HashMap<ProjectId, CollectionId> =
        projects.iter().map(|&p| (p, INBOX)).collect();
    let mut moved_by: HashMap<CollectionId, Vec<ProjectId>> = HashMap::new();
    let mut next_id = INBOX + 1;
    // Changes that went through, per kind: the sequence must exercise each one.
    let mut done = [0; 5];
    // xorshift: a fixed pseudo-random sequence, the same on every run.
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    let taken = |rows: &[(CollectionId, String, bool)], name: &str| {
        rows.iter().any(|r| !r.2 && r.1 == name)
    };
    for step in 0..400 {
        let live: Vec<CollectionId> = rows.iter().filter(|r| !r.2).map(|r| r.0).collect();
        let pick = live[next(live.len() as u64) as usize];
        let kind = next(5) as usize;
        let ok = match kind {
            0 => {
                let name = format!("c{}", next(6));
                let got = s.add_collection(&name).unwrap();
                if taken(&rows, &name) {
                    assert_eq!(got, Err(Refusal::NameTaken), "step {step}");
                    false
                } else {
                    let c = got.unwrap();
                    assert_eq!((c.id, c.position as usize), (next_id, live.len()));
                    rows.push((next_id, name, false));
                    next_id += 1;
                    true
                }
            }
            1 => {
                let to = next(live.len() as u64 + 1) as usize;
                let from = live.iter().position(|&id| id == pick).unwrap();
                let want = if pick == INBOX || to == 0 {
                    Err(Refusal::InboxLocked)
                } else if to >= live.len() {
                    Err(Refusal::PastTheEnd)
                } else {
                    Ok((to, from != to))
                };
                let got = s
                    .move_collection(pick, to as u32)
                    .unwrap()
                    .map(|(c, moved)| (c.position as usize, moved));
                assert_eq!(got, want, "step {step}: move {pick} to {to}");
                let moved = want == Ok((to, true));
                if moved {
                    // Out of the order, then in next to the live one that was at `to`.
                    let target = live[to];
                    let row = rows.remove(rows.iter().position(|r| r.0 == pick).unwrap());
                    let at = rows.iter().position(|r| r.0 == target).unwrap();
                    rows.insert(if to < from { at } else { at + 1 }, row);
                }
                moved
            }
            2 => {
                let got = s.delete_collection(pick).unwrap();
                if pick == INBOX {
                    assert_eq!(got, Err(Refusal::InboxLocked), "step {step}");
                    false
                } else {
                    let mut want: Vec<ProjectId> = projects
                        .iter()
                        .copied()
                        .filter(|p| filed[p] == pick)
                        .collect();
                    want.sort_unstable();
                    let got: Vec<ProjectId> = got.unwrap().iter().map(|p| p.id).collect();
                    assert_eq!(got, want, "step {step}: delete {pick}");
                    for &p in &want {
                        filed.insert(p, INBOX);
                    }
                    rows.iter_mut().find(|r| r.0 == pick).unwrap().2 = true;
                    moved_by.insert(pick, want);
                    true
                }
            }
            3 => {
                let deleted: Vec<CollectionId> = rows.iter().filter(|r| r.2).map(|r| r.0).collect();
                if deleted.is_empty() {
                    false
                } else {
                    let id = deleted[next(deleted.len() as u64) as usize];
                    let name = rows.iter().find(|r| r.0 == id).unwrap().1.clone();
                    let listed = moved_by[&id].clone();
                    let got = s.restore_collection(id, &listed).unwrap();
                    if taken(&rows, &name) {
                        assert_eq!(got, Err(Refusal::NameTaken), "step {step}");
                        false
                    } else {
                        let (c, moved) = got.unwrap();
                        rows.iter_mut().find(|r| r.0 == id).unwrap().2 = false;
                        let at = rows.iter().filter(|r| !r.2).position(|r| r.0 == id);
                        assert_eq!(Some(c.position as usize), at, "step {step}");
                        // Back: only the listed workspaces still in the Inbox.
                        let want: Vec<ProjectId> =
                            listed.into_iter().filter(|p| filed[p] == INBOX).collect();
                        let got: Vec<ProjectId> = moved.unwrap().iter().map(|p| p.id).collect();
                        assert_eq!(got, want, "step {step}: restore {id}");
                        for p in want {
                            filed.insert(p, id);
                        }
                        true
                    }
                }
            }
            _ => {
                let p = projects[next(projects.len() as u64) as usize];
                let (q, changed) = s.update_project(p, Some(pick), None).unwrap().unwrap();
                assert_eq!((q.collection_id, changed), (pick, filed[&p] != pick));
                filed.insert(p, pick);
                changed
            }
        };
        done[kind] += usize::from(ok);
        // The store is the model: the live list, the order of every row, each workspace.
        let want: Vec<Collection> = rows
            .iter()
            .filter(|r| !r.2)
            .enumerate()
            .map(|(i, r)| Collection {
                id: r.0,
                name: r.1.clone(),
                position: i as u32,
            })
            .collect();
        assert_eq!(s.list_collections().unwrap(), want, "step {step}");
        let order: Vec<(CollectionId, bool)> = rows.iter().map(|r| (r.0, r.2)).collect();
        assert_eq!(all_rows(&s), order, "step {step}");
        for &p in &projects {
            let c = s.get_project(p).unwrap().unwrap().collection_id;
            assert_eq!(c, filed[&p], "step {step}: workspace {p}");
        }
    }
    assert!(done.iter().all(|&n| n >= 10), "{done:?}");
}
