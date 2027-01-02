use super::abroad::open_two;
use super::sections::{screen, settle};
use super::*;
use crate::canvas::scene::Rect;
use crate::canvas::section::{self, Solved};
use crate::canvas::views_window;
use crate::terminal::TerminalCardView;
use crate::viewer::card_win;
use clerse_protocol::{
    CanvasLayout, Card, CardKind, NodeId, SectionLayout, SectionTile, ShellName, Terminal,
    TerminalId, TerminalState, ViewsWindow,
};

const LAPTOP: NodeId = 1;
const OTHER: NodeId = 10;
const BUSY: [TerminalId; 2] = [4, 5];
const AT_FIRST: &str = "1: chat | v1 v2 | 1 2 | (3) 4 | _5 ; 10: chat | 6 7 | _8";

fn terminal(id: TerminalId) -> Terminal {
    Terminal {
        id,
        project_id: 1,
        folder: "/w".into(),
        name: (id != 2).then(|| format!("shell {id}")),
        shell: ShellName("0".repeat(32)),
        state: TerminalState::Open,
        busy: BUSY.contains(&id),
        cols: None,
        rows: None,
        exit_code: None,
        opened_at: 0,
    }
}

fn card(id: TerminalId) -> Card {
    Card::Terminal { terminal: id }
}

fn side_by_side(a: TerminalId, b: TerminalId) -> serde_json::Value {
    let leaf = |id| json!({"leaf": {"terminal": id}});
    json!({"split": {"dir": "row", "share": 0.5, "a": leaf(a), "b": leaf(b)}})
}

fn lay_out(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    windows: [serde_json::Value; 2],
    stacks: serde_json::Value,
) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.terminals = (1..=8).map(terminal).collect();
        let mut all: Vec<_> = l.sections.iter().map(|d| d.layout.clone()).collect();
        for (s, windows) in all.iter_mut().zip(windows) {
            s.windows = serde_json::from_value(windows).unwrap();
            s.w = 3000.;
        }
        all[0].stacks = serde_json::from_value(stacks).unwrap();
        let calls = l.model.arrange(&[], &all, None);
        l.send_all(calls);
        l.dirty = true;
    });
    draw(cx);
    cx.update(|window, _| window.activate_window());
    see_all(wb, cx);
    sent(wb, cx);
}

fn see_all(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.2;
        t.camera.pan = point(100., 40.);
    });
    draw(cx);
}

fn open_terminals(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_two(false, cx);
    let windows = [
        json!([
            {"id": 1, "cards": [1, 2]},
            {"id": 2, "cards": [{"terminal": 1}, {"terminal": 2}], "tree": side_by_side(1, 2)},
            {"id": 3, "cards": [{"terminal": 3}]},
            {"id": 4, "cards": [{"terminal": 4}]},
            {"id": 5, "minimised": true, "cards": [{"terminal": 5}]},
        ]),
        json!([
            {"id": 11, "cards": [{"terminal": 6}, {"terminal": 7}], "tree": side_by_side(6, 7)},
            {"id": 12, "minimised": true, "cards": [{"terminal": 8}]},
        ]),
    ];
    lay_out(&wb, cx, windows, json!([{"tabs": [3, 4], "shown": 3}]));
    assert_eq!(places(&wb, cx), AT_FIRST);
    (wb, cx)
}

fn section_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: NodeId) -> section::Drawn {
    wb.read_with(cx, |t, _| {
        let all = &t.live_ref().unwrap().sections;
        all.iter()
            .find(|d| d.layout.root == chat)
            .expect("on the canvas")
            .clone()
    })
}

fn solved(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: NodeId) -> Solved {
    section::solve(&section_of(wb, cx, chat).layout)
}

