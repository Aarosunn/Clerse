//! A chat's subagent strip (C24b): shown above its head, its tabs and detail, clear finished,
//! quiet in full screen. Read only: the only call it makes is the first `agent.list`.
use super::*;
use crate::canvas::scene::{Win, WinKind};
use clerse_protocol::{Agent, AgentStatus};

fn agent(id: &str, status: AgentStatus, started_at: i64) -> Agent {
    Agent {
        id: id.as_bytes()[0].into(),
        project_id: 1,
        chat_id: 1,
        parent_node_id: 2,
        tool_call_id: id.into(),
        child_node_id: None,
        description: format!("task {id}"),
        agent_type: None,
        model: Some("claude-haiku".into()),
        status,
        stuck: None,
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

/// F1b: the camera follows the selected chat with its strip on it (`Win::footprint`), so a
/// reveal never leaves the strip under the crumb.
#[gpui::test]
fn the_camera_follows_a_chat_with_its_strip(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.on_response(
            &Call::AgentList { node_id: 1 },
            Ok(json!([agent("a", AgentStatus::Running, 1)])),
        );
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let (w, followed) = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap().clone();
        (w, t.live_ref().unwrap().follow.followed())
    });
    assert!(w.strip_h() > 0., "the strip shows");
    assert_eq!(followed, Some(w.footprint()));
}

/// R-F2e: a new branch joins its chat's section and the camera fits the section, so the chat's
/// strip (inside the section, above the chat) shows with the branch.
#[gpui::test]
fn a_new_branch_is_shown_with_its_parent_chats_strip(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.on_response(
            &Call::AgentList { node_id: 1 },
            Ok(json!([agent("a", AgentStatus::Running, 1)])),
        );
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan = gpui::point(0., -4000.);
        let l = t.live_mut().unwrap();
        let made = Call::BranchCreate {
            project_id: 1,
            parent_id: Some(2),
            message_id: None,
            options: Default::default(),
        };
        l.model
            .on_response(&made, Ok(json!(heads_branch(node(3, Some(2), Role::User)))));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let chat = win(&wb, cx);
    assert!(chat.strip_h() > 0., "the strip shows");
    wb.read_with(cx, |t, _| {
        let s = (t.scene.sections.iter().find(|s| s.tiled.is_some())).expect("a section");
        let branch = t.scene.windows.iter().find(|w| w.id == 3).expect("drawn");
        assert_eq!(
            branch.section,
            Some(s.id),
            "the branch tiles in the section"
        );
        let inside = |r: crate::canvas::scene::Rect| {
            r.x >= s.rect.x
                && r.y >= s.rect.y
                && r.x + r.w <= s.rect.x + s.rect.w
                && r.y + r.h <= s.rect.y + s.rect.h
        };
        assert!(inside(chat.footprint()), "the chat and its strip");
        assert!(inside(branch.rect), "the branch");
    });
    fits_section(&wb, cx, 1);
}

