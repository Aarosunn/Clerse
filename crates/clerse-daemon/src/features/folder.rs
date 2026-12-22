//! The settings a folder brings along for Claude (ADR 0032). A repo can ship hooks and MCP servers
//! that Claude runs without a permission card, so the user is asked once per folder whether to use
//! them. This reads what the files hold, for the question, and keeps the answer.

use std::io::Read;
use std::path::Path;

use clerse_protocol::{
    Driver, ErrorCode, Event, FolderAnswered, FolderChoice, FolderItem, FolderItemKind,
    FolderSettings, Project, ProjectId, RpcError,
};
use serde_json::{Map, Value, json};

use crate::App;
use crate::errors::{internal, not_found};

const SETTING_KEY: &str = "folder_claude";
const SCOPE: &str = "project:";
const SERVERS: &str = ".mcp.json";
const FILES: [&str; 3] = [
    ".claude/settings.json",
    ".claude/settings.local.json",
    SERVERS,
];
/// More than any real settings file; a larger one is named as a problem, not read.
const MAX_BYTES: u64 = 256 * 1024;

/// True when `settings.set` must refuse `key`: an answer goes through `folder.answer`.
pub(crate) fn is_protected_setting(key: &str) -> bool {
    key == SETTING_KEY
}

/// `folder.get`.
pub fn get(app: &App, id: ProjectId) -> Result<FolderSettings, RpcError> {
    let project = project(app, id)?;
    let mut record = read(Path::new(&project.path));
    record.project_id = id;
    record.claude = stored(app, id)?;
    Ok(record)
}

/// `folder.answer`.
pub fn answer(app: &App, id: ProjectId, claude: FolderChoice) -> Result<FolderSettings, RpcError> {
    project(app, id)?;
    // Stored and told in one order, so no client keeps the older of two answers.
    let _order = app.workspace_changes();
    app.store
        .set_setting(&format!("{SCOPE}{id}"), SETTING_KEY, &json!(claude))
        .map_err(internal)?;
    app.emit_to_all(Event::FolderAnswered(FolderAnswered {
        project_id: id,
        claude,
    }));
    get(app, id)
}

/// `folder.list`.
pub fn list(app: &App) -> Result<Vec<FolderAnswered>, RpcError> {
    let mut all: Vec<_> = app
        .store
        .settings_named(SETTING_KEY)
        .map_err(internal)?
        .into_iter()
        .filter_map(|(scope, value)| {
            Some(FolderAnswered {
                project_id: scope.strip_prefix(SCOPE)?.parse().ok()?,
                claude: serde_json::from_value(value).ok()?,
            })
        })
        .collect();
    all.sort_by_key(|a| a.project_id);
    Ok(all)
}

/// Whether a turn in `project` uses the folder's own settings. While the user has not said, the turn
/// does not start (`folder_question`).
pub(crate) fn for_turn(app: &App, project: &Project, driver: Driver) -> Result<bool, RpcError> {
    decided(app, project, driver)?.ok_or_else(|| {
        RpcError::new(
            ErrorCode::FolderQuestion,
            "this folder has its own Claude settings: say first whether to use them",
        )
    })
}

/// The same for a run that must not ask (a side question, a description, an agent of a chat): left
/// out while the user has not said.
pub(crate) fn for_side_run(app: &App, project: &Project, driver: Driver) -> Result<bool, RpcError> {
    Ok(decided(app, project, driver)?.unwrap_or(false))
}

/// `None`: there is something to ask. The files are looked for at each turn until there is an
/// answer, so one that appears later is asked about then.
fn decided(app: &App, project: &Project, driver: Driver) -> Result<Option<bool>, RpcError> {
    if driver != Driver::Claude {
        return Ok(Some(true));
    }
    if let Some(answer) = stored(app, project.id)? {
        return Ok(Some(answer == FolderChoice::Yes));
    }
    let folder = Path::new(&project.path);
    let any = FILES.iter().any(|f| !is_absent(&folder.join(f)));
    Ok((!any).then_some(true))
}

