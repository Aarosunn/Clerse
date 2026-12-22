//! Building the `claude -p` command: argv, the `--tools` allowlist, env scrubbing, process-group kill.

use super::turn::setting_str;
use crate::App;
use clerse_protocol::{Effort, PermissionMode};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

/// The CLI's bare name: what `Config::claude_bin` holds when nothing names a path.
const CLAUDE: &str = "claude";
/// Where the CLI's installers put it, under the home folder and outside it.
const HOME_FOLDERS: [&str; 4] = [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin"];
const SYSTEM_FOLDERS: [&str; 2] = ["/usr/local/bin", "/opt/homebrew/bin"];
const NOT_INSTALLED: &str = "Claude Code was not found on PATH or in the usual folders \
(~/.local/bin, /usr/local/bin). Install it with `curl -fsSL https://claude.ai/install.sh | bash`, \
run `claude` once to log in, then send again.";

/// The `claude` to spawn: the `global/claude_bin` setting, else the daemon's own
/// (`CLERSE_CLAUDE_BIN`), else the installed one. Looked up for each process, so installing it
/// needs no restart of the daemon.
pub(crate) fn claude_bin(app: &App) -> PathBuf {
    if let Some(bin) = setting_str(app, "claude_bin") {
        return bin.into();
    }
    if app.claude_bin != Path::new(CLAUDE) {
        return app.claude_bin.clone();
    }
    let home = directories::BaseDirs::new().map(|d| d.home_dir().to_owned());
    let folders = (home.iter())
        .flat_map(|h| HOME_FOLDERS.map(|f| h.join(f)))
        .chain(SYSTEM_FOLDERS.map(PathBuf::from));
    find_claude(std::env::var_os("PATH").as_deref(), folders)
}

/// The first `claude` file on `path`, else in `folders` (a launch from the app menu often has a
/// `PATH` without `~/.local/bin`). None: the bare name, which [`spawn_error`] explains.
fn find_claude(path: Option<&OsStr>, folders: impl IntoIterator<Item = PathBuf>) -> PathBuf {
    path.into_iter()
        .flat_map(std::env::split_paths)
        // A relative entry would be read against another folder when spawned.
        .filter(|dir| dir.is_absolute())
        .chain(folders)
        .map(|dir| dir.join(CLAUDE))
        .find(|file| file.is_file())
        .unwrap_or_else(|| CLAUDE.into())
}

/// Why `bin` did not start, for the chat.
pub(crate) fn spawn_error(bin: &Path, e: &std::io::Error) -> String {
    if bin == Path::new(CLAUDE) && e.kind() == std::io::ErrorKind::NotFound {
        return NOT_INSTALLED.into();
    }
    format!("failed to start {}: {e}", bin.display())
}

/// Credentials `claude` must find on its own (keychain / its config), never inherited from us.
const SCRUBBED_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
];
/// Also dropped by prefix. `CLERSE_*` keeps the agent (and its Bash) from finding our socket.
const SCRUBBED_ENV_PREFIXES: &[&str] = &["CLAUDE_CODE_USE_", "CLERSE_"];

/// The label `claude` reports to Anthropic as its entrypoint. Without it
/// `claude -p` says `sdk-cli`, which the probe of 2026-12-11 measured using the 5-hour limit about
/// 2.5x faster than the interactive CLI for the same work. Our own honest name: never `cli`.
const ENTRYPOINT_ENV: &str = "CLAUDE_CODE_ENTRYPOINT";
const ENTRYPOINT: &str = "clerse";
/// The owner's override of [`ENTRYPOINT`], read from the daemon's environment. An inherited
/// `CLAUDE_CODE_ENTRYPOINT` is replaced on purpose: a daemon started from a terminal inside
/// Claude Code would otherwise pass on `cli` or `sdk-cli`. (`CLERSE_*` never reaches the child.)
const ENTRYPOINT_OVERRIDE_ENV: &str = "CLERSE_CLAUDE_ENTRYPOINT";

/// The entrypoint label for a child: a non-empty override, else [`ENTRYPOINT`].
fn entrypoint_label(over: Option<std::ffi::OsString>) -> std::ffi::OsString {
    over.filter(|v| !v.is_empty())
        .unwrap_or_else(|| ENTRYPOINT.into())
}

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
    // Always pass `--permission-mode` explicitly so the user's own Claude settings (e.g.
    // `defaultMode: auto` or `acceptEdits`) can never silently override Clerse's window mode.
    // - `Ask` (`manual`): asks through our permission bridge for every tool not covered by the
    //   user's own allow rules. Default for every new chat, branch, fork, retry, edit, and btw-branch.
    // - `Plan` (`plan`): read-only planning; no project tools run, though (recorded, `plan.ndjson`)
    //   the CLI writes its own plan file under `~/.claude/plans/` with no permission request.
    // - `Auto` (`auto`): the CLI's own classifier approves safe actions without hitting the bridge;
    //   unsafe actions still ask through our bridge. Reaches here ONLY from an explicit user pick
    //   for that window (`chat.set_mode`, ADR 0013).
    // - `Bypass` (`bypassPermissions`): the CLI skips permission prompts; any `control_request` it
    //   still sends goes through our bridge normally. Reaches here ONLY from an explicit user pick
    //   for that window (`chat.set_mode`, ADR 0013).
    // Never passed: `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`,
    // `acceptEdits`, or `dontAsk`.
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
    build_aside_command(AsideCommandSpec {
        bin,
        cwd,
        tools: TOOLS,
        persist_session: true,
        model,
        effort,
        resume,
        resume_at,
    })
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
    build_aside_command(AsideCommandSpec {
        bin,
        cwd,
        tools: "",
        persist_session: false,
        model,
        effort: None,
        resume,
        resume_at,
    })
}

