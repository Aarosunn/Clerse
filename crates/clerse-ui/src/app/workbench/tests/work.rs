//! The five scenarios of `dev/scripts/tools/perf.sh`, zooms over long replies and over
//! 20 windows, and changes, files
//! and outputs of 5,000 lines, for a fixed number of frames, counted instead of timed: no GPU, no fonts, no daemon, and (run by `dev/scripts/tools/perf-gate.sh`, which
//! compares the counts with a tracked baseline) no motion, whose frames depend on the clock. The
//! numbers are the same on every machine and under any load. `working` and
//! `waiting` are the ones with motion: a chat's marks move by themselves, and nothing else may be
//! drawn for them.
//!
//! Each checks that what it counts really happened: work that is not done is no work saved.
//! Ignored in a normal run, which has no baseline to compare with.
use super::*;
use crate::app::stats::Counts;
use serde_json::{Map, Value};

/// Frames per scenario.
const FRAMES: usize = 120;

fn sized(cx: &mut VisualTestContext) {
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
}

/// Runs `frame` [`FRAMES`] times, each followed by what the frame before asked to draw, and writes
/// what they cost to `$CLERSE_WORK_COUNTS/<scenario>.json`. With motion on, what the marks paint
/// depends on the clock: those counts are left out. `most_views` is no sum: the most views that one
/// frame rendered.
fn count(
    scenario: &str,
    cx: &mut VisualTestContext,
    mut frame: impl FnMut(usize, &mut VisualTestContext),
) {
    if clerse_theme::motion::disabled() {
        // What still fades is over, and nothing starts to by the clock while this counts.
        clerse_theme::motion::hold_clock(clerse_theme::motion::now_ms() + 60_000.);
        cx.update(|w, _| w.refresh());
        for _ in 0..3 {
            cx.frame_now();
        }
    }
    let views = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().views);
    let before = cx.update(|w, _| Counts::read(w));
    let mut most_views = 0;
    for i in 0..FRAMES {
        let had = views(cx);
        frame(i, cx);
        let drawn_at_once = views(cx);
        if clerse_theme::motion::disabled() {
            cx.frame_now();
        } else {
            cx.next_frame();
        }
        let then = views(cx) - drawn_at_once;
        most_views = most_views.max(drawn_at_once - had).max(then);
    }
    let after = cx.update(|w, _| Counts::read(w));
    let by_the_clock = |name: &str| {
        let painted = ["primitives", "batches", "path_batches", "allocs"];
        !clerse_theme::motion::disabled() && painted.contains(&name)
    };
    let mut counts: Map<String, Value> = (before.named().iter().zip(after.named()))
        .filter(|((name, _), _)| !by_the_clock(name))
        .map(|((name, before), (_, after))| (name.to_string(), json!(after - before)))
        .collect();
    counts.insert("most_views".into(), json!(most_views));
    let counts = Value::Object(counts).to_string();
    println!("{scenario} {counts}");
    if let Some(dir) = std::env::var_os("CLERSE_WORK_COUNTS") {
        let file = std::path::Path::new(&dir).join(format!("{scenario}.json"));
        std::fs::write(file, counts).unwrap();
    }
}

/// Nothing happens in a small open chat.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn idle(cx: &mut TestAppContext) {
    let (_wb, cx) = open_live(cx);
    sized(cx);
    count("idle", cx, |_, _| {});
}

/// The selection walks up a chat of 400 messages, then down again.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn long_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("perf-long-chat").unwrap(), cx);
    sized(cx);
    let mut cursors = Vec::with_capacity(FRAMES);
    count("long-chat", cx, |i, cx| {
        cx.simulate_keystrokes(if i < FRAMES / 2 { "k" } else { "j" });
        cursors.push(wb.read_with(cx, |t, _| t.cursor));
    });
    cursors.dedup();
    assert_eq!(cursors.len(), FRAMES, "every key moved the cursor");
}

/// `at` moved along three sides of a square, 40 steps a side: right, up, left.
fn along_a_square(at: Point<Pixels>, i: usize) -> Point<Pixels> {
    let side = |from: usize| i.saturating_sub(from).min(40) as f32 * 9.;
    at + point(px(side(0) - side(80)), px(-side(40)))
}

/// Presses `button` at `at` and moves it along the square, one step a frame.
fn count_moving(
    scenario: &str,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    button: MouseButton,
    mut moved: impl FnMut(&mut VisualTestContext),
) {
    let none = Modifiers::default();
    cx.simulate_mouse_move(at, None, none);
    cx.simulate_mouse_down(at, button, none);
    count(scenario, cx, |i, cx| {
        cx.simulate_mouse_move(along_a_square(at, i + 1), button, none);
        moved(cx);
    });
}

/// 20 chats and 10 Views under a middle-button pan.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn tiles_20(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("perf-tiles-20").unwrap(), cx);
    sized(cx);
    let mut pans = Vec::with_capacity(FRAMES);
    count_moving(
        "tiles-20",
        cx,
        point(px(800.), px(500.)),
        MouseButton::Middle,
        |cx| pans.push(wb.read_with(cx, |t, _| t.camera.pan)),
    );
    pans.dedup();
    assert_eq!(pans.len(), FRAMES, "every step moved the camera");
}

