//! Everything that shows a pointing hand in the windows and panel that take their parts over from the
//! chat window is pressed, each in a world of its own, and has to do something.

use super::shells::open_with as open_shells;
use super::side::{agent, open_answered, settle};
use super::*;
use crate::chat::shells::tests::shell;
use crate::state::side_windows::{SideKey, SideKind};
use clerse_protocol::{Agent, AgentStatus, Aside, NodeStatus, ShellStatus};
use gpui::Bounds;

type World<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

/// What is open. The last `bool`: tool lines are minimised.
#[derive(Debug, Clone)]
enum Shown {
    /// How it ended.
    Record(AgentStatus, bool),
    Command,
    /// With this answer open.
    Btw(i64),
}

impl Shown {
    fn open<'a>(&self, cx: &'a mut TestAppContext) -> World<'a> {
        clerse_theme::motion::desktop_asks(true);
        let (wb, cx) = match self {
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

/// One that runs shows its minutes, and those change by themselves.
fn ended(id: i64, name: &str) -> Agent {
    Agent {
        status: AgentStatus::Done,
        ended_at: Some(60_000),
        ..agent(id, 2, name)
    }
}

/// An agent of which only its record is known: no messages of its own.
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

/// The panel with its history, one answer open.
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

/// The pointer goes to the first point, which may bring a control out, and presses at the second.
type Press = (Point<Pixels>, Point<Pixels>);

/// What there is to notice after a press, or after none.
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

/// All that shows a pointing hand while the pointer goes down the middle, but for the tab that is
/// shown already.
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
