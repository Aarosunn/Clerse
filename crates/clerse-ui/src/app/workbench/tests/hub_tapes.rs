//! The Hub's flows, replayed from tapes recorded off the real daemon (`dev/fixtures/tapes/hub-*`,
//! how: `dev/fixtures/tapes/README.md`): each test steps a tape request by request and reads the Hub
//! scene the model would draw after it. The scene logic has its own tests; these prove the
//! recorded daemon answers and events end up on the Hub's screen.
use super::*;
use crate::hub::live::{HomeView, open_settings, scene};
use crate::hub::model::{Cost, MenuScene, Overlay, Page, Permissions, Section};
use clerse_protocol::{ItemState, Node};

/// When the tapes were recorded (2026-12-09, mid-morning UTC): the Hub's clock.
const RECORDED_MS: i64 = 1_796_811_600_000;

/// The tape's line count once the `nth` (from 0) request of `method` is done: the request, its
/// answer and the events that follow it, up to the next request.
fn through(tape: &str, method: &str, nth: usize) -> usize {
    let path = format!(
        "{}/../../dev/fixtures/tapes/{tape}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let is_call = |v: &serde_json::Value| v["dir"] == "c2d";
    let at = lines
        .iter()
        .enumerate()
        .filter(|(_, v)| is_call(v) && v["msg"]["method"] == method)
        .nth(nth)
        .unwrap_or_else(|| panic!("{tape} has no request {nth} of {method}"))
        .0;
    lines[at + 1..]
        .iter()
        .position(is_call)
        .map_or(lines.len(), |next| at + 1 + next)
}

/// A live window on an empty model, to play a tape into.
fn open_empty(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(Model::new("/w"), w, cx));
    cx.run_until_parked();
    (wb, cx)
}

/// Plays the tape on from line `from` until the `nth` request of `method` is done; returns where
/// it stopped.
fn play_through(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    tape: &str,
    from: usize,
    method: &str,
    nth: usize,
) -> usize {
    let to = through(tape, method, nth);
    play_tape_lines(wb, cx, tape, from..to);
    to
}

/// What the Hub shows now, with its sheet open on `section` when given.
fn hub(wb: &Entity<Workbench>, cx: &mut VisualTestContext, section: Option<Section>) -> MenuScene {
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        match section {
            Some(s) => open_settings(&mut m.menu, Some(s)),
            None => m.menu.layer = crate::hub::live::Layer::None,
        }
        scene(&m.menu_live(RECORDED_MS), &m.menu)
    })
}

fn rows_of(scene: &MenuScene) -> Vec<(String, String)> {
    let home = &scene.screen.as_ref().unwrap().main;
    home.table
        .rows()
        .map(|r| (r.name.clone(), r.collection.clone()))
        .collect()
}

/// The sidebar's collection rows: name and count.
fn collections_of(scene: &MenuScene) -> Vec<(String, Option<u32>)> {
    let side = &scene.screen.as_ref().unwrap().shell.sidebar;
    let rows = side.collections.iter();
    rows.map(|c| (c.label.clone(), c.count)).collect()
}

fn threads_of(scene: &MenuScene) -> Vec<u32> {
    let home = &scene.screen.as_ref().unwrap().main;
    home.table.rows().map(|r| r.threads).collect()
}

fn show(wb: &Entity<Workbench>, cx: &mut VisualTestContext, view: HomeView) {
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.menu.home_view = view;
    });
}

