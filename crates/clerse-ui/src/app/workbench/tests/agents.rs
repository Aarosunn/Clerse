//! A chat's subagent strip (C24b): shown above its head, its tabs and detail, clear finished,
//! quiet in full screen. Read only: the only call it makes is the first `subagent.list`.
use super::*;
use crate::canvas::scene::Win;
use clerse_protocol::{Subagent, SubagentStatus};

fn agent(id: &str, status: SubagentStatus, started_at: i64) -> Subagent {
    Subagent {
        tool_use_id: id.into(),
        task_id: None,
        node_id: Some(2),
        description: format!("task {id}"),
        subagent_type: None,
        model: Some("claude-haiku".into()),
        status,
        tool_call_count: 3,
        recent_tools: vec!["Read a.txt".into()],
        steps: vec![],
        started_at,
        ended_at: None,
    }
}

fn win(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Win {
    wb.read_with(cx, |t, _| {
        t.scene.windows.iter().find(|w| w.id == 1).unwrap().clone()
    })
}

fn panel_labels(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    let a = win(wb, cx).agents?;
    a.panel
        .map(|p| p.tabs.into_iter().map(|t| t.label).collect())
}

#[gpui::test]
fn the_strip_stands_above_the_head_and_its_tabs_open_pick_clear_and_quiet(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    assert!(
        sent_all(&wb, cx).contains(&Call::SubagentList { node_id: 1 }),
        "the chat's first sight reads its subagents"
    );
    assert!(win(&wb, cx).agents.is_none(), "no agent, no strip");
    assert!(cx.debug_bounds("agents-bar-1").is_none());

    // The daemon's answer: one running, one done.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.on_response(
            &Call::SubagentList { node_id: 1 },
            Ok(json!([
                agent("a", SubagentStatus::Running, 1),
                agent("b", SubagentStatus::Done, 2)
            ])),
        );
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let bar = cx.debug_bounds("agents-bar-1").expect("the bar is drawn");
    let frame = cx.debug_bounds("win-1").expect("the window");
    assert!(
        (bar.bottom() - frame.top()).abs() < px(1.),
        "the bar stands on the window's top edge: {bar:?} / {frame:?}"
    );
    assert!(
        cx.debug_bounds("agent-tab-1-0").is_none(),
        "shut until clicked"
    );

    let before = wb.read_with(cx, |t, _| t.camera);
    click_on(cx, "agents-bar-1");
    let tab = cx
        .debug_bounds("agent-tab-1-0")
        .expect("the tabs are drawn");
    assert!(
        tab.top() >= px(0.),
        "the camera glided so the panel is in view: {tab:?}"
    );
    assert_ne!(
        wb.read_with(cx, |t, _| t.camera),
        before,
        "opening moved the camera"
    );
    assert_eq!(
        panel_labels(&wb, cx),
        Some(vec!["task a".into(), "task b".into()]),
        "two tabs, oldest first"
    );
    assert!(cx.debug_bounds("agent-tab-1-1").is_some());
    click_on(cx, "agent-tab-1-1");
    let detail = win(&wb, cx).agents.unwrap().panel.unwrap().detail;
    assert_eq!(detail.label, "task b", "the second tab's detail");
    assert_eq!(detail.calls, ["Read a.txt"]);

    // Closing the tabs puts the camera back where it was.
    click_on(cx, "agents-bar-1");
    assert_eq!(wb.read_with(cx, |t, _| t.camera), before);
    click_on(cx, "agents-bar-1");

    // Full screen closes the tabs and keeps the strip; putting back keeps it too.
    click_on(cx, "win-max-frame-1");
    assert_eq!(panel_labels(&wb, cx), None, "quiet in full screen");
    assert!(win(&wb, cx).agents.is_some());
    click_on(cx, "win-max-frame-1");
    assert!(win(&wb, cx).agents.is_some(), "put back: the strip stands");

    click_on(cx, "agents-bar-1");
    click_on(cx, "agent-clear-1");
    assert_eq!(panel_labels(&wb, cx), Some(vec!["task a".into()]));
    assert!(
        !win(&wb, cx).agents.unwrap().panel.unwrap().can_clear,
        "nothing finished is left"
    );
    assert!(sent(&wb, cx).is_empty(), "the strip sends nothing");
}
