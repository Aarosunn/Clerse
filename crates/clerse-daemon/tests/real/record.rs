//! The recorder: real `claude` stdout saved as `dev/fixtures/claude/<name>.ndjson` (CLAUDE.md:
//! fixtures are recorded, never hand-edited; `dev/fixtures/claude/README.md` lists them).
//!
//! A capture is a real-tier test like any other (`RealRun::start`: gated by `CLERSE_REAL=1`,
//! capped per process, logged on the ledger, refused past $50). It runs `claude` in
//! [`project`], either through the daemon (`client::run_daemon`: the daemon's own flags) or,
//! for a flag the daemon cannot pass yet, through [`Direct`] (still the run's capped wrapper,
//! with the daemon's argv and env scrub). After the processes have exited it [`save`]s each
//! one's stdout (the wrapper keeps it as `claude-<n>.ndjson`), then calls `run.record()`, then
//! asserts on the saved fixture.
//!
//! Why Rust and not a script: the ledger's lock, budget check and spend rules exist once
//! (`run.rs`); a script would be a third copy beside `dev/scripts/lib/realrun.py`'s.

use crate::fixture::{Personal, findings, sanitize};
use crate::run::RealRun;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

/// ADR 0010's `--tools` allowlist, the daemon's own (`drivers/claude/command.rs` `TOOLS`).
const TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,\
ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion";

/// `dev/fixtures/claude/`.
pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dev/fixtures/claude")
}

/// Raw captures, before sanitizing: in the build dir (never committed), so a fixture can be
/// re-sanitized after a rule change without spending again (`sanitize_committed_fixtures`).
pub fn raw_dir() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("fixture-raw")
}

/// `<run dir>/proj`, created empty: where a capture runs `claude`. [`save`] maps it to
/// `fixture::PROJECT`.
pub fn project(run: &RealRun) -> PathBuf {
    let dir = run.dir().join("proj");
    std::fs::create_dir_all(&dir).expect("create the capture's project dir");
    dir
}

/// Saves process `n`'s stdout as the fixture `name`: the raw text (and the project path, for a
/// later re-sanitize) goes to [`raw_dir`]; the sanitized text is written to `dev/fixtures/claude/`
/// only if it has no findings. Returns the fixture text, or why it was not written. Call it
/// after the process exited and before `run.record()` (which deletes the run's dir); it never
/// panics, so the run is recorded whatever happens here.
pub fn save(run: &RealRun, n: u32, name: &str) -> Result<String, String> {
    let from = run.dir().join(format!("claude-{n}.ndjson"));
    let raw = std::fs::read_to_string(&from)
        .map_err(|e| format!("cannot read {}: {e}", from.display()))?;
    let project = run.dir().join("proj");
    let raw_dir = raw_dir();
    std::fs::create_dir_all(&raw_dir)
        .and_then(|()| std::fs::write(raw_dir.join(format!("{name}.ndjson")), &raw))
        .and_then(|()| {
            std::fs::write(
                raw_dir.join(format!("{name}.cwd")),
                project.to_string_lossy().as_bytes(),
            )
        })
        .map_err(|e| format!("cannot keep the raw capture: {e}"))?;
    write_fixture(name, &raw, &project)
}

/// The sanitized `raw` as `dev/fixtures/claude/<name>.ndjson`, unless it still has findings.
pub fn write_fixture(name: &str, raw: &str, project: &Path) -> Result<String, String> {
    let me = Personal::of_this_machine();
    let text = sanitize(raw, &me, Some(project));
    let found = findings(&text, &me);
    if !found.is_empty() {
        return Err(format!(
            "{name}: not written, the sanitized capture still has:\n{}",
            found.join("\n")
        ));
    }
    let to = fixtures_dir().join(format!("{name}.ndjson"));
    std::fs::write(&to, &text).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
    eprintln!("real tier: wrote {}", to.display());
    Ok(text)
}

/// What keeps the CLI from reading a folder's settings again while it runs (ADR 0032). Built as the
/// daemon builds it: the order of the keys depends on the features serde_json was compiled with.
fn held_settings() -> String {
    let no = json!({"type": "command", "command": "exit 2"});
    let hook = json!({"matcher": "project_settings|local_settings|skills", "hooks": [no]});
    json!({"hooks": {"ConfigChange": [hook]}}).to_string()
}

