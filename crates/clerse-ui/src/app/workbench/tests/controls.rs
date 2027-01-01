use super::shells::open_with as open_shells;
use super::side::{agent, open_answered, settle};
use super::*;
use crate::chat::shells::tests::shell;
use crate::chat::side::side_win;
use crate::state::side_windows::{SideKey, SideKind};
use clerse_protocol::{Agent, AgentStatus, Aside, Node, NodeStatus, ShellStatus};
use gpui::Bounds;

type World<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

#[derive(Debug, Clone)]
enum Shown {
    Agent(std::ops::Range<usize>, bool),
    Record(AgentStatus, bool),
    Command,
    Btw(i64),
}

impl Shown {
    fn open<'a>(&self, cx: &'a mut TestAppContext) -> World<'a> {
        clerse_theme::motion::desktop_asks(true);
        let (wb, cx) = match self {
            Shown::Agent(of, minimised) => agents(cx, of.clone(), *minimised),
            Shown::Record(status, minimised) => recorded(cx, *status, *minimised),
            Shown::Command => commands(cx),
            Shown::Btw(id) => btw(cx, *id),
        };
        cx.simulate_resize(gpui::size(px(2400.), px(1300.)));
        settle(&wb, cx);
        (wb, cx)
    }

    fn bounds(&self, (wb, cx): (&Entity<Workbench>, &mut VisualTestContext)) -> Bounds<Pixels> {
        match self {
            Shown::Btw(_) => cx.debug_bounds("btw-panel").expect("the panel"),
            _ => side_bounds(wb, cx),
        }
    }
}

const AGENTS: SideKey = SideKey {
    kind: SideKind::Agents,
    owner: 1,
};

fn change(wb: &Entity<Workbench>, cx: &mut VisualTestContext, f: impl FnOnce(&mut Live)) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        f(l);
        l.dirty = true;
    });
}

fn edit(id: &str, file: &str) -> serde_json::Value {
    let input = json!({"file_path": file, "old_string": "a", "new_string": "b"});
    json!({"id": id, "name": "Edit", "kind": "edit", "input": input, "result": "ok"})
}

fn messages() -> Vec<Node> {
    let said = |id: i64, role, text: &str| {
        let mut n = node(id, (id > 50).then_some(id - 1), role);
        n.content.text = text.into();
        n.content.agent_id = Some(10);
        n
    };
    let mut works = said(51, Role::Assistant, "Found it.");
    works.content.tools = serde_json::from_value(json!([
        {"id": "r", "name": "Read", "kind": "read", "input": {"file_path": "/w/b.rs"}, "result": "x"},
        edit("e1", "/w/a.rs"),
        edit("e2", "/w/c.rs"),
        {"id": "t11", "name": "Agent", "kind": "agent", "input": {}, "result": "done"},
        {"id": "t30", "name": "Bash", "kind": "command", "input": {"command": "npm t"}, "result": "runs"},
    ]))
    .unwrap();
    let mut edited = said(53, Role::Assistant, "As it was said.");
    edited.content.display_text = Some("As it was edited.".into());
    let mut hidden = said(55, Role::Assistant, "Not to be seen.");
    hidden.content.hidden = true;
    let mut silent = said(57, Role::Assistant, "");
    silent.content.tools = serde_json::from_value(json!([edit("e3", "/w/a.rs")])).unwrap();
    let user = |id| said(id, Role::User, "Look for it");
    vec![
        user(50),
        works,
        user(52),
        edited,
        user(54),
        hidden,
        user(56),
        silent,
    ]
}

fn ended(id: i64, name: &str) -> Agent {
    Agent {
        status: AgentStatus::Done,
        ended_at: Some(60_000),
        ..agent(id, 2, name)
    }
}

fn agents(cx: &mut TestAppContext, of: std::ops::Range<usize>, minimised: bool) -> World<'_> {
    let first = of.start == 0;
    let inner = Agent {
        parent_agent_id: Some(10),
        parent_node_id: 51,
        ..ended(11, "Helper")
    };
    let all = json!([ended(10, "Reader"), inner]);
    let (wb, cx) = open_answered(Call::AgentList { node_id: 1 }, all, cx);
    let shells = json!([clerse_protocol::Shell {
        parent_node_id: 51,
        tool_call_id: "t30".into(),
        ..shell(30, ShellStatus::Done)
    }]);
    change(&wb, cx, |l| {
        let edits = serde_json::from_value(json!([edit("e0", "/w/a.rs")])).unwrap();
        l.model.nodes[1].content.tools = edits;
        (l.model).on_response(&Call::ShellList { node_id: 1 }, Ok(shells));
        l.ui.tools_min = minimised;
    });
    wb.update(cx, |t, cx| t.open_side(AGENTS, 10, cx));
    draw(cx);
    change(&wb, cx, |l| {
        let nodes = json!(messages()[of]);
        (l.model).on_response(&Call::AgentNodes { agent_id: 10 }, Ok(nodes));
    });
    if first {
        incoming(&wb, cx, super::side::asks());
        past_grace(cx);
    }
    (wb, cx)
}

