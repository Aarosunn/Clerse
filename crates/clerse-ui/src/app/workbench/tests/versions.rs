use super::*;
use crate::chat::side::side_win;
use crate::state::side_windows::{SideKey, SideKind};
use clerse_protocol::{CanvasLayout, ViewKind, ViewState};

fn branch_5(docked: bool) -> clerse_protocol::Node {
    let mut n = heads_branch(said(5, Some(2), Role::User, "Try a table keyed by tool"));
    n.content.branch_of = Some(3);
    n.content.docked = docked;
    n
}

pub(super) fn open_versions(
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let nodes = vec![
        said(1, None, Role::User, "Make the timeout configurable"),
        said(2, Some(1), Role::Assistant, "A clamped field"),
        said(3, Some(2), Role::User, "Deny when the timer fires"),
        said(4, Some(3), Role::Assistant, "Done"),
        branch_5(false),
        said(6, Some(5), Role::Assistant, "Bash 30 s"),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(json!(CanvasLayout::default())),
    );
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(2300.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = Some((400., 300.));
        l.dirty = true;
    });
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    seen_from_300(&wb, cx);
    (wb, cx)
}

fn thread_wins(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<WinId> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        (t.scene.windows.iter())
            .filter(|w| w.kind == crate::canvas::scene::WinKind::Thread)
            .map(|w| w.id)
            .collect()
    })
}

fn pill_at(wb: &Entity<Workbench>, cx: &mut VisualTestContext, item: usize) -> Option<String> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1)?;
        match &w.body {
            Body::Thread { items, .. } => match items.get(item) {
                Some(Item::User { attempts, .. }) => attempts
                    .first()
                    .map(clerse_theme::components::Attempts::label),
                _ => None,
            },
            _ => None,
        }
    })
}

fn item_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, n: NodeId) -> usize {
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        l.node_of_item
            .iter()
            .find(|(k, v)| k.0 == 1 && **v == n)
            .map(|(k, _)| k.1)
            .expect("drawn")
    })
}

pub(super) fn docked(wb: &Entity<Workbench>, cx: &mut VisualTestContext, on: bool) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(
                &Call::BranchDock {
                    node_id: 5,
                    docked: on,
                },
                Ok(json!(branch_5(on))),
            );
            l.dirty = true;
        });
    });
    cx.run_until_parked();
}

fn dock_calls(calls: &[Call]) -> Vec<(i64, bool)> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::BranchDock { node_id, docked } => Some((*node_id, *docked)),
            _ => None,
        })
        .collect()
}

fn drag(cx: &mut VisualTestContext, at: Point<Pixels>, by: Point<Pixels>, m: Modifiers) {
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(at + by, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(at + by, MouseButton::Left, m);
    cx.run_until_parked();
}

#[gpui::test]
fn folding_a_branch_tile_docks_it_and_undo_opens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    assert_eq!(thread_wins(&wb, cx), [1, 5], "the branch is a tile");
    cx.update(|w, _| w.refresh());
    click_on(cx, "win-min-frame-5");
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, true)]);
    docked(&wb, cx, true);
    assert_eq!(thread_wins(&wb, cx), [1], "no tile once docked");
    let ask = item_of(&wb, cx, 3);
    assert_eq!(pill_at(&wb, cx, ask), Some("1/2".into()));
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert_eq!(dock_calls(&undo), [(5, false)], "u unfolds it");
    docked(&wb, cx, false);
    assert_eq!(thread_wins(&wb, cx), [1, 5], "unfolded: the tile is back");
}

#[gpui::test]
fn a_chat_does_not_unpin_the_file_of_a_branch_docked_into_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.rs").display().to_string();
    std::fs::write(&path, "fn a() {}").unwrap();
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for id in [4, 6] {
            let n = l.model.nodes.iter_mut().find(|n| n.id == id).unwrap();
            n.content.tools = vec![clerse_protocol::ToolCall {
                id: format!("t{id}"),
                input: json!({ "file_path": path }),
                ..Default::default()
            }];
        }
        l.dirty = true;
    });
    let item = clerse_protocol::ViewItem {
        kind: ViewKind::File,
        title: "a.rs".into(),
        node_id: None,
        tool_use_id: None,
        path: Some(path.clone()),
        text: Some("fn a() {}".into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let mut pinned = a_view(9, item);
    (pinned.node_id, pinned.linked_id) = (Some(6), Some(5));
    view_answer(&wb, cx, pinned);
    let press = |on: NodeId, cx: &mut VisualTestContext| {
        draw(cx);
        let at = (1, item_of(&wb, cx, on));
        wb.update(cx, |t, _| t.cursor = Some(at));
        sent(&wb, cx);
        cx.simulate_keystrokes("shift-p");
        sent(&wb, cx)
    };
    let calls = press(4, cx);
    assert!(
        matches!(
            &calls[..],
            [Call::ViewCreate {
                node_id: Some(4),
                ..
            }]
        ),
        "{calls:?}"
    );
    let ask = item_of(&wb, cx, 3);
    click_on(cx, sel(format!("att-1-{ask}-next")));
    let calls = press(6, cx);
    assert!(
        matches!(
            &calls[..],
            [Call::ViewUpdate {
                view_id: 9,
                state: Some(ViewState::Closed),
                ..
            }]
        ),
        "the branch's own: {calls:?}"
    );
}

#[gpui::test]
fn a_docked_branch_shown_in_place_takes_what_is_typed(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    let ask = item_of(&wb, cx, 3);
    wb.update(cx, |t, cx| {
        t.click_window(1, Some(0), cx);
        t.input.update(cx, |i, _| i.fill("half a thought".into()));
    });
    draw(cx);
    sent(&wb, cx);
    let boxed = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string())
    };
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(&wb, cx, ask), Some("2/2".into()));
    assert!(sent(&wb, cx).is_empty(), "a flip is the UI's own");
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone()),
        "the branch \u{201c}Try a table keyed by tool\u{201d}: what you type goes to it"
    );
    assert_eq!(boxed(cx), "", "the branch has a box of its own");
    wb.update(cx, |t, cx| t.click_window(1, Some(0), cx));
    wb.update_in(cx, |t, w, cx| t.on_submit("more".into(), w, cx));
    let calls = sent(&wb, cx);
    assert!(
        matches!(calls[..], [Call::TurnSend { node_id: 6, .. }]),
        "{calls:?}"
    );
    wb.update(cx, |t, cx| {
        t.input.update(cx, |i, _| i.fill("for the branch".into()));
        t.retry_message(1, ask, cx);
    });
    assert_eq!(
        sent(&wb, cx),
        [Call::TurnResend {
            node_id: 5,
            prompt: None,
            options: Default::default(),
        }]
    );
    click_on(cx, sel(format!("att-1-{ask}-prev")));
    assert_eq!(pill_at(&wb, cx, ask), Some("1/2".into()));
    assert_eq!(boxed(cx), "half a thought");
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(boxed(cx), "for the branch");
}