fn words_of(d: &section::Drawn) -> String {
    let now = section::solve(&d.layout);
    let word = |c: &Card| match c {
        Card::View(v) => format!("v{v}"),
        Card::Terminal { terminal } => terminal.to_string(),
    };
    let cards = |id| {
        let drawn = now.cards.iter().find(|(w, _)| *w == id);
        let in_order: Vec<_> = match drawn {
            Some((_, c)) => c.cards.iter().map(|(c, _)| word(c)).collect(),
            None => {
                let w = views_window::find(&d.layout, id).unwrap();
                w.cards.iter().map(word).collect()
            }
        };
        in_order.join(" ")
    };
    let tile = |(t, _): (SectionTile, Rect)| {
        let SectionTile::Views(id) = t else {
            return "chat".to_string();
        };
        let tabs = views_window::tabs(&d.layout, &d.open, id);
        let tab = |t: &i64| match *t == id && tabs.len() > 1 {
            true => format!("({})", cards(*t)),
            false => cards(*t),
        };
        tabs.iter().map(tab).collect::<Vec<_>>().join(" ")
    };
    let symbols = views_window::minimised(&d.layout, &d.open);
    let symbols = symbols.iter().map(|(id, _)| format!("_{}", cards(*id)));
    let all: Vec<_> = now.all().map(tile).chain(symbols).collect();
    format!("{}: {}", d.layout.root, all.join(" | "))
}

fn places(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    [LAPTOP, OTHER]
        .map(|chat| words_of(&section_of(wb, cx, chat)))
        .join(" ; ")
}

fn stored(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> CanvasLayout {
    wb.read_with(cx, |t, _| {
        let model = &t.live_ref().unwrap().model;
        model.saved_layout().unwrap().clone()
    })
}

fn tiles_and_cards(layout: &CanvasLayout) -> Vec<Solved> {
    layout.sections.iter().map(section::solve).collect()
}

fn part(r: Rect, x: f32, y: f32) -> (f32, f32) {
    (r.x + r.w * x, r.y + r.h * y)
}

#[derive(Clone, Copy, Debug)]
enum At {
    Card(TerminalId, f32, f32),
    Tile(NodeId, SectionTile, f32, f32),
    TabRow(NodeId, i64, f32),
    Symbol(NodeId, i64),
}

fn spot(wb: &Entity<Workbench>, cx: &mut VisualTestContext, at: At) -> Point<Pixels> {
    let world = match at {
        At::Card(id, x, y) => {
            let of = |chat| solved(wb, cx, chat).card(card(id));
            let mut rects = [LAPTOP, OTHER].map(of).into_iter().flatten();
            part(rects.next().expect("the card is shown"), x, y)
        }
        At::Tile(chat, t, x, y) => part(solved(wb, cx, chat).tile(t).expect("a tile"), x, y),
        At::TabRow(chat, id, from_the_end) => {
            let r = solved(wb, cx, chat).tile(SectionTile::Views(id)).unwrap();
            (r.x + r.w - from_the_end, r.y + section::TAB as f32 / 2.)
        }
        At::Symbol(chat, id) => {
            let d = section_of(wb, cx, chat);
            let mut all = crate::canvas::landing::symbol_rects(&d);
            part(all.find(|(w, _)| *w == id).expect("a symbol").1, 0.5, 0.5)
        }
    };
    screen(wb, cx, world)
}

#[derive(Clone, Copy, Debug)]
enum Grab {
    Card(TerminalId),
    Tab(i64),
    Window(NodeId, i64),
}

fn handle(wb: &Entity<Workbench>, cx: &mut VisualTestContext, what: Grab) -> Point<Pixels> {
    let named = |cx: &mut VisualTestContext, name: String| {
        let at = cx.debug_bounds(sel(name.clone()));
        at.unwrap_or_else(|| panic!("{name} is not drawn")).center()
    };
    match what {
        Grab::Card(id) => named(cx, format!("terminal-head-{}", card_win(card(id)))),
        Grab::Tab(id) => named(cx, format!("views-tab-{id}")),
        Grab::Window(chat, id) => {
            let free_end = clerse_theme::tokens::VIEWS_WIN_TAB_KEEP + 12.;
            spot(wb, cx, At::TabRow(chat, id, free_end))
        }
    }
}

fn hold(wb: &Entity<Workbench>, cx: &mut VisualTestContext, what: Grab, to: At) -> Point<Pixels> {
    let grab = handle(wb, cx, what);
    let to = spot(wb, cx, to);
    let m = Modifiers::default();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    settle(wb, cx);
    to
}

fn let_go(wb: &Entity<Workbench>, cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    settle(wb, cx);
}

fn drag(wb: &Entity<Workbench>, cx: &mut VisualTestContext, what: Grab, to: At) {
    let at = hold(wb, cx, what, to);
    let_go(wb, cx, at);
}

fn step(wb: &Entity<Workbench>, cx: &mut VisualTestContext, back: bool) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        let calls = if back { l.model.undo() } else { l.model.redo() };
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    });
    settle(wb, cx);
}

