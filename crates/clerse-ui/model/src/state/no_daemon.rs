use clerse_protocol::{DaemonVersion, ErrorCode, PROTOCOL, RpcError, Work, release};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    TryAgain,
    RestartNow,
    GoOn,
    Install,
}

impl Press {
    pub fn label(self) -> &'static str {
        match self {
            Press::TryAgain => "Try again",
            Press::RestartNow => "Restart now",
            Press::GoOn => "Go on",
            Press::Install => "Install",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoDaemon {
    Down(String),
    Locked(String),
    Starting(Option<String>),
    Old { work: Work, restarting: bool },
    BeforeVersions,
    Newer { replaced: bool },
    PutAside(String),
    Far { is: FarState, why: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FarState {
    Opening,
    NeedsYou,
    Offline,
    NoClerse,
    MayInstall,
}

impl NoDaemon {
    pub fn title(&self) -> &'static str {
        match self {
            NoDaemon::Starting(_)
            | NoDaemon::Far {
                is: FarState::Opening,
                ..
            } => "Opening your canvases",
            NoDaemon::Far {
                is: FarState::MayInstall,
                ..
            } => "Install Clerse there?",
            NoDaemon::Down(_) | NoDaemon::Locked(_) | NoDaemon::Far { .. } => {
                "Your canvases can't be opened"
            }
            NoDaemon::Newer { replaced: false } => "A newer Clerse still runs",
            NoDaemon::PutAside(_) => "Clerse starts empty",
            _ => "Clerse was updated",
        }
    }

    pub fn why(&self) -> String {
        match self {
            NoDaemon::Down(why) | NoDaemon::Locked(why) | NoDaemon::Far { why, .. } => why.clone(),
            NoDaemon::Starting(None) => {
                "This takes longer than usual. They show as soon as they are ready.".into()
            }
            NoDaemon::Starting(Some(doing)) => format!("{doing}. This can take a while."),
            NoDaemon::Old {
                restarting: true, ..
            } => "Restarting…".into(),
            NoDaemon::Old { work, .. } => still_runs(work),
            NoDaemon::BeforeVersions => "The old version still runs in the background. Close its \
                windows and run `pkill -x clerse-daemon` (it saves and exits); this window then \
                goes on."
                .into(),
            NoDaemon::Newer { replaced: true } => {
                "A newer version is running. Close this window and start Clerse again.".into()
            }
            NoDaemon::Newer { replaced: false } => "This is an older version. Install the newer \
                one again, or close its windows and run `pkill -x clerse-daemon` (it saves and \
                exits); this window then goes on."
                .into(),
            NoDaemon::PutAside(kept) => format!(
                "The canvases here were made by a development version of Clerse 0.2.0, which this \
                 one can't read. Nothing was deleted: they are in {kept}."
            ),
        }
    }

    pub fn offers(&self) -> Option<Press> {
        match self {
            NoDaemon::Far {
                is: FarState::Opening,
                ..
            } => None,
            NoDaemon::Far {
                is: FarState::MayInstall,
                ..
            } => Some(Press::Install),
            NoDaemon::Down(_) | NoDaemon::Locked(_) | NoDaemon::Far { .. } => Some(Press::TryAgain),
            NoDaemon::Old {
                restarting: false, ..
            } => Some(Press::RestartNow),
            NoDaemon::PutAside(_) => Some(Press::GoOn),
            _ => None,
        }
    }

    pub fn pressed(&mut self, press: Press) {
        match (&mut *self, press) {
            (NoDaemon::Down(_) | NoDaemon::Locked(_) | NoDaemon::Far { .. }, _)
            | (NoDaemon::PutAside(_), Press::GoOn) => {
                *self = NoDaemon::Starting(None);
            }
            (NoDaemon::Old { restarting, .. }, Press::RestartNow) => *restarting = true,
            _ => {}
        }
    }
}

pub fn update_waits(r: &Work) -> String {
    let (what, is_one) = counted(r);
    let run = if is_one { "runs" } else { "run" };
    format!("An update waits: {what} {run}.")
}

fn counted(r: &Work) -> (String, bool) {
    let counts = [
        (r.turns, "reply", "replies"),
        (r.asides, "side question", "side questions"),
        (r.descriptions, "chat description", "chat descriptions"),
        (r.shells, "background command", "background commands"),
        (r.agents, "agent", "agents"),
    ];
    let mut what: Vec<String> = (counts.iter())
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, more)| format!("{n} {}", if *n == 1 { one } else { more }))
        .collect();
    let one = counts.iter().map(|(n, ..)| n).sum::<u32>() <= 1;
    let last = what.pop().unwrap_or_else(|| "Something".into());
    let what = if what.is_empty() {
        last
    } else {
        format!("{} and {last}", what.join(", "))
    };
    (what, one)
}

fn still_runs(r: &Work) -> String {
    let (what, one) = counted(r);
    let background = r.agents > 0 && Work { agents: 0, ..*r } == Work::default();
    format!(
        "{what} still {} the old version. The new one starts when {} done; restarting now ends {}.",
        match (background, one) {
            (true, true) => "works in the background of",
            (true, false) => "work in the background of",
            (false, true) => "runs in",
            (false, false) => "run in",
        },
        if one { "it is" } else { "they are" },
        if one { "it" } else { "them" },
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Age {
    Same,
    Replaced { work: Work },
    Older { work: Work },
    BeforeVersions,
    Newer,
}

pub fn age_of(answer: Result<DaemonVersion, RpcError>) -> Result<Age, String> {
    use std::cmp::Ordering::*;
    match answer {
        Ok(v) => {
            let ours = (PROTOCOL, release(env!("CARGO_PKG_VERSION")));
            Ok(match (v.protocol, release(&v.version)).cmp(&ours) {
                Less => Age::Older { work: v.work },
                Equal if v.replaced => Age::Replaced { work: v.work },
                Equal => Age::Same,
                Greater => Age::Newer,
            })
        }
        Err(e) if e.code == ErrorCode::BadRequest => Ok(Age::BeforeVersions),
        Err(e) => Err(format!("clerse-daemon: {}", e.message)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_daemon_is_older_or_newer_by_protocol_then_release() {
        let ours = env!("CARGO_PKG_VERSION");
        let work = Work {
            turns: 3,
            ..Default::default()
        };
        let age = |version: &str, protocol| {
            age_of(Ok(DaemonVersion {
                version: version.into(),
                protocol,
                started_at: 1,
                work,
                put_aside: None,
                replaced: false,
                locked: false,
                pid: 0,
                can: vec![],
                machine: None,
                at: None,
                now: None,
                lean: false,
            }))
            .unwrap()
        };
        let older = Age::Older { work };
        assert_eq!(age(ours, PROTOCOL), Age::Same);
        assert_eq!(age("0.0.9", PROTOCOL), older);
        assert_eq!(age("99.0.0", PROTOCOL), Age::Newer);
        assert_eq!(age("99.0.0", PROTOCOL - 1), older);
        assert_eq!(age("0.0.9", PROTOCOL + 1), Age::Newer);
        assert!(release("0.10.0") > release("0.9.9"));
        let refused = |code| age_of(Err(RpcError::new(code, "no")));
        assert_eq!(refused(ErrorCode::BadRequest), Ok(Age::BeforeVersions));
        assert!(refused(ErrorCode::Internal).is_err());
    }

    #[test]
    fn what_still_runs_is_counted() {
        let says = |turns, asides, descriptions, shells, agents| {
            let work = Work {
                turns,
                asides,
                descriptions,
                shells,
                agents,
            };
            NoDaemon::Old {
                work,
                restarting: false,
            }
            .why()
        };
        assert_eq!(
            says(1, 0, 0, 0, 0),
            "1 reply still runs in the old version. The new one starts when it is done; restarting \
             now ends it."
        );
        assert_eq!(
            says(0, 0, 0, 0, 2),
            "2 agents still work in the background of the old version. The new one starts when \
             they are done; restarting now ends them."
        );
        assert!(says(0, 0, 0, 0, 1).starts_with("1 agent still works in the background of"));
        assert!(
            says(2, 1, 0, 0, 1).starts_with("2 replies, 1 side question and 1 agent still run in")
        );
        assert!(says(0, 0, 1, 0, 0).starts_with("1 chat description still runs in"));
        assert!(says(0, 0, 0, 1, 0).starts_with("1 background command still runs in"));
        assert!(says(0, 0, 0, 2, 1).starts_with("2 background commands and 1 agent still run in"));
        assert!(says(0, 0, 0, 0, 0).starts_with("Something still runs in"));
    }
}
