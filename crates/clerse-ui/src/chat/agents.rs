//! A chat's subagents, read only (artifact `AGT`, `agDraw`, `agToggle`, `agClr`, index.html
//! 4637-4690): the daemon's list per chat root (`agent.list`, kept fresh by
//! `agent_updated`), what the owner did with the strip (opened it, picked a tab, cleared the
//! finished ones), and the plain data the window draws from both. Nothing here sends anything
//! but the one read; the daemon's list is a lifetime record, so "clear finished" only hides.

use std::collections::{BTreeSet, HashMap};

use clerse_protocol::{Agent, AgentId, AgentStatus, Call, NodeId};

use crate::canvas::scene::{PlanState, PlanStep};
use crate::derive::{format_duration, plan_steps};

/// How high the strip stands above its window, canvas px (artifact `C.agTop`, `.ag-bar`). The
/// section frame and placement count it as part of the chat's box (`bbox(true)`).
pub const STRIP_H: f32 = clerse_theme::tokens::AGENT_BAR_H;

/// Where a click on the strip landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentHit {
    /// The bar: open or close the tabs.
    Bar,
    /// The tab at this place among the shown ones: its detail.
    Tab(usize),
    /// "clear finished".
    Clear,
}

/// How a subagent stands. A status this build does not know reads as done: it is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentState {
    Running,
    Done,
    Failed,
    Stopped,
}