fn next_step(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        (m.undo.next(m.surface().unwrap(), true)).map(|e| e.label.clone())
    })
}

fn view_of_card(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: TerminalId,
) -> Option<Entity<TerminalCardView>> {
    wb.read_with(cx, |t, _| t.terminals.get(&card_win(card(id))).cloned())
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

#[gpui::test]
fn a_section_shows_its_terminal_windows_their_tabs_and_their_symbol(cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    let tiled = wb.read_with(cx, |t, _| t.scene.sections[0].tiled.clone().unwrap());
    let windows: Vec<_> = (tiled.views.iter())
        .map(|v| (v.kind, v.label(), v.cards.clone()))
        .collect();
    let shells = |ids: &[TerminalId]| ids.iter().map(|id| card_win(card(*id))).collect::<Vec<_>>();
    let views = vec![card_win(Card::View(1)), card_win(Card::View(2))];
    let (view, shell) = (CardKind::View, CardKind::Terminal);
    assert_eq!(
        windows,
        [
            (view, "Views \u{b7} 2".into(), views),
            (shell, "Terminals \u{b7} 2".into(), shells(&[1, 2])),
            (shell, "Terminals 2 \u{b7} 1".into(), shells(&[3])),
        ]
    );
    let tabs: Vec<_> = (tiled.views[2].tabs.iter())
        .map(|t| (t.id, t.label.as_str(), t.running))
        .collect();
    let (shown, hidden) = ("Terminals 2 \u{b7} 1", "Terminals 3 \u{b7} 1");
    assert_eq!(tabs, [(3, shown, false), (4, hidden, true)]);
    let symbols: Vec<_> = (tiled.symbols.iter())
        .map(|s| (s.kind, s.name.as_str(), s.cards, s.running))
        .collect();
    assert_eq!(symbols, [(shell, "Terminals 4", 1, true)]);

    let tile = solved(&wb, cx, LAPTOP).tile(SectionTile::Views(2)).unwrap();
    for (id, is_drawn) in [(1, true), (2, true), (3, true), (4, false), (5, false)] {
        let at = cx.debug_bounds(sel(format!("terminal-card-{}", card_win(card(id)))));
        assert_eq!(at.is_some(), is_drawn, "terminal {id}");
    }
    let rects = [1, 2].map(|id| rect_of(&wb, cx, card_win(card(id))));
    assert!(rects[0].x + rects[0].w < rects[1].x, "side by side");
    for r in rects {
        assert!(tile.contains((r.x, r.y)) && tile.contains((r.x + r.w, r.y + r.h)));
    }
    assert!(cx.debug_bounds("symbol-runs").is_some());
}

#[gpui::test]
fn no_terminal_window_opens_by_itself(cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    let before = stored(&wb, cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.terminals.push(terminal(9));
        l.model.terminals.push(Terminal {
            project_id: 2,
            ..terminal(1)
        });
        l.dirty = true;
    });
    draw(cx);
    assert_eq!(places(&wb, cx), AT_FIRST);
    assert_eq!(stored(&wb, cx), before);
    assert!(view_of_card(&wb, cx, 1).is_some(), "the others are drawn");
    assert!(view_of_card(&wb, cx, 9).is_none());
}

fn each_move_is_one_step_there_and_back(moves: &[(Grab, At, &str)], cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    let before = stored(&wb, cx);
    for &(what, to, want) in moves {
        let case = format!("{what:?} to {to:?}");
        drag(&wb, cx, what, to);
        assert_eq!(places(&wb, cx), want, "{case}");
        let after = stored(&wb, cx);
        let saves = sections_saved(&sent(&wb, cx)).len();
        assert!(saves >= 1, "{case} is saved");
        step(&wb, cx, true);
        assert_eq!(places(&wb, cx), AT_FIRST, "{case}, undone");
        let (now, was) = (stored(&wb, cx), &before);
        assert_eq!(tiles_and_cards(&now), tiles_and_cards(was), "{case}, sizes");
        assert_eq!(next_step(&wb, cx), None, "{case} is one step");
        step(&wb, cx, false);
        assert_eq!(places(&wb, cx), want, "{case}, done again");
        let now = tiles_and_cards(&stored(&wb, cx));
        assert_eq!(now, tiles_and_cards(&after), "{case}, sizes again");
        step(&wb, cx, true);
        sent(&wb, cx);
    }
}