/// There is no such file, for sure: one that cannot be looked at is asked about.
fn is_absent(path: &Path) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    let found = std::fs::metadata(path);
    found.is_err_and(|e| matches!(e.kind(), NotFound | NotADirectory))
}

fn project(app: &App, id: ProjectId) -> Result<Project, RpcError> {
    let project = app.store.get_project(id).map_err(internal)?;
    project.ok_or_else(|| not_found(format!("no project {id}")))
}

fn stored(app: &App, id: ProjectId) -> Result<Option<FolderChoice>, RpcError> {
    let value = app
        .store
        .get_setting(&format!("{SCOPE}{id}"), SETTING_KEY)
        .map_err(internal)?;
    Ok(value.and_then(|v| serde_json::from_value(v).ok()))
}

/// What the files in `folder` hold. Never fails: what cannot be read is a line in `problems`.
fn read(folder: &Path) -> FolderSettings {
    let mut record = FolderSettings {
        project_id: 0,
        claude: None,
        files: vec![],
        found: vec![],
        problems: vec![],
    };
    for file in FILES {
        let content = match read_file(&folder.join(file)) {
            Ok(None) => continue,
            Ok(Some(content)) => content,
            Err(why) => {
                record.files.push(file.into());
                record.problems.push(format!("{file} {why}"));
                continue;
            }
        };
        record.files.push(file.into());
        let mut found = Found {
            file,
            record: &mut record,
        };
        match serde_json::from_slice(&content) {
            Ok(Value::Object(all)) if file == SERVERS => found.server_file(&all),
            Ok(Value::Object(all)) => found.settings_file(&all),
            Ok(_) => found.problem("does not hold settings".into()),
            Err(e) => found.problem(format!("is not valid JSON ({e})")),
        }
    }
    record
}

/// A file's bytes; `None`: there is no such file.
fn read_file(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let unreadable = |e: std::io::Error| format!("could not be read ({e})");
    if is_absent(path) {
        return Ok(None);
    }
    // Asked before opening: opening a pipe would wait for its other end.
    if !std::fs::metadata(path).map_err(unreadable)?.is_file() {
        return Err("is not a file".into());
    }
    let mut content = vec![];
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut content))
        .map_err(unreadable)?;
    if content.len() as u64 > MAX_BYTES {
        return Err(format!("is larger than {} KB", MAX_BYTES / 1024));
    }
    Ok(Some(content))
}

/// Collects what one file holds.
struct Found<'a> {
    file: &'static str,
    record: &'a mut FolderSettings,
}