fn recorded(cx: &mut TestAppContext, status: AgentStatus, minimised: bool) -> World<'_> {
    let ended = Agent {
        status,
        recent_tools: vec!["Read a.txt".into(), "Bash ls".into()],
        ..ended(10, "Reader")
    };
    let (wb, cx) = open_answered(Call::AgentList { node_id: 1 }, json!([ended]), cx);
    change(&wb, cx, |l| {
        l.model.nodes[1].content.tools = serde_json::from_value(json!([{
            "id": "t10", "name": "Agent", "kind": "agent", "input": {}, "result": "Three of them",
            "is_error": status == AgentStatus::Failed,
        }]))
        .unwrap();
        l.ui.tools_min = minimised;
    });
    wb.update(cx, |t, cx| t.open_side(AGENTS, 10, cx));
    (wb, cx)
}

fn commands(cx: &mut TestAppContext) -> World<'_> {
    let (wb, cx) = open_shells(vec![shell(3, ShellStatus::Running)], cx);
    let kind = SideKind::Shells;
    wb.update(cx, |t, cx| t.open_side(SideKey { kind, owner: 1 }, 3, cx));
    (wb, cx)
}

fn btw(cx: &mut TestAppContext, open: i64) -> World<'_> {
    let aside = |id: i64, status, branch_node_id| Aside {
        id,
        project_id: 1,
        node_id: Some(2),
        question: format!("why {id}?"),
        status,
        content: clerse_protocol::NodeContent {
            text: "Because.".into(),
            ..Default::default()
        },
        created_at: id,
        account_id: 1,
        branch_node_id,
        view_id: None,
    };
    let all = json!([
        aside(5, NodeStatus::Done, None),
        aside(6, NodeStatus::Done, Some(3)),
        aside(7, NodeStatus::Error, None),
    ]);
    let (wb, cx) = open_answered(Call::AsideList { project_id: 1 }, all, cx);
    wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx));
    settle(&wb, cx);
    change(&wb, cx, |l| l.model.expand_btw(open));
    opened(cx);
    (wb, cx)
}

fn past_grace(cx: &mut VisualTestContext) {
    let grace = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(grace);
}

fn side_bounds(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    wb.read_with(cx, |t, _| {
        let side = (t.scene.windows.iter()).find(|w| w.side.head.is_some());
        let (r, c) = (side.expect("a side window").rect, t.camera);
        Bounds::new(
            point(px(c.pan.x + r.x * c.zoom), px(c.pan.y + r.y * c.zoom)),
            gpui::size(px(r.w * c.zoom), px(r.h * c.zoom)),
        )
    })
}

type Press = (Point<Pixels>, Point<Pixels>);

fn outcome(
    (wb, cx): World,
    press: Option<Press>,
) -> (Vec<Call>, Option<String>, String, Vec<String>) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
    sent(&wb, cx);
    if let Some((from, at)) = press {
        cx.simulate_mouse_move(from, None, Modifiers::default());
        draw(cx);
        click(cx, at);
    }
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    settle(&wb, cx);
    opened(cx);
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    let seen = (sent(&wb, cx), copied, status, cx.scene());
    cx.update(|w, _| w.remove_window());
    seen
}

fn controls(shown: &Shown, cx: &mut TestAppContext) -> Vec<(String, Press)> {
    let (wb, cx) = shown.open(cx);
    let within = shown.bounds((&wb, cx));
    let mut found: Vec<(String, Press)> = vec![];
    let mut from = point(within.center().x, within.top());
    while from.y < within.bottom() {
        cx.simulate_mouse_move(from, None, Modifiers::default());
        for (name, at) in cx.pressables() {
            let at = at.center();
            let known = found.iter().any(|(_, (_, known))| *known == at);
            let tab = ["agent-tab-10", "shell-tab-3"].contains(&name.as_str());
            if within.contains(&at) && !known && !tab {
                found.push((name, (from, at)));
            }
        }
        from.y += px(12.);
    }
    cx.update(|w, _| w.remove_window());
    found
}

fn all_work(shown: Shown, cx: &mut TestAppContext) -> Vec<String> {
    let still = outcome(shown.open(cx), None);
    let controls = controls(&shown, cx);
    let dead: Vec<_> = (controls.iter())
        .filter(|(_, press)| outcome(shown.open(cx), Some(*press)) == still)
        .collect();
    assert!(dead.is_empty(), "{shown:?}: nothing happens at {dead:?}");
    let again = outcome(shown.open(cx), None);
    assert!(again == still, "{shown:?}: it changes by itself");
    controls.into_iter().map(|(name, _)| name).collect()
}