/// The lowest of three chats dragged by its section's tab.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn drag(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sized(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for id in [3, 5] {
            l.model.nodes.push(node(id, None, Role::User));
            l.model.nodes.push(node(id + 1, Some(id), Role::Assistant));
        }
        for n in &mut l.model.nodes {
            if n.role == Role::Assistant {
                n.content.text = PIECES.concat().repeat(10);
            }
        }
        l.dirty = true;
    });
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.35;
        t.camera.pan = point(0., 0.);
    });
    draw(cx);
    let tab = cx
        .debug_bounds("section-title")
        .expect("a chat's tab")
        .center();
    let places = |cx: &mut VisualTestContext| [1, 3, 5].map(|id| rect_of(&wb, cx, id));
    let before = places(cx);
    count_moving("drag", cx, tab, MouseButton::Left, |_| {});
    assert_ne!(places(cx), before, "a chat moved");
}

/// The wheel turns by `by` px over what is at `at`; gives the offset window `id` then has.
fn scroll(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    (id, at): (WinId, Point<Pixels>),
    by: f32,
) -> Pixels {
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    });
    wb.read_with(cx, |t, cx| t.windows[&id].read(cx).scroll.offset().y)
}

/// The open request card of a change of 5,000 rows is scrolled.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn large_ask(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("perf-large-ask").unwrap(), cx);
    sized(cx);
    let at = cx.debug_bounds("win-1").expect("the chat").center();
    // It opens at its start: down, then up again.
    let mut offsets = Vec::with_capacity(FRAMES);
    count("large-ask", cx, |i, cx| {
        let by = if i < FRAMES / 2 { -60. } else { 60. };
        offsets.push(scroll(&wb, cx, (1, at), by));
    });
    offsets.dedup();
    assert_eq!(offsets.len(), FRAMES, "every turn scrolled");
    let height = wb.read_with(cx, |t, cx| {
        t.windows[&1].read(cx).scroll.max_offset().height
    });
    assert!(height > px(50_000.), "every row has its place: {height:?}");
}

/// The four kinds of large View, scrolled one after the other.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn large_views(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("perf-large-views").unwrap(), cx);
    sized(cx);
    let bodies = [1, 2, 3, 4].map(|id: WinId| {
        let bounds = cx.debug_bounds(["win-1", "win-2", "win-3", "win-4"][id as usize - 1]);
        (id, bounds.expect("a View").center())
    });
    let mut offsets = Vec::with_capacity(FRAMES);
    count("large-views", cx, |i, cx| {
        let body = bodies[i * 4 / FRAMES];
        offsets.push((body.0, scroll(&wb, cx, body, -60.)));
    });
    offsets.dedup();
    assert_eq!(offsets.len(), FRAMES, "every turn scrolled");
}

pub(super) const PIECES: [&str; 8] = [
    "\n## The canvas pipeline\n\n",
    "The layout pass resolves each section frame before painting child tiles. ",
    "Every frame reuses cached glyph runs when the zoom level is unchanged.\n",
    "- Keep allocations out of the steady-state render path.\n",
    "- Derive scene diffs at most once per animation frame.\n\n",
    "```rust\npub fn frame_step(dt_ms: f64) -> f64 {\n",
    "    (16.667 - dt_ms * 0.25).max(0.0)\n",
    "}\n```\n\n",
];

/// A reply streams in, a piece a frame.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn stream(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sized(cx);
    super::stream::start_turn(&wb, cx);
    // Its time on the tab goes by the wall clock: a turn yet to begin stands at 0s, so a slow
    // machine does not count more texts than a fast one.
    wb.update(cx, |t, _| {
        let nodes = &mut t.live_mut().unwrap().model.nodes;
        nodes.iter_mut().find(|n| n.id == 4).unwrap().created_at = i64::MAX / 2;
    });
    // The length of the reply, and how much of the chat is out of sight.
    let grown = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            let nodes = &t.live_ref().unwrap().model.nodes;
            let reply = nodes.iter().find(|n| n.id == 4).unwrap();
            let over = t.windows[&1].read(cx).scroll.max_offset().height;
            (reply.content.text.len(), over)
        })
    };
    let before = grown(cx);
    count("stream", cx, |i, cx| {
        let delta = Event::AssistantDelta {
            node_id: 4,
            text: PIECES[i % PIECES.len()].into(),
            offset: None,
        };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(delta)));
    });
    let (text, over) = grown(cx);
    let sent = PIECES.concat().len() * FRAMES / PIECES.len();
    assert_eq!(text, before.0 + sent, "the reply has it all");
    assert!(over > before.1 + px(1000.), "and shows it: {over:?}");
}