fn chat_root(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (usize, Node) {
    wb.read_with(cx, |t, _| {
        let nodes = &t.live_ref().unwrap().model.nodes;
        let at = nodes.iter().position(|n| n.id == 1).unwrap();
        (at, nodes[at].clone())
    })
}

#[gpui::test]
fn an_archived_chat_keeps_its_place_and_an_archived_canvas_moves_to_the_archive(
    cx: &mut TestAppContext,
) {
    let tape = "hub-archive.ndjson";
    let (wb, cx) = open_empty(cx);
    let at = play_through(&wb, cx, tape, 0, "turn.send", 0);
    let (place, chat) = chat_root(&wb, cx);
    assert_eq!(chat.content.state, ItemState::Active);

    // The chat is archived where it stands: same node, same slot, and the canvas still lists it.
    let at = play_through(&wb, cx, tape, at, "chat.update", 0);
    let (archived_place, chat) = chat_root(&wb, cx);
    assert_eq!(chat.content.state, ItemState::Archived);
    assert_eq!(archived_place, place);
    assert_eq!(threads_of(&hub(&wb, cx, None)), [1]);

    // Brought back, the same.
    let at = play_through(&wb, cx, tape, at, "chat.update", 1);
    let (restored_place, chat) = chat_root(&wb, cx);
    assert_eq!(chat.content.state, ItemState::Active);
    assert_eq!(restored_place, place);
    assert_eq!(threads_of(&hub(&wb, cx, None)), [1]);

    // The canvas archived: out of Recent, in the Archive with its chat, and the sidebar counts it.
    let at = play_through(&wb, cx, tape, at, "project.update_many", 0);
    let sc = hub(&wb, cx, None);
    assert_eq!(rows_of(&sc), []);
    assert_eq!(sc.screen.unwrap().shell.sidebar.nav[1].count, Some(1));
    show(&wb, cx, HomeView::Archive);
    let sc = hub(&wb, cx, None);
    assert_eq!(rows_of(&sc), [("proj".to_string(), "Inbox".to_string())]);
    assert_eq!(threads_of(&sc), [1]);

    // And back from it: in Recent again, the Archive empty.
    play_through(&wb, cx, tape, at, "project.update", 0);
    assert_eq!(rows_of(&hub(&wb, cx, None)), []);
    show(&wb, cx, HomeView::Recent);
    let sc = hub(&wb, cx, None);
    assert_eq!(rows_of(&sc).len(), 1);
    assert_eq!(sc.screen.unwrap().shell.sidebar.nav[1].count, None);
}

#[gpui::test]
fn collections_are_added_moved_deleted_and_restored_with_their_canvas(cx: &mut TestAppContext) {
    let tape = "hub-collections.ndjson";
    let (wb, cx) = open_empty(cx);
    // An empty Inbox shows no count (menu.js `sidebarRaw`); an empty collection shows 0.
    let inbox = |n: u32| ("Inbox".to_string(), (n > 0).then_some(n));
    let work = |n| ("Work".to_string(), Some(n));
    let play = |n| ("Play".to_string(), Some(n));

    // The canvas sits in the Inbox; Work, then Play, are added after it.
    let at = play_through(&wb, cx, tape, 0, "collection.list", 0);
    assert_eq!(collections_of(&hub(&wb, cx, None)), [inbox(1)]);
    let at = play_through(&wb, cx, tape, at, "collection.add", 0);
    assert_eq!(collections_of(&hub(&wb, cx, None)), [inbox(1), work(0)]);
    let at = play_through(&wb, cx, tape, at, "collection.add", 1);
    assert_eq!(
        collections_of(&hub(&wb, cx, None)),
        [inbox(1), work(0), play(0)]
    );

    // The canvas filed in Work.
    let at = play_through(&wb, cx, tape, at, "project.update", 0);
    let sc = hub(&wb, cx, None);
    assert_eq!(collections_of(&sc), [inbox(0), work(1), play(0)]);
    assert_eq!(rows_of(&sc), [("proj".into(), "Work".into())]);

    // Play moved up past Work.
    let at = play_through(&wb, cx, tape, at, "collection.move", 0);
    assert_eq!(
        collections_of(&hub(&wb, cx, None)),
        [inbox(0), play(0), work(1)]
    );

    // Work deleted: its canvas is in the Inbox again.
    let at = play_through(&wb, cx, tape, at, "collection.delete", 0);
    let sc = hub(&wb, cx, None);
    assert_eq!(collections_of(&sc), [inbox(1), play(0)]);
    assert_eq!(rows_of(&sc), [("proj".into(), "Inbox".into())]);

    // Restored with the canvas the delete answered, after Play where it stood.
    play_through(&wb, cx, tape, at, "collection.restore", 0);
    let sc = hub(&wb, cx, None);
    assert_eq!(collections_of(&sc), [inbox(0), play(0), work(1)]);
    assert_eq!(rows_of(&sc), [("proj".into(), "Work".into())]);
}

fn permissions(sc: MenuScene) -> Permissions {
    match sc.overlay {
        Some(Overlay::Settings(s)) => match s.page {
            Page::Permissions(p) => *p,
            p => panic!("{p:?}"),
        },
        o => panic!("{o:?}"),
    }
}

/// The tools of the Permissions page's rules, newest first.
fn rules_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    let p = permissions(hub(wb, cx, Some(Section::Permissions)));
    p.rules
        .iter()
        .map(|r| (r.tool.clone(), r.project.clone()))
        .collect()
}

#[gpui::test]
fn an_always_allow_answer_makes_a_rule_the_hub_lists_removes_and_restores(cx: &mut TestAppContext) {
    let tape = "hub-allow-rules.ndjson";
    let rule = || vec![("Write".to_string(), "proj".to_string())];
    let (wb, cx) = open_empty(cx);

    // The daemon made the rule when the prompt was answered `allow_always`.
    let at = play_through(&wb, cx, tape, 0, "permission.respond", 0);
    assert_eq!(rules_of(&wb, cx), rule());
    // The list read must fill the page by itself (R-C4: the push above already had).
    wb.update(cx, |t, _| t.live_mut().unwrap().model.allow_rules.clear());
    assert_eq!(rules_of(&wb, cx), []);
    let at = play_through(&wb, cx, tape, at, "allow_rule.list", 0);
    assert_eq!(rules_of(&wb, cx), rule());

    // Removed.
    let at = play_through(&wb, cx, tape, at, "allow_rule.delete", 0);
    assert_eq!(rules_of(&wb, cx), []);

    // Restored: the same rule is back.
    play_through(&wb, cx, tape, at, "allow_rule.restore", 0);
    assert_eq!(rules_of(&wb, cx), rule());
}

fn cost_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Cost {
    match hub(wb, cx, Some(Section::Cost)).overlay {
        Some(Overlay::Settings(s)) => match s.page {
            Page::Cost(c) => *c,
            p => panic!("{p:?}"),
        },
        o => panic!("{o:?}"),
    }
}

#[gpui::test]
fn the_turns_reported_cost_is_the_cost_page(cx: &mut TestAppContext) {
    let tape = "hub-cost.ndjson";
    let (wb, cx) = open_empty(cx);
    // The turn has ended (its events follow `turn.send`'s answer) but the spend is not read yet.
    let turn = play_through(&wb, cx, tape, 0, "turn.send", 0);
    assert!(cost_of(&wb, cx).empty, "nothing read yet");

    play_tape_lines(&wb, cx, tape, turn..usize::MAX);
    let c = cost_of(&wb, cx);
    assert!(!c.empty);
    // The one turn's `cost_usd` (0.00637419), to the cent, all of it today's.
    assert_eq!(c.total, "$0.01");
    assert_eq!(c.days.len(), 30);
    assert_eq!(c.days.last().map(|d| d.cents.as_str()), Some("$0.01"));
    assert!(c.days[..29].iter().all(|d| d.usd == 0.0));
    let rows: Vec<_> = c.rows.iter().map(|r| (&*r.name, &*r.share)).collect();
    assert_eq!(rows, [("proj", "100.0%")]);
}
