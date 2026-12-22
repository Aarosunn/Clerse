//! Building the `claude -p` command: argv, the `--tools` allowlist, the account's folder.

use crate::App;
use crate::drivers::process::scrub_inherited_env;
use crate::execution::start::setting_str;
use crate::features::accounts::Cli;
use crate::features::agent_tools::{self, Given, SERVER};
use clerse_protocol::PermissionMode;
use serde_json::json;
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

/// The `claude` of an account that names none: the `global/claude_bin` setting, else the daemon's own
/// (`CLERSE_CLAUDE_BIN`), else the installed one. Looked up for each process, so installing it
/// needs no restart of the daemon.
pub(crate) fn claude_bin(app: &App) -> PathBuf {
    if let Some(bin) = setting_str(app, "claude_bin") {
        return bin.into();
    }
    if app.claude_bin != Path::new(CLAUDE) {
        return app.claude_bin.clone();
    }
    installed(CLAUDE, &[])
}

/// The installed CLI called `name`: on `PATH`, else in the usual folders, else in `more`.
pub(crate) fn installed(name: &str, more: &[&str]) -> PathBuf {
    let home = directories::BaseDirs::new().map(|d| d.home_dir().to_owned());
    let folders = (home.iter())
        .flat_map(|h| HOME_FOLDERS.map(|f| h.join(f)))
        .chain(SYSTEM_FOLDERS.map(PathBuf::from))
        .chain(more.iter().map(PathBuf::from));
    find_cli(name, std::env::var_os("PATH").as_deref(), folders)
}

/// Which build of the CLI `bin` starts: the file it leads to, whose path has the version in it when
/// the CLI installed itself, and when that was written. Nothing is started to find out. `None`: there
/// is no such file.
pub(crate) fn build_of(bin: &Path) -> Option<String> {
    let bin = match bin.components().count() {
        1 => installed(bin.to_str()?, &[]),
        _ => bin.to_owned(),
    };
    let file = std::fs::canonicalize(bin).ok()?;
    let written = file.metadata().ok()?.modified().ok()?;
    let written = written.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("{} {}", file.display(), written.as_millis()))
}

/// The first file called `name` on `path`, else in `folders` (a launch from the app menu often has a
/// `PATH` without `~/.local/bin`). None: the bare name, which [`spawn_error`] explains.
fn find_cli(
    name: &str,
    path: Option<&OsStr>,
    folders: impl IntoIterator<Item = PathBuf>,
) -> PathBuf {
    path.into_iter()
        .flat_map(std::env::split_paths)
        // A relative entry would be read against another folder when spawned.
        .filter(|dir| dir.is_absolute())
        .chain(folders)
        .map(|dir| dir.join(name))
        .find(|file| file.is_file())
        .unwrap_or_else(|| name.into())
}

/// Why `bin` did not start, for the chat.
pub(crate) fn spawn_error(bin: &Path, e: &std::io::Error) -> String {
    if bin == Path::new(CLAUDE) && e.kind() == std::io::ErrorKind::NotFound {
        return NOT_INSTALLED.into();
    }
    format!("failed to start {}: {e}", bin.display())
}

/// The label `claude` reports to Anthropic as its entrypoint. Without it
/// `claude -p` says `sdk-cli`, which the probe of 2026-12-11 measured using the 5-hour limit about
/// 2.5x faster than the interactive CLI for the same work. Our own honest name: never `cli`.
const ENTRYPOINT_ENV: &str = "CLAUDE_CODE_ENTRYPOINT";
const ENTRYPOINT: &str = "clerse";
/// The owner's override of [`ENTRYPOINT`], read from the daemon's environment. An inherited
/// `CLAUDE_CODE_ENTRYPOINT` is replaced on purpose: a daemon started from a terminal inside
/// Claude Code would otherwise pass on `cli` or `sdk-cli`. (`CLERSE_*` never reaches the child.)
const ENTRYPOINT_OVERRIDE_ENV: &str = "CLERSE_CLAUDE_ENTRYPOINT";

/// `--thinking-display`: without it the CLI prints thinking blocks with no words in them
/// (recorded 2026-12-21, CLI 2.1.354).
const THINKING_DISPLAY: &str = "summarized";

/// The CLI's settings folder, which is its login (`accounts::Cli::config_dir`).
pub(crate) const CONFIG_DIR_ENV: &str = "CLAUDE_CONFIG_DIR";

/// The CLI keeps a task list per session id, and every spawn forks a new session (empty list).
/// We name the list instead (recorded: `btw_tasks.ndjson` vs `btw_fork_notasks.ndjson`), so a
/// chat's plan survives respawns and a btw's TaskUpdate reaches it. Not scrubbed.
/// The daemon never reads `~/.claude/tasks`: the plan is built from the stream.
pub(crate) const TASK_LIST_ENV: &str = "CLAUDE_CODE_TASK_LIST_ID";

