//! Pointer and keyboard routing through gpui's real hit-testing and key dispatch (test
//! platform; headless sway has no pointer device).
use super::*;
use crate::app::client::Incoming;
use crate::canvas::camera::reveal;
use crate::canvas::scene::{Composer, Span};
use crate::fixtures;
use crate::state::Model;
use crate::state::tests::{heads_branch, node};
use clerse_protocol::{Call, Decision, Event, PermissionRequest, Project, Role, ServerMsg};
use gpui::{Modifiers, ScrollDelta, TestAppContext, TouchPhase, VisualTestContext};
use serde_json::json;

mod abroad;
mod antigravity;
mod attempts;
mod bystanders;
mod canvas_input;
mod cards;
mod changing;
mod clear;
mod composer;
mod description;
mod drawer;
mod expand;
mod fold;
mod folder;
mod held;
mod hub_tapes;
mod items;
mod jump;
mod keys_at;
mod motion_off;
mod new_canvas;
mod notes;
mod panels;
mod partial;
mod parts;
mod pictures;
mod questions;
mod rail;
mod reconnect;
mod rename;
mod requests;
mod rest;
mod sections;
mod shells;
mod side;
mod start;
mod stream;
mod tab_row;
mod tables;
mod text_box;
mod tips;
mod two_wait;
mod unsent;
mod unsent_branch;
mod versions;
mod views;
mod views_windows;
mod window_head;
mod windows;
mod work;

fn open(scene: Scene, cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::new(scene, w, cx));
    cx.run_until_parked();
    (wb, cx)
}

/// Windows whose entity carries the full composer (and with it the live input).
fn full_windows(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<WinId> {
    wb.read_with(cx, |t, cx| {
        let mut v: Vec<WinId> = t
            .windows
            .iter()
            .filter(|(_, e)| {
                let w = e.read(cx);
                let full = matches!(
                    w.win.body,
                    Body::Thread {
                        composer: Composer::Full { .. },
                        ..
                    }
                );
                assert_eq!(full, w.input.is_some(), "input lives in the full composer");
                full
            })
            .map(|(id, _)| *id)
            .collect();
        v.sort();
        v
    })
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

/// Let `secs` of chat time pass: the clock (the paced reveal of a streamed reply, the mark) moves on by
/// 0.1 s a frame, each followed by a draw.
fn advance_chats(cx: &mut VisualTestContext, secs: f64) {
    for _ in 0..(secs * 10.).ceil() as usize {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        draw(cx);
    }
}

/// Put every chat's rows in their places and draw. A row that just arrived rises
/// first.
fn land_rows(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, cx| {
        for w in t.windows.values() {
            w.update(cx, |w, cx| {
                w.land_rows();
                cx.notify();
            });
        }
    });
    draw(cx);
}

/// Let what has just come or gone finish and draw it: a menu unrolls, the drawer and the panels at
/// the edges slide, and their rows take no press until they stand.
fn opened(cx: &mut VisualTestContext) {
    // A frame first: a motion starts when it is first drawn.
    draw(cx);
    let longest = [
        motion::MENU_IN,
        motion::DRAWER_IN,
        motion::LEFT_POPUP_IN,
        motion::LEFT_POPUP_OUT,
    ]
    .map(|m| m.dur())
    .into_iter()
    .max();
    cx.executor().advance_clock(longest.unwrap());
    draw(cx);
}

/// Puts `text` in the focused field in one edit (typing draws the window once per key).
fn paste(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.into()));
    cx.simulate_keystrokes("ctrl-v");
}

/// Click the centre of the element with debug selector `sel`, once what opens stands.
fn click_on(cx: &mut VisualTestContext, sel: &'static str) {
    opened(cx);
    let b = cx
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("{sel} is drawn"));
    click(cx, b.center());
}

// ------------------------------------------------------------ live mode

/// A connected model with project 1 open: user 1 → assistant 2.
fn live_model() -> Model {
    let mut m = Model::new("/w");
    m.on_connected();
    let p = Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(json!([p])));
    m.on_response(&Call::AccountList {}, Ok(json!(fixtures::accounts())));
    let nodes = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    // The saved canvas has loaded (a fresh workspace's is empty): saves wait for it.
    let layout = clerse_protocol::CanvasLayout::default();
    m.on_response(&Call::CanvasGet { project_id: 1 }, Ok(json!(layout)));
    m
}

