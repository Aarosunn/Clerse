//! Building the `agy acp` process, and which versions we have tested.

use crate::drivers::rpc::command::{EnvRules, Tested, agent, serve, version_in};
use std::ffi::OsString;
use std::path::PathBuf;
use tokio::process::Command;

/// agy must use the login of its own config folder. `GEMINI_*` and `GOOGLE_*` are keys, projects
/// and addresses that would send the user's turns elsewhere; `ANTIGRAVITY_*` and `AGY_*` also what
/// an agy that started this daemon left behind (session tokens, the conversation's id).
const ENV: EnvRules = EnvRules {
    prefixes: &["GEMINI_", "GOOGLE_", "ANTIGRAVITY_", "AGY_"],
    keep: &[
        "AGY_CLI_DISABLE_AUTO_UPDATE",
        "AGY_CLI_AUTO_COMPACT_OVERRIDE",
    ],
};

/// How to start the agy of one account.
#[derive(Debug, Clone)]
pub struct Launch {
    pub bin: PathBuf,
    /// The account's config folder (`--gemini-dir`); `None`: the CLI's default. We only pass the
    /// path on and never open the folder.
    pub home: Option<PathBuf>,
    /// Set after the scrub (the fake CLI's settings, in tests and dev).
    pub env: Vec<(OsString, OsString)>,
}

impl Launch {
    pub fn new(bin: impl Into<PathBuf>) -> Self {
        Self {
            bin: bin.into(),
            home: None,
            env: Vec::new(),
        }
    }

    pub(super) fn server(&self) -> Command {
        let mut cmd = agent(self.bin.as_os_str(), &ENV);
        cmd.arg("acp");
        if let Some(home) = &self.home {
            cmd.arg("--gemini-dir").arg(home);
        }
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        serve(&mut cmd);
        cmd
    }
}

/// First and last tested `major.minor`.
const TESTED: ((u32, u32), (u32, u32)) = ((1, 6), (1, 6));

/// `None`: `version` (what the agent says at the start) has no numbers.
pub fn tested(version: &str) -> Option<Tested> {
    version_in(version).map(|(numbers, _)| Tested::within(numbers, TESTED))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_scrubbed() {
        let mut cmd = Command::new("agy");
        let gone = [
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "GOOGLE_GEMINI_BASE_URL",
            "ANTIGRAVITY_CSRF_TOKEN",
            "ANTIGRAVITY_CONVERSATION_ID",
        ];
        let kept = ["AGY_CLI_DISABLE_AUTO_UPDATE", "PATH", "HOME"];
        ENV.apply(&mut cmd, gone.iter().chain(&kept).map(Into::into));
        let removed: Vec<_> = (cmd.as_std().get_envs())
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for k in gone.iter().chain(&["ANTHROPIC_API_KEY"]) {
            assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
        }
        for k in kept {
            assert!(!removed.contains(&k.to_string()), "{k} scrubbed");
        }
    }

    /// Nothing that skips permissions, ever.
    #[test]
    fn the_arguments_are_these_and_no_others() {
        let mut launch = Launch::new("agy");
        let args = |launch: &Launch| {
            let cmd = launch.server();
            let args = cmd.as_std().get_args();
            args.map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(args(&launch), ["acp"]);
        launch.home = Some("/tmp/second".into());
        assert_eq!(args(&launch), ["acp", "--gemini-dir", "/tmp/second"]);
    }

    #[test]
    fn the_tested_versions() {
        assert_eq!(tested("1.6.0"), Some(Tested::Yes));
        assert_eq!(tested("1.5.28"), Some(Tested::Older));
        assert_eq!(tested("2.0.0"), Some(Tested::Newer));
        assert_eq!(tested("soon"), None);
    }
}
