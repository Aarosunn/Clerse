//! Building the `codex` process: its environment, and which versions we have tested.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// Codex must use the login of its own config folder, never a key inherited from us. The whole
/// `OPENAI_*` family goes (keys, but also a base URL or organisation that would send the user's
/// turns elsewhere), and `CODEX_*` (`CODEX_ACCESS_TOKEN`, and what a Codex that started this
/// daemon left behind). `CLERSE_*` and Claude's keys go too, see `scrub_inherited_env`.
const SCRUBBED_ENV_PREFIXES: &[&str] = &["OPENAI_", "CODEX_"];
/// `CODEX_*` names that say where things are, not who the user is.
const KEPT_ENV: &[&str] = &[HOME_ENV, "CODEX_SQLITE_HOME", "CODEX_CA_CERTIFICATE"];
const HOME_ENV: &str = "CODEX_HOME";

/// How to start the Codex of one account.
#[derive(Debug, Clone)]
pub struct Launch {
    pub bin: PathBuf,
    /// The account's config folder (`CODEX_HOME`); `None`: the CLI's default. We only pass the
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

    pub(super) fn app_server(&self) -> Command {
        let mut cmd = self.command();
        cmd.arg("app-server").stdin(Stdio::piped());
        // Own process group, so its helpers can be killed with it (`KillGroup`).
        #[cfg(unix)]
        cmd.process_group(0);
        cmd
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.bin);
        scrub(&mut cmd, std::env::vars_os().map(|(k, _)| k));
        if let Some(home) = &self.home {
            cmd.env(HOME_ENV, home);
        }
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        cmd
    }

    /// Runs `codex --version`.
    pub async fn version(&self, limit: Duration) -> Result<Version, String> {
        let output = tokio::time::timeout(limit, self.command().arg("--version").output())
            .await
            .map_err(|_| format!("{} --version did not answer", self.bin.display()))?
            .map_err(|e| format!("cannot run {}: {e}", self.bin.display()))?;
        let text = String::from_utf8_lossy(&output.stdout);
        Version::parse(&text)
            .ok_or_else(|| format!("{} --version gave no version", self.bin.display()))
    }
}

fn scrub(cmd: &mut Command, inherited: impl Iterator<Item = OsString>) {
    crate::drivers::claude::scrub_inherited_env(cmd);
    for key in inherited {
        let name = key.to_string_lossy();
        if SCRUBBED_ENV_PREFIXES.iter().any(|p| name.starts_with(p))
            && !KEPT_ENV.contains(&name.as_ref())
        {
            cmd.env_remove(&key);
        }
    }
}

/// A Codex version, with what `--version` printed after the numbers (`-alpha.5.1`) kept in `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub numbers: (u32, u32, u32),
    pub text: String,
}

/// Is a version inside the range our recordings cover? Never a reason to refuse: messages we do
/// not know are ignored. It is what to tell the user when something looks wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tested {
    Yes,
    Older,
    Newer,
}

/// First and last tested `major.minor`; any patch and pre-release of them counts.
const TESTED: ((u32, u32), (u32, u32)) = ((0, 179), (0, 179));

impl Version {
    /// The first word of `text` that starts with `a.b.c`.
    fn parse(text: &str) -> Option<Self> {
        text.split_whitespace().find_map(|word| {
            let word = word.trim_start_matches('v');
            let numbers = word.split(['-', '+']).next()?;
            let mut parts = numbers.split('.').map(|p| p.parse().ok());
            let numbers = (parts.next()??, parts.next()??, parts.next()??);
            Some(Self {
                numbers,
                text: word.to_owned(),
            })
        })
    }

    pub fn tested(&self) -> Tested {
        let (major, minor, _) = self.numbers;
        if (major, minor) < TESTED.0 {
            Tested::Older
        } else if (major, minor) > TESTED.1 {
            Tested::Newer
        } else {
            Tested::Yes
        }
    }
}

/// `path` as text for a JSON message; Codex takes UTF-8 paths only.
pub(super) fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn removed(cmd: &Command) -> Vec<String> {
        (cmd.as_std().get_envs())
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn keys_are_scrubbed_and_places_are_kept() {
        let mut cmd = Command::new("codex");
        let gone = [
            "OPENAI_API_KEY",
            "OPENAI_BASE_URL",
            "CODEX_ACCESS_TOKEN",
            "CODEX_API_KEY",
            "CODEX_THREAD_ID",
        ];
        let kept = ["CODEX_HOME", "CODEX_CA_CERTIFICATE", "PATH", "HOME"];
        scrub(&mut cmd, gone.iter().chain(&kept).map(Into::into));
        let removed = removed(&cmd);
        for k in gone.iter().chain(&["ANTHROPIC_API_KEY"]) {
            assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
        }
        for k in kept {
            assert!(!removed.contains(&k.to_string()), "{k} scrubbed");
        }
    }

    #[test]
    fn the_accounts_folder_is_passed_on() {
        let mut launch = Launch::new("codex");
        launch.home = Some("/tmp/second-account".into());
        let cmd = launch.app_server();
        let home = (cmd.as_std().get_envs()).find(|(k, _)| *k == HOME_ENV);
        assert_eq!(home.unwrap().1.unwrap(), "/tmp/second-account");
        assert_eq!(cmd.as_std().get_args().collect::<Vec<_>>(), ["app-server"]);
    }

    #[test]
    fn versions_are_read_and_compared_with_the_tested_range() {
        let v = Version::parse("codex-cli 0.179.0-alpha.5.1\n").unwrap();
        assert_eq!(v.numbers, (0, 179, 0));
        assert_eq!(v.text, "0.179.0-alpha.5.1");
        assert_eq!(v.tested(), Tested::Yes);
        let tested = |s| Version::parse(s).unwrap().tested();
        assert_eq!(tested("codex 0.178.9"), Tested::Older);
        assert_eq!(tested("v1.0.0"), Tested::Newer);
        for none in ["", "codex-cli", "0.179", "a.b.c", "99999999999.1.1"] {
            assert_eq!(Version::parse(none), None, "{none}");
        }
    }
}
