use super::lines::{self, Line};
use super::parser::CliEvent;
use crate::drivers::remote::{Remote, Switch};
use crate::features::describe::shorten;
use clerse_protocol::RemoteControl;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::Instant;

pub(super) const ON_WITHIN: Duration = Duration::from_secs(30);
const MAX_REASON: usize = 300;
const HIDDEN_LINK: &str = "[link]";

enum Way {
    Off,
    Asks {
        id: String,
        by: Instant,
        connected: bool,
    },
    Switches {
        id: String,
        by: Instant,
        connected: bool,
        url: Option<String>,
    },
    Stands {
        url: String,
    },
}

type Off = (String, oneshot::Sender<Result<(), String>>);

pub(super) struct RemoteTalk {
    shown: Remote,
    way: Way,
    offs: Vec<Off>,
    on_after_off: bool,
    requests: u64,
    is_told_off: bool,
    version: Option<String>,
    link: Option<String>,
}

impl RemoteTalk {
    pub(super) fn new(shown: Remote) -> Self {
        Self {
            shown,
            way: Way::Off,
            offs: vec![],
            on_after_off: false,
            requests: 0,
            is_told_off: false,
            version: None,
            link: None,
        }
    }

    pub(super) fn shown(&self) -> &Remote {
        &self.shown
    }

    pub(super) fn takes_messages(&self) -> bool {
        matches!(self.way, Way::Switches { .. } | Way::Stands { .. })
    }

    pub(super) fn switch(&mut self, to: Switch, now: Instant, out: &mut Vec<Line>) {
        self.on_after_off = matches!(to, Switch::On) && !self.offs.is_empty();
        match (to, &self.way) {
            (Switch::On, Way::Off) => {
                let id = self.next_id();
                out.push(lines::models_request_line(&id));
                self.is_told_off = false;
                self.offs.clear();
                self.on_after_off = false;
                self.way = Way::Asks {
                    id,
                    by: now + ON_WITHIN,
                    connected: false,
                };
                self.shown.set(RemoteControl::Connecting);
            }
            (Switch::On, Way::Asks { .. } | Way::Switches { .. } | Way::Stands { .. }) => {}
            (Switch::Off(done), Way::Off | Way::Asks { .. }) => {
                self.is_off();
                tell(done, Ok(()));
            }
            (Switch::Off(done), Way::Switches { .. } | Way::Stands { .. }) => {
                let id = self.next_id();
                out.push(lines::remote_control_line(&id, false));
                self.offs.push((id, done));
            }
        }
    }

    pub(super) fn read(&mut self, event: &CliEvent, now: Instant, out: &mut Vec<Line>) {
        match event {
            CliEvent::Init {
                version: Some(version),
                ..
            } => self.version = Some(version.clone()),
            CliEvent::ControlResponse {
                request_id,
                response,
            } => self.answered(request_id, response, now, out),
            CliEvent::BridgeState { state, detail } => self.bridge(state, detail.as_deref(), out),
            _ => {}
        }
    }

    fn answered(
        &mut self,
        to: &str,
        answer: &Result<serde_json::Value, String>,
        now: Instant,
        out: &mut Vec<Line>,
    ) {
        if let Some(at) = self.offs.iter().position(|(id, _)| id == to) {
            let (_, done) = self.offs.remove(at);
            let answer = answer.as_ref().map(drop);
            tell(done, answer.map_err(|why| self.said(why)));
            if answer.is_ok() {
                self.is_off();
                if self.on_after_off {
                    self.switch(Switch::On, now, out);
                }
            }
            return;
        }
        match &mut self.way {
            Way::Asks { id, by, connected } if id == to => {
                let (by, connected) = (*by, *connected);
                if let Ok(says) = answer {
                    if let Some(version) = says["claude_code_version"].as_str() {
                        self.version = Some(version.to_owned());
                    }
                    if says["remote_control_available"] == false {
                        return self.fail("it is not available for this login", out);
                    }
                }
                let id = self.next_id();
                out.push(lines::remote_control_line(&id, true));
                self.way = Way::Switches {
                    id,
                    by,
                    connected,
                    url: None,
                };
            }
            Way::Switches {
                id, url, connected, ..
            } if id == to => {
                let link = match answer {
                    Err(why) => return self.fail(&self.said(why), out),
                    Ok(says) => says["session_url"].as_str(),
                };
                let Some(link) = link.filter(|link| link.starts_with("https://")) else {
                    return self.fail("it gave no link", out);
                };
                let connected = *connected;
                *url = Some(link.to_owned());
                self.link = Some(link.to_owned());
                if connected {
                    self.stands(link.to_owned());
                }
            }
            _ => {}
        }
    }