#[gpui::test]
fn a_card_moves_inside_its_section_and_back(cx: &mut TestAppContext) {
    let moves = [
        (
            Grab::Card(1),
            At::Card(2, 0.9, 0.5),
            "1: chat | v1 v2 | 2 1 | (3) 4 | _5 ; 10: chat | 6 7 | _8",
        ),
        (
            Grab::Card(1),
            At::Card(3, 0.9, 0.5),
            "1: chat | v1 v2 | 2 | (3 1) 4 | _5 ; 10: chat | 6 7 | _8",
        ),
        (
            Grab::Card(3),
            At::Card(2, 0.9, 0.5),
            "1: chat | v1 v2 | 1 2 3 | 4 | _5 ; 10: chat | 6 7 | _8",
        ),
        (
            Grab::Card(1),
            At::Symbol(LAPTOP, 5),
            "1: chat | v1 v2 | 2 | (3) 4 | _5 1 ; 10: chat | 6 7 | _8",
        ),
    ];
    each_move_is_one_step_there_and_back(&moves, cx);
}

#[gpui::test]
fn a_card_moves_to_another_section_and_back(cx: &mut TestAppContext) {
    let moves = [
        (
            Grab::Card(1),
            At::Card(7, 0.9, 0.5),
            "1: chat | v1 v2 | 2 | (3) 4 | _5 ; 10: chat | 6 7 1 | _8",
        ),
        (
            Grab::Card(3),
            At::Card(6, 0.1, 0.5),
            "1: chat | v1 v2 | 1 2 | 4 | _5 ; 10: chat | 3 6 7 | _8",
        ),
        (
            Grab::Card(6),
            At::Card(3, 0.9, 0.5),
            "1: chat | v1 v2 | 1 2 | (3 6) 4 | _5 ; 10: chat | 7 | _8",
        ),
        (
            Grab::Card(1),
            At::Symbol(OTHER, 12),
            "1: chat | v1 v2 | 2 | (3) 4 | _5 ; 10: chat | 6 7 | _8 1",
        ),
    ];
    each_move_is_one_step_there_and_back(&moves, cx);
}

#[gpui::test]
fn a_card_makes_a_window_in_a_section_that_shows_none(cx: &mut TestAppContext) {
    let (wb, cx) = open_two(false, cx);
    let windows = [
        json!([{"id": 2, "cards": [{"terminal": 1}, {"terminal": 2}]}]),
        json!([]),
    ];
    lay_out(&wb, cx, windows, json!([]));
    let first = places(&wb, cx);
    assert_eq!(first, "1: chat | 1 2 | v1 v2 ; 10: chat");
    let chat = At::Tile(OTHER, SectionTile::Chat, 0.5, 0.5);
    drag(&wb, cx, Grab::Card(1), chat);
    assert_eq!(places(&wb, cx), "1: chat | 2 | v1 v2 ; 10: chat | 1");
    step(&wb, cx, true);
    assert_eq!(places(&wb, cx), first);
    step(&wb, cx, false);
    assert_eq!(places(&wb, cx), "1: chat | 2 | v1 v2 ; 10: chat | 1");
}