fn box_branch(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> String {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == win).unwrap();
        match &w.body {
            Body::Thread {
                composer: Composer::Full { branch, .. },
                ..
            } => branch.clone(),
            _ => panic!("no full composer on {win}"),
        }
    })
}

#[gpui::test]
fn the_text_box_names_the_docked_branch_it_writes_to(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    let ask = item_of(&wb, cx, 3);
    let send_to = |cx: &mut VisualTestContext, win: WinId| {
        wb.update(cx, |t, cx| t.click_window(win, Some(0), cx));
        sent(&wb, cx);
        wb.update_in(cx, |t, w, cx| t.on_submit("go".into(), w, cx));
        match sent(&wb, cx).as_slice() {
            [Call::TurnSend { node_id, .. }] => *node_id,
            calls => panic!("expected TurnSend, got {calls:?}"),
        }
    };
    assert_eq!(box_branch(&wb, cx, 1), "main");
    assert_eq!(send_to(cx, 1), 4);
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(&wb, cx, ask), Some("2/2".into()));
    assert_eq!(box_branch(&wb, cx, 1), "try-a-table");
    assert_eq!(send_to(cx, 1), 6);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        assert_eq!(w.title, "Make the timeout configurable");
        assert_eq!(t.scene.crumb.last().unwrap().text, "main");
    });
    click_on(cx, sel(format!("att-1-{ask}-prev")));
    assert_eq!(pill_at(&wb, cx, ask), Some("1/2".into()));
    assert_eq!(box_branch(&wb, cx, 1), "main");
    assert_eq!(send_to(cx, 1), 4);

    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 5).unwrap();
        n.content.title = Some("Table approach".into());
        n.content.tab_named = true;
        l.dirty = true;
    });
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(box_branch(&wb, cx, 1), "Table approach");
    assert_eq!(send_to(cx, 1), 6);

    let long = "a".repeat(80);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 5).unwrap();
        n.content.title = Some(long.clone());
        n.content.tab_named = true;
        l.dirty = true;
    });
    assert_eq!(box_branch(&wb, cx, 1), long);
    let label_w = f32::from(cx.debug_bounds("composer-branch").unwrap().size.width);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    assert!(
        label_w <= (clerse_theme::tokens::CRUMB_BRANCH_MAX_W + 1.) * zoom,
        "branch head overflowed: {label_w} at zoom {zoom}"
    );

    docked(&wb, cx, false);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mut child = heads_branch(said(7, Some(6), Role::User, "Compare hash map"));
        child.content.docked = true;
        l.model.nodes.push(child);
        l.model
            .nodes
            .push(said(8, Some(7), Role::Assistant, "O(1)"));
        l.dirty = true;
    });
    draw(cx);
    let ask5 = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        l.node_of_item
            .iter()
            .find(|(k, v)| k.0 == 5 && **v == 5)
            .map(|(k, _)| k.1)
            .expect("drawn")
    });
    assert_eq!(box_branch(&wb, cx, 5), "try-a-table");
    assert_eq!(send_to(cx, 5), 6);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 5).unwrap();
        n.content.title = Some("Table approach".into());
        n.content.tab_named = true;
        l.dirty = true;
    });
    assert_eq!(box_branch(&wb, cx, 5), "Table approach");
    assert_eq!(send_to(cx, 5), 6);
    click_on(cx, sel(format!("att-5-{ask5}-next")));
    assert_eq!(box_branch(&wb, cx, 5), "compare-hash-map");
    assert_eq!(send_to(cx, 5), 8);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 7).unwrap();
        n.content.title = Some("Hash map".into());
        n.content.tab_named = true;
        l.dirty = true;
    });
    assert_eq!(box_branch(&wb, cx, 5), "Hash map");
    assert_eq!(send_to(cx, 5), 8);
    click_on(cx, sel(format!("att-5-{ask5}-prev")));
    assert_eq!(box_branch(&wb, cx, 5), "Table approach");
    assert_eq!(send_to(cx, 5), 6);

    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 5).unwrap();
        n.parent_id = None;
        n.content.branch_head = false;
        n.content.detached_from = Some(2);
        l.dirty = true;
    });
    assert_eq!(box_branch(&wb, cx, 5), "Table approach");

    let item = clerse_protocol::ViewItem {
        kind: ViewKind::Note,
        title: "n".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some("note".into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let mut card = a_view(9, item);
    card.node_id = Some(6);
    view_answer(&wb, cx, card);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 5).unwrap();
        n.content.title = None;
        n.content.tab_named = false;
        n.content.window_session_epoch = Some(1);
        l.dirty = true;
    });
    assert_eq!(box_branch(&wb, cx, 5), "new-chat");
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert_eq!(l.ui.view_owners[&9].branch.as_deref(), Some("new-chat"));
    });
}

