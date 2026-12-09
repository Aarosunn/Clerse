//! The subagent strip above a chat's head (artifact `.cagents`): drawn from `Win::agents`, read
//! only. Its clicks go to the workbench as [`WinEvent::Agents`]; nothing here asks the daemon.

use super::*;
use crate::canvas::scene::PlanState;
use crate::chat::agents::{AgentHit, AgentState, tab_label};

fn mark(s: PlanState) -> ui::PlanMark {
    match s {
        PlanState::Todo => ui::PlanMark::Todo,
        PlanState::Doing => ui::PlanMark::Doing,
        PlanState::Done => ui::PlanMark::Done,
    }
}

fn dot(s: AgentState) -> ui::AgentDot {
    match s {
        AgentState::Running => ui::AgentDot::Running,
        AgentState::Done => ui::AgentDot::Done,
        AgentState::Failed => ui::AgentDot::Failed,
    }
}

impl ThreadWindow {
    /// The strip, standing on the window's top edge (its bottom on the edge, so it lies outside
    /// the window); in full screen the open tabs drop over the chat instead. `None`: no agents.
    pub(super) fn agents(&self) -> Option<AnyElement> {
        let a = self.win.agents.as_ref()?;
        let id = self.win.id;
        let key = id as usize;
        let marks: Vec<ui::PlanMark> = a.marks.iter().copied().map(mark).collect();
        let bar = ui::agent_bar(&a.summary, a.running, a.panel.is_some(), &marks)
            .debug_selector(move || format!("agents-bar-{id}"))
            .on_click(self.emit_click(WinEvent::Agents(id, AgentHit::Bar)));
        let panel = a.panel.as_ref().map(|p| {
            let on = self.on_event.clone();
            let on_tab: ui::ItemHandler =
                Rc::new(move |i, w, cx| on(WinEvent::Agents(id, AgentHit::Tab(i)), w, cx));
            let (n, w) = (p.tabs.len(), self.rect().w);
            let tabs = p
                .tabs
                .iter()
                .map(|t| ui::AgentTabView {
                    label: tab_label(&t.label, &t.count, n, w, p.can_clear).into(),
                    dot: dot(t.state),
                    count: t.count.clone().into(),
                })
                .collect();
            let d = &p.detail;
            let steps = (d.steps.iter())
                .map(|s| (s.text.clone(), mark(s.state)))
                .collect();
            let clear = p.can_clear.then(|| {
                let h: ui::ClickHandler =
                    Rc::new(self.emit_click(WinEvent::Agents(id, AgentHit::Clear)));
                h
            });
            ui::agent_panel(
                key,
                tabs,
                p.sel,
                on_tab,
                clear,
                ui::agent_detail(
                    key,
                    &d.label,
                    d.model.as_deref(),
                    &d.status,
                    steps,
                    d.calls.clone(),
                )
                .into_any_element(),
                self.expanded.is_some(),
            )
        });
        Some(
            div()
                .id(("agents", key))
                .debug_selector(move || format!("agents-{id}"))
                .absolute()
                .left_0()
                .w_full()
                .bottom(gpui::relative(1.))
                // The strip is not the window: a press on it neither selects it nor pans the canvas.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(ui::agent_strip(bar, panel, self.expanded.is_some()))
                .into_any_element(),
        )
    }
}
