use crate::App;
use crate::drivers::process::scrub_inherited_env;
use crate::execution::start::setting_str;
use crate::features::accounts::Cli;
use crate::features::agent_tools::{self, Given, SERVER};
use clerse_protocol::{PermissionMode, RpcError};
use serde_json::json;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

/// What `Config::claude_bin` holds when nothing names a path.
const CLAUDE: &str = "claude";
const HOME_FOLDERS: [&str; 4] = [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin"];
const SYSTEM_FOLDERS: [&str; 2] = ["/usr/local/bin", "/opt/homebrew/bin"];
const NOT_INSTALLED: &str = "Claude Code was not found on PATH or in the usual folders \
(~/.local/bin, /usr/local/bin). Install it with `curl -fsSL https://claude.ai/install.sh | bash`, \
run `claude` once to log in, then send again.";

/// The `claude` of an account that names none. Looked up for each process, so installing it needs
/// no restart of the daemon.
pub(crate) fn claude_bin(app: &App) -> Result<PathBuf, RpcError> {
    if let Some(bin) = setting_str(app, "claude_bin")? {
        return Ok(bin.into());
    }
    if app.claude_bin != Path::new(CLAUDE) {
        return Ok(app.claude_bin.clone());
    }
    Ok(installed(CLAUDE, &[]))
}

pub(crate) fn installed(name: &str, more: &[&str]) -> PathBuf {
    let home = directories::BaseDirs::new().map(|d| d.home_dir().to_owned());
    let folders = (home.iter())
        .flat_map(|h| HOME_FOLDERS.map(|f| h.join(f)))
        .chain(SYSTEM_FOLDERS.map(PathBuf::from))
        .chain(more.iter().map(PathBuf::from));
    find_cli(name, std::env::var_os("PATH").as_deref(), folders)
}

/// The file `bin` leads to, whose path has the version in it when the CLI installed itself, and
/// when that was written.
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

/// A launch from the app menu often has a `PATH` without `~/.local/bin`. The bare name if there is
/// none, which [`spawn_error`] explains.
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

pub(crate) fn spawn_error(bin: &Path, e: &std::io::Error) -> String {
    if bin == Path::new(CLAUDE) && e.kind() == std::io::ErrorKind::NotFound {
        return NOT_INSTALLED.into();
    }
    format!("failed to start {}: {e}", bin.display())
}

/// The entrypoint `claude` reports to Anthropic. As `sdk-cli`, its own word for `-p`, it used the
/// 5-hour limit about 2.5 times faster than the interactive CLI (measured 2026-12-11). Never `cli`:
/// SPEC, "Client identity spoofing".
const ENTRYPOINT_ENV: &str = "CLAUDE_CODE_ENTRYPOINT";
const ENTRYPOINT: &str = "clerse";
/// The owner's override of [`ENTRYPOINT`]. An inherited `CLAUDE_CODE_ENTRYPOINT` does not count:
/// inside Claude Code it is `cli` or `sdk-cli`.
const ENTRYPOINT_OVERRIDE_ENV: &str = "CLERSE_CLAUDE_ENTRYPOINT";

/// Without it the CLI prints thinking blocks with no words in them (recorded with 2.1.354).
const THINKING_DISPLAY: &str = "summarized";

/// The CLI's settings folder, which is its login.
pub(crate) const CONFIG_DIR_ENV: &str = "CLAUDE_CONFIG_DIR";

/// The CLI keeps a task list per session id, and every spawn forks a new session: we name the list
/// instead (recorded: `btw_tasks.ndjson`, `btw_fork_notasks.ndjson`).
pub(crate) const TASK_LIST_ENV: &str = "CLAUDE_CODE_TASK_LIST_ID";

fn entrypoint_label(over: Option<std::ffi::OsString>) -> std::ffi::OsString {
    over.filter(|v| !v.is_empty())
        .unwrap_or_else(|| ENTRYPOINT.into())
}

/// For chats and side questions alike (ADR 0010): another list is another prompt prefix, which
/// loses the cache. A built-in tool not named here does not exist for Claude. The Task tools are
/// loaded through `ToolSearch`.
const TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,\
ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion";

/// The user's MCP tools, and what a newer CLI adds.
pub(crate) fn unlisted_tools(init: &[String]) -> Vec<&str> {
    let listed: Vec<&str> = TOOLS.split(',').collect();
    init.iter()
        .map(String::as_str)
        .filter(|t| !listed.contains(t) && agent_tools::ours(t).is_none())
        .collect()
}

pub(crate) fn warn_unlisted(init: &[String], who: &str) {
    let extra = unlisted_tools(init);
    if !extra.is_empty() {
        eprintln!(
            "clerse-daemon: warn: {who}: tools not in the allowlist: {}",
            extra.join(", ")
        );
    }
}

/// Without a folder of its own the variable is removed, so the login never depends on the shell
/// that started the daemon.
fn start(cli: &Cli) -> Command {
    let mut cmd = Command::new(&cli.bin);
    match &cli.config_dir {
        Some(dir) => cmd.env(CONFIG_DIR_ENV, dir),
        None => cmd.env_remove(CONFIG_DIR_ENV),
    };
    cmd
}

/// In both, a request the CLI sends goes through our bridge (ADR 0023).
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
    // Always passed: the user's own `defaultMode` would override the window's mode.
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

/// Leaves out the settings the folder brings along (ADR 0032). For every process of the chat alike:
/// another prompt prefix loses the cache.
pub(crate) fn leave_out_own_settings(cmd: &mut Command, cwd: &Path) {
    // `--add-dir` takes all that follows it up to the next flag, so one stands behind it.
    cmd.arg("--add-dir").arg(cwd);
    cmd.args(["--setting-sources", "user"]);
    cmd.env(ADDED_DIRS_CLAUDE_MD_ENV, "1");
}

/// Holds all settings and skills as they are when the CLI starts (ADR 0032): it asks this hook
/// before it reads changed ones, and exit code 2 is the no. For every source: one change let
/// through brings in the ones held before.
pub(crate) fn keep_own_settings(cmd: &mut Command) {
    let no = json!({"type": "command", "command": "exit 2"});
    let hook = json!({"matcher": "*", "hooks": [no]});
    let settings = json!({"hooks": {"ConfigChange": [hook]}});
    cmd.args(["--settings", &settings.to_string()]);
}

/// Our own MCP server, beside those of the user (ADR 0031). `alwaysLoad`: the model has the tools
/// without a search for them.
pub(crate) fn give_agent_tools(cmd: &mut Command, given: &Given) {
    let mut server = given.server();
    server["alwaysLoad"] = true.into();
    let config = json!({"mcpServers": {SERVER: server}});
    cmd.args(["--mcp-config", &config.to_string()]);
}

/// Always a fork: two branches would write into one transcript (ADR 0001). `resume_at` cuts the
/// history at the node's last message: a session continued by a live process holds later turns too
/// (recorded: `fork_at.ndjson`).
fn resume_args(cmd: &mut Command, resume: Option<&str>, resume_at: Option<&str>) {
    if let Some(sid) = resume {
        cmd.args(["--resume", sid]);
        if let Some(uuid) = resume_at {
            cmd.args(["--resume-session-at", uuid]);
        }
        cmd.arg("--fork-session");
    }
}

/// A side question's process (ADR 0007): the CLI denies what would prompt. Its transcript is kept,
/// so that `aside.branch` can resume it.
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

/// `chat.describe` (ADR 0014).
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

/// Only answers questions about itself (ADR 0033). A chat's tools, model and effort, because they
/// fill its context window too.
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
    // For [`KillTree`](crate::drivers::process::KillTree).
    #[cfg(unix)]
    cmd.process_group(0);
    cmd.current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd
}

#[cfg(test)]
mod tests;
