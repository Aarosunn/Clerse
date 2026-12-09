//! Building the `claude -p` command: argv, the `--tools` allowlist, env scrubbing, process-group kill.

use clerse_protocol::{Effort, PermissionMode};
use std::path::Path;
use std::process::Stdio;
use tokio::process::Command;

/// Credentials `claude` must find on its own (keychain / its config), never inherited from us.
const SCRUBBED_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
];
/// Also dropped by prefix. `CLERSE_*` keeps the agent (and its Bash) from finding our socket.
const SCRUBBED_ENV_PREFIXES: &[&str] = &["CLAUDE_CODE_USE_", "CLERSE_"];

/// `--tools` allowlist for every chat AND btw process (ADR 0010; recorded `plan_tasks.ndjson`):
/// any built-in tool not named here does not exist for Claude. The btw passes the same list so
/// its prompt prefix (and cache) matches the chat's. `ToolSearch` must stay: the Task tools are
/// deferred and loaded through it. `WebFetch` is kept although 2.1.333 does not expose it (harmless).
/// `AskUserQuestion` / `ExitPlanMode` reach the user through the permission bridge (`ask.ndjson`,
/// `control/permissions.rs` `is_interactive`); in a btw (`--permission-prompts none`) they are refused.
const TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,\
ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion,ExitPlanMode";

/// Tools in a `system:init` that are not in [`TOOLS`] (user MCP tools, tools a newer CLI adds).
pub(crate) fn unlisted_tools(init: &[String]) -> Vec<&str> {
    let listed: Vec<&str> = TOOLS.split(',').collect();
    init.iter()
        .map(String::as_str)
        .filter(|t| !listed.contains(t))
        .collect()
}

/// Logged once per process (from its `system:init`); never fatal, nothing is removed.
pub(crate) fn warn_unlisted(init: &[String], who: &str) {
    let extra = unlisted_tools(init);
    if !extra.is_empty() {
        eprintln!(
            "clerse-daemon: warn: {who}: tools not in the allowlist: {}",
            extra.join(", ")
        );
    }
}

pub fn command(
    bin: &Path,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<Effort>,
    mode: PermissionMode,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    let mut cmd = Command::new(bin);
    cmd.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
        "--tools",
        TOOLS,
    ]);
    // The user's own settings may set a default mode that approves tools without asking
    // (`auto`, `acceptEdits`, `bypassPermissions`); then the request never reaches our bridge.
    // `manual` makes claude ask for every tool its allow rules do not cover. `plan` runs no
    // project tools, but (recorded, `plan.ndjson`) the CLI writes its own plan file under
    // `~/.claude/plans/` with no permission request: that write never reaches the bridge. `PermissionMode` has no other value, so nothing here can skip the bridge.
    cmd.args(["--permission-mode", mode.cli_flag()]);
    if let Some(m) = model {
        cmd.args(["--model", m]);
    }
    if let Some(e) = effort {
        cmd.args(["--effort", e.as_str()]);
    }
    resume_args(&mut cmd, resume, resume_at);
    finish_command(cmd, cwd)
}

/// A spawned process always forks: two branches resuming one session would share a transcript
/// (ADR 0001 #2, still true for spawns; ADR 0009). `resume_at` cuts the history at the node's last
/// assistant message: a session continued by a live process holds later turns too (recorded:
/// `fork_at.ndjson`).
fn resume_args(cmd: &mut Command, resume: Option<&str>, resume_at: Option<&str>) {
    if let Some(sid) = resume {
        cmd.args(["--resume", sid]);
        if let Some(uuid) = resume_at {
            cmd.args(["--resume-session-at", uuid]);
        }
        cmd.arg("--fork-session");
    }
}

/// A side question's process (ADR 0007). No permission bridge by design: the CLI denies anything
/// that would prompt (`--permission-prompts none`) and the daemon denies any control request it
/// still gets, so a btw is never given an approval (tools that need none still run; ADR 0007). Its
/// transcript is kept (ADR 0007 amendment) so `aside.branch` can resume it. The tool list is
/// deliberately the chat's own: the same `--tools` (ADR 0010); any other tool flag changes the
/// prompt prefix and loses the cache (recorded: cache_read 25k -> 0).
pub(crate) fn aside_command(
    bin: &Path,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<Effort>,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    build_aside_command(bin, cwd, TOOLS, true, model, effort, resume, resume_at)
}

/// One-shot description aside process (`chat.describe`, ADR 0014): shares the aside command path
/// (`--permission-mode manual --permission-prompts none`, no permission bridge), passes NO tools
/// (`--tools ""`), does not persist a throwaway transcript (`--no-session-persistence`), and uses
/// the chat's model over a forked resume of its session.
pub(crate) fn describe_command(
    bin: &Path,
    cwd: &Path,
    model: Option<&str>,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    build_aside_command(bin, cwd, "", false, model, None, resume, resume_at)
}

