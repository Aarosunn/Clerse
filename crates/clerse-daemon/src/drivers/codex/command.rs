use crate::drivers::claude;
use crate::drivers::rpc::command::{EnvRules, Numbers, agent, serve, version_in};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

pub use crate::drivers::rpc::command::Tested;

/// Codex must use the login of its own config folder. `OPENAI_*` also holds a base URL or
/// organisation that would send the user's turns elsewhere; `CODEX_*` is also what a Codex that
/// started this daemon left behind.
const ENV: EnvRules = EnvRules {
    prefixes: &["OPENAI_", "CODEX_"],
    keep: &["CODEX_SQLITE_HOME", "CODEX_CA_CERTIFICATE"],
};
/// Codex's config folder, which is its login. Set from the account, never inherited.
pub(crate) const HOME_ENV: &str = "CODEX_HOME";

/// Names the Codex of accounts that name none.
const BIN_ENV: &str = "CLERSE_CODEX_BIN";
/// The desktop app's own copy: the last choice.
const DESKTOP_FOLDER: &str = "/usr/lib/chatgpt/resources";

/// Looked up each time, so installing it needs no restart of the daemon.
pub(crate) fn installed() -> PathBuf {
    match std::env::var_os(BIN_ENV) {
        Some(bin) if !bin.is_empty() => bin.into(),
        _ => claude::installed("codex", &[DESKTOP_FOLDER]),
    }
}

pub(crate) fn found() -> Option<PathBuf> {
    Some(installed()).filter(|bin| bin.is_file())
}

#[derive(Debug, Clone)]
pub struct Launch {
    pub bin: PathBuf,
    /// `CODEX_HOME`; `None`: the CLI's default, whatever we inherited. We only pass the path on and
    /// never open the folder.
    pub home: Option<PathBuf>,
    /// Never a project: Codex reads the settings of this folder, and one process serves the chats
    /// of many.
    folder: PathBuf,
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

    pub(super) fn app_server(&self) -> Command {
        let mut cmd = self.command();
        cmd.arg("app-server");
        serve(&mut cmd);
        cmd
    }

    fn command(&self) -> Command {
        let mut cmd = agent(self.bin.as_os_str(), &ENV);
        cmd.current_dir(&self.folder);
        match &self.home {
            Some(home) => cmd.env(HOME_ENV, home),
            None => cmd.env_remove(HOME_ENV),
        };
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd
    }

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

/// `text` keeps what `--version` printed after the numbers (`-alpha.5.1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub numbers: Numbers,
    pub text: String,
}

/// First and last tested `major.minor`.
const TESTED: ((u32, u32), (u32, u32)) = ((0, 179), (0, 179));

impl Version {
    fn parse(text: &str) -> Option<Self> {
        version_in(text).map(|(numbers, text)| Self {
            numbers,
            text: text.to_owned(),
        })
    }

    pub fn tested(&self) -> Tested {
        Tested::within(self.numbers, TESTED)
    }

    /// `0.179.0`, or `0.181.0, not tested with this Clerse`.
    pub fn shown(&self) -> String {
        match self.tested() {
            Tested::Yes => self.text.clone(),
            Tested::Older | Tested::Newer => format!("{}, not tested with this Clerse", self.text),
        }
    }

    /// `None`: this version is tested.
    pub fn doubt(&self) -> Option<String> {
        let ((major, first), (_, last)) = TESTED;
        let mut range = format!("{major}.{first}");
        if last != first {
            range = format!("{range} to {major}.{last}");
        }
        (self.tested() != Tested::Yes).then(|| {
            format!(
                "Codex {} was not tested with this Clerse ({range})",
                self.text
            )
        })
    }
}

/// Codex takes UTF-8 paths only.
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
            "CODEX_HOME",
        ];
        let kept = ["CODEX_SQLITE_HOME", "CODEX_CA_CERTIFICATE", "PATH", "HOME"];
        ENV.apply(&mut cmd, gone.iter().chain(&kept).map(Into::into));
        let removed = removed(&cmd);
        for k in gone.iter().chain(&["ANTHROPIC_API_KEY"]) {
            assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
        }
        for k in kept {
            assert!(!removed.contains(&k.to_string()), "{k} scrubbed");
        }
    }

    #[test]
    fn the_accounts_folder_is_passed_on_and_no_other() {
        let mut launch = Launch::new("codex", "/neutral");
        // Also when the daemon was started from a shell with another one.
        assert!(removed(&launch.app_server()).contains(&HOME_ENV.to_owned()));
        launch.home = Some("/tmp/second-account".into());
        let cmd = launch.app_server();
        let home = (cmd.as_std().get_envs()).find(|(k, _)| *k == HOME_ENV);
        assert_eq!(home.unwrap().1.unwrap(), "/tmp/second-account");
        assert_eq!(cmd.as_std().get_args().collect::<Vec<_>>(), ["app-server"]);
        let folder = cmd.as_std().get_current_dir();
        assert_eq!(folder, Some(Path::new("/neutral")));
    }

    #[test]
    fn versions_are_read_and_compared_with_the_tested_range() {
        let v = Version::parse("codex-cli 0.179.0-alpha.5.1\n").unwrap();
        assert_eq!(v.numbers, (0, 179, 0));
        assert_eq!(v.text, "0.179.0-alpha.5.1");
        assert_eq!(v.tested(), Tested::Yes);
        let tested = |s| Version::parse(s).unwrap().tested();
        assert_eq!(tested("codex 0.178.9"), Tested::Older);
        assert_eq!((v.shown(), v.doubt()), (v.text.clone(), None));
        let newer = Version::parse("codex-cli 0.181.0").unwrap();
        assert_eq!(newer.shown(), "0.181.0, not tested with this Clerse");
        let doubt = "Codex 0.181.0 was not tested with this Clerse (0.179)";
        assert_eq!(newer.doubt().as_deref(), Some(doubt));
        assert_eq!(tested("v1.0.0"), Tested::Newer);
        for none in ["", "codex-cli", "0.179", "a.b.c", "99999999999.1.1"] {
            assert_eq!(Version::parse(none), None, "{none}");
        }
    }
}
