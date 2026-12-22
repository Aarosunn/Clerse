//! Why the app has no daemon to work with: none answers, or the one that does is of another
//! version of Clerse. The daemon outlives the app, so after an update the app may find the old one,
//! and a window left open may find the new one.

use clerse_protocol::{DaemonVersion, ErrorCode, PROTOCOL, RpcError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoDaemon {
    /// None answers, or it did not start: the reason.
    Down(String),
    /// An older one still works on `turns` replies and runs `shells` commands in the background
    /// (0 and 0: a side question or a description). `restarting`: the user asked not to wait.
    Old {
        turns: u32,
        shells: u32,
        restarting: bool,
    },
    /// v0.1.0's, which a client can't stop.
    BeforeVersions,
    /// A newer one: this window is the old part.
    Newer,
}

impl NoDaemon {
    pub fn title(&self) -> &'static str {
        match self {
            NoDaemon::Down(_) => "Your canvases can't be opened",
            _ => "Clerse was updated",
        }
    }

    pub fn why(&self) -> String {
        match self {
            NoDaemon::Down(why) => why.clone(),
            NoDaemon::Old {
                restarting: true, ..
            } => "Restarting…".into(),
            NoDaemon::Old { turns, shells, .. } => {
                let some = |n: u32, one: &str, more: &str| match n {
                    0 => None,
                    1 => Some(format!("1 {one}")),
                    n => Some(format!("{n} {more}")),
                };
                let running = [
                    some(*turns, "reply", "replies"),
                    some(*shells, "background command", "background commands"),
                ];
                let running = running.into_iter().flatten().collect::<Vec<_>>();
                let (what, one) = if running.is_empty() {
                    ("An answer is still being written".to_owned(), true)
                } else {
                    let one = turns + shells == 1;
                    let is = if one { "is" } else { "are" };
                    (format!("{} {is} still running", running.join(" and ")), one)
                };
                let (they, them) = if one {
                    ("it is", "it")
                } else {
                    ("they are", "them")
                };
                format!(
                    "{what} in the old version. The new one starts when {they} done; restarting \
                     now ends {them}."
                )
            }
            NoDaemon::BeforeVersions => "The old version still runs in the background. Close its \
                windows and run `pkill -x clerse-daemon` (it saves and exits); this window then \
                goes on."
                .into(),
            NoDaemon::Newer => {
                "A newer version is running. Close this window and start Clerse again.".into()
            }
        }
    }

    /// "Restart now" is offered.
    pub fn can_restart(&self) -> bool {
        matches!(
            self,
            NoDaemon::Old {
                restarting: false,
                ..
            }
        )
    }
}

/// How a daemon's version compares with this app's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Age {
    Same,
    Older { turns: u32, shells: u32 },
    BeforeVersions,
    Newer,
}

/// Judge the answer to `daemon.version`; `Err` is a refusal that says nothing about the version.
/// The protocol decides, then the release.
pub fn age_of(answer: Result<DaemonVersion, RpcError>) -> Result<Age, String> {
    use std::cmp::Ordering::*;
    match answer {
        Ok(v) => {
            let ours = (PROTOCOL, release(env!("CARGO_PKG_VERSION")));
            Ok(match (v.protocol, release(&v.version)).cmp(&ours) {
                Less => Age::Older {
                    turns: v.turns,
                    shells: v.shells,
                },
                Equal => Age::Same,
                Greater => Age::Newer,
            })
        }
        Err(e) if e.code == ErrorCode::BadRequest => Ok(Age::BeforeVersions),
        Err(e) => Err(format!("clerse-daemon: {}", e.message)),
    }
}

/// "0.10.2" as numbers, so it is newer than "0.9.0". A suffix ("-rc1") does not count.
fn release(version: &str) -> Vec<u32> {
    version
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|n| n.parse().unwrap_or(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_daemon_is_older_or_newer_by_protocol_then_release() {
        let ours = env!("CARGO_PKG_VERSION");
        let age = |version: &str, protocol| {
            age_of(Ok(DaemonVersion {
                version: version.into(),
                protocol,
                turns: 3,
                shells: 1,
            }))
            .unwrap()
        };
        let older = Age::Older {
            turns: 3,
            shells: 1,
        };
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
        let says = |turns, shells| {
            NoDaemon::Old {
                turns,
                shells,
                restarting: false,
            }
            .why()
        };
        assert!(says(0, 0).starts_with("An answer is still being written in"));
        assert!(says(1, 0).starts_with("1 reply is still running in"));
        assert!(says(2, 0).starts_with("2 replies are still running in"));
        assert!(says(0, 1).starts_with("1 background command is still running in"));
        assert!(says(1, 2).starts_with("1 reply and 2 background commands are still running in"));
        assert!(says(0, 2).ends_with("when they are done; restarting now ends them."));
    }
}