fn pressed(item: &Item) -> Option<&'static str> {
    match item {
        Item::User { .. } => Some("task"),
        Item::Assistant { .. } => Some("reply"),
        Item::Tool(_) => Some("tool"),
        Item::ToolGroup(_) => Some("tools"),
        Item::Changed(_) => Some("changed"),
        Item::ToolsFolded(_) => Some("wrenches"),
        Item::Failed { .. } => Some("failed"),
        Item::Permission(_) => Some("permission"),
        Item::Plan(_)
        | Item::PlanNote { .. }
        | Item::Stopped(_)
        | Item::Quiet(_)
        | Item::Folder { .. }
        | Item::Question { .. }
        | Item::Woken(_)
        | Item::Note(_)
        | Item::Silent { .. }
        | Item::NowOn(_)
        | Item::Repos { .. }
        | Item::SameFile(_)
        | Item::Compacted(_)
        | Item::ShellEnded { .. }
        | Item::ShellRights { .. }
        | Item::AgentRights { .. }
        | Item::Output { .. } => None,
    }
}

fn kinds(shown: &Shown, cx: &mut TestAppContext) -> Vec<&'static str> {
    let (wb, cx) = shown.open(cx);
    wb.read_with(cx, |t, _| {
        let id = side_win(SideKind::Agents, 10);
        let win = t.scene.windows.iter().find(|w| w.id == id).unwrap();
        let Body::Thread { items, .. } = &win.body else {
            panic!("a thread")
        };
        items.iter().filter_map(pressed).collect()
    })
}

#[gpui::test]
fn every_control_of_an_agents_window_works(cx: &mut TestAppContext) {
    all_work(Shown::Agent(0..2, false), cx);
}

#[gpui::test]
fn every_control_of_an_agents_window_works_with_its_tools_minimised(cx: &mut TestAppContext) {
    all_work(Shown::Agent(0..2, true), cx);
}

#[gpui::test]
fn every_control_of_an_agents_later_messages_works(cx: &mut TestAppContext) {
    all_work(Shown::Agent(2..8, false), cx);
}

#[gpui::test]
fn every_control_of_an_agents_later_messages_works_with_their_tools_minimised(
    cx: &mut TestAppContext,
) {
    all_work(Shown::Agent(2..8, true), cx);
}

#[gpui::test]
fn those_windows_have_every_kind_of_row(cx: &mut TestAppContext) {
    let shown = [
        Shown::Agent(0..8, false),
        Shown::Agent(0..8, true),
        Shown::Record(AgentStatus::Failed, false),
    ];
    let kinds: std::collections::BTreeSet<_> =
        (shown.iter()).flat_map(|shown| kinds(shown, cx)).collect();
    let all = [
        "failed",
        "permission",
        "reply",
        "task",
        "tool",
        "tools",
        "wrenches",
    ];
    assert_eq!(Vec::from_iter(kinds), all);
}

#[gpui::test]
fn every_control_of_an_agents_record_works(cx: &mut TestAppContext) {
    for (status, minimised) in [
        (AgentStatus::Done, false),
        (AgentStatus::Done, true),
        (AgentStatus::Failed, false),
    ] {
        let names = all_work(Shown::Record(status, minimised), cx);
        assert!(!names.iter().any(|n| n == "retry"), "an agent has no retry");
    }
}

#[gpui::test]
fn every_control_of_a_commands_window_works(cx: &mut TestAppContext) {
    all_work(Shown::Command, cx);
}

#[gpui::test]
fn every_control_of_the_btw_panel_works(cx: &mut TestAppContext) {
    for id in [5, 6, 7] {
        all_work(Shown::Btw(id), cx);
    }
}

