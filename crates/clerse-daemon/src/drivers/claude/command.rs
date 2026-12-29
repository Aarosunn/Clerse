use crate::App;
use crate::drivers::process::scrub_inherited_env;
use crate::drivers::{Folders, Origin, Purpose, Setup};
use crate::execution::start::setting_str;
use crate::features::accounts::Cli;
use crate::features::agent_tools::{self, Given, SERVER};
use crate::features::figures::HOW_TO_DRAW;
use clerse_protocol::{PermissionMode, RpcError};
use serde_json::{Map, Value, json};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use tokio::process::Command;

const CLAUDE: &str = "claude";
const HOME_FOLDERS: [&str; 4] = [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin"];
const SYSTEM_FOLDERS: [&str; 2] = ["/usr/local/bin", "/opt/homebrew/bin"];
const NOT_INSTALLED: &str = "Claude Code was not found on PATH or in the usual folders \
(~/.local/bin, /usr/local/bin). Install it with `curl -fsSL https://claude.ai/install.sh | bash`, \
run `claude` once to log in, then send again.";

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

fn find_cli(
    name: &str,
    path: Option<&OsStr>,
    folders: impl IntoIterator<Item = PathBuf>,
) -> PathBuf {
    path.into_iter()
        .flat_map(std::env::split_paths)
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
const ENTRYPOINT_OVERRIDE_ENV: &str = "CLERSE_CLAUDE_ENTRYPOINT";

const THINKING_DISPLAY: &str = "summarized";

pub(crate) const CONFIG_DIR_ENV: &str = "CLAUDE_CONFIG_DIR";

/// The CLI keeps a task list per session id, and a copy has a new one: we name the list instead
/// (recorded: `btw_tasks.ndjson`, `btw_fork_notasks.ndjson`).
pub(crate) const TASK_LIST_ENV: &str = "CLAUDE_CODE_TASK_LIST_ID";

static LABEL: LazyLock<OsString> =
    LazyLock::new(|| entrypoint_label(std::env::var_os(ENTRYPOINT_OVERRIDE_ENV)));

fn entrypoint_label(over: Option<OsString>) -> OsString {
    over.filter(|v| !v.is_empty())
        .unwrap_or_else(|| ENTRYPOINT.into())
}

pub(crate) fn is_ours(entrypoint: &str) -> bool {
    is_ours_beside(&LABEL, entrypoint)
}

fn is_ours_beside(label: &OsStr, entrypoint: &str) -> bool {
    [OsStr::new(ENTRYPOINT), label].contains(&OsStr::new(entrypoint))
}

/// For chats and side questions alike (ADR 0010): another list is another prompt prefix, which
/// loses the cache. A built-in tool not named here does not exist for Claude. The Task tools are
/// loaded through `ToolSearch`.
const TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,\
ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion";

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

fn start(cli: &Cli) -> Command {
    let mut cmd = Command::new(&cli.bin);
    match &cli.config_dir {
        Some(dir) => cmd.env(CONFIG_DIR_ENV, dir),
        None => cmd.env_remove(CONFIG_DIR_ENV),
    };
    cmd
}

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
    origin: &Origin,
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
    cmd.args(["--permission-mode", mode_flag(mode)]);
    if let Some(m) = model {
        cmd.args(["--model", m]);
    }
    if let Some(e) = effort {
        cmd.args(["--effort", e]);
    }
    resume_args(&mut cmd, origin);
    finish_command(cmd, cwd)
}

fn pattern_of_this_file_only(file: &str) -> String {
    let as_it_is = |c: char| match "*?[]{}()+|\"".contains(c) {
        true => format!("[{c}]"),
        false => c.into(),
    };
    file.chars().map(as_it_is).collect()
}

const ADDED_DIRS_CLAUDE_MD_ENV: &str = "CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD";

/// The CLI asks the hook `ConfigChange` before it reads changed settings or skills, and exit code 2
/// is the no: it keeps those of its start (ADR 0032). For every source: one change let through
/// brings in the ones held before.
pub(crate) fn give_settings(cmd: &mut Command, setup: &Setup) {
    let mut settings = Map::new();
    if setup.purpose == Purpose::Question {
        settings.insert("disableAllHooks".into(), true.into());
    } else if setup.own_settings {
        let no = json!({"type": "command", "command": "exit 2"});
        let hook = json!({"matcher": "*", "hooks": [no]});
        settings.insert("hooks".into(), json!({"ConfigChange": [hook]}));
    }
    if let Some(memory) = setup.folders.memory() {
        settings.insert("autoMemoryDirectory".into(), memory.into());
    }
    if !setup.folders.our_links.is_empty() {
        let files = setup
            .folders
            .our_links
            .iter()
            .map(|file| pattern_of_this_file_only(file));
        settings.insert("claudeMdExcludes".into(), files.collect());
    }
    if !settings.is_empty() {
        cmd.args(["--settings", &Value::Object(settings).to_string()]);
    }
}

/// For every process of the chat alike: another prompt prefix loses the cache. Without the folders'
/// own settings (ADR 0032) the CLI reads the `CLAUDE.md` where it works only if that is added too.
pub(crate) fn give_folders(cmd: &mut Command, folders: &Folders, own_settings: bool) {
    let works_in = [&folders.works_in].into_iter().filter(|_| !own_settings);
    for folder in works_in.chain(folders.added()) {
        cmd.arg("--add-dir").arg(folder.named());
        cmd.env(ADDED_DIRS_CLAUDE_MD_ENV, "1");
    }
    if !own_settings {
        cmd.args(["--setting-sources", "user"]);
    }
}

/// Our own MCP server, beside those of the user (ADR 0031). `alwaysLoad`: the model has the tools
/// without a search for them.
pub(crate) fn give_agent_tools(cmd: &mut Command, given: &Given) {
    let mut server = given.server();
    server["alwaysLoad"] = true.into();
    let config = json!({"mcpServers": {SERVER: server}});
    cmd.args(["--mcp-config", &config.to_string()]);
}

pub(crate) fn give_name(cmd: &mut Command, name: &str) {
    cmd.arg(format!("--name={name}"));
}

pub(crate) fn tell(cmd: &mut Command, setup: &Setup) {
    let figures = setup.figures.then(|| HOW_TO_DRAW.to_owned());
    let told = [figures, setup.folders.where_rules_go()];
    let told: Vec<_> = told.into_iter().flatten().collect();
    if !told.is_empty() {
        cmd.args(["--append-system-prompt", &told.join("\n\n")]);
    }
}

/// A copy is cut: its session can hold later replies too (recorded: `fork_at.ndjson`).
fn resume_args(cmd: &mut Command, origin: &Origin) {
    match origin {
        Origin::New => {}
        Origin::Continue { session_id, .. } => {
            cmd.args(["--resume", session_id]);
        }
        Origin::Fork { session_id, at, .. } => {
            cmd.args(["--resume", session_id]);
            if let Some(uuid) = at {
                cmd.args(["--resume-session-at", uuid]);
            }
            cmd.arg("--fork-session");
        }
    }
}

/// A side question's process (ADR 0007): the CLI denies what would prompt. Its transcript is kept,
/// so that `aside.branch` can resume it.
pub(crate) fn aside_command(
    cli: &Cli,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    origin: &Origin,
) -> Command {
    build_aside_command(AsideCommandSpec {
        cli,
        cwd,
        tools: TOOLS,
        persist_session: true,
        model,
        effort,
        origin,
    })
}

pub(crate) fn describe_command(
    cli: &Cli,
    cwd: &Path,
    model: Option<&str>,
    origin: &Origin,
) -> Command {
    build_aside_command(AsideCommandSpec {
        cli,
        cwd,
        tools: "",
        persist_session: false,
        model,
        effort: None,
        origin,
    })
}

/// Only answers questions about itself (ADR 0033). A chat's tools, model and effort, because they
/// fill its context window too.
pub(crate) fn question_command(
    cli: &Cli,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    origin: &Origin,
) -> Command {
    build_aside_command(AsideCommandSpec {
        cli,
        cwd,
        tools: TOOLS,
        persist_session: false,
        model,
        effort,
        origin,
    })
}

struct AsideCommandSpec<'a> {
    cli: &'a Cli,
    cwd: &'a Path,
    tools: &'a str,
    persist_session: bool,
    model: Option<&'a str>,
    effort: Option<&'a str>,
    origin: &'a Origin,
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
    resume_args(&mut cmd, spec.origin);
    finish_command(cmd, spec.cwd)
}

fn finish_command(mut cmd: Command, cwd: &Path) -> Command {
    scrub_inherited_env(&mut cmd);
    cmd.env(ENTRYPOINT_ENV, &*LABEL);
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