#[allow(clippy::too_many_arguments)]
fn build_aside_command(
    bin: &Path,
    cwd: &Path,
    tools: &str,
    persist_session: bool,
    model: Option<&str>,
    effort: Option<Effort>,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    let mut cmd = Command::new(bin);
    cmd.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--tools",
        tools,
        "--permission-mode",
        "manual",
        "--permission-prompts",
        "none",
    ]);
    if !persist_session {
        cmd.arg("--no-session-persistence");
    }
    if let Some(m) = model {
        cmd.args(["--model", m]);
    }
    if let Some(e) = effort {
        cmd.args(["--effort", e.as_str()]);
    }
    resume_args(&mut cmd, resume, resume_at);
    finish_command(cmd, cwd)
}

fn finish_command(mut cmd: Command, cwd: &Path) -> Command {
    scrub_inherited_env(&mut cmd);
    // Own process group, so a turn's whole process tree can be killed at once (`KillGroup`).
    #[cfg(unix)]
    cmd.process_group(0);
    cmd.current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // If the turn task is dropped (daemon shutdown), the child must not outlive it.
        .kill_on_drop(true);
    cmd
}

/// Removes from `cmd` what `claude` must never inherit from this process: [`SCRUBBED_ENV`] and
/// every variable starting with one of [`SCRUBBED_ENV_PREFIXES`].
pub(crate) fn scrub_inherited_env(cmd: &mut Command) {
    scrub_env(cmd, std::env::vars_os().map(|(k, _)| k));
}

fn scrub_env(cmd: &mut Command, inherited: impl Iterator<Item = std::ffi::OsString>) {
    for k in SCRUBBED_ENV {
        cmd.env_remove(k);
    }
    for k in inherited {
        let name = k.to_string_lossy();
        if SCRUBBED_ENV_PREFIXES.iter().any(|p| name.starts_with(p)) {
            cmd.env_remove(&k);
        }
    }
}

/// SIGKILLs the child's whole process group when dropped (turn end, cancel, panic, shutdown), so
/// grandchildren (tool subprocesses) never outlive their turn. The child is its own group leader
/// (`process_group(0)`), so pgid == pid.
// ponytail: after the child is reaped its pid could in theory be reused by an unrelated group
// before this drop; the window is microseconds. Upgrade path: pidfd, or kill before reaping.
pub(crate) struct KillGroup(pub(crate) Option<u32>);
impl KillGroup {
    pub(crate) fn kill(&self) {
        #[cfg(unix)]
        if let Some(pid) = self.0 {
            // SAFETY: plain syscall; a stale/missing group just returns ESRCH.
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    }
}
impl Drop for KillGroup {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_keeps_the_tools_the_permission_bridge_answers() {
        // ask.ndjson: Claude asks the user through `AskUserQuestion`; a plan-mode turn ends with
        // an `ExitPlanMode` approval (control/permissions.rs `is_interactive`). Unlisted = gone.
        let listed: Vec<&str> = TOOLS.split(',').collect();
        for t in ["AskUserQuestion", "ExitPlanMode"] {
            assert!(listed.contains(&t), "{t} missing from TOOLS");
        }
    }

    #[test]
    fn command_scrubs_credentials_and_forks_on_resume() {
        let cmd = command(
            Path::new("claude"),
            Path::new("/"),
            Some("haiku"),
            None,
            PermissionMode::Ask,
            Some("S"),
            Some("U"),
        );
        let cmd = cmd.as_std();
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.windows(5).any(|w| w
            == [
                "--resume",
                "S",
                "--resume-session-at",
                "U",
                "--fork-session"
            ]));
        assert!(
            args.windows(2)
                .any(|w| w == ["--permission-prompt-tool", "stdio"])
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["--permission-mode", "manual"]),
            "the user's default permission mode must not bypass the bridge"
        );
        assert_modes_never_skip_the_bridge();
        assert!(args.windows(2).any(|w| w == ["--model", "haiku"]));
        assert!(
            !args.iter().any(|a| a == "--effort"),
            "no effort unless asked"
        );
        let removed: Vec<_> = cmd
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for k in SCRUBBED_ENV {
            assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
        }