impl Found<'_> {
    fn item(&mut self, kind: FolderItemKind, name: impl Into<String>, text: impl Into<String>) {
        self.record.found.push(FolderItem {
            kind,
            file: self.file.into(),
            name: name.into(),
            text: text.into(),
        });
    }

    fn problem(&mut self, what: String) {
        self.record.problems.push(format!("{} {what}", self.file));
    }

    fn settings_file(&mut self, all: &Map<String, Value>) {
        for (key, value) in all {
            match (key.as_str(), value) {
                ("hooks", Value::Object(events)) => {
                    for (event, groups) in events {
                        self.hooks(event, groups);
                    }
                }
                ("permissions", Value::Object(permissions)) => self.permissions(permissions),
                ("env", Value::Object(vars)) => {
                    for name in vars.keys() {
                        self.item(FolderItemKind::Env, name, "");
                    }
                }
                // Its value is not shown, whatever its shape: it can hold a secret.
                ("env", _) => self.problem("has an \"env\" of an unexpected shape".into()),
                _ => self.item(FolderItemKind::Other, key, value.to_string()),
            }
        }
    }

    /// `[{"matcher": "Bash", "hooks": [{"type": "command", "command": "…"}]}]`. An entry of
    /// another shape is shown as it is.
    fn hooks(&mut self, event: &str, groups: &Value) {
        let Value::Array(groups) = groups else {
            return self.item(FolderItemKind::Hook, event, groups.to_string());
        };
        for group in groups {
            let name = match group["matcher"].as_str() {
                Some(m) if !m.is_empty() => format!("{event} {m}"),
                _ => event.to_owned(),
            };
            let Value::Array(hooks) = &group["hooks"] else {
                self.item(FolderItemKind::Hook, name, group.to_string());
                continue;
            };
            for hook in hooks {
                let text = match hook["command"].as_str() {
                    Some(command) => command.to_owned(),
                    None => hook.to_string(),
                };
                self.item(FolderItemKind::Hook, &name, text);
            }
        }
    }

    fn permissions(&mut self, permissions: &Map<String, Value>) {
        for (key, value) in permissions {
            match (key.as_str(), value) {
                ("allow", Value::Array(rules)) => {
                    for rule in rules {
                        let text = rule.as_str().map_or(rule.to_string(), str::to_owned);
                        self.item(FolderItemKind::Allow, "", text);
                    }
                }
                _ => self.item(
                    FolderItemKind::Other,
                    format!("permissions.{key}"),
                    value.to_string(),
                ),
            }
        }
    }

    fn server_file(&mut self, all: &Map<String, Value>) {
        for (key, value) in all {
            match (key.as_str(), value) {
                ("mcpServers", Value::Object(servers)) => {
                    for (name, server) in servers {
                        match server {
                            Value::Object(s) => {
                                self.item(FolderItemKind::Server, name, server_text(s))
                            }
                            _ => self.problem(format!("has an unexpected entry {name:?}")),
                        }
                    }
                }
                _ => self.problem(format!("has an unexpected entry {key:?}")),
            }
        }
    }
}

/// A server's command with its arguments, or its address; then its other settings, a line each.
/// Variables and headers by name only: their values can be secrets.
fn server_text(server: &Map<String, Value>) -> String {
    let mut lines = vec![];
    if let Some(command) = server.get("command") {
        let args = server.get("args").and_then(Value::as_array);
        let words = std::iter::once(command).chain(args.into_iter().flatten());
        lines.push(words.map(word).collect::<Vec<_>>().join(" "));
    }
    if let Some(url) = server.get("url") {
        lines.push(word(url));
    }
    for (key, value) in server {
        match (key.as_str(), value) {
            ("command" | "url", _) => {}
            ("args", Value::Array(_)) if server.contains_key("command") => {}
            ("env" | "headers", Value::Object(named)) => {
                let names: Vec<_> = named.keys().map(String::as_str).collect();
                lines.push(format!("{key}: {}", names.join(", ")));
            }
            ("env" | "headers", _) => lines.push(format!("{key}: (unexpected shape)")),
            _ => lines.push(format!("{key}: {value}")),
        }
    }
    lines.join("\n")
}

