//! The recorder: real `claude` stdout saved as `dev/fixtures/claude/<name>.ndjson` (its `README.md`: how,
//! and what each one is).

use crate::fixture::{Personal, findings, sanitize};
use crate::run::RealRun;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

const TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,\
ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion";

pub(crate) fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dev/fixtures/claude")
}

pub(crate) fn raw_dir() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("fixture-raw")
}

pub(crate) fn project(run: &RealRun) -> PathBuf {
    let dir = run.dir().join("proj");
    std::fs::create_dir_all(&dir).expect("create the capture's project dir");
    dir
}

pub(crate) fn save(run: &RealRun, n: u32, name: &str) -> Result<String, String> {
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

pub(crate) fn write_fixture(name: &str, raw: &str, project: &Path) -> Result<String, String> {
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

/// Keeps the CLI from reading a folder's settings again while it runs (ADR 0032).
fn held_settings() -> String {
    let no = json!({"type": "command", "command": "exit 2"});
    let hook = json!({"matcher": "*", "hooks": [no]});
    json!({"hooks": {"ConfigChange": [hook]}}).to_string()
}

const HOW_TO_DRAW: &str = include_str!("../../src/features/figures.md");

pub(crate) fn chat_args(mode: &str, model: &str) -> Vec<String> {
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
        "--append-system-prompt",
        HOW_TO_DRAW,
    ]
    .map(str::to_owned)
    .to_vec()
}

pub(crate) fn words(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    Some(v["event"]["delta"]["text"].as_str()?.to_owned())
}

#[derive(Debug, Default)]
pub(crate) struct DirectTurn {
    pub ended: bool,
    pub asked: Vec<String>,
    pub result: Option<Value>,
}

pub(crate) struct Direct {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
}

impl Direct {
    pub(crate) fn spawn(run: &RealRun, cwd: &Path, args: &[String]) -> Direct {
        Direct::start(run, cwd, args, None)
    }

    pub(crate) fn spawn_in(run: &RealRun, cwd: &Path, args: &[String], folder: &Path) -> Direct {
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

    pub(crate) async fn send(&mut self, content: impl Into<Value>) {
        let content = content.into();
        let line = json!({"type": "user", "message": {"role": "user", "content": content}});
        self.write(&line).await;
    }

    async fn write(&mut self, line: &Value) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        let mut text = line.to_string();
        text.push('\n');
        if let Err(e) = stdin.write_all(text.as_bytes()).await {
            eprintln!("real tier: cannot write to claude: {e}");
        }
    }

    pub(crate) async fn turn(&mut self, wait: Duration) -> DirectTurn {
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
                                "error": "not supported by Clerse"})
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

    pub(crate) async fn wrote(&mut self, bytes: usize, wait: Duration) -> bool {
        let mut seen = 0;
        let enough = async {
            while seen < bytes
                && let Ok(Some(line)) = self.lines.next_line().await
            {
                seen += words(&line).map_or(0, |text| text.len());
            }
        };
        tokio::time::timeout(wait, enough).await.is_ok() && seen >= bytes
    }

    pub(crate) async fn kill(mut self) {
        self.child.kill().await.expect("kill the run's claude");
    }

    pub(crate) async fn close(mut self) {
        drop(self.stdin.take());
        if tokio::time::timeout(Duration::from_secs(30), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
    }
}