#[gpui::test]
fn a_tab_moves_to_every_place_and_back(cx: &mut TestAppContext) {
    let moves = [
        (
            Grab::Tab(4),
            At::Tile(LAPTOP, SectionTile::Views(3), 0.02, 0.01),
            "1: chat | v1 v2 | 1 2 | 4 (3) | _5 ; 10: chat | 6 7 | _8",
        ),
        (
            Grab::Tab(4),
            At::Tile(LAPTOP, SectionTile::Chat, 0.5, 0.5),
            "1: chat | 4 | v1 v2 | 1 2 | 3 | _5 ; 10: chat | 6 7 | _8",
        ),
        (
            Grab::Tab(4),
            At::Tile(LAPTOP, SectionTile::Views(2), 0.5, 0.5),
            "1: chat | v1 v2 | 1 2 (4) | 3 | _5 ; 10: chat | 6 7 | _8",
        ),
        (
            Grab::Tab(3),
            At::Tile(OTHER, SectionTile::Chat, 0.5, 0.5),
            "1: chat | v1 v2 | 1 2 | 4 | _5 ; 10: chat | 3 | 6 7 | _8",
        ),
        (
            Grab::Tab(4),
            At::Tile(OTHER, SectionTile::Views(11), 0.5, 0.5),
            "1: chat | v1 v2 | 1 2 | 3 | _5 ; 10: chat | 6 7 (4) | _8",
        ),
    ];
    each_move_is_one_step_there_and_back(&moves, cx);
}

#[gpui::test]
fn a_window_moves_to_every_place_and_back(cx: &mut TestAppContext) {
    let moves = [
        (
            Grab::Window(LAPTOP, 2),
            At::Tile(LAPTOP, SectionTile::Chat, 0.5, 0.5),
            "1: chat | 1 2 | v1 v2 | (3) 4 | _5 ; 10: chat | 6 7 | _8",
        ),
        (
            Grab::Window(LAPTOP, 2),
            At::Tile(LAPTOP, SectionTile::Views(3), 0.5, 0.5),
            "1: chat | v1 v2 | 3 4 (1 2) | _5 ; 10: chat | 6 7 | _8",
        ),
        (
            Grab::Window(LAPTOP, 2),
            At::Tile(OTHER, SectionTile::Views(11), 0.95, 0.5),
            "1: chat | v1 v2 | (3) 4 | _5 ; 10: chat | 6 7 | 1 2 | _8",
        ),
        (
            Grab::Window(LAPTOP, 3),
            At::Tile(OTHER, SectionTile::Chat, 0.5, 0.5),
            "1: chat | v1 v2 | 1 2 | _5 ; 10: chat | (3) 4 | 6 7 | _8",
        ),
        (
            Grab::Window(LAPTOP, 3),
            At::Tile(OTHER, SectionTile::Views(11), 0.5, 0.5),
            "1: chat | v1 v2 | 1 2 | _5 ; 10: chat | 6 7 (3) 4 | _8",
        ),
        (
            Grab::Window(OTHER, 11),
            At::Tile(LAPTOP, SectionTile::Views(2), 0.5, 0.5),
            "1: chat | v1 v2 | 1 2 (6 7) | (3) 4 | _5 ; 10: chat | _8",
        ),
    ];
    each_move_is_one_step_there_and_back(&moves, cx);
}

#[gpui::test]
fn a_window_keeps_its_name_in_another_section(cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        crate::views::window::rename(l, LAPTOP, 4, "servers".into());
    });
    draw(cx);
    let chat = At::Tile(OTHER, SectionTile::Chat, 0.5, 0.5);
    drag(&wb, cx, Grab::Window(LAPTOP, 3), chat);
    let said = "2 terminal windows moved to the section of chat ten 10 (u undoes)";
    assert_eq!(status(&wb, cx), said);
    assert_eq!(
        next_step(&wb, cx).as_deref(),
        Some("move 2 terminal windows")
    );
    let d = section_of(&wb, cx, OTHER);
    let names = (d.layout.windows.iter())
        .filter(|w| w.cards.iter().any(|c| [card(3), card(4)].contains(c)))
        .map(views_window::name);
    assert_eq!(names.collect::<Vec<_>>(), ["Terminals 3", "servers"]);
    wb.read_with(cx, |t, _| {
        let picked = t.live_ref().unwrap().model.selected;
        assert_eq!(picked, Some(11), "the chat it stands beside now");
    });
}