fn path_end(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    draw(cx);
    wb.read_with(cx, |t, _| t.scene.crumb.last().unwrap().text.clone())
}

#[gpui::test]
fn a_branch_named_by_the_user_has_that_name_everywhere(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let item = clerse_protocol::ViewItem {
        kind: ViewKind::Note,
        title: "n".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some("note".into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let mut card = a_view(9, item);
    card.node_id = Some(6);
    view_answer(&wb, cx, card);
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 5).unwrap();
        n.content.title = Some("Table approach".into());
        n.content.tab_named = true;
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    wb.update(cx, |t, cx| t.click_window(5, Some(0), cx));
    assert_eq!(path_end(&wb, cx), "Table approach");
    assert_eq!(box_branch(&wb, cx, 5), "Table approach");
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let owner = l.ui.view_owners[&9].branch.as_deref();
        assert_eq!(owner, Some("Table approach"));
    });

    wb.update(cx, |t, cx| {
        let agent = super::side::agent(10, 6, "Reader");
        let l = t.live_mut().unwrap();
        l.model.apply(Event::AgentUpdated { agent });
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    let agents = SideKey {
        kind: SideKind::Agents,
        owner: 5,
    };
    wb.update(cx, |t, cx| t.open_side(agents, 10, cx));
    let win = side_win(SideKind::Agents, 10);
    assert_eq!(box_branch(&wb, cx, win), "via Table approach");
}

#[gpui::test]
fn a_branch_keeps_its_name_while_a_docked_one_replaces_its_first_message(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        let mut again = heads_branch(said(7, Some(2), Role::User, "Compare hash map"));
        again.content.branch_of = Some(5);
        again.content.docked = true;
        l.model.nodes.push(again);
        l.model
            .nodes
            .push(said(8, Some(7), Role::Assistant, "O(1)"));
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    let ask = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let mut of = l.node_of_item.iter();
        of.find(|(k, v)| k.0 == 5 && **v == 5).expect("drawn").0.1
    });
    click_on(cx, sel(format!("att-5-{ask}-next")));
    assert_eq!(box_branch(&wb, cx, 5), "compare-hash-map");
    wb.update(cx, |t, cx| t.click_window(5, Some(0), cx));
    assert_eq!(path_end(&wb, cx), "try-a-table");
}

#[gpui::test]
fn going_to_a_message_behind_a_counter_flips_to_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    let ask = item_of(&wb, cx, 3);
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    draw(cx);
    let go = |cx: &mut VisualTestContext, n: NodeId| {
        wb.update(cx, |t, cx| {
            let l = t.live_mut().unwrap();
            l.model.select(Some(n));
            l.dirty = true;
            cx.notify();
        });
        pill_at(&wb, cx, ask)
    };
    assert_eq!(go(cx, 6), Some("2/2".into()));
    assert_eq!(go(cx, 4), Some("1/2".into()));
    click_on(cx, sel(format!("att-1-{ask}-next")));
    let selected = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected);
    assert_eq!(selected, Some(6));
}

fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext, event: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    draw(cx);
}

fn card_of(id: i64, chat: NodeId) -> clerse_protocol::View {
    let item = clerse_protocol::ViewItem {
        kind: ViewKind::Note,
        title: "a note".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some("a line".into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let mut card = a_view(id, item);
    card.node_id = Some(chat);
    card
}

fn drop_a_card_of_chat_20(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    use super::sections::{screen, settle};
    view_answer(wb, cx, card_of(8, 20));
    let [card, lands_on] = [8, 9].map(crate::viewer::view_win);
    let (stands, on) = (rect_of(wb, cx, card), rect_of(wb, cx, lands_on));
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.4;
        t.camera.pan = point(600., 100. - stands.y * 0.4);
    });
    draw(cx);
    let from = super::windows::head_of(cx, card).center();
    let to = screen(wb, cx, (on.x + on.w / 2., on.y + on.h * 0.9));
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    cx.simulate_mouse_move(from, None, m);
    cx.simulate_mouse_down(from, MouseButton::Left, m);
    cx.simulate_mouse_move(to, left, m);
    settle(wb, cx);
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    settle(wb, cx);
}

type Back = fn(&Entity<Workbench>, &mut VisualTestContext);
const BACK: [(&str, Back); 6] = [
    ("its number", |_, cx| click_on(cx, "rail-chat-1")),
    ("its number on the map", |_, cx| {
        click_on(cx, "minimap-open");
        click_on(cx, "map-chat-1");
    }),
    ("the chat list", |_, cx| {
        click_on(cx, "crumb-thread");
        click_on(cx, "switcher-row-0");
    }),
    ("the key of the chat before", |_, cx| {
        cx.simulate_keystrokes("escape [");
    }),
    ("a press on its card", |wb, cx| {
        let card = crate::viewer::view_win(9);
        wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(card), w, cx));
    }),
    ("a card dropped into it", drop_a_card_of_chat_20),
];

fn open_beside_chat_20(
    cx: &mut TestAppContext,
    on_branch: bool,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_versions(cx);
    let first = said(20, None, Role::User, "the other chat");
    says(&wb, cx, Event::NodeCreated { node: first });
    super::plus::stand(&wb, cx, &[(1, 0), (20, 1)]);
    view_answer(&wb, cx, card_of(9, 2));
    docked(&wb, cx, true);
    if on_branch {
        docked_in_place(&wb, cx);
        for node in [
            said(21, Some(4), Role::User, "And the tests"),
            said(22, Some(21), Role::Assistant, "They pass"),
        ] {
            says(&wb, cx, Event::NodeCreated { node });
        }
    }
    (wb, cx)
}

