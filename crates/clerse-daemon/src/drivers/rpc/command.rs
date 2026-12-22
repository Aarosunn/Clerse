//! Building an agent's process: its environment, its pipes, and which versions we have tested.

use std::ffi::{OsStr, OsString};
use std::process::Stdio;
use tokio::process::Command;

/// Which inherited variables an agent must not see, beside those no child may see
/// (`scrub_inherited_env`): it must use the login of its own config folder, never a key of ours.
pub struct EnvRules {
    pub prefixes: &'static [&'static str],
    /// Names under a prefix that say where things are or how to work, not who the user is.
    pub keep: &'static [&'static str],
}

impl EnvRules {
    pub fn apply(&self, cmd: &mut Command, inherited: impl Iterator<Item = OsString>) {
        crate::drivers::process::scrub_inherited_env(cmd);
        for key in inherited {
            let name = key.to_string_lossy();
            if self.prefixes.iter().any(|p| name.starts_with(p))
                && !self.keep.contains(&name.as_ref())
            {
                cmd.env_remove(&key);
            }
        }
    }
}

/// `bin` with a clean environment and its output piped.
pub fn agent(bin: &OsStr, rules: &EnvRules) -> Command {
    let mut cmd = Command::new(bin);
    rules.apply(&mut cmd, std::env::vars_os().map(|(k, _)| k));
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd
}

/// Makes `cmd` one for `link::start`.
pub fn serve(cmd: &mut Command) {
    cmd.stdin(Stdio::piped());
    // Own process group, so its helpers can be killed with it (`KillTree`).
    #[cfg(unix)]
    crate::drivers::process::own_group(cmd);
}

pub type Numbers = (u32, u32, u32);

/// The first word of `text` that starts with `a.b.c`, and those numbers.
pub fn version_in(text: &str) -> Option<(Numbers, &str)> {
    text.split_whitespace().find_map(|word| {
        let word = word.trim_start_matches('v');
        let numbers = word.split(['-', '+']).next()?;
        let mut parts = numbers.split('.').map(|p| p.parse().ok());
        Some(((parts.next()??, parts.next()??, parts.next()??), word))
    })
}

/// Is a version inside the range our recordings cover? Never a reason to refuse: messages we do
/// not know are ignored. It is what to tell the user when something looks wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tested {
    Yes,
    Older,
    Newer,
}

impl Tested {
    /// `range`: first and last tested `major.minor`; any patch and pre-release of them counts.
    pub fn within((major, minor, _): Numbers, range: ((u32, u32), (u32, u32))) -> Self {
        if (major, minor) < range.0 {
            Self::Older
        } else if (major, minor) > range.1 {
            Self::Newer
        } else {
            Self::Yes
        }
    }
}