#[gpui::test]
fn a_terminal_finds_no_place_in_a_views_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    let before = tiles_and_cards(&stored(&wb, cx));
    let views = |x, y| At::Tile(LAPTOP, SectionTile::Views(1), x, y);
    let held = [
        (Grab::Card(1), views(0.5, 0.5)),
        (Grab::Card(1), views(0.95, 0.5)),
        (Grab::Card(6), views(0.5, 0.5)),
        (Grab::Tab(4), views(0.5, 0.5)),
        (Grab::Window(LAPTOP, 2), views(0.5, 0.5)),
        (Grab::Window(OTHER, 11), views(0.5, 0.5)),
    ];
    let is_over_views = |cx: &mut VisualTestContext, at: Point<Pixels>| {
        let corner = |cx: &mut VisualTestContext, x, y| spot(&wb, cx, views(x, y));
        let (a, b) = (corner(cx, 0., 0.), corner(cx, 1., 1.));
        a.x < at.x && at.x < b.x && a.y < at.y && at.y < b.y
    };
    for (what, to) in held {
        let at = hold(&wb, cx, what, to);
        assert!(cx.debug_bounds("in-hand").is_some(), "{what:?} is held");
        let marked = cx.debug_bounds("landing-box").map(|b| b.center());
        assert!(
            !marked.is_some_and(|at| is_over_views(cx, at)),
            "{what:?} over {to:?}"
        );
        let_go(&wb, cx, at);
        assert_eq!(places(&wb, cx), AT_FIRST, "{what:?} over {to:?}");
        assert_eq!(tiles_and_cards(&stored(&wb, cx)), before);
        assert_eq!(next_step(&wb, cx), None);
    }
    let grab = super::windows::head_of(cx, card_win(Card::View(2))).center();
    let to = spot(&wb, cx, At::Card(1, 0.5, 0.5));
    let m = Modifiers::default();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    settle(&wb, cx);
    assert!(cx.debug_bounds("in-hand").is_some());
    let marked = cx.debug_bounds("landing-box").map(|b| b.center());
    assert!(
        marked.is_none_or(|at| is_over_views(cx, at)),
        "nor a View there"
    );
    let_go(&wb, cx, to);
    assert_eq!(places(&wb, cx), AT_FIRST);
}

#[gpui::test]
fn a_card_keeps_its_view_wherever_it_goes(cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    let all = |cx: &mut VisualTestContext| {
        [1, 3, 6].map(|id| view_of_card(&wb, cx, id).expect("a view").entity_id())
    };
    let first = all(cx);
    let moves = [
        (Grab::Card(1), At::Card(3, 0.9, 0.5)),
        (Grab::Card(1), At::Card(6, 0.1, 0.5)),
        (
            Grab::Window(OTHER, 11),
            At::Tile(LAPTOP, SectionTile::Views(2), 0.5, 0.5),
        ),
        (
            Grab::Window(LAPTOP, 3),
            At::Tile(OTHER, SectionTile::Chat, 0.5, 0.5),
        ),
    ];
    for (what, to) in moves {
        let was = places(&wb, cx);
        drag(&wb, cx, what, to);
        assert_ne!(places(&wb, cx), was, "{what:?} moved");
        assert_eq!(all(cx), first, "{what:?} to {to:?}");
    }
    for _ in moves {
        step(&wb, cx, true);
        assert_eq!(all(cx), first);
    }
    assert_eq!(places(&wb, cx), AT_FIRST);
    see_all(&wb, cx);
    click_on(cx, "views-tab-4");
    assert_eq!(all(cx), first, "another tab shows");
}

#[gpui::test]
fn the_keys_of_a_card_colour_its_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    let lit = |cx: &mut VisualTestContext| -> Vec<i64> {
        draw(cx);
        draw(cx);
        wb.read_with(cx, |t, _| {
            let tiled = t.scene.sections.iter().filter_map(|s| s.tiled.as_ref());
            let views = tiled.flat_map(|t| &t.views);
            views.filter(|v| v.sel).map(|v| v.id).collect()
        })
    };
    assert_eq!(lit(cx), [0; 0], "no shell has the keys");
    for (id, window) in [(1, 2), (6, 11), (3, 3)] {
        let at = spot(&wb, cx, At::Card(id, 0.5, 0.5));
        click(cx, at);
        assert_eq!(lit(cx), [window], "terminal {id}");
        let card = view_of_card(&wb, cx, id).expect("a view");
        let has_keys = cx.update(|w, cx| card.focus_handle(cx).is_focused(w));
        assert!(has_keys, "and it keeps them");
    }
    click_on(cx, "views-tab-4");
    assert_eq!(lit(cx), [4], "its shell has the keys now");
    let chat = spot(&wb, cx, At::Tile(LAPTOP, SectionTile::Chat, 0.5, 0.5));
    click(cx, chat);
    assert_eq!(lit(cx), [0; 0]);
}

