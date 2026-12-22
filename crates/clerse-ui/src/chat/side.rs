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
    /// One asks or is stuck.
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
    pub mark: SideMark,
}

/// The rows under the head.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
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
    /// How long it has run, in whole minutes, at least 1.
    pub mins: i64,
}

/// The kinds that have a chip, a list and a button on the left radial.
pub const LISTED: [SideKind; 1] = [SideKind::Agents];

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
            dash: "Minimise this shell",
            close: "Close all shells in this window, they keep running",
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
    let w = words(kind);
    let text = match of.len() {
        0 => return None,
        _ if asks == 1 => "1 needs permission".into(),
        _ if asks > 1 => format!("{asks} need permission"),
        _ if stuck > 0 => format!("{stuck} stuck"),
        1 if n(&unfinished) > 0 => format!("1 {}", w.one),
        all if n(&unfinished) > 0 => format!("{all} {}", w.many),
        all => format!("{all} done"),
    };
    Some(Chip {
        kind,
        text,
        hot: asks + stuck > 0,
        running: n(&|m| m == SideMark::Running) > 0,
        open,
    })
}

/// The line over the list: "2 running \u{b7} 12m", the minutes of the longest.
pub fn note(of: &[Entry]) -> String {
    let going = of.iter().filter(|e| unfinished(e.mark)).count();
    let longest = |f: &dyn Fn(&Entry) -> bool| {
        (of.iter().filter(|e| f(e)))
            .map(|e| e.mins)
            .max()
            .unwrap_or(1)
    };
    match going {
        0 => format!("All finished \u{b7} {}m", longest(&|_| true)),
        n => format!("{n} running \u{b7} {}m", longest(&|e| unfinished(e.mark))),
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

    fn entry(id: SideId, mark: SideMark, mins: i64) -> Entry {
        Entry {
            id,
            depth: 0,
            name: format!("a{id}"),
            mark,
            whose: None,
            now: String::new(),
            nums: String::new(),
            mins,
        }
    }

    fn of(marks: &[SideMark]) -> Vec<Entry> {
        (marks.iter().enumerate())
            .map(|(i, m)| entry(i as SideId, *m, 1 + i as i64))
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
        assert_eq!(says(&[Done, Failed]), is("2 done", false, false));
    }

    #[test]
    fn the_note_counts_the_ones_that_go_on_and_names_the_longest() {
        use SideMark::*;
        assert_eq!(note(&of(&[Running, Stuck, Done])), "2 running \u{b7} 2m");
        assert_eq!(note(&of(&[Done, Failed])), "All finished \u{b7} 2m");
    }

    #[test]
    fn open_all_hides_when_all_are_open() {
        let two = of(&[SideMark::Done, SideMark::Running]);
        assert!(can_open_all(&two, |id| id == 0));
        assert!(!can_open_all(&two, |_| true));
        assert!(!can_open_all(&two[..1], |_| false), "a single row opens it");
    }
}