        // Prefix rules, checked on synthetic names (mutating our own env would race other tests).
        let mut cmd = Command::new("claude");
        let names = [
            "CLAUDE_CODE_USE_BEDROCK",
            "CLERSE_SOCKET",
            "CLERSE_DATA_DIR",
            "PATH",
        ];
        scrub_env(&mut cmd, names.iter().map(Into::into));
        let removed: Vec<_> = cmd
            .as_std()
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for k in &names[..3] {
            assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
        }
        assert!(!removed.contains(&"PATH".to_string()));
    }

    #[test]
    fn effort_and_model_are_separate_argv_elements() {
        let args = |model: Option<&str>, effort| -> Vec<String> {
            command(
                Path::new("claude"),
                Path::new("/"),
                model,
                effort,
                PermissionMode::Ask,
                None,
                None,
            )
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
        };
        let a = args(Some("opus"), Some(Effort::Xhigh));
        assert!(a.windows(2).any(|w| w == ["--model", "opus"]));
        assert!(a.windows(2).any(|w| w == ["--effort", "xhigh"]));
        let a = args(None, None);
        assert!(!a.iter().any(|x| x == "--model" || x == "--effort"));
    }

    /// An allow-list, not a deny-list: for every mode the flag value is `manual` or `plan`, and
    /// the argv holds none of the flags or modes that would skip the permission bridge.
    fn assert_modes_never_skip_the_bridge() {
        for mode in [PermissionMode::Ask, PermissionMode::Plan] {
            let cmd = command(
                Path::new("claude"),
                Path::new("/"),
                None,
                None,
                mode,
                Some("S"),
                None,
            );
            let args: Vec<String> = cmd
                .as_std()
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let i = args.iter().position(|a| a == "--permission-mode").unwrap();
            assert!(
                ["manual", "plan"].contains(&args[i + 1].as_str()),
                "{args:?}"
            );
            for banned in [
                "--dangerously-skip-permissions",
                "--allow-dangerously-skip-permissions",
                "bypassPermissions",
                "auto",
                "acceptEdits",
                "dontAsk",
            ] {
                assert!(!args.iter().any(|a| a == banned), "{banned} in {args:?}");
            }
        }
    }

    #[test]
    fn plan_mode_is_the_only_other_flag_value() {
        let flag = |m| {
            command(
                Path::new("claude"),
                Path::new("/"),
                None,
                None,
                m,
                None,
                None,
            )
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
        };
        assert!(
            flag(PermissionMode::Plan)
                .windows(2)
                .any(|w| w == ["--permission-mode", "plan"])
        );
        assert!(
            flag(PermissionMode::Ask)
                .windows(2)
                .any(|w| w == ["--permission-mode", "manual"])
        );
    }

    #[test]
    fn chat_command_tools_allowlist_stays_unchanged() {
        // ADR 0010 & ADR 0014: no describe tool is added to the chat or btw `--tools` allowlist,
        // keeping the prompt-cache prefix byte-for-byte unchanged.
        const EXPECTED_TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,\
WebFetch,Skill,ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion,\
ExitPlanMode";
        for cmd in [
            command(
                Path::new("claude"),
                Path::new("/"),
                None,
                None,
                PermissionMode::Ask,
                None,
                None,
            ),
            aside_command(Path::new("claude"), Path::new("/"), None, None, None, None),
        ] {
            let args: Vec<String> = cmd
                .as_std()
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let i = args.iter().position(|a| a == "--tools").expect("--tools");
            assert_eq!(args[i + 1], EXPECTED_TOOLS);
        }
    }

    #[test]
    fn describe_command_has_no_tools_uses_chat_model_and_never_prompts() {
        let cmd = describe_command(
            Path::new("claude"),
            Path::new("/"),
            Some("sonnet"),
            Some("S"),
            Some("U"),
        );
        let std = cmd.as_std();
        let args: Vec<String> = std
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.windows(2).any(|w| w == ["--tools", ""]), "{args:?}");
        assert!(
            args.windows(2).any(|w| w == ["--model", "sonnet"]),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["--permission-mode", "manual"]),
            "{args:?}"
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["--permission-prompts", "none"]),
            "{args:?}"
        );
        assert!(
            args.iter().any(|a| a == "--no-session-persistence"),
            "{args:?}"
        );
        assert!(
            args.windows(5).any(|w| w
                == [
                    "--resume",
                    "S",
                    "--resume-session-at",
                    "U",
                    "--fork-session"
                ]),
            "{args:?}"
        );
        assert!(!args.iter().any(|a| a == "--permission-prompt-tool"));
        assert!(!args.iter().any(|a| a == "--effort"));
        for banned in [
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "bypassPermissions",
            "auto",
            "acceptEdits",
            "dontAsk",
        ] {
            assert!(!args.iter().any(|a| a == banned), "{banned} in {args:?}");
        }
        let removed: Vec<_> = std
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for k in SCRUBBED_ENV {
            assert!(removed.contains(&k.to_string()), "{k} not scrubbed");
        }

        let no_model: Vec<String> =
            describe_command(Path::new("claude"), Path::new("/"), None, None, None)
                .as_std()
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
        assert!(!no_model.iter().any(|a| a == "--model"));
    }
}
