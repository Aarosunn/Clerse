//! What a window shows of its agents and background shells, whatever draws it: the chips in a
//! chat's or branch's head, the list in its left popup, and the head and facts of the window that
//! has a tab for each. Everything takes a [`SideKind`]; what the two kinds say differently is in
//! [`words`]. Built by `derive::sides`. No gpui.

use clerse_theme::Icon;
use clerse_theme::components::SideMark;

use crate::canvas::scene::{PlanStep, WinId};
use crate::state::side_windows::{SideId, SideKey, SideKind};

/// What a window has of them besides its own content.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Side {
    /// A chat's or branch's chips, one per kind it has any of.
    pub chips: Vec<Chip>,
    /// The window is an agents or shells window: its head and facts.
    pub head: Option<Box<Head>>,
}

impl Side {
    /// Which agents or shells window this is.
    pub fn key(&self) -> Option<SideKey> {
        self.head.as_ref().map(|h| h.key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub kind: SideKind,
    pub text: String,
    /// One asks or is stuck, or failed and none goes on.
    pub hot: bool,
    pub running: bool,
    /// Its list is open.
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub key: SideKey,
    /// It is the selected window: the colour is here.
    pub lit: bool,
    pub tabs: Vec<Tab>,
    pub shown: SideId,
    pub facts: Facts,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub id: SideId,
    pub name: String,
    /// "npm run dev: running".
    pub tip: String,
    pub mark: SideMark,
}

/// The rows under the head.
#[derive(Debug, Clone, PartialEq)]
pub enum Facts {
    Agent(AgentFacts),
    Shell(ShellFacts),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShellFacts {
    pub command: String,
    pub mark: SideMark,
    /// "Finished, exit 0".
    pub state: String,
    pub time: ShellTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellTime {
    /// It runs since then (unix ms): the time is written as it is drawn.
    Since(i64),
    /// How long it ran.
    Ran(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentFacts {
    pub task: String,
    pub mark: SideMark,
    pub steps: Vec<PlanStep>,
    pub nums: String,
    pub why: Option<String>,
}

/// One agent or shell as every place shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: SideId,
    /// How many agents stand between it and the chat: 0 is the chat's own, 1 one that such an
    /// agent started. The list sets it in by as many steps.
    pub depth: usize,
    pub name: String,
    pub mark: SideMark,
    /// Its CLI's icon, and its model for the tooltip.
    pub whose: Option<(Icon, String)>,
    /// What it does, why it stands still, or how it ended: one line.
    pub now: String,
    /// "8 tools \u{b7} 12m".
    pub nums: String,
    /// How long an agent has run, in seconds.
    pub secs: i64,
    /// A shell that runs, since then (unix ms): its time goes after `now` as it is drawn.
    pub since: Option<i64>,
    /// A shell that failed, and whose output was not looked at since.
    pub unseen: bool,
}

/// The kinds that have a chip.
pub const CHIPS: [SideKind; 1] = [SideKind::Agents];
/// The kinds that have a button on the left radial, in its order.
pub const FAN: [SideKind; 2] = [SideKind::Agents, SideKind::Shells];

/// A tab's word for how it stands ("Reviewer: running" is its tooltip).
pub fn state_word(mark: SideMark) -> &'static str {
    match mark {
        SideMark::Running => "Running",
        SideMark::Asks => "Needs you",
        SideMark::Stuck => "Stuck",
        SideMark::Failed => "Failed",
        SideMark::Done => "Done",
        SideMark::Stopped => "Stopped",
    }
}

/// It has not ended.
pub fn unfinished(mark: SideMark) -> bool {
    matches!(mark, SideMark::Running | SideMark::Asks | SideMark::Stuck)
}

/// The words of one kind.
pub struct Words {
    /// The list's tag, the chip's and the fan button's tooltip.
    pub title: &'static str,
    pub one: &'static str,
    pub many: &'static str,
    /// Tooltips of its window's dash, x and arrow, and of the list's "Open all".
    pub dash: &'static str,
    pub close: &'static str,
    pub owner: &'static str,
    pub all: &'static str,
    /// An empty list, of a chat and of a branch.
    pub none: [&'static str; 2],
    /// What tests find its tabs, chip and fan button by.
    pub tab: &'static str,
    pub chip: &'static str,
    pub fan: &'static str,
}

pub fn words(kind: SideKind) -> &'static Words {
    match kind {
        SideKind::Agents => &Words {
            title: "Agents",
            one: "agent",
            many: "agents",
            dash: "Minimise this agent into the agents chip (u undoes)",
            close: "Close all agents in this window (u undoes)",
            owner: "Show the chat that started it",
            all: "Open every agent in one window, a tab each",
            none: [
                "No agents in this chat yet.",
                "No agents in this branch yet.",
            ],
            tab: "agent-tab",
            chip: "agents-chip",
            fan: "radial-agents",
        },
        SideKind::Shells => &Words {
            title: "Shells",
            one: "shell",
            many: "shells",
            dash: "Minimise this shell (u undoes)",
            close: "Close all shells in this window, they keep running (u undoes)",
            owner: "Show the chat that started it",
            all: "Open every shell in one window, a tab each",
            none: [
                "No shells in this chat yet.",
                "No shells in this branch yet.",
            ],
            tab: "shell-tab",
            chip: "shells-chip",
            fan: "radial-shells",
        },
    }
}

/// The chip over `of` (`None`: there are none): the first of these that is true.
pub fn chip(kind: SideKind, of: &[Entry], open: bool) -> Option<Chip> {
    let n = |f: &dyn Fn(SideMark) -> bool| of.iter().filter(|e| f(e.mark)).count();
    let asks = n(&|m| m == SideMark::Asks);
    let stuck = n(&|m| m == SideMark::Stuck);
    let going = n(&unfinished);
    let failed = n(&|m| m == SideMark::Failed);
    let w = words(kind);
    let text = match of.len() {
        0 => return None,
        _ if asks == 1 => "1 needs permission".into(),
        _ if asks > 1 => format!("{asks} need permission"),
        _ if stuck > 0 => format!("{stuck} stuck"),
        1 if going > 0 => format!("1 {}", w.one),
        all if going > 0 => format!("{all} {}", w.many),
        _ if failed > 0 => format!("{failed} failed"),
        all => format!("{all} done"),
    };
    Some(Chip {
        kind,
        text,
        hot: asks + stuck > 0 || (going == 0 && failed > 0),
        running: n(&|m| m == SideMark::Running) > 0,
        open,
    })
}

/// What the button on the left radial says of `of`, and whether that is red. Agents: how many there
/// are. Shells: how many run; when none does, a mark for a failure nobody looked at.
pub fn badge(kind: SideKind, of: &[Entry]) -> Option<(String, bool)> {
    let count = |n: usize| (n > 0).then(|| n.to_string());
    match kind {
        SideKind::Agents => Some((count(of.len())?, of.iter().any(|e| e.mark.hot()))),
        SideKind::Shells => {
            let failed = of.iter().any(|e| e.unseen);
            let running = of.iter().filter(|e| e.mark == SideMark::Running).count();
            Some((count(running).or(failed.then(|| "!".into()))?, failed))
        }
    }
}

/// How long an agent ran: whole minutes, or the seconds of one that ended sooner. One that goes on
/// says at least 1 minute: it is not drawn again every second.
pub fn ran_for(secs: i64, going: bool) -> String {
    match secs.max(0) {
        secs @ 0..60 if !going => format!("{secs}s"),
        secs => format!("{}m", (secs / 60).max(1)),
    }
}

/// The line over the list: "2 running \u{b7} 12m", the time of the longest. Shells say their time
/// one by one.
pub fn note(kind: SideKind, of: &[Entry]) -> String {
    let going = of.iter().filter(|e| unfinished(e.mark)).count();
    if kind == SideKind::Shells {
        return match going {
            0 => "None running".into(),
            n => format!("{n} running"),
        };
    }
    let longest = |f: &dyn Fn(&Entry) -> bool| {
        (of.iter().filter(|e| f(e)))
            .map(|e| e.secs)
            .max()
            .unwrap_or(0)
    };
    if going > 0 {
        let ran = ran_for(longest(&|e| unfinished(e.mark)), true);
        return format!("{going} running \u{b7} {ran}");
    }
    let ran = ran_for(longest(&|_| true), false);
    match of.iter().filter(|e| e.mark == SideMark::Failed).count() {
        0 => format!("All finished \u{b7} {ran}"),
        n => format!("{n} failed \u{b7} {ran}"),
    }
}

/// "Open all" has something to do: two or more, one of them without a tab.
pub fn can_open_all(of: &[Entry], has_tab: impl Fn(SideId) -> bool) -> bool {
    of.len() > 1 && of.iter().any(|e| !has_tab(e.id))
}

const AGENT_TAG: u64 = 1 << 57;
const SHELL_TAG: u64 = 1 << 58;

/// The window of agent (or shell) `id`: every tab of an agents window is a window of its own, of
/// which one is drawn, so each keeps its scroll. Tagged apart from node ids, Views and files.
pub fn side_win(kind: SideKind, id: SideId) -> WinId {
    let tag = match kind {
        SideKind::Agents => AGENT_TAG,
        SideKind::Shells => SHELL_TAG,
    };
    tag | id as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: SideId, mark: SideMark, secs: i64) -> Entry {
        Entry {
            id,
            depth: 0,
            name: format!("a{id}"),
            mark,
            whose: None,
            now: String::new(),
            nums: String::new(),
            secs,
            since: None,
            unseen: false,
        }
    }

    fn of(marks: &[SideMark]) -> Vec<Entry> {
        (marks.iter().enumerate())
            .map(|(i, m)| entry(i as SideId, *m, 60 * (1 + i as i64)))
            .collect()
    }

    #[test]
    fn chip_text_and_red_follow_the_first_that_fits() {
        use SideMark::*;
        let says = |marks: &[SideMark]| {
            chip(SideKind::Agents, &of(marks), false).map(|c| (c.text, c.hot, c.running))
        };
        let is = |t: &str, hot, runs| Some((t.to_string(), hot, runs));
        assert_eq!(says(&[]), None);
        assert_eq!(
            says(&[Running, Stuck, Asks]),
            is("1 needs permission", true, true)
        );
        assert_eq!(says(&[Asks, Asks]), is("2 need permission", true, false));
        assert_eq!(says(&[Stuck, Done]), is("1 stuck", true, false));
        assert_eq!(says(&[Running]), is("1 agent", false, true));
        assert_eq!(says(&[Running, Done, Failed]), is("3 agents", false, true));
        assert_eq!(says(&[Done, Failed]), is("1 failed", true, false));
        assert_eq!(says(&[Failed, Stuck]), is("1 stuck", true, false));
        assert_eq!(says(&[Done, Stopped]), is("2 done", false, false));
    }

    #[test]
    fn the_note_counts_the_ones_that_go_on_and_names_the_longest() {
        use SideMark::*;
        let says = |marks: &[SideMark]| note(SideKind::Agents, &of(marks));
        assert_eq!(says(&[Running, Stuck, Done]), "2 running \u{b7} 2m");
        assert_eq!(says(&[Done, Stopped]), "All finished \u{b7} 2m");
        assert_eq!(says(&[Done, Failed]), "1 failed \u{b7} 2m");
        let says = |marks: &[SideMark]| note(SideKind::Shells, &of(marks));
        assert_eq!(says(&[Running, Running, Done]), "2 running");
        assert_eq!(says(&[Done]), "None running");
    }

    #[test]
    fn an_agent_that_ended_within_a_minute_says_its_seconds() {
        for (secs, going, says) in [
            (3, false, "3s"),
            (59, false, "59s"),
            (60, false, "1m"),
            (754, false, "12m"),
            (-5, false, "0s"),
            (3, true, "1m"),
            (754, true, "12m"),
        ] {
            assert_eq!(ran_for(secs, going), says, "{secs} {going}");
        }
    }

    #[test]
    fn badge_is_a_mark_for_an_unseen_failure() {
        use SideMark::*;
        let says = |marks: &[SideMark], unseen: bool| {
            let mut of = of(marks);
            for e in of.iter_mut().filter(|e| e.mark == Failed) {
                e.unseen = unseen;
            }
            badge(SideKind::Shells, &of)
        };
        let is = |t: &str, hot| Some((t.to_string(), hot));
        assert_eq!(says(&[Running, Running, Done], false), is("2", false));
        assert_eq!(says(&[Running, Failed], true), is("1", true));
        assert_eq!(says(&[Done, Failed], true), is("!", true));
        assert_eq!(says(&[Done, Failed], false), None, "it was looked at");
        assert_eq!(badge(SideKind::Agents, &of(&[Done, Done])), is("2", false));
    }

    #[test]
    fn open_all_hides_when_all_are_open() {
        let two = of(&[SideMark::Done, SideMark::Running]);
        assert!(can_open_all(&two, |id| id == 0));
        assert!(!can_open_all(&two, |_| true));
        assert!(!can_open_all(&two[..1], |_| false), "a single row opens it");
    }
}