fn open_live(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(live_model(), w, cx));
    cx.run_until_parked();
    (wb, cx)
}

fn request(id: &str, project: i64) -> Incoming {
    let ask = permission(id, project);
    Incoming::msg(ServerMsg::event(Event::ControlRequest(ask)))
}

fn permission(id: &str, project: i64) -> PermissionRequest {
    PermissionRequest {
        driver: clerse_protocol::Driver::Claude,
        request_id: id.into(),
        project_id: project,
        node_id: 2,
        agent_id: None,
        allow: clerse_protocol::Allow::Always,
        tool_name: "Bash".into(),
        kind: crate::fixtures::kind_of("Bash"),
        input: json!({"command": "ls"}),
        description: None,
        decision_reason: None,
        ask_rule: None,
        files: vec![],
        details: vec![],
        requested_at: None,
        deadline_ms: Some(0),
        counts_from: None,
        tool_use_id: None,
        mode: Default::default(),
    }
}

fn incoming(wb: &Entity<Workbench>, cx: &mut VisualTestContext, msg: Incoming) {
    wb.update_in(cx, |t, w, cx| t.hear(w, cx, [msg]));
    cx.run_until_parked();
}

/// Everything sent since the last call, including the mode reads a window's first sight makes.
fn sent_all(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox))
}

/// What the owner's actions sent since the last call: without the `chat.get_mode` and
/// `agent.list` reads a window makes when it first shows, the `usage.refresh` after a reply and the
/// `account.models` of a picker that opens (they have their own tests).
fn sent(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent_all(wb, cx);
    calls.retain(|c| {
        !matches!(
            c,
            Call::ChatGetMode { .. }
                | Call::AgentList { .. }
                | Call::ShellList { .. }
                | Call::UsageRefresh { .. }
                | Call::AccountModels { .. }
        )
    });
    calls
}

/// The camera moved (the window got its size, a panel made room): let its own save go out and
/// forget it, so what is sent after this is the owner's.
fn camera_saved(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    draw(cx);
    sent(wb, cx);
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// A debug selector made at run time.
fn sel(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn drag_by(cx: &mut VisualTestContext, at: Point<Pixels>, by: Point<Pixels>) {
    let m = Modifiers::default();
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(at + by, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(at + by, MouseButton::Left, m);
    cx.run_until_parked();
}

/// The sections of each layout saved in `calls`.
fn sections_saved(calls: &[Call]) -> Vec<Vec<clerse_protocol::SectionLayout>> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::CanvasSet { layout, .. } => Some(layout.sections.clone()),
            _ => None,
        })
        .collect()
}

fn said(id: NodeId, parent: Option<NodeId>, role: Role, text: &str) -> clerse_protocol::Node {
    let mut n = node(id, parent, role);
    n.content.text = text.into();
    n
}

/// The daemon made branch 3 at reply 2.
fn branch_3_made(m: &mut Model) {
    let made = Call::BranchCreate {
        project_id: 1,
        parent_id: Some(2),
        message_id: None,
        options: Default::default(),
    };
    let head = heads_branch(node(3, Some(2), Role::User));
    m.on_response(&made, Ok(json!(head)));
}

/// Zoom 1, the canvas 300 px to the left, drawn; nothing sent for it.
fn seen_from_300(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 1.;
        t.camera.pan = point(-300., 0.);
    });
    draw(cx);
    sent(wb, cx);
}

/// Reply 2 runs tool `id`.
fn tool_runs(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: &str,
    name: &str,
    input: serde_json::Value,
) {
    let run = Event::ToolUse {
        node_id: 2,
        id: id.into(),
        name: name.into(),
        kind: crate::fixtures::kind_of(name),
        input,
        started_at: None,
        text_offset: None,
    };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(run)));
}

/// Reply 2 ran tool `id`.
fn tool_ran(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: &str,
    name: &str,
    input: serde_json::Value,
) {
    tool_runs(wb, cx, id, name, input);
    let result = Event::ToolResult {
        files: vec![],
        node_id: 2,
        tool_use_id: id.into(),
        content: "ok".into(),
        is_error: false,
        stopped: None,
        finished_at: None,
    };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(result)));
}