fn goes_away_and_back(
    cx: &mut TestAppContext,
    on_branch: bool,
    back: Back,
) -> (NodeId, String, Option<NodeId>) {
    let (wb, cx) = open_beside_chat_20(cx, on_branch);
    let shown = box_branch(&wb, cx, 1);
    assert_eq!(shown, if on_branch { "try-a-table" } else { "main" });
    click_on(cx, "rail-chat-2");
    let window = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, _| {
            t.live_ref().unwrap().selected_section().expect("in a chat")
        })
    };
    assert_eq!(window(cx), 20, "it went away");
    back(&wb, cx);
    let chat = window(cx);
    sent(&wb, cx);
    let shown = box_branch(&wb, cx, 1);
    wb.update_in(cx, |t, w, cx| t.on_submit("go".into(), w, cx));
    let sent_to = sent(&wb, cx).iter().find_map(|c| match c {
        Call::TurnSend { node_id, .. } => Some(*node_id),
        _ => None,
    });
    (chat, shown, sent_to)
}

#[gpui::test]
fn a_chat_gone_back_to_still_shows_its_docked_branch_and_writes_to_it(cx: &mut TestAppContext) {
    let there = BACK.map(|(way, back)| (way, goes_away_and_back(cx, true, back)));
    assert_eq!(
        there,
        BACK.map(|(way, _)| (way, (1, "try-a-table".to_string(), Some(6))))
    );
}

#[gpui::test]
fn a_chat_gone_back_to_stays_on_its_own_line_when_a_docked_branch_is_newer(
    cx: &mut TestAppContext,
) {
    let there = BACK.map(|(way, back)| (way, goes_away_and_back(cx, false, back)));
    assert_eq!(
        there,
        BACK.map(|(way, _)| (way, (1, "main".to_string(), Some(4))))
    );
}

const NAMES_IT: &str =
    "the branch \u{201c}Try a table keyed by tool\u{201d}: what you type goes to it";

fn line_over(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: WinId) -> Option<String> {
    draw(cx);
    wb.read_with(cx, |t, cx| {
        let said = t.windows[&chat].read(cx).status.clone();
        said.map(|(line, _)| line)
    })
}

#[gpui::test]
fn the_line_that_names_the_branch_stands_only_over_the_box_of_its_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_beside_chat_20(cx, true);
    assert_eq!(line_over(&wb, cx, 1).as_deref(), Some(NAMES_IT));
    click_on(cx, "rail-chat-2");
    assert_eq!(line_over(&wb, cx, 20), None, "chat 20 has no such branch");
    click_on(cx, "rail-chat-1");
    assert_eq!(line_over(&wb, cx, 1).as_deref(), Some(NAMES_IT));
}

#[gpui::test]
fn a_line_about_the_branch_shown_goes_when_its_answer_finishes(cx: &mut TestAppContext) {
    let (wb, cx) = open_beside_chat_20(cx, true);
    let answers = |cx: &mut VisualTestContext| {
        let mut node = said(6, Some(5), Role::Assistant, "One");
        node.status = clerse_protocol::NodeStatus::Streaming;
        says(&wb, cx, Event::NodeUpdated { node });
    };
    let finishes = |cx: &mut VisualTestContext| {
        let end = Event::Result {
            node_id: 6,
            text: "One table".into(),
            cost_usd: None,
            usage: json!({}),
            is_error: false,
            reason: None,
        };
        says(&wb, cx, end);
    };
    answers(cx);
    assert_eq!(line_over(&wb, cx, 1).as_deref(), Some(NAMES_IT));
    finishes(cx);
    let named = line_over(&wb, cx, 1);

    answers(cx);
    let ask = item_of(&wb, cx, 5);
    click_on(cx, sel(format!("att-1-{ask}-prev")));
    let refused = crate::derive::FLIP_REFUSED;
    assert_eq!(line_over(&wb, cx, 1).as_deref(), Some(refused));
    finishes(cx);
    let waits = line_over(&wb, cx, 1);
    assert_eq!((named, waits), (None, None));
}

#[gpui::test]
fn a_chat_gone_to_right_after_its_window_turned_keeps_the_branch(cx: &mut TestAppContext) {
    type Turn = fn(&mut Workbench, usize, &mut gpui::Context<Workbench>);
    let turns: [(&str, Turn); 2] = [
        ("its counter", |t, ask, cx| {
            let next = clerse_theme::components::AttemptsHit::Next;
            t.step_version(1, ask, 0, next, cx);
        }),
        ("a chat named in a list", |t, _, cx| t.go_to_worker(5, cx)),
    ];
    let shown = turns.map(|(way, turn)| {
        let (wb, cx) = open_beside_chat_20(cx, false);
        click_on(cx, "rail-chat-2");
        let ask = item_of(&wb, cx, 3);
        wb.update_in(cx, |t, w, cx| {
            turn(t, ask, cx);
            t.go_to_chat(1, w, cx);
        });
        (way, box_branch(&wb, cx, 1))
    });
    assert_eq!(shown, turns.map(|(way, _)| (way, "try-a-table".into())));
}

#[gpui::test]
fn a_message_that_just_came_to_the_hidden_line_does_not_turn_the_window(cx: &mut TestAppContext) {
    type Go = fn(&mut Workbench, &mut Window, &mut gpui::Context<Workbench>);
    let goes: [(&str, Go); 2] = [
        ("the key of the chat before", |t, w, cx| {
            t.with_live(w, cx, |l| l.model.cycle_chat(-1));
        }),
        ("a press on its card", |t, w, cx| {
            t.win_event(WinEvent::Select(crate::viewer::view_win(9)), w, cx);
        }),
    ];
    let shown = goes.map(|(way, go)| {
        let (wb, cx) = open_beside_chat_20(cx, true);
        click_on(cx, "rail-chat-2");
        let node = said(23, Some(22), Role::User, "And the docs");
        let came = Incoming::msg(ServerMsg::event(Event::NodeCreated { node }));
        wb.update_in(cx, |t, w, cx| {
            t.hear(w, cx, [came]);
            go(t, w, cx);
        });
        (way, box_branch(&wb, cx, 1))
    });
    assert_eq!(shown, goes.map(|(way, _)| (way, "try-a-table".into())));
}

