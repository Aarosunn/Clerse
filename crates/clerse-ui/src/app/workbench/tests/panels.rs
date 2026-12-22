//! The tool panel and the diffs a group of edits opens (M32), and where the panel stands.
use super::*;

/// Reply 2 ran `tools` (name, input), all finished.
fn ran(wb: &Entity<Workbench>, cx: &mut VisualTestContext, tools: &[(&str, serde_json::Value)]) {
    for (i, (name, input)) in tools.iter().enumerate() {
        let id = format!("t{i}");
        incoming(
            wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::ToolUse {
                node_id: 2,
                id: id.clone(),
                name: (*name).into(),
                kind: crate::fixtures::kind_of(name),
                input: input.clone(),
                started_at: None,
                text_offset: None,
            })),
        );
        incoming(
            wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::ToolResult {
                files: vec![],
                node_id: 2,
                tool_use_id: id,
                content: "ok".into(),
                is_error: false,
                finished_at: None,
            })),
        );
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// The debug selector of the line of the tool group right after reply 2's text.
fn group_line(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> &'static str {
    let (win, reply) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let at = l
            .node_of_item
            .iter()
            .filter(|(_, n)| **n == 2)
            .map(|(k, _)| *k);
        at.min_by_key(|k| k.1).unwrap()
    });
    Box::leak(format!("tools-{win}-{}", reply + 1).into_boxed_str())
}

fn reads() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        ("Read", json!({"file_path": "a.rs"})),
        ("Grep", json!({"pattern": "x"})),
    ]
}

fn edits() -> Vec<(&'static str, serde_json::Value)> {
    let edit = |p: &str| json!({"file_path": p, "old_string": "a", "new_string": "b"});
    vec![
        ("Edit", edit("a.rs")),
        ("Edit", edit("b.rs")),
        ("Edit", edit("a.rs")),
    ]
}

/// A group of edits has no panel: each of its files opens as its own diff View.
#[gpui::test]
fn a_group_of_edits_opens_one_diff_per_file(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    ran(&wb, cx, &edits());
    sent(&wb, cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    let calls = sent(&wb, cx);
    let opened: Vec<Option<&str>> = calls
        .iter()
        .map(|c| match c {
            Call::ViewCreate { item, .. } => item.tool_use_id.as_deref(),
            _ => None,
        })
        .collect();
    assert_eq!(
        opened,
        [Some("t0"), Some("t1")],
        "a.rs once, b.rs once: {calls:?}"
    );
    assert!(
        wb.read_with(cx, |t, _| t.tools.panel.is_none()),
        "no panel for edits"
    );
}

/// M32: the panel stands on the chat's left edge, and inside the chat while it is in full screen.
#[gpui::test]
fn the_tool_panel_stands_beside_the_chat_and_inside_it_in_full_screen(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    ran(&wb, cx, &reads());
    let line = group_line(&wb, cx);
    click_on(cx, line);
    let chat = cx.debug_bounds("win-1").expect("the chat");
    let panel = cx.debug_bounds("tools-panel").expect("the panel");
    assert!(
        panel.origin.x < chat.origin.x,
        "beside: left of the chat's edge: {panel:?} {chat:?}"
    );
    click_on(cx, "tools-close");
    assert!(
        wb.read_with(cx, |t, _| t.tools.panel.is_none()),
        "the x closes it"
    );
    wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let line = group_line(&wb, cx);
    click_on(cx, line);
    let chat = cx.debug_bounds("win-1").expect("the expanded chat");
    let panel = cx
        .debug_bounds("tools-panel")
        .expect("the panel opens in full screen");
    assert!(
        panel.origin.x >= chat.origin.x
            && panel.origin.x + panel.size.width <= chat.origin.x + chat.size.width,
        "inside: {panel:?} in {chat:?}"
    );
}