/// The reply of `break.sh`'s stream cases (`gen_stream` in `dev/scripts/lib/perf.py`): 40 sections of
/// a heading, prose, a list, a code block and a long paragraph.
fn long_reply() -> String {
    (0..40)
        .map(|s| {
            let batches: String = (s * 20 + 12..s * 20 + 20)
                .map(|i| {
                    format!(
                        "Token batch {i:03} updates `Scene::windows` and checks bounds stability. "
                    )
                })
                .collect();
            let (prose, code) = (PIECES[1..5].concat(), PIECES[5..].concat());
            format!(
                "\n## Section {}: Canvas Pipeline\n\n{prose}{code}{batches}",
                s + 1
            )
        })
        .collect()
}

/// Twenty windows are zoomed under the fingers, from 90% to 30% and back, a percent a frame.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn zoom_tiles(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("perf-tiles-20").unwrap(), cx);
    sized(cx);
    let at = point(px(800.), px(500.));
    wb.update(cx, |t, cx| t.set_zoom(0.9, at.map(f32::from), cx));
    cx.run_until_parked();
    let mut zooms = Vec::with_capacity(FRAMES);
    count("zoom-tiles", cx, |i, cx| {
        zooms.push(wb.read_with(cx, |t, _| t.camera.zoom));
        let (wb, zoom) = (wb.clone(), 0.3 + (i as f32 + 1. - 60.).abs() / 100.);
        // Along with what else waits for the next frame, so that a step is one frame.
        cx.update(|window, _| {
            window.on_next_frame(move |_, cx| {
                wb.update(cx, |t, cx| t.set_zoom(zoom, at.map(f32::from), cx));
            });
        });
    });
    zooms.dedup();
    assert_eq!(zooms.len(), FRAMES, "every step zoomed");
}

/// A chat of two long replies is zoomed from 200% to 100% and back, a step a frame.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn zoom(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sized(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.push(node(3, Some(2), Role::User));
        l.model.nodes.push(node(4, Some(3), Role::Assistant));
        for n in &mut l.model.nodes {
            if n.role == Role::Assistant {
                n.content.text = long_reply();
            }
        }
        l.dirty = true;
    });
    let to = |cx: &mut VisualTestContext, zoom: f32| {
        wb.update(cx, |t, cx| t.set_zoom(zoom, point(800., 500.), cx));
        cx.run_until_parked();
    };
    to(cx, 2.);
    for _ in 0..20 {
        cx.next_frame();
    }
    let zoom_of = |i: usize| 1. + (i as f32 - 60.).abs() / 60.;
    let mut zooms = Vec::with_capacity(FRAMES);
    count("zoom", cx, |i, cx| {
        to(cx, zoom_of(i + 1));
        zooms.push(wb.read_with(cx, |t, _| t.camera.zoom));
    });
    zooms.dedup();
    assert_eq!(zooms.len(), FRAMES, "every step zoomed");
    let height = wb.read_with(cx, |t, cx| {
        t.windows[&1].read(cx).scroll.max_offset().height
    });
    assert!(height > px(10_000.), "both replies are there: {height:?}");
}

/// A turn runs and says nothing yet: the working mark turns, with motion on.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn working(cx: &mut TestAppContext) {
    let motion = !clerse_theme::motion::disabled();
    assert!(motion, "run it without CLERSE_NO_MOTION");
    let (wb, cx) = open_live(cx);
    sized(cx);
    super::stream::start_turn(&wb, cx);
    // What came with the turn fades in first, on the clock.
    cx.executor().advance_clock(clerse_theme::motion::dur(1000));
    cx.next_frame();
    cx.next_frame();
    let scene = cx.scene();
    count("working", cx, |_, _| {});
    assert_ne!(cx.scene(), scene, "the mark turned");
}

/// A chat waits for an answer to a permission card, with motion on: its marks move, and nothing
/// else may be drawn for them, for as long as nobody answers.
#[gpui::test]
#[ignore = "counted by perf-gate.sh"]
fn waiting(cx: &mut TestAppContext) {
    let motion = !clerse_theme::motion::disabled();
    assert!(motion, "run it without CLERSE_NO_MOTION");
    let (wb, cx) = open_live(cx);
    sized(cx);
    super::stream::start_turn(&wb, cx);
    incoming(&wb, cx, request("r1", 1));
    // What came with the card fades in first, on the clock.
    cx.executor().advance_clock(clerse_theme::motion::dur(1500));
    cx.next_frame();
    cx.next_frame();
    let scene = cx.scene();
    count("waiting", cx, |_, _| {});
    assert_ne!(cx.scene(), scene, "the marks moved");
}

/// A running reply from which nothing has come says so under what it wrote, until something comes.
#[gpui::test]
fn a_silent_running_reply_has_a_quiet_line(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let delta = || Event::AssistantDelta {
        node_id: 2,
        text: "a".into(),
        offset: None,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(delta())));
    let minutes = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, n: i64| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.hear_running(0);
            let at = crate::chat::live::unix_ms() - n * 60_000;
            l.model.hear(&delta(), at);
            l.dirty = true;
        });
        draw(cx);
        cx.debug_bounds("reply-quiet")
    };
    assert_eq!(minutes(&wb, cx, 4), None);
    assert!(minutes(&wb, cx, 6).is_some());
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(delta())));
    draw(cx);
    assert_eq!(cx.debug_bounds("reply-quiet"), None);
}
