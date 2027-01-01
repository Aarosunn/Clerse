use super::*;
use gpui::{Bounds, ExternalPaths, FileDropEvent};

const KEY: NodeId = 11;
const HEAD: &str = "talk-stuck-11";

fn bounds(cx: Cx, name: &str) -> Bounds<Pixels> {
    let at = cx.debug_bounds(sel(name.to_string()));
    at.unwrap_or_else(|| panic!("{name} is drawn"))
}

fn long_box(cx: &mut TestAppContext, works_on: bool) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = talked(cx);
    asks(
        &wb,
        cx,
        KEY,
        NOTES,
        &"Please look at all of it. ".repeat(40),
    );
    answers(&wb, cx, 12, "See [the page](https://a.example/b) for it.");
    let run = Event::ToolUse {
        node_id: 12,
        id: "t1".into(),
        name: "Bash".into(),
        kind: crate::fixtures::kind_of("Bash"),
        input: json!({"command": "ls"}),
        started_at: None,
        text_offset: None,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(run)));
    asks(&wb, cx, 13, DOCS, "Which words?");
    for i in 0..8 {
        answers(&wb, cx, 14 + 2 * i, &"A long answer. ".repeat(60));
        asks(&wb, cx, 15 + 2 * i, NOTES, "And then?");
    }
    let status = match works_on {
        true => NodeStatus::Streaming,
        false => NodeStatus::Done,
    };
    works(&wb, cx, 30, status);
    done(&wb, cx);
    if !works_on {
        press(cx, "talk-11");
    }
    advance_chats(cx, 0.5);
    (wb, cx)
}

fn picks(wb: &Entity<Workbench>, cx: Cx, node: NodeId) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(node));
        l.dirty = true;
    });
    draw(cx);
}

fn goes_under_the_head(cx: Cx, name: &str) -> Point<Pixels> {
    for _ in 0..8 {
        if is_there(cx, HEAD) && is_there(cx, name) {
            let (head, at) = (bounds(cx, HEAD), bounds(cx, name));
            let off = f32::from(head.center().y - at.center().y);
            if off.abs() < 2. {
                break;
            }
            wheel_on(cx, "body-1", off);
        } else {
            let up = if is_there(cx, name) { -40. } else { 300. };
            wheel_on(cx, "body-1", up);
        }
        advance_chats(cx, 0.2);
    }
    let (head, at) = (bounds(cx, HEAD), bounds(cx, name).center());
    assert!(head.contains(&at), "{name} at {at:?} is under {head:?}");
    at
}

fn first_of(cx: Cx, name: impl Fn(usize) -> String) -> String {
    let mut all = (0..60).map(name);
    all.find(|n| is_there(cx, n)).expect("it is drawn")
}

fn is_open(cx: Cx) -> bool {
    !is_there(cx, "talk-11") || is_there(cx, "msg-1-10") || is_there(cx, HEAD)
}

fn leads_nowhere(cx: &mut TestAppContext, what: &str, name: fn(Cx) -> String) {
    for works_on in [false, true] {
        let (wb, cx) = long_box(cx, works_on);
        wheel_on(cx, "body-1", 90_000.);
        advance_chats(cx, 0.5);
        for _ in 0..40 {
            if is_there(cx, "md-link-0-0") || is_there(cx, "talk-from-13") {
                break;
            }
            wheel_on(cx, "body-1", -60.);
        }
        let name = name(cx);
        let at = goes_under_the_head(cx, &name);
        goes_out(&wb, cx);
        cx.simulate_mouse_move(at, None, Modifiers::default());
        advance_chats(cx, 1.);
        let tip = cx.debug_bounds("text-tip");
        assert!(tip.is_none(), "{what}, works {works_on}: a tip of it");
        click(cx, at);
        advance_chats(cx, 0.5);
        let selected = wb.read_with(cx, |t, _| t.scene.selected);
        assert_eq!(selected, Some(1), "{what}, works {works_on}");
        let link = is_there(cx, "link-panel");
        assert!(!link, "{what}, works {works_on}: the link opened");
        assert_eq!(goes_out(&wb, cx), [], "{what}, works {works_on}");
        assert_eq!(is_open(cx), works_on, "{what}: only the head has the click");
        if !works_on {
            press(cx, "talk-11");
        }
        let steps = (0..60).any(|i| is_there(cx, &format!("tool-steps-1-{i}-0")));
        assert!(!steps, "{what}, works {works_on}: the command opened");
    }
}