impl AgentState {
    fn of(s: AgentStatus) -> Self {
        match s {
            AgentStatus::Running => Self::Running,
            AgentStatus::Failed => Self::Failed,
            AgentStatus::Stopped => Self::Stopped,
            AgentStatus::Done | AgentStatus::Unknown => Self::Done,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

/// The strip of a chat that has subagents: the bar, and under a click the tabs.
#[derive(Debug, Clone, PartialEq)]
pub struct Agents {
    /// "3 agents · 2 running".
    pub summary: String,
    pub running: bool,
    /// One mark per step of every shown agent (artifact `.ag-seg`: steps, not percent).
    pub marks: Vec<PlanState>,
    /// The tabs and the picked agent's detail while the strip is open.
    pub panel: Option<AgentPanel>,
}

/// The open strip: one tab per agent, then the picked one in full.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentPanel {
    pub tabs: Vec<AgentTab>,
    pub sel: usize,
    /// At least one shown agent is over, so "clear finished" has something to hide.
    pub can_clear: bool,
    pub detail: AgentDetail,
}

impl AgentPanel {
    /// About how high the open panel stands, canvas px (its tab row, then the picked agent's head,
    /// steps and tool-call rows, at most the theme's cap). Layout decides the real height; this is
    /// what the camera glide needs before there is one (artifact `agShow` measures it instead).
    pub fn height_hint(&self) -> f32 {
        const TABS: f32 = 36.;
        const BODY_PAD: f32 = 14.;
        const HEAD: f32 = 17.;
        const STEP: f32 = 21.;
        const LABEL: f32 = 21.;
        const CALL: f32 = 20.;
        let d = &self.detail;
        let body = BODY_PAD
            + HEAD
            + 8.
            + d.steps.len() as f32 * STEP
            + LABEL
            + d.calls.len().max(1) as f32 * CALL;
        (TABS + body).min(clerse_theme::tokens::AGENT_PANEL_MAX_H)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentTab {
    pub label: String,
    pub state: AgentState,
    /// Beside the label: the tool-call count, after "done" / "failed" once it is over.
    pub count: String,
    /// The tab's tooltip: the whole line, "task · Haiku 5.5 · running · 3 tool calls".
    pub tip: String,
}

/// What `agDraw` writes under the tabs.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentDetail {
    pub label: String,
    /// The agent's model. Its effort is never reported (PROTOCOL.md `Agent`), so none is shown.
    pub model: Option<String>,
    /// "running · 3 tool calls · 12s".
    pub status: String,
    pub steps: Vec<PlanStep>,
    /// The last tool calls, newest first, at most 3; empty reads "none yet".
    pub calls: Vec<String>,
}

/// One chat's list and what the owner did with its strip.
#[derive(Default)]
struct Chat {
    /// Oldest first.
    list: Vec<Agent>,
    open: bool,
    /// The picked tab, by agent (a clear or a new agent must not move it).
    sel: Option<AgentId>,
    /// Finished agents the owner cleared.
    hidden: BTreeSet<AgentId>,
}

impl Chat {
    fn shown(&self) -> Vec<&Agent> {
        (self.list.iter())
            .filter(|a| !self.hidden.contains(&a.id))
            .collect()
    }

    /// With nothing left to show, the tabs are shut: the next spawn shows only the bar.
    fn shut_if_empty(&mut self) {
        if self.shown().is_empty() {
            self.open = false;
            self.sel = None;
        }
    }
}

/// How far a subagent has got: it only moves forward (over after running, more tool calls), so
/// of two copies of one agent the further one is the newer.
fn progress(a: &Agent) -> (bool, u32) {
    (
        AgentState::of(a.status) != AgentState::Running,
        a.tool_call_count,
    )
}

/// Every chat's subagents, by chat root.
#[derive(Default)]
pub struct Book {
    chats: HashMap<NodeId, Chat>,
    /// Roots whose list this connection has asked for (once; forgotten on a lost socket).
    asked: BTreeSet<NodeId>,
}

/// The tab labels for a panel `panel_w` wide holding `tabs` (label, count) and "clear finished"
/// after them when `clear`: each whole when it fits, else cut to end in "…". What is left of the
/// row once every tab's padding, dot and count are counted is shared among the labels, a short
/// label giving what it does not need to the longer ones; no tab passes the theme's cap. Gpui
/// keeps a no-wrap text's first measurement, so an ellipsis is cut in code, from per-character
/// estimates that err wide (Geist Medium 12 px runs about 0.5 of its size a character, the mono
/// count 0.6). Should a tab still not fit, it shrinks and clips its label, never its count
/// (`clerse_theme::components::agent_panel`).
pub fn tab_labels(tabs: &[(&str, &str)], panel_w: f32, clear: bool) -> Vec<String> {
    use clerse_theme::tokens::AGENT_TAB_MAX_W;
    // Tab padding 12 + 12, the dot 7 and its gap 7, the gap before the count 7; "clear finished"
    // 109 and its 10 px margins.
    const CHROME: f32 = 45.;
    const CLEAR_W: f32 = 129.;
    const COUNT_CHAR: f32 = 11. * 0.62;
    let fixed = |count: &str| CHROME + chars(count) * COUNT_CHAR;
    // What each label would take, up to what a tab at its cap leaves it.
    let want: Vec<f32> = (tabs.iter())
        .map(|(l, c)| (chars(l) * LABEL_CHAR).min(AGENT_TAB_MAX_W - fixed(c)))
        .collect();
    let mut left = panel_w
        - if clear { CLEAR_W } else { 0. }
        - tabs.iter().map(|(_, c)| fixed(c)).sum::<f32>();
    let mut order: Vec<usize> = (0..tabs.len()).collect();
    order.sort_by(|&a, &b| want[a].total_cmp(&want[b]));
    let mut room = vec![0.; tabs.len()];
    for (k, &i) in order.iter().enumerate() {
        room[i] = want[i].min(left / (tabs.len() - k) as f32).max(0.);
        left -= room[i];
    }
    (tabs.iter().zip(room))
        .map(|((label, _), room)| cut_label(label, room))
        .collect()
}

/// Width of one character of a tab's label, canvas px (12 px, erring wide).
const LABEL_CHAR: f32 = 12. * 0.55;

fn chars(s: &str) -> f32 {
    s.chars().count() as f32
}

/// `label` whole when it fits in `room`, else cut to end in "…"; never less than one character.
fn cut_label(label: &str, room: f32) -> String {
    if chars(label) * LABEL_CHAR <= room {
        return label.to_string();
    }
    let keep = ((room / LABEL_CHAR) as usize).saturating_sub(1).max(1);
    let mut s: String = label
        .chars()
        .take(keep)
        .collect::<String>()
        .trim_end()
        .into();
    s.push('…');
    s
}

fn tool_calls(n: u32) -> String {
    format!("{n} tool call{}", if n == 1 { "" } else { "s" })
}

impl Book {
    /// The read of `root`'s list, once per chat and connection; `agent_updated` keeps it fresh
    /// after that. A list stored from before a lost socket shows until the new read answers.
    pub fn request(&mut self, root: NodeId, connected: bool) -> Option<Call> {
        if !connected || !self.asked.insert(root) {
            return None;
        }
        Some(Call::AgentList { node_id: root })
    }

    /// The agents of chat `root`, oldest first.
    pub fn of(&self, root: NodeId) -> &[Agent] {
        self.chats.get(&root).map_or(&[], |c| &c.list)
    }

    pub fn find(&self, id: AgentId) -> Option<&Agent> {
        (self.chats.values())
            .flat_map(|c| &c.list)
            .find(|a| a.id == id)
    }

    /// A lost socket: every shown chat is read again.
    pub fn forget_asked(&mut self) {
        self.asked.clear();
    }

    /// Another project opened: its chats are not these, and these are read again on return.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// `root`'s whole list, as the daemon answered it. An agent an event already took further
    /// than the answer (the answer was read before the event) keeps the event's copy.
    pub fn replace(&mut self, root: NodeId, list: Vec<Agent>) {
        self.asked.insert(root);
        let chat = self.chats.entry(root).or_default();
        let mut known: HashMap<AgentId, Agent> = std::mem::take(&mut chat.list)
            .into_iter()
            .map(|a| (a.id, a))
            .collect();
        chat.list = (list.into_iter())
            .map(|a| match known.remove(&a.id) {
                Some(k) if progress(&k) > progress(&a) => k,
                _ => a,
            })
            .collect();
        chat.list.sort_by_key(|a| a.started_at);
        chat.shut_if_empty();
    }

    /// An agent started, progressed or ended: it replaces the one with its
    /// id, else it is new.
    pub fn update(&mut self, agent: Agent) {
        let chat = self.chats.entry(agent.chat_id).or_default();
        match chat.list.iter_mut().find(|a| a.id == agent.id) {
            Some(a) => *a = agent,
            None => {
                chat.list.push(agent);
                chat.list.sort_by_key(|a| a.started_at);
            }
        }
    }

    /// A click on `root`'s strip.
    pub fn hit(&mut self, root: NodeId, hit: AgentHit) {
        let Some(chat) = self.chats.get_mut(&root) else {
            return;
        };
        match hit {
            AgentHit::Bar => chat.open = !chat.open,
            AgentHit::Tab(i) => {
                if let Some(a) = chat.shown().get(i) {
                    chat.sel = Some(a.id);
                }
            }
            AgentHit::Clear => {
                let over: Vec<AgentId> = (chat.shown().into_iter())
                    .filter(|a| AgentState::of(a.status) != AgentState::Running)
                    .map(|a| a.id)
                    .collect();
                chat.hidden.extend(over);
                chat.sel = None;
                chat.shut_if_empty();
            }
        }
    }

    /// Esc on `root`'s strip (artifact `agToggle(false)`): its tabs close. `true`: they were open.
    pub fn close(&mut self, root: NodeId) -> bool {
        self.chats
            .get_mut(&root)
            .is_some_and(|c| std::mem::take(&mut c.open))
    }

    /// Every strip's tabs close (artifact `agQuiet`: a chat goes full screen or comes back).
    pub fn quiet(&mut self) {
        self.chats.values_mut().for_each(|c| c.open = false);
    }

    /// Some shown agent runs: its clock counts.
    pub fn any_running(&self) -> bool {
        (self.chats.values())
            .flat_map(Chat::shown)
            .any(|a| AgentState::of(a.status) == AgentState::Running)
    }

    /// What chat `root`'s window shows above its head at `now_ms`; `None` without a shown agent.
    pub fn strip(&self, root: NodeId, now_ms: i64) -> Option<Agents> {
        let chat = self.chats.get(&root)?;
        let shown = chat.shown();
        if shown.is_empty() {
            return None;
        }
        let running = (shown.iter())
            .filter(|a| AgentState::of(a.status) == AgentState::Running)
            .count();
        let panel = chat.open.then(|| {
            let sel = (chat.sel)
                .and_then(|id| shown.iter().position(|a| a.id == id))
                .unwrap_or(0);
            AgentPanel {
                tabs: shown.iter().map(|a| tab(a)).collect(),
                sel,
                can_clear: shown
                    .iter()
                    .any(|a| AgentState::of(a.status) != AgentState::Running),
                detail: detail(shown[sel], now_ms),
            }
        });
        Some(Agents {
            summary: format!(
                "{} agent{} · {running} running",
                shown.len(),
                if shown.len() == 1 { "" } else { "s" }
            ),
            running: running > 0,
            marks: (shown.iter())
                .flat_map(|a| plan_steps(&a.steps))
                .map(|s| s.state)
                .collect(),
            panel,
        })
    }
}

fn tab(a: &Agent) -> AgentTab {
    let state = AgentState::of(a.status);
    AgentTab {
        label: a.description.clone(),
        state,
        count: match state {
            AgentState::Running => a.tool_call_count.to_string(),
            _ => format!("{} · {}", state.word(), a.tool_call_count),
        },
        tip: tab_tip(a, state),
    }
}

/// A tab's tooltip (UX `.ag-tab` title): its task, its model (the effort is never reported), how
/// it stands and its tool calls.
fn tab_tip(a: &Agent, state: AgentState) -> String {
    // An agent's model comes as the CLI's full id, which reads without the accounts' lists.
    let model = (a.model.as_deref()).map(|m| crate::derive::model_display(&[], m));
    let parts = [
        Some(a.description.clone()),
        model,
        Some(state.word().to_string()),
        Some(tool_calls(a.tool_call_count)),
    ];
    parts
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

fn detail(a: &Agent, now_ms: i64) -> AgentDetail {
    let state = AgentState::of(a.status);
    // An agent that is over without an end time has no clock (it must not count on).
    let end = match (a.ended_at, state) {
        (Some(end), _) => Some(end),
        (None, AgentState::Running) => Some(now_ms),
        (None, _) => None,
    };
    let mut status = format!("{} · {}", state.word(), tool_calls(a.tool_call_count));
    if let Some(end) = end {
        status += &format!(" · {}", format_duration(end - a.started_at));
    }
    AgentDetail {
        label: a.description.clone(),
        model: a.model.clone(),
        status,
        steps: plan_steps(&a.steps),
        calls: a.recent_tools.iter().take(3).cloned().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{PlanTask, TaskStatus};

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
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            started_at,
            ended_at: None,
        }
    }

    fn step(subject: &str, status: TaskStatus) -> PlanTask {
        PlanTask {
            id: "1".into(),
            subject: subject.into(),
            description: String::new(),
            active_form: None,
            status,
        }
    }

    /// A book with one running (`a`, started second) and one done (`b`, started first) agent.
    fn book() -> Book {
        let mut b = Book::default();
        b.replace(
            1,
            vec![
                agent("a", AgentStatus::Running, 20),
                agent("b", AgentStatus::Done, 10),
            ],
        );
        b
    }

    #[test]
    fn the_list_is_read_once_per_chat_and_connection() {
        let mut b = Book::default();
        let ask = Call::AgentList { node_id: 1 };
        assert_eq!(b.request(1, false), None, "not while disconnected");
        assert_eq!(b.request(1, true), Some(ask.clone()));
        assert_eq!(b.request(1, true), None);
        assert_eq!(b.request(2, true), Some(Call::AgentList { node_id: 2 }));
        b.forget_asked();
        assert_eq!(b.request(1, true), Some(ask));
    }

    #[test]
    fn a_chat_with_no_agent_has_no_strip() {
        let mut b = Book::default();
        assert_eq!(b.strip(1, 0), None);
        b.replace(1, vec![]);
        assert_eq!(b.strip(1, 0), None);
    }

    #[test]
    fn tabs_are_oldest_first_with_status_label_and_count() {
        let mut b = book();
        b.update({
            let mut a = agent("a", AgentStatus::Running, 20);
            a.tool_call_count = 4;
            a
        });
        b.update({
            let mut c = agent("c", AgentStatus::Failed, 30);
            c.tool_call_count = 1;
            c
        });
        b.hit(1, AgentHit::Bar);
        let strip = b.strip(1, 0).unwrap();
        let tabs = strip.panel.unwrap().tabs;
        let seen: Vec<_> = tabs
            .iter()
            .map(|t| (t.label.as_str(), t.state, t.count.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("task b", AgentState::Done, "done · 0"),
                ("task a", AgentState::Running, "4"),
                ("task c", AgentState::Failed, "failed · 1"),
            ]
        );
    }

    #[test]
    fn the_bar_counts_agents_and_marks_every_step() {
        let mut b = book();
        assert_eq!(
            b.strip(1, 0).unwrap().summary,
            "2 agents · 1 running",
            "plural"
        );
        assert!(b.strip(1, 0).unwrap().running);
        let mut a = agent("a", AgentStatus::Running, 20);
        a.steps = vec![
            step("one", TaskStatus::Completed),
            step("two", TaskStatus::InProgress),
            step("three", TaskStatus::Pending),
        ];
        b.update(a);
        let strip = b.strip(1, 0).unwrap();
        assert_eq!(
            strip.marks,
            [PlanState::Done, PlanState::Doing, PlanState::Todo]
        );
        let mut one = Book::default();
        one.replace(1, vec![agent("z", AgentStatus::Done, 1)]);
        let strip = one.strip(1, 0).unwrap();
        assert_eq!(strip.summary, "1 agent · 0 running");
        assert!(!strip.running);
    }

    #[test]
    fn an_update_replaces_by_id() {
        let mut b = book();
        let mut done = agent("a", AgentStatus::Done, 20);
        done.tool_call_count = 7;
        b.update(done);
        let strip = b.strip(1, 0).unwrap();
        assert_eq!(strip.summary, "2 agents · 0 running");
        b.hit(1, AgentHit::Bar);
        let tabs = b.strip(1, 0).unwrap().panel.unwrap().tabs;
        assert_eq!(tabs.len(), 2, "replaced, not added");
        assert_eq!(tabs[1].count, "done · 7");
        assert!(!b.any_running());
    }

    #[test]
    fn the_tabs_open_with_the_bar_and_a_tab_picks_its_detail() {
        let mut b = book();
        assert_eq!(b.strip(1, 0).unwrap().panel, None, "shut until clicked");
        b.hit(1, AgentHit::Bar);
        let panel = b.strip(1, 0).unwrap().panel.unwrap();
        assert_eq!(panel.sel, 0, "the first by default");
        assert_eq!(panel.detail.label, "task b");
        b.hit(1, AgentHit::Tab(1));
        assert_eq!(b.strip(1, 0).unwrap().panel.unwrap().detail.label, "task a");
        b.hit(1, AgentHit::Tab(9));
        assert_eq!(
            b.strip(1, 0).unwrap().panel.unwrap().sel,
            1,
            "a tab that is not there changes nothing"
        );
        b.hit(1, AgentHit::Bar);
        assert_eq!(b.strip(1, 0).unwrap().panel, None);
    }

    #[test]
    fn the_detail_has_model_steps_and_the_last_three_calls_with_a_clock() {
        let mut b = Book::default();
        let mut a = agent("a", AgentStatus::Running, 1_000);
        a.tool_call_count = 5;
        a.recent_tools = ["Read a", "Grep b", "Bash c", "Edit d"]
            .map(String::from)
            .to_vec();
        a.steps = vec![step("Find it", TaskStatus::Completed)];
        b.replace(1, vec![a.clone()]);
        b.hit(1, AgentHit::Bar);
        let d = b.strip(1, 13_000).unwrap().panel.unwrap().detail;
        assert_eq!(d.model.as_deref(), Some("claude-haiku"));
        assert_eq!(d.status, "running · 5 tool calls · 12s");
        assert_eq!(
            d.calls,
            ["Read a", "Grep b", "Bash c"],
            "three, newest first"
        );
        assert_eq!(
            d.steps,
            [PlanStep {
                text: "Find it".into(),
                state: PlanState::Done
            }]
        );
        // Over: the clock stops at the end, and one call reads in the singular.
        a.status = AgentStatus::Done;
        a.ended_at = Some(66_000);
        a.tool_call_count = 1;
        b.update(a);
        let d = b.strip(1, 99_000).unwrap().panel.unwrap().detail;
        assert_eq!(d.status, "done · 1 tool call · 1m 5s");
    }

    #[test]
    fn clear_finished_hides_only_finished_agents_and_only_in_the_ui() {
        let mut b = book();
        b.update(agent("c", AgentStatus::Failed, 30));
        b.hit(1, AgentHit::Bar);
        assert!(b.strip(1, 0).unwrap().panel.unwrap().can_clear);
        b.hit(1, AgentHit::Clear);
        let panel = b.strip(1, 0).unwrap().panel.unwrap();
        let labels: Vec<_> = panel.tabs.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["task a"], "the done and the failed one went");
        assert!(!panel.can_clear, "nothing left to clear");
        // The agent that was hidden stays hidden through its own later update.
        b.update(agent("b", AgentStatus::Done, 10));
        assert_eq!(b.strip(1, 0).unwrap().summary, "1 agent · 1 running");
        // The daemon's list is still whole: a fresh read brings back nothing that was hidden.
        b.replace(
            1,
            vec![
                agent("a", AgentStatus::Done, 20),
                agent("b", AgentStatus::Done, 10),
            ],
        );
        let strip = b.strip(1, 0).unwrap();
        assert_eq!(strip.summary, "1 agent · 0 running");
        // All hidden: no strip at all.
        b.hit(1, AgentHit::Clear);
        assert_eq!(b.strip(1, 0), None);
    }

    #[test]
    fn a_new_agent_after_a_clear_shows_and_the_pick_follows_the_agent() {
        let mut b = book();
        b.hit(1, AgentHit::Bar);
        b.hit(1, AgentHit::Tab(1));
        b.update(agent("c", AgentStatus::Running, 5));
        let panel = b.strip(1, 0).unwrap().panel.unwrap();
        assert_eq!(panel.tabs.len(), 3);
        assert_eq!(
            panel.detail.label, "task a",
            "c sorted first; the pick stayed on a"
        );
        assert_eq!(panel.sel, 2);
    }

    #[test]
    fn the_panel_height_hint_grows_with_the_detail_up_to_the_cap() {
        let mut b = Book::default();
        let mut a = agent("a", AgentStatus::Running, 1);
        b.replace(1, vec![a.clone()]);
        b.hit(1, AgentHit::Bar);
        let small = b.strip(1, 0).unwrap().panel.unwrap().height_hint();
        a.steps = vec![
            step("one", TaskStatus::Pending),
            step("two", TaskStatus::Pending),
        ];
        a.recent_tools = vec!["Read a".into(), "Read b".into()];
        b.update(a.clone());
        let more = b.strip(1, 0).unwrap().panel.unwrap().height_hint();
        assert!(more > small, "{more} > {small}");
        a.steps = (0..30)
            .map(|i| step(&i.to_string(), TaskStatus::Pending))
            .collect();
        b.update(a);
        let huge = b.strip(1, 0).unwrap().panel.unwrap().height_hint();
        assert_eq!(huge, clerse_theme::tokens::AGENT_PANEL_MAX_H);
    }

    #[test]
    fn a_tab_label_is_cut_to_the_room_its_tab_has() {
        let long = "Survey permission call sites";
        let one = |label, count, w, clear| tab_labels(&[(label, count)], w, clear).remove(0);
        let wide = one(long, "done · 11", 800., false);
        assert!(
            wide.ends_with('…'),
            "a tab is never wider than 190 px: {wide}"
        );
        assert_eq!(one("Draft tests", "4", 800., false), "Draft tests");
        let narrow = tab_labels(&[(long, "done · 11"); 3], 510., true).remove(0);
        assert!(
            narrow.ends_with('…') && narrow.len() < long.len(),
            "{narrow}"
        );
        assert!(long.starts_with(narrow.trim_end_matches('…')));
        let with_hi = tab_labels(
            &[("Hi", "4"), (long, "done · 11"), (long, "done · 11")],
            510.,
            true,
        );
        assert_eq!(with_hi[0], "Hi");
        assert_eq!(
            tab_labels(&[(long, "4"); 50], 100., true)[0],
            "S…",
            "never empty"
        );
    }

    #[test]
    fn a_short_label_gives_its_room_to_the_long_ones() {
        let long = "Survey permission call sites";
        let even = tab_labels(&[(long, "done · 11"); 3], 510., true);
        let with_hi = tab_labels(
            &[("Hi", "4"), (long, "done · 11"), (long, "done · 11")],
            510.,
            true,
        );
        assert!(
            with_hi[1].chars().count() > even[1].chars().count(),
            "{with_hi:?} / {even:?}"
        );
    }

    #[test]
    fn close_shuts_one_open_strip_and_says_whether_it_did() {
        let mut b = book();
        b.replace(2, vec![agent("x", AgentStatus::Running, 1)]);
        assert!(!b.close(1), "shut already: nothing to close");
        assert!(!b.close(9), "no such chat");
        b.hit(1, AgentHit::Bar);
        b.hit(2, AgentHit::Bar);
        assert!(b.close(1));
        assert_eq!(b.strip(1, 0).unwrap().panel, None);
        assert!(
            b.strip(2, 0).unwrap().panel.is_some(),
            "another chat's stays"
        );
        assert!(!b.close(1), "once");
    }

    #[test]
    fn quiet_shuts_every_open_strip_but_keeps_the_strips() {
        let mut b = book();
        b.replace(2, vec![agent("x", AgentStatus::Running, 1)]);
        b.hit(1, AgentHit::Bar);
        b.hit(2, AgentHit::Bar);
        b.quiet();
        assert_eq!(b.strip(1, 0).unwrap().panel, None);
        assert_eq!(b.strip(2, 0).unwrap().panel, None);
        assert!(b.any_running());
    }

    #[test]
    fn a_stale_list_answer_never_takes_an_agent_back() {
        let mut b = Book::default();
        assert!(b.request(1, true).is_some());
        // An event overtakes the read's answer.
        let mut ended = agent("a", AgentStatus::Done, 20);
        ended.tool_call_count = 6;
        ended.ended_at = Some(90);
        b.update(ended.clone());
        let mut stale = agent("a", AgentStatus::Running, 20);
        stale.tool_call_count = 4;
        let mut fresh = agent("b", AgentStatus::Running, 30);
        fresh.tool_call_count = 2;
        b.replace(1, vec![stale, fresh]);
        b.hit(1, AgentHit::Bar);
        let tabs = b.strip(1, 0).unwrap().panel.unwrap().tabs;
        let counts: Vec<_> = tabs.iter().map(|t| t.count.as_str()).collect();
        assert_eq!(
            counts,
            ["done · 6", "2"],
            "a kept its end; b came from the list"
        );
        // A list that moved on wins.
        let mut on = agent("b", AgentStatus::Running, 30);
        on.tool_call_count = 3;
        b.replace(1, vec![ended, on]);
        assert_eq!(b.strip(1, 0).unwrap().panel.unwrap().tabs[1].count, "3");
    }

    #[test]
    fn the_tabs_close_when_nothing_is_left_to_show() {
        // An empty answer (a restarted daemon) closes them.
        let mut b = book();
        b.hit(1, AgentHit::Bar);
        b.replace(1, vec![]);
        assert_eq!(b.strip(1, 0), None);
        b.update(agent("n", AgentStatus::Running, 40));
        assert_eq!(
            b.strip(1, 0).unwrap().panel,
            None,
            "the next spawn stays shut"
        );
        // So does clearing the last finished agent.
        let mut b = Book::default();
        b.replace(1, vec![agent("d", AgentStatus::Done, 1)]);
        b.hit(1, AgentHit::Bar);
        b.hit(1, AgentHit::Clear);
        assert_eq!(b.strip(1, 0), None);
        b.update(agent("n", AgentStatus::Running, 40));
        assert_eq!(
            b.strip(1, 0).unwrap().panel,
            None,
            "the next spawn stays shut"
        );
    }

    #[test]
    fn clear_forgets_every_chat_and_every_read() {
        let mut b = book();
        assert!(b.any_running());
        b.clear();
        assert!(!b.any_running(), "the clock stops");
        assert_eq!(b.strip(1, 0), None);
        assert_eq!(b.request(1, true), Some(Call::AgentList { node_id: 1 }));
    }

    #[test]
    fn an_agent_that_is_over_without_an_end_time_shows_no_clock() {
        let mut b = Book::default();
        let mut a = agent("a", AgentStatus::Done, 1_000);
        a.tool_call_count = 2;
        b.replace(1, vec![a]);
        b.hit(1, AgentHit::Bar);
        let at = |b: &Book, now| b.strip(1, now).unwrap().panel.unwrap().detail.status;
        assert_eq!(at(&b, 5_000), "done · 2 tool calls");
        assert_eq!(at(&b, 9_000), at(&b, 5_000), "it does not tick");
    }
}