/// The daemon has the answer to request `id`.
fn resolved(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: &str, allowed: bool) {
    let ev = Event::PermissionResolved {
        request_id: id.into(),
        node_id: None,
        agent_id: None,
        allowed,
        reason: String::new(),
        outcome: None,
        resolved_at: None,
        message: None,
        tool_use_id: None,
    };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
}

fn responses(calls: &[Call]) -> Vec<(String, Decision)> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::PermissionRespond {
                request_id,
                decision,
                ..
            } => Some((request_id.clone(), *decision)),
            _ => None,
        })
        .collect()
}

/// A live chat with one pinned file (a Viewer window), drawn.
fn open_with_viewer(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.pinned_files.push(crate::derive::PinnedFile {
            path: "/w/a.txt".into(),
            lines: vec!["one".into()],
        });
        l.dirty = true;
    });
    draw(cx);
    (wb, cx)
}

fn rect_of(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: WinId,
) -> crate::canvas::scene::Rect {
    wb.read_with(cx, |t, _| {
        t.scene.windows.iter().find(|w| w.id == id).unwrap().rect
    })
}

fn view_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> View {
    wb.read_with(cx, |t, _| t.view())
}

/// The daemon's answer to a View call, as the model applies it.
fn view_answer(wb: &Entity<Workbench>, cx: &mut VisualTestContext, v: clerse_protocol::View) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::ViewUpdated { view: v });
        l.dirty = true;
    });
    draw(cx);
}

/// The daemon made `v` for `call`, and says so.
fn view_made(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    v: clerse_protocol::View,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, Ok(json!(v)));
            l.send_all(next);
        })
    });
    draw(cx);
}

fn a_view(id: i64, item: clerse_protocol::ViewItem) -> clerse_protocol::View {
    clerse_protocol::View {
        id,
        project_id: 1,
        node_id: Some(2),
        linked_id: None,
        state: clerse_protocol::ViewState::Open,
        item,
        place: None,
        call: None,
        created_at: 0,
        updated_at: 0,
    }
}

fn turn_ends(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ev: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
}

fn box_text(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    let input = wb.read_with(cx, |t, _| t.input.clone());
    input.read_with(cx, |i, _| i.text().to_string())
}

/// The user opens workspace `project_id`, which has `nodes`; the list takes a moment.
fn open_workspace(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    project_id: i64,
    nodes: &[clerse_protocol::Node],
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            if l.model.projects.iter().all(|p| p.id != project_id) {
                l.model.projects.push(Project {
                    id: project_id,
                    ..Default::default()
                });
            }
            drop(l.model.open_project(project_id));
        });
        t.with_live(w, cx, |_| {});
        t.with_live(w, cx, |l| {
            let list = Call::NodeList { project_id };
            let next = l.model.on_response(&list, Ok(json!(nodes)));
            l.send_all(next);
        });
        t.with_live(w, cx, |l| {
            let canvas = Call::CanvasGet { project_id };
            let layout = clerse_protocol::CanvasLayout::default();
            l.model.on_response(&canvas, Ok(json!(layout)));
        });
    });
    draw(cx);
}

/// Feeds a recorded daemon session straight into the model (no socket).
fn play_tape(wb: &Entity<Workbench>, cx: &mut VisualTestContext, name: &str) {
    play_tape_to(wb, cx, name, usize::MAX);
}

/// The first `lines` lines of a tape.
fn play_tape_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, name: &str, lines: usize) {
    play_tape_lines(wb, cx, name, 0..lines);
}

/// Lines `range` of a tape (a later range carries on from an earlier one on the same window; a
/// response needs only its request to be somewhere before it on the tape).
fn play_tape_lines(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    name: &str,
    range: std::ops::Range<usize>,
) {
    play_tape_drawn(wb, cx, name, range, 1);
}