struct AsideCommandSpec<'a> {
    bin: &'a Path,
    cwd: &'a Path,
    tools: &'a str,
    persist_session: bool,
    model: Option<&'a str>,
    effort: Option<Effort>,
    resume: Option<&'a str>,
    resume_at: Option<&'a str>,
}

fn build_aside_command(spec: AsideCommandSpec<'_>) -> Command {
    let mut cmd = Command::new(spec.bin);
    cmd.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--tools",
        spec.tools,
        "--permission-mode",
        "manual",
        "--permission-prompts",
        "none",
    ]);
    if !spec.persist_session {
        cmd.arg("--no-session-persistence");
    }
    if let Some(m) = spec.model {
        cmd.args(["--model", m]);
    }
    if let Some(e) = spec.effort {
        cmd.args(["--effort", e.as_str()]);
    }
    resume_args(&mut cmd, spec.resume, spec.resume_at);
    finish_command(cmd, spec.cwd)
}

fn finish_command(mut cmd: Command, cwd: &Path) -> Command {
    scrub_inherited_env(&mut cmd);
    cmd.env(
        ENTRYPOINT_ENV,
        entrypoint_label(std::env::var_os(ENTRYPOINT_OVERRIDE_ENV)),
    );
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

    /// Launched from the app menu, `PATH` may lack the folder `claude` is in.
    #[tokio::test]
    async fn claude_off_path_is_found_in_a_usual_folder_or_the_install_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let (on_path, usual) = (dir.path().join("bin"), dir.path().join(".local/bin"));
        std::fs::create_dir_all(&on_path).unwrap();
        std::fs::create_dir_all(&usual).unwrap();
        let find = || find_claude(Some(on_path.as_os_str()), [usual.clone()]);

        // None anywhere: spawning the bare name fails, and the chat says how to install it.
        let bin = find();
        assert_eq!(bin, Path::new("claude"));
        let e = Command::new(&bin)
            .env("PATH", &on_path)
            .spawn()
            .unwrap_err();
        assert!(spawn_error(&bin, &e).contains("claude.ai/install.sh"));
        // A path the user named is reported as it is.
        assert!(spawn_error(Path::new("/x/claude"), &e).starts_with("failed to start /x/claude"));

        std::fs::write(usual.join("claude"), "").unwrap();
        assert_eq!(find(), usual.join("claude"));
        std::fs::write(on_path.join("claude"), "").unwrap();
        assert_eq!(find(), on_path.join("claude"), "PATH wins");
    }

    /// The value `cmd` sets for `key` (`None`: not set by us, so inherited or absent).
    fn env_of(cmd: &Command, key: &str) -> Option<String> {
        (cmd.as_std().get_envs())
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
    }

    /// Every claude process (turn, btw, describe) is labelled `clerse`.
    #[test]
    fn every_claude_process_is_labelled_clerse() {
        let p = Path::new("/");
        let cmds = [
            command(
                Path::new("claude"),
                p,
                None,
                None,
                PermissionMode::Ask,
                None,
                None,
            ),
            aside_command(Path::new("claude"), p, None, None, None, None),
            describe_command(Path::new("claude"), p, None, None, None),
        ];
        for cmd in &cmds {
            assert_eq!(
                env_of(cmd, "CLAUDE_CODE_ENTRYPOINT").as_deref(),
                Some("clerse")
            );
            for k in SCRUBBED_ENV {
                assert!(
                    cmd.as_std().get_envs().any(|(n, v)| n == *k && v.is_none()),
                    "{k} not scrubbed"
                );
            }
        }
    }

    /// The owner can pick another label with `CLERSE_CLAUDE_ENTRYPOINT`; empty means unset.
    #[test]
    fn the_entrypoint_override_is_honoured() {
        assert_eq!(entrypoint_label(Some("sdk-ts".into())), "sdk-ts");
        assert_eq!(entrypoint_label(Some("".into())), "clerse");
        assert_eq!(entrypoint_label(None), "clerse");
    }

    /// A daemon started from a terminal inside Claude Code inherits `cli` or `sdk-cli`: the child
    /// must still say `clerse` (run for real: `sh` prints what it got).
    #[tokio::test]
    async fn an_inherited_entrypoint_is_replaced() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "printf %s \"$CLAUDE_CODE_ENTRYPOINT\""]);
        // Stands for the daemon's own environment: set before the label, like inheritance.
        cmd.env("CLAUDE_CODE_ENTRYPOINT", "sdk-cli");
        let out = finish_command(cmd, Path::new("/")).output().await.unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "clerse");
    }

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
            "CLERSE_TRANSCRIPTS_DIR",
            "PATH",
        ];
        scrub_env(&mut cmd, names.iter().map(Into::into));
        let removed: Vec<_> = cmd
            .as_std()
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for k in &names[..4] {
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

    /// C23d Invariant 1: `aside_command` (btw) and `describe_command` keep their exact fixed
    /// permission flags (`--permission-mode manual --permission-prompts none`, never a bridge tool
    /// flag, never auto/plan/bypass).
    #[test]
    fn aside_and_describe_commands_pin_fixed_manual_no_prompt_flags() {
        let argv = |cmd: Command| -> Vec<String> {
            cmd.as_std()
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let aside = argv(aside_command(
            Path::new("claude"),
            Path::new("/"),
            Some("haiku"),
            Some(Effort::Low),
            Some("S"),
            Some("U"),
        ));
        let describe = argv(describe_command(
            Path::new("claude"),
            Path::new("/"),
            Some("haiku"),
            Some("S"),
            Some("U"),
        ));
        for (label, args) in [("aside", &aside), ("describe", &describe)] {
            assert!(
                args.windows(2)
                    .any(|w| w == ["--permission-mode", "manual"]),
                "{label}: {args:?}"
            );
            assert!(
                args.windows(2)
                    .any(|w| w == ["--permission-prompts", "none"]),
                "{label}: {args:?}"
            );
            assert!(
                !args.iter().any(|a| a == "--permission-prompt-tool"),
                "{label} must never attach the permission bridge: {args:?}"
            );
            for forbidden in [
                "--dangerously-skip-permissions",
                "--allow-dangerously-skip-permissions",
                "bypassPermissions",
                "auto",
                "plan",
                "acceptEdits",
                "dontAsk",
            ] {
                assert!(
                    !args.iter().any(|a| a == forbidden),
                    "{label}: {forbidden} in {args:?}"
                );
            }
        }
        assert!(
            !aside.iter().any(|a| a == "--no-session-persistence"),
            "aside keeps its transcript for aside.branch: {aside:?}"
        );
        assert!(
            describe.iter().any(|a| a == "--no-session-persistence"),
            "describe never leaves a throwaway transcript: {describe:?}"
        );
        assert!(aside.windows(2).any(|w| w == ["--tools", TOOLS]));
        assert!(describe.windows(2).any(|w| w == ["--tools", ""]));
    }

    /// C23d Invariant 2: `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`,
    /// `acceptEdits`, and `dontAsk` never appear in ANY command the daemon builds; every builder's
    /// `--permission-mode` matches the exact allow-list.
    #[test]
    fn no_command_builder_ever_emits_banned_permission_flags() {
        let all_modes = [
            (PermissionMode::Ask, "manual"),
            (PermissionMode::Auto, "auto"),
            (PermissionMode::Plan, "plan"),
            (PermissionMode::Bypass, "bypassPermissions"),
        ];
        let mut built: Vec<(&'static str, &'static str, Vec<String>)> = Vec::new();
        for (mode, expected) in all_modes {
            let args = command(
                Path::new("claude"),
                Path::new("/"),
                Some("haiku"),
                Some(Effort::High),
                mode,
                Some("S"),
                Some("U"),
            )
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
            built.push(("command", expected, args));
        }
        built.push((
            "aside_command",
            "manual",
            aside_command(
                Path::new("claude"),
                Path::new("/"),
                Some("haiku"),
                Some(Effort::High),
                Some("S"),
                Some("U"),
            )
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect(),
        ));
        built.push((
            "describe_command",
            "manual",
            describe_command(
                Path::new("claude"),
                Path::new("/"),
                Some("haiku"),
                Some("S"),
                Some("U"),
            )
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect(),
        ));

        for (builder, expected_mode, args) in &built {
            let i = args
                .iter()
                .position(|a| a == "--permission-mode")
                .unwrap_or_else(|| panic!("{builder}: missing --permission-mode in {args:?}"));
            assert_eq!(
                args[i + 1],
                *expected_mode,
                "{builder}: wrong --permission-mode in {args:?}"
            );
            for banned in [
                "--dangerously-skip-permissions",
                "--allow-dangerously-skip-permissions",
                "acceptEdits",
                "dontAsk",
            ] {
                assert!(
                    !args.iter().any(|a| a == banned),
                    "{builder}: banned token {banned} in {args:?}"
                );
            }
        }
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