/// The entrypoint label for a child: a non-empty override, else [`ENTRYPOINT`].
fn entrypoint_label(over: Option<std::ffi::OsString>) -> std::ffi::OsString {
    over.filter(|v| !v.is_empty())
        .unwrap_or_else(|| ENTRYPOINT.into())
}

/// `--tools` allowlist for every chat AND btw process (ADR 0010; recorded `plan_tasks.ndjson`):
/// any built-in tool not named here does not exist for Claude. The btw passes the same list so
/// its prompt prefix (and cache) matches the chat's. `ToolSearch` must stay: the Task tools are
/// deferred and loaded through it. `WebFetch` is kept although 2.1.333 does not expose it (harmless).
/// `AskUserQuestion` reaches the user through the permission bridge (`ask.ndjson`); in a btw
/// (`--permission-prompts none`) it is refused.
const TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,\
ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion";

/// Tools in a `system:init` that are neither in [`TOOLS`] nor our own (user MCP tools, tools a newer
/// CLI adds).
pub(crate) fn unlisted_tools(init: &[String]) -> Vec<&str> {
    let listed: Vec<&str> = TOOLS.split(',').collect();
    init.iter()
        .map(String::as_str)
        .filter(|t| !listed.contains(t) && agent_tools::ours(t).is_none())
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

/// An account's CLI: its binary and its settings folder. Without a folder of its own the variable
/// is removed, so the login never depends on the shell that started the daemon. (Not set to
/// `~/.claude`: with the variable set the CLI may look for `.claude.json` in that folder instead of
/// the home folder.)
fn start(cli: &Cli) -> Command {
    let mut cmd = Command::new(&cli.bin);
    match &cli.config_dir {
        Some(dir) => cmd.env(CONFIG_DIR_ENV, dir),
        None => cmd.env_remove(CONFIG_DIR_ENV),
    };
    cmd
}

/// What `--permission-mode` takes for a window's mode (ADR 0023). In both, a request the CLI
/// sends goes through our bridge: `auto` asks for risky actions, `bypassPermissions` hardly ever.
fn mode_flag(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Auto => "auto",
        PermissionMode::Bypass => "bypassPermissions",
    }
}

pub(crate) fn command(
    cli: &Cli,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    mode: PermissionMode,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    let mut cmd = start(cli);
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
        "--thinking-display",
        THINKING_DISPLAY,
        // Without it an agent's own chat has its tool calls only (ADR 0026).
        "--forward-subagent-text",
        "--tools",
        TOOLS,
    ]);
    // Always passed, so the user's own Claude settings (`defaultMode`) can never silently override
    // the window's mode. Never passed: `--dangerously-skip-permissions`,
    // `--allow-dangerously-skip-permissions`, `acceptEdits` or `dontAsk`.
    cmd.args(["--permission-mode", mode_flag(mode)]);
    if let Some(m) = model {
        cmd.args(["--model", m]);
    }
    if let Some(e) = effort {
        cmd.args(["--effort", e]);
    }
    resume_args(&mut cmd, resume, resume_at);
    finish_command(cmd, cwd)
}

/// `--add-dir` alone does not read the folder's `CLAUDE.md`; with this it does, `@import`s too.
const ADDED_DIRS_CLAUDE_MD_ENV: &str = "CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD";

/// Leaves out the settings the folder brings along (ADR 0032): its hooks, MCP servers, allow rules,
/// skills and commands (probed 2026-12-22, CLI 2.1.355). Its `CLAUDE.md` stays. For every process of
/// the chat alike, side questions too: another prompt prefix loses the cache.
pub(crate) fn leave_out_own_settings(cmd: &mut Command, cwd: &Path) {
    // `--add-dir` takes all that follows it up to the next flag, so one stands behind it.
    cmd.arg("--add-dir").arg(cwd);
    cmd.args(["--setting-sources", "user"]);
    cmd.env(ADDED_DIRS_CLAUDE_MD_ENV, "1");
}

/// Holds the folder's own settings and skills as they are when the CLI starts (ADR 0032): else it reads them again
/// whenever they change, and runs a hook that a chat has just written, in a reply that runs. The CLI
/// asks this hook of ours before it does so; exit code 2 is the no. Not with [`question_command`],
/// where no hook runs and which has the one `--settings` that the CLI takes.
pub(crate) fn keep_own_settings(cmd: &mut Command) {
    let no = json!({"type": "command", "command": "exit 2"});
    let hook = json!({"matcher": "project_settings|local_settings|skills", "hooks": [no]});
    let settings = json!({"hooks": {"ConfigChange": [hook]}});
    cmd.args(["--settings", &settings.to_string()]);
}