#[gpui::test]
fn an_agents_rows_open_what_they_name(cx: &mut TestAppContext) {
    let (wb, cx) = Shown::Agent(0..2, false).open(cx);
    let id = side_win(SideKind::Agents, 10);
    sent(&wb, cx);
    let views = |cx: &mut VisualTestContext| -> Vec<_> {
        (sent(&wb, cx).into_iter())
            .filter_map(|c| match c {
                Call::ViewCreate { node_id, item, .. } => {
                    Some((node_id, item.node_id, item.tool_use_id.unwrap()))
                }
                _ => None,
            })
            .collect()
    };
    let of = |call: &str| vec![(Some(2), Some(51), call.to_string())];
    for unfolded in [false, true] {
        if unfolded {
            click_on(cx, "tools-close");
            change(&wb, cx, |l| l.ui.tools_min = true);
            settle(&wb, cx);
            assert!(cx.debug_bounds(sel(format!("tool-{id}-2-0"))).is_none());
            click_on(cx, sel(format!("tools-unfold-{id}-1")));
            settle(&wb, cx);
            sent(&wb, cx);
        }
        click_on(cx, sel(format!("tool-{id}-2-0")));
        assert_eq!(views(cx), of("r"), "in the Views of the chat it began with");
        click_on(cx, sel(format!("tool-{id}-5-4")));
        settle(&wb, cx);
        assert_eq!(views(cx), []);
        click_on(cx, sel(format!("tool-output-{id}-5-4")));
        assert_eq!(views(cx), of("t30"), "unfolded: {unfolded}");
        click_on(cx, sel(format!("tool-{id}-5-4")));
        settle(&wb, cx);
        click_on(cx, sel(format!("tools-{id}-3")));
        click_on(cx, "tools-row-1");
        assert_eq!(views(cx), of("e2"), "unfolded: {unfolded}");
    }

    let cards = |cx: &mut VisualTestContext| -> Vec<Option<WinId>> {
        wb.read_with(cx, |t, _| {
            let win = t.scene.windows.iter().find(|w| w.id == id).unwrap();
            let Body::Thread { items, .. } = &win.body else {
                panic!("a thread")
            };
            let Item::Assistant { attachments, .. } = &items[1] else {
                panic!("the reply")
            };
            attachments.iter().map(|a| a.opens).collect()
        })
    };
    assert_eq!(cards(cx), [None; 4]);
    let view = json!({
        "id": 1, "project_id": 1, "node_id": 2, "state": "open", "created_at": 1, "updated_at": 1,
        "item": {"kind": "file", "title": "b.rs", "node_id": 51, "tool_use_id": "r"},
    });
    let view = serde_json::from_value(view).unwrap();
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ViewUpdated { view })),
    );
    settle(&wb, cx);
    let card = Some(crate::viewer::view_win(1));
    assert_eq!(cards(cx), [card, None, None, None]);

    click_on(cx, sel(format!("tool-{id}-4-3")));
    settle(&wb, cx);
    let shown = super::side::tabs(&wb, cx, AGENTS);
    assert_eq!(shown, Some((vec![10, 11], 11)));
}

#[gpui::test]
fn the_row_of_a_command_that_an_agent_ran_stays_open(cx: &mut TestAppContext) {
    let (wb, cx) = Shown::Agent(0..2, false).open(cx);
    let id = side_win(SideKind::Agents, 10);
    let [row, steps] = ["tool", "tool-steps"].map(|part| sel(format!("{part}-{id}-5-4")));
    for is_open in [true, false] {
        click_on(cx, row);
        for _ in 0..2 {
            change(&wb, cx, |_| ());
            settle(&wb, cx);
            assert_eq!(cx.debug_bounds(steps).is_some(), is_open);
        }
    }
}

#[gpui::test]
fn a_file_also_edited_by_an_agent_leads_to_its_window(cx: &mut TestAppContext) {
    let (wb, cx) = Shown::Agent(0..2, false).open(cx);
    let id = side_win(SideKind::Agents, 10);
    wb.update(cx, |t, cx| t.go_to_window(1, cx));
    settle(&wb, cx);
    let at = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let side = t.scene.windows.iter().find(|w| w.id == id).unwrap();
            let lit = side.side.head.as_ref().unwrap().lit;
            (t.live_ref().unwrap().model.selected, lit)
        })
    };
    let (node, lit) = at(cx);
    assert!(!lit);
    wb.update(cx, |t, cx| t.go_to_window(id, cx));
    settle(&wb, cx);
    assert_eq!(at(cx), (node, true));
}

#[gpui::test]
fn an_agents_rows_are_short_against_its_starters_repos(cx: &mut TestAppContext) {
    let (wb, cx) = Shown::Agent(0..2, false).open(cx);
    change(&wb, cx, |l| {
        l.model.nodes[0].content.repos = Some(vec!["/x/api".into(), "/w".into()]);
    });
    settle(&wb, cx);
    let targets = wb.read_with(cx, |t, _| {
        let id = side_win(SideKind::Agents, 10);
        let win = t.scene.windows.iter().find(|w| w.id == id).unwrap();
        let Body::Thread { items, .. } = &win.body else {
            panic!("a thread")
        };
        let rows = items.iter().flat_map(|it| match it {
            Item::Tool(row) => std::slice::from_ref(row),
            Item::ToolGroup(group) => &group.rows,
            _ => &[],
        });
        let edits = rows.filter(|row| ["Read", "Edit"].contains(&row.verb.as_str()));
        edits.map(|row| row.target.clone()).collect::<Vec<_>>()
    });
    assert_eq!(targets, ["w/b.rs", "w/a.rs", "w/c.rs"]);
}