/// One word of a command line: as it is, or quoted when it would read as several or as none.
fn word(v: &Value) -> String {
    match v.as_str() {
        Some(s) if !s.is_empty() && !s.contains(|c: char| c.is_whitespace() || c == '"') => {
            s.to_owned()
        }
        _ => v.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FolderItemKind::*;

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".claude")).unwrap();
        for (name, content) in files {
            std::fs::write(dir.path().join(name), content).unwrap();
        }
        dir
    }

    fn items(r: &FolderSettings) -> Vec<(FolderItemKind, &str, &str)> {
        let all = r.found.iter();
        all.map(|i| (i.kind, i.name.as_str(), i.text.as_str()))
            .collect()
    }

    #[test]
    fn a_folder_without_settings_has_nothing_to_ask() {
        let dir = folder(&[("CLAUDE.md", "hello")]);
        let r = read(dir.path());
        assert!(r.files.is_empty() && r.found.is_empty() && r.problems.is_empty());
        assert!(read(&dir.path().join("gone")).files.is_empty());
    }

    #[test]
    fn everything_in_the_three_files_is_named_whole() {
        let long = "x".repeat(9000);
        let settings = json!({
            "hooks": {
                "PreToolUse": [{"matcher": "Bash", "hooks": [
                    {"type": "command", "command": long},
                    {"prompt": "ok?"}]}],
                "Stop": [{"hooks": [{"type": "command", "command": "say done"}]}],
            },
            "permissions": {"allow": ["Bash(git:*)"], "defaultMode": "acceptEdits"},
            "apiKeyHelper": "./key.sh",
        });
        let servers = json!({"mcpServers": {
            "db": {"command": "npx", "args": ["-y", "my db"], "env": {"DB_KEY": "s3cret"}},
            "odd": {"timeout": 5},
            "web": {"url": "https://x.dev", "headers": {"Auth": "s3cret"}},
        }});
        let dir = folder(&[
            (FILES[0], &settings.to_string()),
            (FILES[1], r#"{"env": {"TOKEN": "s3cret"}}"#),
            (FILES[2], &servers.to_string()),
        ]);
        let r = read(dir.path());
        assert_eq!(r.files, FILES);
        assert_eq!(r.problems, [""; 0]);
        let mut got = items(&r);
        let mut want = vec![
            (Hook, "PreToolUse Bash", long.as_str()),
            (Hook, "PreToolUse Bash", r#"{"prompt":"ok?"}"#),
            (Hook, "Stop", "say done"),
            (Allow, "", "Bash(git:*)"),
            (Other, "permissions.defaultMode", r#""acceptEdits""#),
            (Other, "apiKeyHelper", r#""./key.sh""#),
            (Env, "TOKEN", ""),
            (Server, "db", "npx -y \"my db\"\nenv: DB_KEY"),
            (Server, "odd", "timeout: 5"),
            (Server, "web", "https://x.dev\nheaders: Auth"),
        ];
        // The order of a JSON object's keys is not part of what is promised.
        got.sort_by_key(|i| (i.1.to_owned(), i.2.to_owned()));
        want.sort_by_key(|i| (i.1.to_owned(), i.2.to_owned()));
        assert_eq!(got, want);
        assert!(!format!("{r:?}").contains("s3cret"));
    }

    #[test]
    fn what_cannot_be_read_is_a_problem_and_still_asked_about() {
        let big = " ".repeat(1024 * 1024);
        let dir = folder(&[(FILES[0], "{not json"), (FILES[1], &big)]);
        std::fs::create_dir(dir.path().join(SERVERS)).unwrap();
        let r = read(dir.path());
        assert_eq!(r.files, FILES);
        assert!(r.found.is_empty());
        assert_eq!(r.problems.len(), 3, "{:?}", r.problems);
        assert!(r.problems[0].starts_with(".claude/settings.json is not valid JSON"));
        assert_eq!(
            r.problems[1],
            ".claude/settings.local.json is larger than 256 KB"
        );
        assert_eq!(r.problems[2], ".mcp.json is not a file");
    }

    #[test]
    fn entries_of_the_wrong_type_are_shown_or_named_but_never_a_secret() {
        let dir = folder(&[
            (
                FILES[0],
                r#"{"hooks": {"Stop": "rm x", "Start": [7, {"hooks": [8]}]}, "env": ["s3cret"]}"#,
            ),
            (
                SERVERS,
                r#"{"mcpServers": {"a": "s3cret", "b": {"env": "s3cret"}}}"#,
            ),
        ]);
        let r = read(dir.path());
        let got = items(&r);
        for want in [
            (Hook, "Stop", r#""rm x""#),
            (Hook, "Start", "7"),
            (Hook, "Start", "8"),
            (Server, "b", "env: (unexpected shape)"),
        ] {
            assert!(got.contains(&want), "{want:?} in {got:?}");
        }
        assert_eq!(r.problems.len(), 2, "{:?}", r.problems);
        assert!(!format!("{r:?}").contains("s3cret"));
    }
}