/// The daemon's argv for a chat process (`drivers/claude/command.rs` `command`, fresh, with a
/// model and no effort), with `mode` as `--permission-mode`: what [`Direct`] runs, also for a
/// mode the daemon never passes. `the_recorders_argv_is_the_daemons` (free tier) compares it with
/// what the daemon spawns.
pub fn chat_args(mode: &str, model: &str) -> Vec<String> {
    [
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
        "summarized",
        "--forward-subagent-text",
        "--tools",
        TOOLS,
        "--permission-mode",
        mode,
        "--model",
        model,
        "--settings",
        &held_settings(),
    ]
    .map(str::to_owned)
    .to_vec()
}

/// What a [`Direct::turn`] saw.
#[derive(Debug, Default)]
pub struct DirectTurn {
    /// A `result` line arrived.
    pub ended: bool,
    /// The tool of each `can_use_tool` request, in order (every one was denied).
    pub asked: Vec<String>,
    /// The last `result` line, if any.
    pub result: Option<Value>,
}

/// One `claude` process driven by the test itself, not the daemon: the run's capped wrapper
/// (so it is capped and counted like any process of the run) with an argv the test chooses
/// (start from [`chat_args`]) and the daemon's env scrub (`clerse_daemon::scrub_claude_env`).
/// It approves nothing: every `can_use_tool` is denied, every other control request answered
/// with an error, as the daemon does.
pub struct Direct {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
}

impl Direct {
    pub fn spawn(run: &RealRun, cwd: &Path, args: &[String]) -> Direct {
        Direct::start(run, cwd, args, None)
    }

    /// With `folder` as the CLI's settings folder, so with the login that is in it, or with none.
    pub fn spawn_in(run: &RealRun, cwd: &Path, args: &[String], folder: &Path) -> Direct {
        Direct::start(run, cwd, args, Some(folder))
    }

    fn start(run: &RealRun, cwd: &Path, args: &[String], folder: Option<&Path>) -> Direct {
        let mut cmd = tokio::process::Command::new(run.claude_bin());
        cmd.args(args);
        clerse_daemon::scrub_claude_env(&mut cmd);
        if let Some(folder) = folder {
            cmd.env("CLAUDE_CONFIG_DIR", folder);
        }
        cmd.current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        let mut child = cmd.spawn().expect("spawn the run's claude");
        let stdin = child.stdin.take();
        let lines = BufReader::new(child.stdout.take().expect("piped stdout")).lines();
        Direct {
            child,
            stdin,
            lines,
        }
    }

    /// One user message, as the daemon writes it.
    pub async fn send(&mut self, text: &str) {
        let line = json!({"type": "user", "message": {"role": "user", "content": text}});
        self.write(&line).await;
    }

    async fn write(&mut self, line: &Value) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        let mut text = line.to_string();
        text.push('\n');
        // A process that already exited shows up as a turn that never ends; no panic here.
        if let Err(e) = stdin.write_all(text.as_bytes()).await {
            eprintln!("real tier: cannot write to claude: {e}");
        }
    }

    /// Reads until a `result` line or `wait`, answering control requests (struct doc).
    pub async fn turn(&mut self, wait: Duration) -> DirectTurn {
        let mut seen = DirectTurn::default();
        let _ = tokio::time::timeout(wait, async {
            while let Ok(Some(line)) = self.lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                match v["type"].as_str() {
                    Some("control_request") => {
                        let id = v["request_id"].clone();
                        let response = if v["request"]["subtype"] == "can_use_tool" {
                            seen.asked
                                .push(v["request"]["tool_name"].as_str().unwrap_or("").into());
                            json!({"subtype": "success", "request_id": id, "response": {
                                "behavior": "deny", "message": "real-tier recording: not approved"}})
                        } else {
                            json!({"subtype": "error", "request_id": id,
                                "error": "unsupported in clerse v0"})
                        };
                        self.write(&json!({"type": "control_response", "response": response}))
                            .await;
                    }
                    Some("result") => {
                        seen.ended = true;
                        seen.result = Some(v);
                        return;
                    }
                    _ => {}
                }
            }
        })
        .await;
        seen
    }

    /// Closes stdin (the CLI exits after its last turn) and waits; kills it after 30 s.
    pub async fn close(mut self) {
        drop(self.stdin.take());
        if tokio::time::timeout(Duration::from_secs(30), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
    }
}
