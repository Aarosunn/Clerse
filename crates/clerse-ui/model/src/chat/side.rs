use clerse_theme::components::{AgentLook, SideMark};

use crate::canvas::scene::{PlanStep, WinId};
use crate::state::side_windows::{SideId, SideKey, SideKind};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Side {
    pub chips: Vec<Chip>,
    pub helpers: usize,
    pub head: Option<Box<Head>>,
}

impl Side {
    pub fn key(&self) -> Option<SideKey> {
        self.head.as_ref().map(|h| h.key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub kind: SideKind,
    pub text: String,
    pub hot: bool,
    pub running: bool,
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub key: SideKey,
    pub lit: bool,
    pub tabs: Vec<Tab>,
    pub shown: SideId,
    pub facts: Facts,
    pub agent: Option<AgentLook>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub id: SideId,
    pub name: String,
    pub tip: String,
    pub mark: SideMark,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Facts {
    Agent(AgentFacts),
    Shell(ShellFacts),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShellFacts {
    pub command: String,
    pub mark: SideMark,
    pub state: String,
    pub time: ShellTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellTime {
    Since(i64),
    Ran(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentFacts {
    pub task: String,
    pub mark: SideMark,
    pub stops: bool,
    pub steps: Vec<PlanStep>,
    pub nums: String,
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: SideId,
    pub depth: usize,
    pub name: String,
    pub mark: SideMark,
    pub whose: Option<(AgentLook, String)>,
    pub now: String,
    pub nums: String,
    pub secs: i64,
    pub since: Option<i64>,
    pub unseen: bool,
    pub helper: bool,
    pub silent: bool,
}

pub const CHIPS: [SideKind; 1] = [SideKind::Agents];
pub const FAN: [SideKind; 2] = [SideKind::Agents, SideKind::Shells];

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

pub fn unfinished(mark: SideMark) -> bool {
    matches!(mark, SideMark::Running | SideMark::Asks | SideMark::Stuck)
}

pub fn working(of: &[Entry]) -> usize {
    let works = |e: &&Entry| e.helper && unfinished(e.mark);
    of.iter().filter(works).count()
}

pub fn works(helpers: usize) -> String {
    match helpers {
        1 => "1 helper works".into(),
        n => format!("{n} helpers work"),
    }
}

pub struct Words {
    pub title: &'static str,
    pub one: &'static str,
    pub many: &'static str,
    pub dash: &'static str,
    pub close: &'static str,
    pub owner: &'static str,
    pub all: &'static str,
    pub none: [&'static str; 2],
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

pub fn chip(kind: SideKind, of: &[Entry], open: bool, replies: bool) -> Option<Chip> {
    let n = |f: &dyn Fn(SideMark) -> bool| of.iter().filter(|e| f(e.mark)).count();
    let asks = n(&|m| m == SideMark::Asks);
    let stuck = n(&|m| m == SideMark::Stuck);
    let going = n(&unfinished);
    let failed = n(&|m| m == SideMark::Failed);
    let stopped = n(&|m| m == SideMark::Stopped);
    let w = words(kind);
    let helpers = working(of);
    let only_helpers = (of.iter().filter(|e| e.depth == 0 && unfinished(e.mark))).all(|e| e.helper);
    let text = match of.len() {
        0 => return None,
        _ if asks == 1 => "1 needs permission".into(),
        _ if asks > 1 => format!("{asks} need permission"),
        _ if stuck > 0 => format!("{stuck} stuck"),
        _ if helpers > 0 && only_helpers && !replies => works(helpers),
        1 if going > 0 => format!("1 {}", w.one),
        all if going > 0 => format!("{all} {}", w.many),
        _ if failed > 0 => format!("{failed} failed"),
        all if stopped == all => format!("{all} stopped"),
        all => format!("{all} done"),
    };
    Some(Chip {
        kind,
        text,
        hot: asks + stuck > 0 || (going == 0 && failed > 0),
        running: (of.iter()).any(|e| e.mark == SideMark::Running && !e.silent),
        open,
    })
}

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

pub fn ran_for(secs: i64, going: bool) -> String {
    match secs.max(0) {
        0..60 if going => "<1m".into(),
        secs @ 0..60 => format!("{secs}s"),
        secs => format!("{}m", secs / 60),
    }
}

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

pub fn can_open_all(of: &[Entry], has_tab: impl Fn(SideId) -> bool) -> bool {
    of.len() > 1 && of.iter().any(|e| !has_tab(e.id))
}

const AGENT_TAG: u64 = 1 << 57;
const SHELL_TAG: u64 = 1 << 58;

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
            helper: false,
            silent: false,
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
            chip(SideKind::Agents, &of(marks), false, false).map(|c| (c.text, c.hot, c.running))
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
        assert_eq!(says(&[Stopped, Failed]), is("1 failed", true, false));
        assert_eq!(says(&[Done, Stopped]), is("2 done", false, false));
        assert_eq!(says(&[Stopped]), is("1 stopped", false, false));
        assert_eq!(says(&[Stopped, Stopped]), is("2 stopped", false, false));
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
    fn a_running_agent_shows_only_completed_minutes() {
        for (secs, expected) in [
            (0, "<1m"),
            (25, "<1m"),
            (59, "<1m"),
            (60, "1m"),
            (119, "1m"),
        ] {
            assert_eq!(ran_for(secs, true), expected, "{secs}s elapsed");
        }
    }

    #[test]
    fn an_agent_that_ended_within_a_minute_says_its_seconds() {
        for (secs, going, says) in [
            (3, false, "3s"),
            (59, false, "59s"),
            (60, false, "1m"),
            (754, false, "12m"),
            (-5, false, "0s"),
            (3, true, "<1m"),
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