/// Gives the CLI the agent tools (ADR 0031): our own MCP server, beside those of the user (never
/// `--strict-mcp-config`). Nothing is allowed by it: its calls ask as those of any other server do.
/// `alwaysLoad`: the model has the tools without a search for them.
pub(crate) fn give_agent_tools(cmd: &mut Command, given: &Given) {
    let mut server = given.server();
    server["alwaysLoad"] = true.into();
    let config = json!({"mcpServers": {SERVER: server}});
    cmd.args(["--mcp-config", &config.to_string()]);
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
    cli: &Cli,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    build_aside_command(AsideCommandSpec {
        cli,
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
    cli: &Cli,
    cwd: &Path,
    model: Option<&str>,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    build_aside_command(AsideCommandSpec {
        cli,
        cwd,
        tools: "",
        persist_session: false,
        model,
        effort: None,
        resume,
        resume_at,
    })
}

/// Only answers questions about itself (ADR 0033): as a side question, which nothing is allowed, and
/// no transcript. A chat's tools, model and effort, because they fill its context window too. No hook
/// starts, the user's own neither: a look at a number is no session. (Those of managed settings do,
/// says the CLI.)
pub(crate) fn question_command(
    cli: &Cli,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    resume: Option<&str>,
    resume_at: Option<&str>,
) -> Command {
    let mut cmd = build_aside_command(AsideCommandSpec {
        cli,
        cwd,
        tools: TOOLS,
        persist_session: false,
        model,
        effort,
        resume,
        resume_at,
    });
    let settings = json!({"disableAllHooks": true});
    cmd.args(["--settings", &settings.to_string()]);
    cmd
}

struct AsideCommandSpec<'a> {
    cli: &'a Cli,
    cwd: &'a Path,
    tools: &'a str,
    persist_session: bool,
    model: Option<&'a str>,
    effort: Option<&'a str>,
    resume: Option<&'a str>,
    resume_at: Option<&'a str>,
}

fn build_aside_command(spec: AsideCommandSpec<'_>) -> Command {
    let mut cmd = start(spec.cli);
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
        cmd.args(["--effort", e]);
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
    // Own process group, so a turn's whole process tree can be killed at once (`KillTree`).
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::process::SCRUBBED_ENV;

    /// Launched from the app menu, `PATH` may lack the folder `claude` is in.
    #[tokio::test]
    async fn claude_off_path_is_found_in_a_usual_folder_or_the_install_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let (on_path, usual) = (dir.path().join("bin"), dir.path().join(".local/bin"));
        std::fs::create_dir_all(&on_path).unwrap();
        std::fs::create_dir_all(&usual).unwrap();
        let find = || find_cli(CLAUDE, Some(on_path.as_os_str()), [usual.clone()]);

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

    #[test]
    fn a_cli_is_looked_for_by_its_own_name_and_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let [on_path, usual, last] = ["path", "usual", "last"].map(|f| dir.path().join(f));
        let find = || {
            find_cli(
                "codex",
                Some(on_path.as_os_str()),
                [usual.clone(), last.clone()],
            )
        };
        for folder in [&on_path, &usual, &last] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("claude"), "").unwrap();
        }
        assert_eq!(find(), Path::new("codex"), "another CLI is not taken");
        for folder in [&last, &usual, &on_path] {
            std::fs::write(folder.join("codex"), "").unwrap();
            assert_eq!(find(), folder.join("codex"));
        }
    }

    /// The first account's CLI.
    fn claude() -> Cli {
        Cli {
            account: 1,
            driver: Default::default(),
            bin: "claude".into(),
            config_dir: None,
        }
    }

    /// The value `cmd` sets for `key` (`None`: not set by us, so inherited or absent).
    fn env_of(cmd: &Command, key: &str) -> Option<String> {
        (cmd.as_std().get_envs())
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
    }

    /// The finished command of a turn, a btw, a description and a question.
    fn every_command(cli: &Cli) -> [Command; 4] {
        let p = Path::new("/");
        [
            command(cli, p, None, None, PermissionMode::Auto, None, None),
            aside_command(cli, p, None, None, None, None),
            describe_command(cli, p, None, None, None),
            question_command(cli, p, None, None, None, None),
        ]
    }

    #[test]
    fn a_folders_own_settings_are_left_out_of_every_command_with_no_right_given() {
        for mut cmd in every_command(&claude()) {
            let args = |cmd: &Command| -> Vec<String> {
                let args = cmd.as_std().get_args();
                args.map(|a| a.to_string_lossy().into_owned()).collect()
            };
            let before = args(&cmd);
            assert_eq!(env_of(&cmd, ADDED_DIRS_CLAUDE_MD_ENV), None);
            leave_out_own_settings(&mut cmd, Path::new("/my repo"));
            let after = args(&cmd);
            assert_eq!(after[..before.len()], before);
            assert_eq!(
                after[before.len()..],
                ["--add-dir", "/my repo", "--setting-sources", "user"]
            );
            assert_eq!(env_of(&cmd, ADDED_DIRS_CLAUDE_MD_ENV).as_deref(), Some("1"));
        }
    }

    /// The CLI's own words for it: exit code 2 of this hook stops the reload.
    #[test]
    fn settings_that_are_used_are_held_as_they_were_at_the_start() {
        let mut cmd = Command::new("claude");
        keep_own_settings(&mut cmd);
        let args: Vec<_> = cmd.as_std().get_args().collect();
        assert_eq!(args[0], "--settings");
        let settings: serde_json::Value = serde_json::from_str(args[1].to_str().unwrap()).unwrap();
        let change = &settings["hooks"]["ConfigChange"][0];
        assert_eq!(change["matcher"], "project_settings|local_settings|skills");
        assert_eq!(change["hooks"][0]["command"], "exit 2");
        assert_eq!(
            settings.as_object().unwrap().len(),
            1,
            "it sets nothing else"
        );
    }

    /// Account 1 is the CLI's default folder, also when the daemon was started from a shell with
    /// another one: the variable is removed, not left to be inherited.
    #[test]
    fn an_account_without_a_folder_gets_none() {
        for cmd in every_command(&claude()) {
            let removed = |(k, v): (&OsStr, Option<&OsStr>)| k == CONFIG_DIR_ENV && v.is_none();
            assert!(cmd.as_std().get_envs().any(removed), "{cmd:?}");
        }
    }

    /// Checked on the finished command: the scrub must not take the account's folder away again.
    #[test]
    fn an_account_with_a_folder_gets_it() {
        let second = Cli {
            config_dir: Some("/x/.claude-2".into()),
            ..claude()
        };
        for cmd in every_command(&second) {
            assert_eq!(
                env_of(&cmd, CONFIG_DIR_ENV).as_deref(),
                Some("/x/.claude-2")
            );
        }
    }

    /// Every claude process (turn, btw, describe) is labelled `clerse`.
    #[test]
    fn every_claude_process_is_labelled_clerse() {
        for cmd in &every_command(&claude()) {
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
        // ask.ndjson: Claude asks the user through `AskUserQuestion`. Unlisted = gone.
        assert!(TOOLS.split(',').any(|t| t == "AskUserQuestion"));
    }

    #[test]
    fn command_scrubs_credentials_and_forks_on_resume() {
        let cmd = command(
            &claude(),
            Path::new("/"),
            Some("haiku"),
            None,
            PermissionMode::Auto,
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
            args.windows(2).any(|w| w == ["--permission-mode", "auto"]),
            "the window's mode is said, so the user's own default never applies"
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
    }

    #[test]
    fn effort_and_model_are_separate_argv_elements() {
        let args = |model: Option<&str>, effort| -> Vec<String> {
            command(
                &claude(),
                Path::new("/"),
                model,
                effort,
                PermissionMode::Auto,
                None,
                None,
            )
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
        };
        let a = args(Some("opus"), Some("xhigh"));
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
            &claude(),
            Path::new("/"),
            Some("haiku"),
            Some("low"),
            Some("S"),
            Some("U"),
        ));
        let describe = argv(describe_command(
            &claude(),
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
            (PermissionMode::Auto, "auto"),
            (PermissionMode::Bypass, "bypassPermissions"),
        ];
        let mut built: Vec<(&'static str, &'static str, Vec<String>)> = Vec::new();
        for (mode, expected) in all_modes {
            let args = command(
                &claude(),
                Path::new("/"),
                Some("haiku"),
                Some("high"),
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
                &claude(),
                Path::new("/"),
                Some("haiku"),
                Some("high"),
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
                &claude(),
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
WebFetch,Skill,ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion";
        for cmd in [
            command(
                &claude(),
                Path::new("/"),
                None,
                None,
                PermissionMode::Auto,
                None,
                None,
            ),
            aside_command(&claude(), Path::new("/"), None, None, None, None),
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
            &claude(),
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

        let no_model: Vec<String> = describe_command(&claude(), Path::new("/"), None, None, None)
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!no_model.iter().any(|a| a == "--model"));
    }
}