#[gpui::test]
fn minimise_is_refused_while_it_answers_and_without_its_message(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let refused = |cx: &mut VisualTestContext| {
        assert!(wb.update(cx, |t, cx| t.fold_branch(5, cx)));
        assert!(dock_calls(&sent(&wb, cx)).is_empty());
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
    };
    let mut reply = said(6, Some(5), Role::Assistant, "Ba");
    reply.status = clerse_protocol::NodeStatus::Streaming;
    let update = |cx: &mut VisualTestContext, node| {
        let ev = ServerMsg::event(Event::NodeUpdated { node });
        incoming(&wb, cx, Incoming::msg(ev));
        draw(cx);
    };
    update(cx, reply.clone());
    assert_eq!(refused(cx), "minimise the branch once this answer finishes");
    reply.status = clerse_protocol::NodeStatus::Done;
    update(cx, reply);
    let mut first = said(1, None, Role::User, "Make the timeout configurable");
    first.content.replaced = true;
    update(cx, first);
    let mut again = said(20, None, Role::User, "Make the timeout configurable");
    again.content.resend_of = Some(1);
    update(cx, again);
    assert_eq!(
        refused(cx),
        "the message Try a table keyed by tool forks was replaced, so there is nowhere to minimise it to"
    );
}

pub(super) fn docked_in_place(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> usize {
    docked(wb, cx, true);
    let ask = item_of(wb, cx, 3);
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(wb, cx, ask), Some("2/2".into()));
    sent(wb, cx);
    land_rows(wb, cx);
    ask
}

fn under_chat(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Point<Pixels> {
    let chat = rect_of(wb, cx, 1);
    wb.read_with(cx, |t, _| {
        let c = t.camera;
        let (x, y) = (chat.x + chat.w / 2., chat.y + chat.h + 60.);
        point(px(c.pan.x + x * c.zoom), px(c.pan.y + y * c.zoom))
    })
}

#[gpui::test]
fn a_flip_waits_for_the_running_answer(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    let mut running = said(4, Some(3), Role::Assistant, "Do");
    running.status = clerse_protocol::NodeStatus::Streaming;
    let ev = ServerMsg::event(Event::NodeUpdated { node: running });
    incoming(&wb, cx, Incoming::msg(ev));
    draw(cx);
    let ask = item_of(&wb, cx, 3);
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(&wb, cx, ask), Some("1/2".into()));
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone()),
        crate::derive::FLIP_REFUSED
    );
}

#[gpui::test]
fn dragging_the_counter_out_opens_the_docked_branch(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let ask = docked_in_place(&wb, cx);
    let count = sel(format!("att-1-{ask}-count"));
    let at = {
        draw(cx);
        cx.debug_bounds(count).expect("the counter").center()
    };
    let to = under_chat(&wb, cx);
    for by in [point(px(10.), px(0.)), point(px(900.), px(300.))] {
        drag(cx, at, by, Modifiers::default());
        let s = sent(&wb, cx);
        assert!(s.is_empty(), "{by:?}: {s:?}");
    }
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    assert!(wb.read_with(cx, |t, _| t.in_hand()));
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(sent(&wb, cx).is_empty(), "Esc cancels");
    click(cx, at);
    assert!(sent(&wb, cx).is_empty());
    drag(cx, at, to - at, Modifiers::default());
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, false)]);
}

#[gpui::test]
fn on_the_own_line_the_counter_gives_the_first_branch(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    land_rows(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    let what = crate::canvas::carrying::Pulled {
        win: 1,
        item: ask,
        what: crate::canvas::carrying::Pull::Undock { head: 5 },
    };
    let mini = wb.read_with(cx, |t, _| t.pulled_window(&what, (400., 300.)).unwrap());
    assert_eq!(mini.win.title, "Try a table keyed by tool");
    let Body::Thread { items, .. } = &mini.win.body else {
        panic!("a branch")
    };
    let Item::User { blocks, .. } = &items[0] else {
        panic!("its first message: {items:?}")
    };
    let text = crate::markdown::parse("Try a table keyed by tool", false);
    assert_eq!(*blocks, crate::canvas::scene::Blocks::from(text));
    let count = sel(format!("att-1-{ask}-count"));
    let at = cx.debug_bounds(count).expect("the counter").center();
    let by = under_chat(&wb, cx) - at;
    drag(cx, at, by, Modifiers::default());
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, false)]);
}

#[gpui::test]
fn a_refused_pull_does_not_place_what_another_window_does_later(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    land_rows(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    let count = sel(format!("att-1-{ask}-count"));
    let at = cx.debug_bounds(count).expect("the counter").center();
    let by = under_chat(&wb, cx) - at;
    drag(cx, at, by, Modifiers::default());
    let calls = sent(&wb, cx);
    let undock = (calls.iter())
        .find(|c| matches!(c, Call::BranchDock { .. }))
        .cloned()
        .expect("the branch is undocked");
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        let refused = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Internal, "no");
        l.model.on_response(&undock, Err(refused));
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    sent(&wb, cx);
    let ev = ServerMsg::event(Event::NodeUpdated {
        node: branch_5(false),
    });
    incoming(&wb, cx, Incoming::msg(ev));
    draw(cx);
    let (chat, branch) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 5));
    assert!(
        branch.y == chat.y && branch.x > chat.x + chat.w,
        "the drop place went with the refusal: {branch:?}, {chat:?}"
    );
    assert_eq!(saved(&sent(&wb, cx)), 1, "it stands beside the chat");
}

fn saved(calls: &[Call]) -> usize {
    let set = |c: &&Call| matches!(c, Call::CanvasSet { .. });
    calls.iter().filter(set).count()
}

