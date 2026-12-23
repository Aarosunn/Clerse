use std::ffi::{OsStr, OsString};
use std::process::Stdio;
use tokio::process::Command;

pub(crate) struct EnvRules {
    pub prefixes: &'static [&'static str],
    pub keep: &'static [&'static str],
}

impl EnvRules {
    pub(crate) fn apply(&self, cmd: &mut Command, inherited: impl Iterator<Item = OsString>) {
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

pub(crate) fn agent(bin: &OsStr, rules: &EnvRules) -> Command {
    let mut cmd = Command::new(bin);
    rules.apply(&mut cmd, std::env::vars_os().map(|(k, _)| k));
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd
}

pub(crate) fn serve(cmd: &mut Command) {
    cmd.stdin(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0);
}

pub(crate) type Numbers = (u32, u32, u32);

pub(crate) fn version_in(text: &str) -> Option<(Numbers, &str)> {
    text.split_whitespace().find_map(|word| {
        let word = word.trim_start_matches('v');
        let numbers = word.split(['-', '+']).next()?;
        let mut parts = numbers.split('.').map(|p| p.parse().ok());
        Some(((parts.next()??, parts.next()??, parts.next()??), word))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tested {
    Yes,
    Older,
    Newer,
}

impl Tested {
    pub(crate) fn within((major, minor, _): Numbers, range: ((u32, u32), (u32, u32))) -> Self {
        if (major, minor) < range.0 {
            Self::Older
        } else if (major, minor) > range.1 {
            Self::Newer
        } else {
            Self::Yes
        }
    }
}
