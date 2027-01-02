use clerse_protocol::{Driver, RemoteControl};
use clerse_theme::components::{RemoteChip, RemoteLook, RemoteSays};

use super::mode::Modes;
use super::slash::SEND_FIRST;
use crate::canvas::scene::Win;
use crate::state::sentence;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Remote {
    pub look: Option<RemoteLook>,
    pub open: bool,
    pub waits: bool,
}

pub fn look(of: &RemoteControl) -> RemoteLook {
    match of {
        RemoteControl::Off => RemoteLook::Off,
        RemoteControl::Connecting => RemoteLook::Connecting,
        RemoteControl::Connected { .. } => RemoteLook::Connected,
        RemoteControl::Lost {
            for_good: false, ..
        } => RemoteLook::Lost,
        RemoteControl::Lost { for_good: true, .. } => RemoteLook::Ended,
        RemoteControl::Failed { .. } => RemoteLook::Failed,
        RemoteControl::Unknown => RemoteLook::Unknown,
    }
}

pub fn turns_on(look: RemoteLook) -> bool {
    match look {
        RemoteLook::Off | RemoteLook::Ended | RemoteLook::Failed => true,
        RemoteLook::Connecting | RemoteLook::Connected | RemoteLook::Lost | RemoteLook::Unknown => {
            false
        }
    }
}

pub fn offered(win: &Win, modes: Option<Modes>) -> Option<Remote> {
    let remote = win.remote?;
    let (_, driver) = win.mode?;
    let kind = win.pane.is_some_and(|kind| kind.look().mode_pill);
    let next = modes.filter(|_| win.unsent).map_or(driver, |m| m.driver);
    let still_on = remote.look.is_some_and(|l| !turns_on(l));
    (kind && (next == Driver::Claude || still_on)).then_some(remote)
}

pub fn chip(win: &Win, modes: Option<Modes>) -> Option<RemoteChip> {
    let Remote { look, open, waits } = offered(win, modes)?;
    let look = look.unwrap_or(RemoteLook::Off);
    let (word, tip) = match look {
        RemoteLook::Off => (None, "Remote control"),
        RemoteLook::Connecting => (Some("connecting"), "Remote control: connecting"),
        RemoteLook::Connected => (
            Some("remote"),
            "Remote control: your phone can read and answer this chat",
        ),
        RemoteLook::Lost | RemoteLook::Ended => {
            (Some("remote lost"), "Remote control: connection lost")
        }
        RemoteLook::Failed => (Some("remote failed"), "Remote control: could not connect"),
        RemoteLook::Unknown => (Some("remote ?"), "Remote control: Clerse cannot tell"),
    };
    Some(RemoteChip {
        id: win.id.to_string().into(),
        look,
        word: word.map(Into::into),
        tip: tip.into(),
        open,
        waits,
    })
}

pub fn says(of: Option<&RemoteControl>, unsent: bool, refused: Option<&str>) -> RemoteSays {
    let (state, text, switch) = match of.map_or(RemoteLook::Unknown, look) {
        RemoteLook::Off => (
            "Off",
            "Lets the Claude app of the same account read and answer this chat, which is stored at \
             Anthropic while it is connected.",
            "Switch on",
        ),
        RemoteLook::Connecting => (
            "Connecting",
            "Claude Code asks Anthropic for a link to this chat. That takes a few seconds, 30 at \
             most.",
            "Cancel",
        ),
        RemoteLook::Connected => (
            "Connected",
            "Scan it with your phone, or open the link there. The chat is stored at Anthropic \
             until you switch this off.",
            "Switch off",
        ),
        RemoteLook::Lost => (
            "Connection lost, trying again",
            "Your phone does not reach this chat right now. Here it goes on as before.",
            "Switch off",
        ),
        RemoteLook::Ended => (
            "Connection ended",
            "Your phone no longer reaches this chat. Here it goes on as before.",
            "Switch on again",
        ),
        RemoteLook::Failed => (
            "Could not connect",
            "This chat is not on your phone. Here it goes on as before.",
            "Try again",
        ),
        RemoteLook::Unknown => (
            "Not known",
            "Clerse cannot tell right now whether your phone reaches this chat.",
            "Switch off",
        ),
    };
    let reason = match of {
        Some(RemoteControl::Lost { reason, .. } | RemoteControl::Failed { reason }) => {
            Some(reason.as_str())
        }
        _ => None,
    };
    let why = match refused.or(reason) {
        Some(why) => Some(with_full_stop(why).into()),
        None if unsent && of == Some(&RemoteControl::Off) => {
            Some(with_full_stop(&sentence(SEND_FIRST)).into())
        }
        None => None,
    };
    RemoteSays {
        state: state.into(),
        text: text.into(),
        why,
        switch: switch.into(),
    }
}

fn with_full_stop(words: &str) -> String {
    let words = words.trim_end();
    match words.ends_with(['.', '!', '?', '\u{2026}']) {
        true => words.into(),
        false => format!("{words}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_ends_with_one_full_stop() {
        let of = ["it said \u{201c}no\u{201d}", "It ended.", "Why?", "a \n"].map(with_full_stop);
        let want = ["it said \u{201c}no\u{201d}.", "It ended.", "Why?", "a."];
        assert_eq!(of, want);
    }

    #[test]
    fn a_state_nobody_knows_is_never_called_off() {
        for of in [None, Some(&RemoteControl::Unknown)] {
            let said = says(of, true, None);
            assert_eq!(said.state, "Not known");
            assert_eq!((said.switch.as_ref(), said.why), ("Switch off", None));
        }
    }
}