#[gpui::test]
fn escape_ends_a_drag_and_is_not_typed(cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    let held = view_of_card(&wb, cx, 1).unwrap();
    let told = Rc::new(std::cell::RefCell::new(vec![]));
    let hears = told.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&held, move |_, told, _| {
            if let crate::terminal::CardTells::Write(bytes) = told {
                hears.borrow_mut().push(bytes.clone());
            }
        })
    });
    let at = hold(&wb, cx, Grab::Card(1), At::Card(7, 0.9, 0.5));
    assert!(wb.read_with(cx, |t, _| t.in_hand()));
    cx.simulate_keystrokes("escape");
    settle(&wb, cx);
    assert!(!wb.read_with(cx, |t, _| t.in_hand()));
    let_go(&wb, cx, at);
    assert_eq!(places(&wb, cx), AT_FIRST);
    assert!(told.borrow().is_empty());
    cx.simulate_keystrokes("escape");
    assert_eq!(*told.borrow(), [b"\x1b".to_vec()], "the next one is typed");
}

#[gpui::test]
fn a_window_goes_to_its_symbol_and_back_with_its_name(cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    let hit = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, id, hit| {
        wb.update_in(cx, |t, w, cx| t.views_hit((LAPTOP, id), hit, w, cx));
        settle(wb, cx);
    };
    use clerse_theme::components::ViewsWinHit;
    hit(&wb, cx, 2, ViewsWinHit::Minimise);
    let away = "1: chat | v1 v2 | (3) 4 | _1 2 | _5 ; 10: chat | 6 7 | _8";
    assert_eq!(places(&wb, cx), away);
    assert_eq!(
        status(&wb, cx),
        "Terminals minimised with its 2 cards, which keep running: the round symbol at the \
         section's top right brings it back"
    );
    assert_eq!(next_step(&wb, cx).as_deref(), Some("minimise Terminals"));
    hit(&wb, cx, 2, ViewsWinHit::Back);
    assert_eq!(places(&wb, cx), AT_FIRST);
    step(&wb, cx, true);
    assert_eq!(places(&wb, cx), away);
    step(&wb, cx, true);
    assert_eq!(places(&wb, cx), AT_FIRST);
    assert_eq!(next_step(&wb, cx), None);

    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        crate::views::window::rename(l, LAPTOP, 2, "servers".into());
    });
    draw(cx);
    assert_eq!(
        status(&wb, cx),
        "terminal window renamed to servers (u undoes)"
    );
    let step_now = next_step(&wb, cx);
    assert_eq!(step_now.as_deref(), Some("rename Terminals to servers"));
}

#[gpui::test]
fn a_gutter_between_two_terminals_shares_their_room(cx: &mut TestAppContext) {
    let (wb, cx) = open_terminals(cx);
    let widths = |cx: &mut VisualTestContext| {
        draw(cx);
        [1, 2].map(|id| rect_of(&wb, cx, card_win(card(id))).w)
    };
    let before = widths(cx);
    let (a, b) = (At::Card(1, 1., 0.5), At::Card(2, 0., 0.5));
    let (a, b) = (spot(&wb, cx, a), spot(&wb, cx, b));
    let between = point((a.x + b.x) / 2., a.y);
    drag_by(cx, between, point(px(-8.), px(0.)));
    settle(&wb, cx);
    let after = widths(cx);
    assert!(after[0] < before[0] && after[1] > before[1], "{after:?}");
    step(&wb, cx, true);
    assert_eq!(widths(cx), before);
    assert_eq!(next_step(&wb, cx), None);
}

