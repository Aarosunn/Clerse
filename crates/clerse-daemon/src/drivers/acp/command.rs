//! Building the `agy acp` process, and which versions we have tested.

use crate::drivers::claude;
use crate::drivers::rpc::command::{EnvRules, Tested, agent, serve, version_in};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::process::Command;

/// agy must use the login of its own config folder. `GEMINI_*` and `GOOGLE_*` are keys, projects
/// and addresses that would send the user's turns elsewhere; `ANTIGRAVITY_*` and `AGY_*` also what
/// an agy that started this daemon left behind (session tokens, the conversation's id). The rest
/// picks a Google Cloud login or project, by the names Google's own libraries read.
const ENV: EnvRules = EnvRules {
    prefixes: &[
        "GEMINI_",
        "GOOGLE_",
        "ANTIGRAVITY_",
        "AGY_",
        "CLOUDSDK_",
        "GCLOUD_",
        "GCE_",
        "VERTEX",
        "CODE_ASSIST_",
    ],
    keep: &[
        "AGY_CLI_DISABLE_AUTO_UPDATE",
        "AGY_CLI_AUTO_COMPACT_OVERRIDE",
    ],
};

/// Names the agy of accounts that name none; a path without a file means none.
const BIN_ENV: &str = "CLERSE_AGY_BIN";

/// The agy on this computer, if there is one. It is not started for that.
///
/// A debug daemon with a socket or a data folder of its own is one of a test or a script: it has to
/// name its agy, or a script that forgot to would spend the user's quota.
pub(crate) fn found() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let apart = set("CLERSE_SOCKET").is_some() || set("CLERSE_DATA_DIR").is_some();
    let bin = match place(set(BIN_ENV), cfg!(debug_assertions) && apart) {
        Place::Named(bin) => bin,
        Place::Installed => claude::installed("agy", &[]),
        Place::NotLookedFor => {
            eprintln!("clerse-daemon: agy is not looked for: {BIN_ENV} is not set");
            return None;
        }
    };
    Some(bin).filter(|bin| bin.is_file())
}

#[derive(Debug, PartialEq)]
enum Place {
    Named(PathBuf),
    Installed,
    NotLookedFor,
}

fn place(named: Option<OsString>, of_a_test: bool) -> Place {
    match named {
        Some(bin) => Place::Named(bin.into()),
        None if of_a_test => Place::NotLookedFor,
        None => Place::Installed,
    }
}

/// How to start the agy of one account.
#[derive(Debug, Clone)]
pub struct Launch {
    pub bin: PathBuf,
    /// The account's config folder (`--gemini-dir`); `None`: the CLI's default. We only pass the
    /// path on and never open the folder.
    pub home: Option<PathBuf>,
    /// Where it runs: a neutral folder, or it could read the settings of a project there.
    pub folder: PathBuf,
    /// Set after the scrub (the fake CLI's settings, in tests and dev).
    pub env: Vec<(OsString, OsString)>,
}

impl Launch {
    pub fn new(bin: impl Into<PathBuf>, folder: impl Into<PathBuf>) -> Self {
        Self {
            bin: bin.into(),
            home: None,
            folder: folder.into(),
            env: Vec::new(),
        }
    }

    pub(super) fn server(&self) -> Command {
        let mut cmd = self.command(&["acp"]);
        serve(&mut cmd);
        cmd
    }

    /// Says the limits of the login, and ends.
    pub(super) fn usage(&self) -> Command {
        let mut cmd = self.command(&["usage", "--json"]);
        cmd.stderr(Stdio::null());
        #[cfg(unix)]
        cmd.process_group(0); // for `KillTree`
        cmd
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = agent(self.bin.as_os_str(), &ENV);
        cmd.current_dir(&self.folder).args(args);
        if let Some(home) = &self.home {
            cmd.arg("--gemini-dir").arg(home);
        }
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd
    }
}

/// First and last tested `major.minor`.
const TESTED: ((u32, u32), (u32, u32)) = ((1, 6), (1, 6));

/// `None`: `version` (what the agent says at the start) has no numbers.
pub fn tested(version: &str) -> Option<Tested> {
    version_in(version).map(|(numbers, _)| Tested::within(numbers, TESTED))
}

/// What an account shows: `1.6.0`, or `1.7.0, not tested with this Clerse`.
pub(super) fn shown_version(version: &str) -> String {
    match tested(version) {
        Some(Tested::Yes) => version.to_owned(),
        _ => format!("{version}, not tested with this Clerse"),
    }
}

/// The sentence that goes behind an error; `None`: this version is tested.
pub(super) fn version_doubt(version: &str) -> Option<String> {
    let ((major, minor), _) = TESTED;
    (tested(version) != Some(Tested::Yes))
        .then(|| format!("Antigravity {version} was not tested with this Clerse ({major}.{minor})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_that_names_no_agy_gets_none() {
        assert_eq!(place(None, true), Place::NotLookedFor);
        assert_eq!(place(None, false), Place::Installed);
        for of_a_test in [true, false] {
            let none = place(Some("none".into()), of_a_test);
            assert_eq!(none, Place::Named("none".into()));
        }
    }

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
            "CLOUDSDK_AUTH_ACCESS_TOKEN",
            "GCLOUD_PROJECT",
            "GCE_METADATA_HOST",
            "CODE_ASSIST_ENDPOINT",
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
        let mut launch = Launch::new("agy", "/tmp");
        let args = |cmd: Command| {
            let args = cmd.as_std().get_args();
            args.map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(args(launch.server()), ["acp"]);
        assert_eq!(args(launch.usage()), ["usage", "--json"]);
        launch.home = Some("/tmp/second".into());
        let second = ["--gemini-dir", "/tmp/second"];
        assert_eq!(args(launch.server()), [&["acp"], &second[..]].concat());
        assert_eq!(
            args(launch.usage()),
            [&["usage", "--json"], &second[..]].concat()
        );
    }

    #[test]
    fn the_tested_versions() {
        assert_eq!(tested("1.6.0"), Some(Tested::Yes));
        assert_eq!(tested("1.5.28"), Some(Tested::Older));
        assert_eq!(tested("2.0.0"), Some(Tested::Newer));
        assert_eq!(tested("soon"), None);
        assert_eq!(shown_version("1.6.2"), "1.6.2");
        assert_eq!(shown_version("2.0.0"), "2.0.0, not tested with this Clerse");
        assert_eq!(version_doubt("1.6.0"), None);
    }
}