fn made_at(calls: &[Call]) -> Vec<NodeId> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::BranchCreate { message_id, .. } => *message_id,
            _ => None,
        })
        .collect()
}

fn on_bubble(cx: &mut VisualTestContext, item: usize) -> Point<Pixels> {
    draw(cx);
    let row = cx.debug_bounds(sel(format!("msg-1-{item}"))).unwrap();
    point(row.right() - px(20.), row.center().y)
}

#[gpui::test]
fn ctrl_dragging_a_message_of_a_branch_in_place_makes_a_new_branch_there(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let ask = docked_in_place(&wb, cx);
    let row = on_bubble(cx, ask);
    let out = under_chat(&wb, cx) - row;
    drag(cx, row, out, Modifiers::default());
    assert!(sent(&wb, cx).is_empty());
    drag(cx, row, out, Modifiers::control());
    let calls = sent(&wb, cx);
    assert_eq!((made_at(&calls), dock_calls(&calls)), (vec![5], vec![]));
}

#[gpui::test]
fn a_press_knows_where_a_pan_left_the_message(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    land_rows(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    let before = wb
        .update(cx, |t, cx| t.message_rect(1, ask, cx))
        .expect("the message is drawn");
    let views = cx.update(|w, _| w.draw_counters().views);
    wb.update(cx, |t, cx| {
        t.camera.pan.x += 40.;
        t.camera.pan.y -= 24.;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|w, _| w.draw_counters().views), views);
    let row = cx.debug_bounds(sel(format!("msg-1-{ask}"))).unwrap();
    let on_it = point(row.right() - px(20.), row.center().y);
    cx.simulate_mouse_move(on_it, None, Modifiers::control());
    cx.simulate_mouse_down(on_it, MouseButton::Left, Modifiers::control());
    let from = wb
        .read_with(cx, |t, _| t.pulled_from())
        .expect("it is held");
    let off = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(
        off(from.x, before.x) && off(from.y, before.y),
        "{before:?} {from:?}"
    );
    cx.simulate_mouse_up(on_it, MouseButton::Left, Modifiers::control());
}

#[gpui::test]
fn ctrl_dragging_a_message_out_makes_a_branch_where_it_is_dropped(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let mut running = said(4, Some(3), Role::Assistant, "Do");
    running.status = clerse_protocol::NodeStatus::Streaming;
    let ev = ServerMsg::event(Event::NodeUpdated { node: running });
    incoming(&wb, cx, Incoming::msg(ev));
    land_rows(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    let row = on_bubble(cx, ask);
    drag(cx, row, point(px(-30.), px(0.)), Modifiers::control());
    assert!(sent(&wb, cx).is_empty(), "over its own window");
    wb.update(cx, |t, _| t.camera.pan.y = -150.);
    land_rows(&wb, cx);
    let row = on_bubble(cx, ask);
    let out = under_chat(&wb, cx) - row;
    drag(cx, row, out, Modifiers::control());
    let calls = sent(&wb, cx);
    assert_eq!(made_at(&calls), [3]);
    let create = calls
        .iter()
        .find(|c| matches!(c, Call::BranchCreate { .. }));
    cx.simulate_input("!");
    let mut head = heads_branch(said(9, Some(2), Role::User, ""));
    head.status = clerse_protocol::NodeStatus::Draft;
    head.content.branch_of = Some(3);
    let ev = ServerMsg::event(Event::NodeCreated { node: head.clone() });
    incoming(&wb, cx, Incoming::msg(ev));
    draw(cx);
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.on_response(create.unwrap(), Ok(json!(head)));
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    assert_eq!(saved(&sent(&wb, cx)), 2, "that it came, then its place");
    let (chat, new) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 9));
    assert!(new.y > chat.y && new.x < chat.x + chat.w, "under the chat");
    assert_eq!(
        wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string()),
        "Deny when the timer fires!"
    );
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert!(undo.contains(&Call::NodeDelete { node_id: 9 }), "{undo:?}");
    assert_eq!(saved(&undo), 1, "one step");
}

#[gpui::test]
fn ctrl_dragging_a_reply_makes_a_note_view_and_hides_it_in_one_undo_step(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let reply = item_of(&wb, cx, 4);
    draw(cx);
    let row = cx
        .debug_bounds(sel(format!("reply-1-{reply}")))
        .unwrap()
        .center();
    drag(cx, row, point(px(700.), px(300.)), Modifiers::control());
    let calls = sent(&wb, cx);
    let Some(create) = calls
        .iter()
        .find(|c| matches!(c, Call::ViewCreate { .. }))
        .cloned()
    else {
        panic!("a note View is made: {calls:?}")
    };
    let Call::ViewCreate {
        item,
        node_id,
        linked_id,
        ..
    } = &create
    else {
        unreachable!()
    };
    assert_eq!(
        (item.kind, item.text.as_deref()),
        (ViewKind::Note, Some("Done"))
    );
    assert_eq!((*node_id, *linked_id), (Some(4), None));
    assert!(calls.contains(&Call::ReplyUpdate {
        node_id: 4,
        hidden: Some(true),
        display_text: None
    }));
    assert_eq!(calls.len(), 2, "two calls");
    let view = clerse_protocol::View {
        id: 9,
        project_id: 1,
        node_id: Some(4),
        linked_id: None,
        state: ViewState::Open,
        item: item.clone(),
        place: None,
        calls: vec![],
        plan: vec![],
        created_at: 0,
        updated_at: 0,
    };
    let undo = wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.on_response(&create, Ok(json!(view)));
        m.undo()
    });
    assert_eq!(
        undo,
        vec![
            Call::ReplyUpdate {
                node_id: 4,
                hidden: Some(false),
                display_text: None
            },
            Call::ViewDelete { view_id: 9 }
        ]
    );
}