#[gpui::test]
fn an_undo_leaves_a_shell_opened_since_in_a_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_two(false, cx);
    let windows = [
        json!([{"id": 2, "cards": [{"terminal": 1}, {"terminal": 2}]}]),
        json!([]),
    ];
    lay_out(&wb, cx, windows, json!([]));
    let chat = At::Tile(OTHER, SectionTile::Chat, 0.5, 0.5);
    drag(&wb, cx, Grab::Card(1), chat);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mut all: Vec<SectionLayout> = l.sections.iter().map(|d| d.layout.clone()).collect();
        let into = all[1].windows.iter_mut().find(|w| w.cards == [card(1)]);
        into.unwrap().cards.push(card(3));
        let calls = l.model.arrange(&[], &all, None);
        l.send_all(calls);
        l.dirty = true;
    });
    draw(cx);
    assert_eq!(places(&wb, cx), "1: chat | 2 | v1 v2 ; 10: chat | 1 3");
    step(&wb, cx, true);
    assert_eq!(places(&wb, cx), "1: chat | 1 2 | v1 v2 ; 10: chat | 3");
    step(&wb, cx, false);
    let now = places(&wb, cx);
    assert!(
        now.starts_with("1: chat | 2 | v1 v2 ; 10: chat | "),
        "{now}"
    );
    assert!(now.ends_with("1 3") || now.ends_with("3 1"), "{now}");
}

fn cards_sent(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(NodeId, Vec<Card>)> {
    let layouts = sent(wb, cx).into_iter().filter_map(|c| match c {
        Call::CanvasSet { layout, .. } => Some(layout),
        _ => None,
    });
    let last = layouts.last().expect("the layout is sent");
    let of_shells = |w: &ViewsWindow| w.kind() == Some(CardKind::Terminal);
    (last.sections.iter())
        .flat_map(|s| s.windows.iter().map(|w| (s.root, w)))
        .filter(|(_, w)| of_shells(w))
        .map(|(chat, w)| (chat, w.cards.clone()))
        .collect()
}

fn undo_after_opening(since: &[TerminalId], cx: &mut TestAppContext) {
    let (wb, cx) = open_two(false, cx);
    let windows = [
        json!([{"id": 2, "cards": [{"terminal": 1}, {"terminal": 2}]}]),
        json!([]),
    ];
    lay_out(&wb, cx, windows, json!([]));
    let chat = At::Tile(OTHER, SectionTile::Chat, 0.5, 0.5);
    drag(&wb, cx, Grab::Card(1), chat);
    let opened: Vec<Card> = since.iter().copied().map(card).collect();
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mut all: Vec<SectionLayout> = l.sections.iter().map(|d| d.layout.clone()).collect();
        let into = all[1].windows.iter_mut().find(|w| w.cards == [card(1)]);
        into.unwrap().cards.extend(&opened);
        let calls = l.model.arrange(&[], &all, None);
        l.send_all(calls);
        l.dirty = true;
    });
    draw(cx);
    let both = [vec![card(1)], opened.clone()].concat();
    let moved = vec![(LAPTOP, vec![card(2)]), (OTHER, both)];
    assert_eq!(cards_sent(&wb, cx), moved);
    let back = vec![(LAPTOP, vec![card(1), card(2)]), (OTHER, opened)];
    for _ in 0..2 {
        step(&wb, cx, true);
        assert_eq!(cards_sent(&wb, cx), back, "undone");
        step(&wb, cx, false);
        assert_eq!(cards_sent(&wb, cx), moved, "done again");
    }
}

#[gpui::test]
fn an_undo_saves_a_shell_opened_since_once(cx: &mut TestAppContext) {
    undo_after_opening(&[3], cx);
}

#[gpui::test]
fn an_undo_saves_each_of_several_shells_opened_since_once(cx: &mut TestAppContext) {
    undo_after_opening(&[3, 4, 5], cx);
}

#[gpui::test]
fn the_buttons_for_shells_end_none_and_open_none(cx: &mut TestAppContext) {
    use clerse_theme::components::ViewsWinHit;
    let (wb, cx) = open_terminals(cx);
    let before = stored(&wb, cx);
    for hit in [
        ViewsWinHit::Add,
        ViewsWinHit::Close,
        ViewsWinHit::CloseTab(4),
    ] {
        wb.update_in(cx, |t, w, cx| t.views_hit((LAPTOP, 3), hit, w, cx));
        draw(cx);
        assert_eq!(stored(&wb, cx), before, "{hit:?}");
        assert!(cx.debug_bounds("views-win-menu").is_none());
        assert_eq!(next_step(&wb, cx), None);
    }
    assert_eq!(places(&wb, cx), AT_FIRST);
}
