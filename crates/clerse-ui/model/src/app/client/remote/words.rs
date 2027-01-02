use crate::app::machines::Machine;
use crate::state::no_daemon::{FarState, NoDaemon};

const MAX_LETTERS: usize = 300;
const OF_SSH: i32 = 255;
const NOT_A_PROGRAM: [i32; 2] = [126, 127];

pub(super) fn shown(text: &str) -> String {
    let plain = text.chars().filter(|c| !c.is_control());
    plain.take(MAX_LETTERS).collect::<String>().trim().into()
}

pub(super) fn far(is: FarState, why: String) -> NoDaemon {
    NoDaemon::Far { is, why }
}

pub(super) fn needs_you(why: String) -> NoDaemon {
    far(FarState::NeedsYou, why)
}

pub(super) fn waits(is: FarState) -> NoDaemon {
    let why = "ssh waits for something, maybe a touch of your security key.";
    far(is, why.into())
}

pub(super) fn no_clerse_answered(name: &str) -> NoDaemon {
    needs_you(format!("No Clerse answered on {name}."))
}

pub(super) fn no_daemon(name: &str) -> NoDaemon {
    needs_you(format!("Clerse does not run on {name}."))
}

pub(super) fn is_newer(name: &str) -> NoDaemon {
    needs_you(format!(
        "Clerse on {name} is newer. Update Clerse on this laptop."
    ))
}

pub(super) fn is_older(name: &str) -> NoDaemon {
    needs_you(format!("Clerse on {name} is older. Update it there."))
}

pub(super) fn is_another() -> NoDaemon {
    let why = "This is another Clerse than before. Close this window and start Clerse again.";
    needs_you(why.into())
}

pub(super) fn cannot_start(e: &std::io::Error) -> NoDaemon {
    needs_you(match e.kind() {
        std::io::ErrorKind::NotFound => "ssh is missing on this laptop: install OpenSSH.".into(),
        _ => format!("ssh can't be started: {e}"),
    })
}

pub(super) fn out_of_reach(name: &str, own: Option<String>) -> NoDaemon {
    let why = match own {
        Some(own) => format!("Can't reach {name}: {own}"),
        None => format!("Can't reach {name}."),
    };
    far(FarState::Offline, why)
}

pub(super) fn of_ssh(machine: &Machine, code: Option<i32>, said: &str) -> NoDaemon {
    let Machine { name, ssh, .. } = machine;
    let has = |any: &[&str]| any.iter().any(|words| said.contains(words));
    let own = (said.lines().rev().map(shown)).find(|line| !line.is_empty());
    if code.is_some_and(|code| NOT_A_PROGRAM.contains(&code)) {
        let why = format!("Clerse is not on {name} yet.");
        return far(FarState::NoClerse, why);
    }
    let offline = |own| out_of_reach(name, own);
    if code != Some(OF_SSH) {
        return offline(own);
    }
    if has(&["REMOTE HOST IDENTIFICATION HAS CHANGED"]) {
        needs_you(format!(
            "{name} shows another host key than before. That can be a new system, or somebody in \
             between. Clerse does not connect."
        ))
    } else if has(&["Host key verification failed"]) {
        needs_you(format!(
            "This laptop does not know {name} yet. Run `ssh {ssh}` once in a terminal and compare \
             the key."
        ))
    } else if has(&["Permission denied", "Too many authentication failures"]) {
        needs_you(format!(
            "ssh could not log in to {name}. Run `ssh {ssh}` in a terminal to see why: a locked \
             key must be unlocked first."
        ))
    } else if has(&[
        "Could not resolve",
        "timed out",
        "No route",
        "refused",
        "not responding",
    ]) {
        offline(None)
    } else if has(&["Bad configuration option", "Bad owner or permissions"]) {
        let own = own.unwrap_or_default();
        needs_you(format!("ssh does not take its settings: {own}"))
    } else {
        offline(own)
    }
}
