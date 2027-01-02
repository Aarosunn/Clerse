use crate::app::machines::Machine;
use crate::state::no_daemon::{FarState, NoDaemon};

const MAX_LETTERS: usize = 300;
const MAX_LETTERS_OF_OURS: usize = 1000;
const OF_SSH: i32 = 255;
const NOT_A_PROGRAM: [i32; 2] = [126, 127];

pub(in crate::app::client) fn shown(text: &str) -> String {
    plain(text, MAX_LETTERS)
}

pub(in crate::app::client) fn shown_at_length(text: &str) -> String {
    plain(text, MAX_LETTERS_OF_OURS)
}

fn plain(text: &str, most: usize) -> String {
    let plain = text.chars().filter(|c| !c.is_control());
    plain.take(most).collect::<String>().trim().into()
}

pub(in crate::app::client) fn last_line(said: &str) -> String {
    let mut lines = said.lines().rev().map(shown);
    lines.find(|line| !line.is_empty()).unwrap_or_default()
}

pub(in crate::app::client) fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

pub(in crate::app::client) fn may_install(name: &str, programs: &str, bytes: u64) -> NoDaemon {
    let size = megabytes(bytes);
    let why = format!(
        "Clerse is not on {name} yet. This copies {programs} ({size}) into ~/.local/lib/clerse in \
         your home there, without root. clerse-daemon then runs there in the background, also while \
         this laptop is away. To remove it, end clerse-daemon there and delete that folder."
    );
    far(FarState::MayInstall, why)
}

pub(in crate::app::client) fn nothing_to_copy(name: &str, why: &str) -> NoDaemon {
    needs_you(format!(
        "Clerse is not on {name} yet, and this laptop can't put it there: {why}"
    ))
}

pub(in crate::app::client) fn wrong_system(name: &str, there: &str) -> NoDaemon {
    let there = shown(there);
    needs_you(format!(
        "Clerse needs Linux x86_64, {name} has {there}. Nothing was copied."
    ))
}

pub(in crate::app::client) fn old_glibc(
    name: &str,
    needs: (u32, u32),
    there: Option<(u32, u32)>,
) -> NoDaemon {
    let there = there.map_or("none".into(), |(major, minor)| format!("{major}.{minor}"));
    needs_you(format!(
        "Clerse needs glibc {}.{}, {name} has {there}.",
        needs.0, needs.1
    ))
}

pub(in crate::app::client) fn no_sums(name: &str) -> NoDaemon {
    needs_you(format!(
        "Clerse needs the program sha256sum, {name} has none. Nothing was copied."
    ))
}

pub(in crate::app::client) fn no_room(name: &str, needs: u64, free: u64) -> NoDaemon {
    needs_you(format!(
        "Clerse needs {} in your home on {name}, {} are free. Nothing was copied.",
        megabytes(needs),
        megabytes(free)
    ))
}

pub(in crate::app::client) fn not_copied(name: &str, why: &dyn std::fmt::Display) -> NoDaemon {
    let why = shown(&why.to_string());
    let why = if why.is_empty() {
        "what arrived there is not what was sent".into()
    } else {
        why
    };
    needs_you(format!("Clerse could not be copied to {name}: {why}"))
}

pub(in crate::app::client) fn far(is: FarState, why: String) -> NoDaemon {
    NoDaemon::Far { is, why }
}

pub(in crate::app::client) fn needs_you(why: String) -> NoDaemon {
    far(FarState::NeedsYou, why)
}

pub(in crate::app::client) fn waits(is: FarState) -> NoDaemon {
    let why = "ssh waits for something, maybe a touch of your security key.";
    far(is, why.into())
}

pub(in crate::app::client) fn no_clerse_answered(name: &str) -> NoDaemon {
    needs_you(format!("No Clerse answered on {name}."))
}

pub(in crate::app::client) fn no_daemon(name: &str) -> NoDaemon {
    needs_you(format!("Clerse does not run on {name}."))
}

pub(in crate::app::client) fn is_newer(name: &str) -> NoDaemon {
    needs_you(format!(
        "Clerse on {name} is newer. Update Clerse on this laptop."
    ))
}

pub(in crate::app::client) fn is_older(name: &str) -> NoDaemon {
    needs_you(format!("Clerse on {name} is older. Update it there."))
}

pub(in crate::app::client) fn is_another() -> NoDaemon {
    let why = "This is another Clerse than before. Close this window and start Clerse again.";
    needs_you(why.into())
}

pub(in crate::app::client) fn cannot_start(e: &std::io::Error) -> NoDaemon {
    needs_you(match e.kind() {
        std::io::ErrorKind::NotFound => "ssh is missing on this laptop: install OpenSSH.".into(),
        _ => format!("ssh can't be started: {e}"),
    })
}

pub(in crate::app::client) fn out_of_reach(name: &str, own: Option<String>) -> NoDaemon {
    let why = match own {
        Some(own) => format!("Can't reach {name}: {own}"),
        None => format!("Can't reach {name}."),
    };
    far(FarState::Offline, why)
}

pub(in crate::app::client) fn of_ssh(machine: &Machine, code: Option<i32>, said: &str) -> NoDaemon {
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