#[gpui::test]
fn the_strip_stands_above_the_head_and_its_tabs_open_pick_clear_and_quiet(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    assert!(
        sent_all(&wb, cx).contains(&Call::AgentList { node_id: 1 }),
        "the chat's first sight reads its subagents"
    );
    assert!(win(&wb, cx).agents.is_none(), "no agent, no strip");
    assert!(cx.debug_bounds("agents-bar-1").is_none());

    // The daemon's answer: one running, one done.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.on_response(
            &Call::AgentList { node_id: 1 },
            Ok(json!([
                agent("a", AgentStatus::Running, 1),
                agent("b", AgentStatus::Done, 2)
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
    assert_eq!(
        wb.read_with(cx, |t, _| t.camera),
        before,
        "put back: the camera is where it was"
    );

    click_on(cx, "agents-bar-1");
    click_on(cx, "agent-clear-1");
    assert_eq!(panel_labels(&wb, cx), Some(vec!["task a".into()]));
    assert!(
        !win(&wb, cx).agents.unwrap().panel.unwrap().can_clear,
        "nothing finished is left"
    );
    assert!(
        sent_all(&wb, cx).is_empty(),
        "the strip sends nothing, not even another agent.list"
    );
}

/// The live chat (window 1) with one running and one done subagent, on a 1600 x 1000 window.
fn open_with_agents(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.on_response(
            &Call::AgentList { node_id: 1 },
            Ok(json!([
                agent("a", AgentStatus::Running, 1),
                agent("b", AgentStatus::Done, 2)
            ])),
        );
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    (wb, cx)
}

fn camera(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Camera {
    wb.read_with(cx, |t, _| t.camera)
}

fn open_directory(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    win(wb, cx).agents.is_some_and(|a| a.panel.is_some())
}

#[gpui::test]
fn esc_closes_the_open_directory_and_the_camera_goes_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_agents(cx);
    let before = camera(&wb, cx);
    click_on(cx, "agents-bar-1");
    assert!(open_directory(&wb, cx));
    assert_ne!(camera(&wb, cx), before, "opening moved the camera");
    cx.simulate_keystrokes("escape");
    assert!(!open_directory(&wb, cx), "Esc closed the directory");
    assert_eq!(camera(&wb, cx), before, "and the camera came back");
    assert!(win(&wb, cx).agents.is_some(), "the strip stays");
    cx.simulate_keystrokes("escape");
    assert_eq!(camera(&wb, cx), before, "shut already: Esc does nothing");
    assert!(sent_all(&wb, cx).is_empty());
}

/// P9: `/clear` shuts the chat's directory and takes back its pan, as Esc does. A cleared branch's
/// does not: the strip is the chat's.
#[gpui::test]
fn clearing_the_chat_closes_its_directory_and_a_cleared_branch_does_not(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_agents(cx);
    let before = camera(&wb, cx);
    click_on(cx, "agents-bar-1");
    let cleared = |node_id| {
        Incoming::msg(ServerMsg::event(Event::ChatCleared {
            node_id,
            session_epoch: 1,
        }))
    };
    incoming(&wb, cx, cleared(3));
    draw(cx);
    assert!(open_directory(&wb, cx));
    incoming(&wb, cx, cleared(1));
    draw(cx);
    assert!(!open_directory(&wb, cx));
    assert_eq!(camera(&wb, cx), before);
}

#[gpui::test]
fn esc_in_the_composer_leaves_it_first_and_the_directory_stays_open(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_agents(cx);
    click_on(cx, "agents-bar-1");
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("escape");
    assert!(open_directory(&wb, cx), "that Esc was the composer's");
    cx.simulate_keystrokes("escape");
    assert!(!open_directory(&wb, cx), "the next closes the directory");
}

#[gpui::test]
fn esc_with_no_agents_does_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let before = camera(&wb, cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(camera(&wb, cx), before);
    assert!(win(&wb, cx).agents.is_none());
}

#[gpui::test]
fn expanding_with_the_directory_open_undoes_its_pan_so_putting_back_returns_to_before(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_with_agents(cx);
    let before = camera(&wb, cx);
    click_on(cx, "agents-bar-1");
    assert_ne!(camera(&wb, cx), before, "opening moved the camera");

    click_on(cx, "win-max-frame-1");
    assert!(!open_directory(&wb, cx), "the tabs closed on expand");
    let saved = wb.read_with(cx, |t, _| t.expanded.unwrap().camera);
    assert_eq!(
        saved,
        ((before.pan.x, before.pan.y), before.zoom),
        "put back goes to the view from before the directory opened"
    );
    click_on(cx, "win-max-frame-1");
    assert_eq!(camera(&wb, cx), before, "put back: exactly as before");
}

#[gpui::test]
fn in_full_screen_the_directory_drops_over_the_chat_and_nothing_moves(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_agents(cx);
    click_on(cx, "win-max-frame-1");
    let full = camera(&wb, cx);
    // The crumb's pop-out covers the bar's middle in full screen: press its right end.
    let bar = cx.debug_bounds("agents-bar-1").expect("the bar");
    click(cx, point(bar.right() - px(14.), bar.center().y));
    assert!(open_directory(&wb, cx));
    assert_eq!(camera(&wb, cx), full, "the camera stays");
    // The panel slides out of the bar for 200 ms (UX `agDown`): measure it at rest.
    std::thread::sleep(std::time::Duration::from_millis(220));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let (panel, frame, bar) = (
        cx.debug_bounds("agents-panel-1").expect("the panel"),
        cx.debug_bounds("win-1").expect("the window"),
        cx.debug_bounds("agents-bar-1").expect("the bar"),
    );
    assert!(
        (panel.top() - frame.top()).abs() < px(1.),
        "it hangs from the window's top edge: {panel:?} / {frame:?}"
    );
    assert!(bar.bottom() <= panel.top() + px(1.), "the bar stays above");
    assert!(
        (panel.left() - frame.left()).abs() < px(1.)
            && (panel.right() - frame.right()).abs() < px(1.),
        "as wide as the chat"
    );
    cx.simulate_keystrokes("escape");
    assert!(!open_directory(&wb, cx), "Esc closes it");
    assert_eq!(camera(&wb, cx), full);
}

#[gpui::test]
fn the_glide_estimate_matches_the_panel_layout_gives(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_agents(cx);
    click_on(cx, "agents-bar-1");
    let hint = win(&wb, cx).agents.unwrap().panel.unwrap().height_hint();
    let zoom = camera(&wb, cx).zoom;
    let h = cx
        .debug_bounds("agents-panel-1")
        .expect("the panel")
        .size
        .height;
    assert!(
        (f32::from(h) / zoom - hint).abs() < 6.,
        "estimate {hint} vs laid out {h:?} at zoom {zoom}"
    );
}

/// F1b (Fable review): a zoom reset with the directory open moves the camera itself; closing the
/// directory then leaves the camera there instead of gliding up from the new place.
#[gpui::test]
fn closing_the_directory_after_a_zoom_reset_leaves_the_camera_put(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_agents(cx);
    // Away from 100 %, so the reset has a zoom to take back.
    wb.update(cx, |t, cx| t.set_zoom(0.9, point(400., 300.), cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    click_on(cx, "agents-bar-1");
    assert!(open_directory(&wb, cx));
    cx.simulate_keystrokes("0");
    let reset = camera(&wb, cx);
    assert!(
        open_directory(&wb, cx),
        "the reset leaves the directory open"
    );
    cx.simulate_keystrokes("escape");
    assert!(!open_directory(&wb, cx));
    assert_eq!(
        camera(&wb, cx),
        reset,
        "no glide back from the reset camera"
    );
}

/// R-A9: Esc with a branch of the chat selected closes the chat's directory and takes back the
/// chat's own pan (it is the root's, not the selected window's).
#[gpui::test]
fn esc_on_a_selected_branch_takes_back_its_chats_pan(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_agents(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            node(3, Some(2), Role::User),
            node(4, Some(2), Role::User),
        ];
        l.model
            .on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let branch = wb.read_with(cx, |t, _| {
        (t.scene.windows.iter())
            .find(|w| w.id != 1 && w.kind == WinKind::Thread)
            .map(|w| w.id)
            .expect("a branch window")
    });
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(branch as NodeId));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let before = camera(&wb, cx);
    // The chat's bar may be off screen now: its click, as the window sends it.
    wb.update_in(cx, |t, w, cx| {
        t.agents_hit(1, crate::chat::agents::AgentHit::Bar, w, cx)
    });
    cx.run_until_parked();
    assert!(open_directory(&wb, cx));
    assert_eq!(
        wb.read_with(cx, |t, _| t.scene.selected),
        Some(branch),
        "the branch stays selected"
    );
    let opened = camera(&wb, cx);
    assert_ne!(opened, before, "opening moved the camera");
    cx.simulate_keystrokes("escape");
    assert!(!open_directory(&wb, cx), "Esc closed the chat's directory");
    let back = camera(&wb, cx);
    assert!(
        back.pan.y < opened.pan.y,
        "and the camera went back up: {opened:?} -> {back:?}"
    );
    assert_eq!(
        wb.read_with(cx, |t, _| t.agents_pans.clone()),
        Default::default(),
        "no pan is left behind"
    );
}

/// Three tabs with long labels and wide counts in the chat's strip (`canvas-agents`, whose tabs
/// are open): every count shows whole, left of "clear finished" (C24b review: the running tab's
/// count was clipped off the row).
#[gpui::test]
fn every_tabs_count_shows_whole_left_of_clear_finished(cx: &mut TestAppContext) {
    let scene = fixtures::load("canvas-agents").unwrap();
    let key = scene.selected.expect("a selected chat");
    let (_wb, cx) = open(scene, cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let sel = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let clear = cx
        .debug_bounds(sel(format!("agent-clear-{key}")))
        .expect("clear finished is drawn");
    for i in 0..3 {
        let tab = cx
            .debug_bounds(sel(format!("agent-tab-{key}-{i}")))
            .expect("the tab is drawn");
        let count = cx
            .debug_bounds(sel(format!("agent-tab-count-{key}-{i}")))
            .expect("its count is drawn");
        assert!(
            count.right() <= tab.right() && tab.right() <= clear.left(),
            "tab {i}: count {count:?} in tab {tab:?}, before clear {clear:?}"
        );
    }
}