#[gpui::test]
fn a_tool_line_under_the_stuck_head_has_no_click(cx: &mut TestAppContext) {
    leads_nowhere(cx, "a tool line", |cx| {
        first_of(cx, |i| format!("tool-1-{i}-0"))
    });
}

#[gpui::test]
fn a_link_under_the_stuck_head_has_no_click(cx: &mut TestAppContext) {
    leads_nowhere(cx, "a link", |_| "md-link-0-0".into());
}

#[gpui::test]
fn the_arrow_under_the_stuck_head_has_no_click(cx: &mut TestAppContext) {
    leads_nowhere(cx, "the arrow", |_| "talk-from-13".into());
}

#[gpui::test]
fn a_permission_under_the_stuck_head_is_not_answered_by_a_click(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, KEY, NOTES, "Please delete it");
    works(&wb, cx, 12, NodeStatus::Streaming);
    for i in 1..=8 {
        let asked = PermissionRequest {
            node_id: 12,
            ..permission(&format!("r{i}"), 1)
        };
        let asked = ServerMsg::event(Event::ControlRequest(asked));
        incoming(&wb, cx, Incoming::msg(asked));
    }
    advance_chats(cx, 2.);
    let button = first_of(cx, |i| format!("decide-1-{i}-y"));
    let at = goes_under_the_head(cx, &button);
    goes_out(&wb, cx);
    click(cx, at);
    advance_chats(cx, 0.5);
    assert_eq!(goes_out(&wb, cx), [], "nobody saw what he allows");
    assert!(is_there(cx, HEAD), "it stays open");
}

#[gpui::test]
fn over_the_stuck_head_the_wheel_moves_the_chat(cx: &mut TestAppContext) {
    for works_on in [false, true] {
        let (wb, cx) = long_box(cx, works_on);
        goes_under_the_head(cx, "talk-from-13");
        let y = |cx: Cx| wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.offset().y);
        let was = y(cx);
        wheel_on(cx, HEAD, 50.);
        assert!(y(cx) > was + px(40.), "works {works_on}");
    }
}

#[gpui::test]
fn over_the_stuck_head_the_chat_is_picked_the_view_moves_and_files_land(cx: &mut TestAppContext) {
    let (wb, cx) = long_box(cx, true);
    goes_under_the_head(cx, "talk-from-13");
    let none = Modifiers::default();
    let shift = Modifiers::shift();
    for (button, held) in [(MouseButton::Middle, none), (MouseButton::Left, shift)] {
        let pan = wb.read_with(cx, |t, _| t.camera.pan);
        let from = bounds(cx, HEAD).center();
        let to = from + point(px(30.), px(-20.));
        cx.simulate_mouse_down(from, button, held);
        cx.simulate_mouse_move(to, button, held);
        cx.simulate_mouse_up(to, button, held);
        draw(cx);
        let now = wb.read_with(cx, |t, _| t.camera.pan);
        let off = now - pan - point(30., -20.);
        assert!(off.x.abs() + off.y.abs() < 0.01, "{button:?}: {off:?}");
    }
    picks(&wb, cx, DOCS);
    super::super::inbox::look_at_chat(&wb, cx);
    goes_under_the_head(cx, "talk-from-13");
    let head = bounds(cx, HEAD).center();
    click(cx, head);
    let selected = wb.read_with(cx, |t, _| t.scene.selected);
    assert_eq!(selected, Some(1));
    let position = bounds(cx, HEAD).center();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "A note").unwrap();
    let paths = ExternalPaths(vec![file].into());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Pending { position });
    draw(cx);
    cx.simulate_event(FileDropEvent::Submit { position });
    draw(cx);
    let files = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.attachments.len());
    assert_eq!(files, 1);
}

#[gpui::test]
fn a_click_on_an_icon_or_the_plus_is_none_on_the_reply_behind_it(cx: &mut TestAppContext) {
    for (name, mut press_on) in [("talk-icon-3", false), ("talk-plus-3", true)] {
        let (wb, cx) = talked(cx);
        minimize(cx, 3);
        picks(&wb, cx, 10);
        points_at(cx, "talk-icon-3");
        let picked = |cx: Cx| wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected);
        let was = picked(cx);
        press(cx, name);
        assert_eq!(picked(cx), was, "{name}");
        press_on ^= is_there(cx, "msg-1-2");
        assert!(press_on, "{name} does its own");
    }
}