#[gpui::test]
fn a_counter_dropped_in_the_section_opens_its_branch_there_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_versions(cx);
    let ask = docked_in_place(&wb, cx);
    let count = cx
        .debug_bounds(sel(format!("att-1-{ask}-count")))
        .expect("the counter")
        .center();
    let to = under_chat(&wb, cx);
    drag(cx, count, to - count, Modifiers::default());
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, false)]);
    docked(&wb, cx, false);
    let (chat, branch) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 5));
    assert!(branch.x == chat.x && branch.y > chat.y, "{branch:?}");
    assert_eq!(saved(&sent(&wb, cx)), 1);
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert_eq!((dock_calls(&undo), saved(&undo)), (vec![(5, true)], 1));
    docked(&wb, cx, true);
    assert_eq!(pill_at(&wb, cx, ask), Some("2/2".into()));
}

#[gpui::test]
fn in_full_screen_no_message_and_no_branch_leaves_the_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let ask = docked_in_place(&wb, cx);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    land_rows(&wb, cx);
    sent(&wb, cx);
    let under_its_own_place = under_chat(&wb, cx);
    let full = cx.debug_bounds("win-1").expect("the chat");
    assert!(full.contains(&under_its_own_place));
    let bubble = on_bubble(cx, ask);
    let mut middle = |s: String| cx.debug_bounds(sel(s)).expect("in the chat").center();
    let reply = middle(format!("reply-1-{}", ask + 1));
    let count = middle(format!("att-1-{ask}-count"));
    for (what, at, m) in [
        ("a message", bubble, Modifiers::control()),
        ("a reply", reply, Modifiers::control()),
        ("a branch", count, Modifiers::default()),
    ] {
        cx.simulate_mouse_move(at, None, m);
        cx.simulate_mouse_down(at, MouseButton::Left, m);
        cx.simulate_mouse_move(under_its_own_place, Some(MouseButton::Left), m);
        assert!(wb.read_with(cx, |t, _| t.in_hand()), "{what}");
        cx.simulate_mouse_up(under_its_own_place, MouseButton::Left, m);
        super::sections::settle(&wb, cx);
        assert_eq!(sent(&wb, cx), [], "{what}");
    }
}

#[gpui::test]
fn a_branch_that_must_wait_says_so_only_outside_the_chat_as_it_is_drawn(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let ask = docked_in_place(&wb, cx);
    let mut running = said(6, Some(5), Role::Assistant, "Ba");
    running.status = clerse_protocol::NodeStatus::Streaming;
    let ev = ServerMsg::event(Event::NodeUpdated { node: running });
    incoming(&wb, cx, Incoming::msg(ev));
    for (full_screen, says) in [(false, crate::derive::FLIP_REFUSED), (true, "")] {
        if full_screen {
            wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
        }
        land_rows(&wb, cx);
        let to = under_chat(&wb, cx);
        let count = sel(format!("att-1-{ask}-count"));
        let at = cx.debug_bounds(count).expect("the counter").center();
        wb.update(cx, |t, _| t.live_mut().unwrap().model.status.clear());
        drag(cx, at, to - at, Modifiers::default());
        let said = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
        assert_eq!(said, says, "full screen: {full_screen}");
        super::sections::settle(&wb, cx);
    }
}

#[gpui::test]
fn a_new_branch_in_the_hand_looks_as_it_lands(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let what = crate::canvas::carrying::Pulled {
        win: 1,
        item: item_of(&wb, cx, 3),
        what: crate::canvas::carrying::Pull::Branch {
            message: 3,
            text: "Try a table ".into(),
            options: Default::default(),
        },
    };
    let mini = wb.read_with(cx, |t, _| t.pulled_window(&what, (400., 300.)).unwrap());
    assert!(mini.tile && mini.selected && !mini.named);
    assert_eq!(mini.draft, Some("Try a table".into()));
    assert!(mini.branch_from.is_some(), "the arrow of a branch");
}

#[gpui::test]
fn a_reply_in_the_hand_has_the_colour_of_its_note(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let what = crate::canvas::carrying::Pulled {
        win: 1,
        item: item_of(&wb, cx, 4),
        what: crate::canvas::carrying::Pull::Reply {
            node: 4,
            text: "Done".into(),
        },
    };
    let (mini, made) = wb.update(cx, |t, cx| {
        t.click_window(1, Some(what.item), cx);
        let mini = t.pulled_window(&what, crate::viewer::place::LOOSE_MIN);
        let made = crate::viewer::reply_note(&t.live_ref().unwrap().model, 4, "Done");
        (mini.expect("a note"), made.unwrap().remove(0))
    });
    let Call::ViewCreate { item, .. } = made else {
        panic!("a note is made")
    };
    let view = clerse_protocol::View {
        node_id: Some(4),
        ..a_view(9, item)
    };
    view_answer(&wb, cx, view);
    let id = crate::viewer::view_win(9);
    let own = wb.read_with(cx, |t, _| {
        t.scene.windows.iter().find(|w| w.id == id).unwrap().own
    });
    assert_eq!((mini.win.own, own), (true, true));
}

#[gpui::test]
fn the_wheel_goes_through_a_pulled_message_to_the_chat_under_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let long = said(4, Some(3), Role::Assistant, &"a line\n\n".repeat(300));
    let ev = ServerMsg::event(Event::NodeUpdated { node: long });
    incoming(&wb, cx, Incoming::msg(ev));
    land_rows(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, _| {
            w.follow_tail = false;
            w.scroll.set_offset(point(px(0.), px(0.)));
        });
    });
    let row = on_bubble(cx, ask);
    let (ctrl, left) = (Modifiers::control(), Some(MouseButton::Left));
    cx.simulate_mouse_move(row, None, ctrl);
    cx.simulate_mouse_down(row, MouseButton::Left, ctrl);
    let to = row + point(px(-30.), px(30.));
    cx.simulate_mouse_move(to, left, ctrl);
    super::sections::settle(&wb, cx);
    let state = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            assert!(t.in_hand());
            (t.windows[&1].read(cx).scroll.offset().y, t.camera.pan)
        })
    };
    let hand = cx.debug_bounds("in-hand").expect("the miniature");
    assert!(hand.contains(&to), "it is under the pointer");
    let before = state(cx);
    cx.simulate_event(gpui::ScrollEvent {
        position: to,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-60.))),
        modifiers: Modifiers::default(),
        touch_phase: gpui::TouchPhase::Moved,
        source: Default::default(),
    });
    cx.run_until_parked();
    let after = state(cx);
    assert_eq!(after.0, before.0 - px(60.));
    assert_eq!(after.1, before.1, "the canvas stands still");
}