/// [`play_tape_lines`], the window drawn after every `every` lines instead of after each.
fn play_tape_drawn(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    name: &str,
    range: std::ops::Range<usize>,
    every: usize,
) {
    let path = format!(
        "{}/../../dev/fixtures/tapes/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let tape: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let mut calls = HashMap::new();
    for v in tape.iter().filter(|v| v["dir"] == "c2d") {
        let r: clerse_protocol::Request = serde_json::from_value(v["msg"].clone()).unwrap();
        calls.insert(r.id, r.call);
    }
    let play =
        |t: &mut Workbench, v: &serde_json::Value, w: &mut Window, cx: &mut Context<Workbench>| {
            if v["dir"] == "c2d" {
                let r: clerse_protocol::Request = serde_json::from_value(v["msg"].clone()).unwrap();
                // The recording client sent its prompt from its selection: be there too.
                if let Call::TurnSend { node_id, .. } = r.call {
                    t.with_live(w, cx, |l| l.model.select(Some(node_id)));
                }
                return;
            }
            let msg: ServerMsg = serde_json::from_value(v["msg"].clone()).unwrap();
            t.with_live(w, cx, |l| match msg {
                ServerMsg::Event(e) => l.model.apply(*e),
                ServerMsg::Response(r) => {
                    let res = match r.outcome {
                        clerse_protocol::Outcome::Result(v) => Ok(v),
                        clerse_protocol::Outcome::Error(e) => Err(e),
                    };
                    l.model.on_response(&calls[&r.id], res);
                }
            })
        };
    let lines = &tape[range.start.min(tape.len())..range.end.min(tape.len())];
    for together in lines.chunks(every) {
        wb.update_in(cx, |t, w, cx| {
            for v in together {
                play(t, v, w, cx);
            }
        });
        cx.run_until_parked();
    }
}

/// A live chat whose node 2 has two tools (a Read and a Bash), the Read in a View (id 1).
fn open_with_view(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let call = |id: &str, name: &str, key: &str, v: &str| clerse_protocol::ToolCall {
            id: id.into(),
            name: name.into(),
            kind: crate::fixtures::kind_of(name),
            input: json!({ key: v }),
            result: Some("out".into()),
            is_error: false,
            ..Default::default()
        };
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        n.content.tools = vec![
            call("a", "Read", "file_path", "/w/a.rs"),
            call("b", "Bash", "command", "ls"),
        ];
        l.dirty = true;
    });
    let item = tool_item(&wb, cx, 0);
    view_answer(&wb, cx, a_view(1, item));
    (wb, cx)
}

/// [`open_with_view`] and the Bash in a View of its own (id 2).
fn open_with_views(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_with_view(cx);
    let item = tool_item(&wb, cx, 1);
    view_answer(&wb, cx, a_view(2, item));
    (wb, cx)
}

/// Two presses at `at`, the second counted as the second click.
fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    draw(cx);
    let m = Modifiers::default();
    cx.simulate_mouse_move(at, None, m);
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: m,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: m,
            click_count,
        });
    }
    cx.run_until_parked();
}

/// The item for tool `t` of node 2.
fn tool_item(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    t: usize,
) -> clerse_protocol::ViewItem {
    wb.read_with(cx, |w, _| {
        let m = &w.live_ref().unwrap().model;
        crate::viewer::item_for_tool(&m.nodes[m.index_of(2).unwrap()], t).unwrap()
    })
}

/// The camera's target fits the section of window `id` (`camera::cam_fit` on what it takes), as a
/// section that grew (a new tile) refits it (UX page `refit`).
fn fits_section(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: WinId) {
    draw(cx);
    let (got, want) = wb.read_with(cx, |t, _| {
        use crate::canvas::camera;
        let s = (t.scene.windows.iter().find(|w| w.id == id))
            .and_then(|w| w.section)
            .and_then(|s| t.scene.sections.iter().find(|x| x.id == s))
            .expect("the window sits in a section");
        let vp = t.last_canvas.unwrap();
        (
            t.target_camera(),
            camera::cam_fit(
                camera::chat_fit_box(s.tiled.as_ref().and_then(|t| t.alone).unwrap_or(s.rect)),
                vp,
            ),
        )
    });
    let ((x, y), zoom) = want;
    assert!(
        (got.pan.x - x).abs() < 0.01
            && (got.pan.y - y).abs() < 0.01
            && (got.zoom - zoom).abs() < 1e-4,
        "the camera fits the section: {got:?} vs {want:?}"
    );
}