    fn bridge(&mut self, state: &str, detail: Option<&str>, out: &mut Vec<Line>) {
        let said = match detail.filter(|detail| !detail.trim().is_empty()) {
            Some(detail) => self.said(detail),
            None => format!("Claude Code says \u{201c}{}\u{201d}", self.said(state)),
        };
        match (state, &mut self.way) {
            ("ready", _) => {}
            ("connected", Way::Off) => self.tell_off(out),
            ("connected", Way::Asks { connected, .. }) => *connected = true,
            ("connected", Way::Switches { connected, url, .. }) => {
                *connected = true;
                if let Some(url) = url.take() {
                    self.stands(url);
                }
            }
            ("connected", Way::Stands { url }) => {
                let url = url.clone();
                self.stands(url);
            }
            ("failed", Way::Asks { .. } | Way::Switches { .. }) => self.fail(&said, out),
            ("failed", Way::Stands { .. }) => {
                self.way = Way::Off;
                self.lost(said, true);
            }
            (_, Way::Stands { .. }) => self.lost(said, false),
            (_, Way::Off | Way::Asks { .. } | Way::Switches { .. }) => {}
        }
    }

    pub(super) fn wake_at(&self) -> Option<Instant> {
        match self.way {
            Way::Asks { by, .. } | Way::Switches { by, .. } => Some(by),
            Way::Off | Way::Stands { .. } => None,
        }
    }

    pub(super) fn wake(&mut self, now: Instant, out: &mut Vec<Line>) {
        if self.wake_at().is_some_and(|by| by <= now) {
            let secs = ON_WITHIN.as_secs();
            self.fail(&format!("no answer within {secs} seconds"), out);
        }
    }

    fn next_id(&mut self) -> String {
        self.requests += 1;
        format!("clerse-remote-{}", self.requests)
    }

    fn is_off(&mut self) {
        self.way = Way::Off;
        self.shown.set(RemoteControl::Off);
    }

    fn stands(&mut self, url: String) {
        self.way = Way::Stands { url: url.clone() };
        self.shown.set(RemoteControl::Connected { url });
    }

    fn lost(&self, reason: String, for_good: bool) {
        self.shown.set(RemoteControl::Lost { reason, for_good });
    }

    fn fail(&mut self, why: &str, out: &mut Vec<Line>) {
        if matches!(self.way, Way::Switches { .. }) {
            self.tell_off(out);
        }
        self.way = Way::Off;
        let who = match &self.version {
            Some(version) => format!("Claude Code {}", self.said(version)),
            None => "Claude Code (its version is not known)".into(),
        };
        let reason = format!("{who} could not switch remote control on: {why}");
        self.shown.set(RemoteControl::Failed { reason });
    }

    fn tell_off(&mut self, out: &mut Vec<Line>) {
        if !std::mem::replace(&mut self.is_told_off, true) {
            let id = self.next_id();
            out.push(lines::remote_control_line(&id, false));
        }
    }

    fn said(&self, words: &str) -> String {
        shorten(&self.without_link(words), MAX_REASON)
    }

    pub(super) fn without_link(&self, text: &str) -> String {
        if self.requests == 0 {
            return text.to_owned();
        }
        let link = self.link.as_deref().unwrap_or_default();
        let id = link.trim_end_matches('/').rsplit('/').next();
        let id = id.filter(|id| !id.is_empty());
        let is_link = |word: &str| word.contains("://") || id.is_some_and(|id| word.contains(id));
        let words = text.split_inclusive(char::is_whitespace);
        let shown = words.map(|word| match is_link(word) {
            true => format!("{HIDDEN_LINK}{}", &word[word.trim_end().len()..]),
            false => word.to_owned(),
        });
        shown.collect()
    }
}

fn tell(done: oneshot::Sender<Result<(), String>>, answer: Result<(), String>) {
    let _ = done.send(answer);
}

#[cfg(test)]
mod tests;