#[gpui::test]
fn a_changed_message_that_goes_out_of_sight_comes_back_changed(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let edited = |cx: &mut VisualTestContext| {
        draw(cx);
        draw(cx);
        wb.read_with(cx, |t, cx| {
            (t.msg_edit.as_ref()).map(|e| e.editor.read(cx).text().to_string())
        })
    };
    let status = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
    };
    for typed in ["", " and by hour"] {
        let (win, item) = wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            *l.node_of_item.iter().find(|(_, n)| **n == 5).unwrap().0
        });
        wb.update_in(cx, |t, w, cx| t.start_msg_edit(win, item, w, cx));
        cx.simulate_input(typed);
        docked(&wb, cx, true);
        assert_eq!(edited(cx), None);
        assert_eq!(status(cx).contains("is kept"), !typed.is_empty());
        docked(&wb, cx, false);
        let back = (!typed.is_empty()).then(|| format!("Try a table keyed by tool{typed}"));
        assert_eq!(edited(cx), back);
    }
}

#[gpui::test]
fn a_jump_to_another_workspace_shows_the_docked_branch_it_is_for(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let nodes = [
        said(1, None, Role::User, "Make the timeout configurable"),
        said(2, Some(1), Role::Assistant, "A clamped field"),
        said(3, Some(2), Role::User, "Deny when the timer fires"),
        said(4, Some(3), Role::Assistant, "Done"),
        branch_5(true),
        said(6, Some(5), Role::Assistant, "Bash 30 s"),
    ]
    .map(|n| clerse_protocol::Node {
        id: n.id + 20,
        project_id: 2,
        parent_id: n.parent_id.map(|p| p + 20),
        content: clerse_protocol::NodeContent {
            branch_of: n.content.branch_of.map(|b| b + 20),
            ..n.content
        },
        ..n
    });
    let change = |cx: &mut VisualTestContext, f: &dyn Fn(&mut Model)| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                f(&mut l.model);
                l.dirty = true;
            });
        });
        draw(cx);
    };
    let there = crate::hub::live::Action::Open {
        project: 2,
        node: Some(26),
    };
    change(cx, &|m| {
        m.projects.push(clerse_model::test_support::project(2, "b"));
    });
    change(cx, &|m| drop(m.perform(there.clone())));
    change(cx, &|m| {
        m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!(nodes)));
    });
    change(cx, &|m| {
        let layout = json!(CanvasLayout::default());
        m.on_response(&Call::CanvasGet { project_id: 2 }, Ok(layout));
    });
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert_eq!(l.model.selected, Some(26));
        assert_eq!(l.docks.len(), 1);
        assert!(!l.model.hidden.contains(&26), "its version shows");
    });
}

#[gpui::test]
fn a_docked_branch_has_a_view_of_its_own(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_versions(cx);
    let talk = |cx: &mut VisualTestContext, id: NodeId, parent: NodeId| {
        let by = super::inbox::by_chat(Some(940));
        let asked = super::inbox::sent_message(id, parent, Some(by));
        super::inbox::tell(&wb, cx, Event::NodeCreated { node: asked });
        let node = said(id + 1, Some(id), Role::Assistant, "Yes.");
        super::inbox::tell(&wb, cx, Event::NodeCreated { node });
    };
    talk(cx, 20, 4);
    talk(cx, 30, 6);
    super::agent_talk::talk_is(&wb, cx, "views");
    let ask = docked_in_place(&wb, cx);
    let shows = |cx: &mut VisualTestContext, view: &str| {
        advance_chats(cx, 1.);
        let name = format!("talk-shows-{view}-1");
        assert!(super::inbox::is_there(cx, &name), "{name}");
    };
    shows(cx, "Yours");
    super::agent_talk::press(cx, "talk-view-everything-1");
    shows(cx, "Everything");
    click_on(cx, sel(format!("att-1-{ask}-prev")));
    shows(cx, "Yours");
}

#[gpui::test]
fn a_docked_branch_tried_again_keeps_its_view(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_versions(cx);
    let by = super::inbox::by_chat(Some(940));
    let node = super::inbox::sent_message(30, 6, Some(by));
    super::inbox::tell(&wb, cx, Event::NodeCreated { node });
    let node = said(31, Some(30), Role::Assistant, "Yes.");
    super::inbox::tell(&wb, cx, Event::NodeCreated { node });
    super::agent_talk::talk_is(&wb, cx, "views");
    docked_in_place(&wb, cx);
    super::agent_talk::press(cx, "talk-view-agents-1");
    assert!(super::inbox::is_there(cx, "talk-shows-Agents-1"));
    let mut user = super::inbox::sent_message(32, 6, Some(by));
    user.content.resend_of = Some(30);
    let call = Call::TurnResend {
        node_id: 30,
        prompt: None,
        options: Default::default(),
    };
    let reply = said(33, Some(32), Role::Assistant, "Yes.");
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let started = json!({"user_node": user, "assistant_node": reply});
        l.model.on_response(&call, Ok(started));
        l.dirty = true;
    });
    advance_chats(cx, 2.);
    assert!(super::inbox::is_there(cx, "talk-shows-Agents-1"));
}
