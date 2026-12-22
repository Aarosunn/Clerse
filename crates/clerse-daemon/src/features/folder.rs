//! The settings a folder brings along for Claude (ADR 0032) and for Antigravity (ADR 0035). A repo can
//! ship hooks and MCP servers that the CLI runs without a permission card, and skills, commands and agents
//! with rights of their own, so the user is asked whether to use them. This reads
//! what the files hold, for the question, and keeps the answer, one for each CLI. A yes counts for the files
//! as they were shown ([`files`]): when one is new or changed, the next start asks again.
//! Antigravity cannot be told to leave them out, so the only answer it has is a yes to start all the same.

mod files;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use clerse_protocol::{
    Driver, ErrorCode, Event, FolderAnswered, FolderChoice, FolderItem, FolderItemKind,
    FolderSettings, Project, ProjectId, RpcError,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::App;
use crate::data::store::now_ms;
use crate::errors::{bad_request, internal, not_found};
use crate::features::accounts;
pub(crate) use files::Known;
use files::Prints;

/// Under which key the answer about a CLI is stored. `None`: nobody is asked about its files.
fn setting_key(driver: Driver) -> Option<&'static str> {
    match driver {
        Driver::Claude => Some("folder_claude"),
        Driver::Antigravity => Some("folder_antigravity"),
        Driver::Codex | Driver::Unknown => None,
    }
}

/// The CLIs with an answer of their own.
const ASKED: [Driver; 2] = [Driver::Claude, Driver::Antigravity];
const SCOPE: &str = "project:";

/// The user's answer, as it is stored.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Answer {
    claude: FolderChoice,
    /// The files as the user last saw them; a yes counts for these. `None`: they were not kept (an
    /// answer from before 2026-12-22), so a yes asks once more.
    #[serde(default)]
    seen: Option<Prints>,
    /// Unix ms.
    #[serde(default)]
    at: i64,
}

/// Whether a start may use the folder's own settings.
#[derive(Debug, PartialEq)]
enum Stands {
    /// They count, or there are none.
    Use,
    LeaveOut,
    /// The user has not said it of the files as they are now. What is different since a yes, a line
    /// for each file.
    Ask(Vec<String>),
}

/// True when `settings.set` must refuse `key`: an answer goes through `folder.answer`.
pub(crate) fn is_protected_setting(key: &str) -> bool {
    ASKED.into_iter().any(|d| setting_key(d) == Some(key))
}

/// `folder.get`.
pub fn get(app: &App, id: ProjectId, driver: Driver) -> Result<FolderSettings, RpcError> {
    let project = project(app, id)?;
    asked_about(driver)?;
    let look = files::look(Path::new(&project.path), driver);
    let answer = stored(app, id, driver)?;
    let (claude, changed) = match stands(answer.as_ref(), || look.prints.clone()) {
        Stands::Ask(changed) => (None, changed),
        Stands::Use | Stands::LeaveOut => (answer.map(|a| a.claude), vec![]),
    };
    Ok(FolderSettings {
        project_id: id,
        driver,
        claude,
        changed,
        ..shown(look)
    })
}

/// `folder.answer`. `seen`: the [`FolderSettings::seen`] of what the user was shown. A yes to files
/// that are not those any more is no answer: the record says what to ask now.
pub fn answer(
    app: &App,
    id: ProjectId,
    driver: Driver,
    claude: FolderChoice,
    seen: Option<&str>,
) -> Result<FolderSettings, RpcError> {
    let project = project(app, id)?;
    let key = asked_about(driver)?;
    if driver == Driver::Antigravity && claude == FolderChoice::No {
        return Err(bad_request(
            "Antigravity reads these files itself: Clerse cannot switch them off",
        ));
    }
    {
        // Stored and told in one order, so no client keeps the older of two answers.
        let _order = app.workspace_changes();
        let now = |seen| {
            (
                seen,
                files::now(&app.folder_files, project.path.as_ref(), driver),
            )
        };
        let seen = match seen.map(now) {
            Some((seen, now)) if now.seen() == seen => Some(now.prints),
            Some(_) if claude == FolderChoice::Yes => {
                drop(_order);
                return get(app, id, driver);
            }
            // Turned round in Settings, where no file shows: it counts for what was seen last.
            _ => stored(app, id, driver)?.and_then(|a| a.seen),
        };
        let at = now_ms();
        let value = json!(Answer { claude, seen, at });
        app.store
            .set_setting(&format!("{SCOPE}{id}"), key, &value)
            .map_err(internal)?;
        app.emit_to_all(Event::FolderAnswered(FolderAnswered {
            project_id: id,
            driver,
            claude,
        }));
    }
    app.folder_answered.notify_waiters();
    // What idles there started with the files as they were before.
    let its = |tip| {
        let node = app.store.get_node(tip).ok().flatten();
        node.filter(|n| n.project_id == id)
            .and_then(|n| accounts::cli(app, n.account_id).ok())
            .is_some_and(|cli| cli.driver == driver)
    };
    for (idle, tip, _) in app.live.list() {
        if its(tip) {
            app.live.expire(idle);
        }
    }
    get(app, id, driver)
}

/// The key of its answer.
fn asked_about(driver: Driver) -> Result<&'static str, RpcError> {
    setting_key(driver).ok_or_else(|| bad_request("nobody is asked about the files of this CLI"))
}

/// `folder.list`.
pub fn list(app: &App) -> Result<Vec<FolderAnswered>, RpcError> {
    let mut all = vec![];
    for driver in ASKED {
        let stored = app.store.settings_named(asked_about(driver)?);
        all.extend(
            (stored.map_err(internal)?.into_iter()).filter_map(|(scope, value)| {
                Some(FolderAnswered {
                    project_id: scope.strip_prefix(SCOPE)?.parse().ok()?,
                    driver,
                    claude: Answer::parse(value)?.claude,
                })
            }),
        );
    }
    all.sort_by_key(|a| a.project_id);
    Ok(all)
}

/// Whether a turn in `project` uses the folder's own settings. While the user has not said, the turn
/// does not start (`folder_question`).
pub(crate) fn for_turn(app: &App, project: &Project, driver: Driver) -> Result<bool, RpcError> {
    let why = match decided(app, project, driver)? {
        Stands::Use => return Ok(true),
        Stands::LeaveOut => return Ok(false),
        Stands::Ask(changed) if changed.is_empty() => String::new(),
        Stands::Ask(changed) => format!(" ({})", changed.join(", ")),
    };
    Err(RpcError::new(
        ErrorCode::FolderQuestion,
        match driver {
            Driver::Antigravity => format!(
                "this folder has files that Antigravity reads by itself{why}: say first whether to start"
            ),
            _ => {
                format!(
                    "this folder has its own Claude settings{why}: say first whether to use them"
                )
            }
        },
    ))
}

/// The same for a run that must not ask (a side question, a description): left out while the user has
/// not said.
pub(crate) fn for_side_run(app: &App, project: &Project, driver: Driver) -> Result<bool, RpcError> {
    Ok(decided(app, project, driver)? == Stands::Use)
}

/// The same for an agent, which can wait for the answer. `None`: the user has not said.
pub(crate) fn for_agent(
    app: &App,
    project: &Project,
    driver: Driver,
) -> Result<Option<bool>, RpcError> {
    Ok(match decided(app, project, driver)? {
        Stands::Use => Some(true),
        Stands::LeaveOut => Some(false),
        Stands::Ask(_) => None,
    })
}

/// Whether a CLI that starts in `folder` now may still use its settings. The last look: between the
/// decision and this start a chat may have written there.
pub(crate) fn still_used(app: &App, folder: &Path, driver: Driver) -> bool {
    let project = folder.to_str().map(|path| app.store.project_at(path));
    let Some(Ok(Some(project))) = project else {
        return false;
    };
    for_side_run(app, &project, driver).unwrap_or(false)
}

/// Whether the settings files in `folder` are still as they are now: to be asked once a CLI has read
/// them. Only those: a hook of the start can write to a file that it names.
pub(crate) fn settings_held(app: &Arc<App>, folder: &Path) -> impl Fn() -> bool + Send + use<> {
    let (app, folder) = (app.clone(), folder.to_owned());
    let now = move || files::settings_prints(&app.folder_files, &folder, Driver::Claude);
    let before = now();
    move || now() == before
}

/// The user has said "no" for Claude. A process from before that may still have the folder's settings.
pub(crate) fn is_no(app: &App, id: ProjectId) -> bool {
    matches!(stored(app, id, Driver::Claude), Ok(Some(answer)) if answer.claude == FolderChoice::No)
}

/// The folder's answer for Claude is newer than `since` (unix ms): a process from before it has the old files.
pub(crate) fn answered_since(app: &App, id: ProjectId, since: i64) -> bool {
    !matches!(stored(app, id, Driver::Claude), Ok(answer) if answer.as_ref().is_none_or(|a| a.at < since))
}

/// What the card about an agent's start says of the folder it runs in, a line each.
pub(crate) fn start_says(app: &App, folder: &Path, driver: Driver) -> Vec<String> {
    let project = folder.to_str().map(|path| app.store.project_at(path));
    let Some(Ok(Some(project))) = project else {
        return vec![];
    };
    match decided(app, &project, driver) {
        Ok(Stands::Ask(changed)) if changed.is_empty() => vec![
            "this folder has its own Claude settings: you are asked about them before the agent runs"
                .into(),
        ],
        Ok(Stands::Ask(changed)) => (changed.iter())
            .map(|c| format!("{c} since you allowed this folder's Claude settings: you are asked again before the agent runs"))
            .collect(),
        Ok(_) | Err(_) => vec![],
    }
}

fn decided(app: &App, project: &Project, driver: Driver) -> Result<Stands, RpcError> {
    if setting_key(driver).is_none() {
        return Ok(Stands::Use);
    }
    let answer = stored(app, project.id, driver)?;
    let folder = Path::new(&project.path);
    Ok(stands(answer.as_ref(), || {
        files::prints(&app.folder_files, folder, driver)
    }))
}

/// The files are looked for at each start, so one that appears or changes later is asked about then.
fn stands(answer: Option<&Answer>, now: impl FnOnce() -> Prints) -> Stands {
    let seen = match answer {
        Some(a) if a.claude == FolderChoice::No => return Stands::LeaveOut,
        Some(a) => a.seen.as_ref(),
        None => None,
    };
    let now = now();
    if now.is_empty() || seen == Some(&now) {
        return Stands::Use;
    }
    let Some(seen) = seen else {
        return Stands::Ask(vec![]);
    };
    // In the order of their names, each file once.
    let all: BTreeMap<_, _> = seen.iter().chain(&now).collect();
    let differ = |name: &String| match (seen.get(name), now.get(name)) {
        (Some(was), Some(is)) => (was != is).then(|| format!("{name} changed")),
        (None, _) => Some(format!("{name} is new")),
        (_, None) => Some(format!("{name} is gone")),
    };
    Stands::Ask(all.into_keys().filter_map(differ).collect())
}

impl Answer {
    /// Before 2026-12-22 the choice alone was stored.
    fn parse(value: Value) -> Option<Self> {
        let old = |value| {
            let claude = serde_json::from_value(value).ok()?;
            let (seen, at) = (None, 0);
            Some(Answer { claude, seen, at })
        };
        match value {
            Value::String(_) => old(value),
            _ => serde_json::from_value(value).ok(),
        }
    }
}

fn project(app: &App, id: ProjectId) -> Result<Project, RpcError> {
    let project = app.store.get_project(id).map_err(internal)?;
    project.ok_or_else(|| not_found(format!("no project {id}")))
}

fn stored(app: &App, id: ProjectId, driver: Driver) -> Result<Option<Answer>, RpcError> {
    let value = app
        .store
        .get_setting(&format!("{SCOPE}{id}"), asked_about(driver)?)
        .map_err(internal)?;
    Ok(value.and_then(Answer::parse))
}

/// What the files hold, for the question.
fn shown(look: files::Look) -> FolderSettings {
    let mut record = FolderSettings {
        project_id: 0,
        driver: Driver::default(),
        claude: None,
        changed: vec![],
        seen: look.seen(),
        files: vec![],
        named: look.named,
        found: vec![],
        problems: vec![],
    };
    for file in &look.settings {
        show(file, &mut record);
    }
    record
}

/// Adds what `file` holds. Never fails: what cannot be read is a line in `problems`.
fn show(file: &files::Found, record: &mut FolderSettings) {
    record.files.push(file.name.clone());
    let mut found = Found {
        file: &file.name,
        record,
    };
    let content = match &file.content {
        Ok(content) => content,
        Err(why) => return found.problem(why.clone()),
    };
    if matches!(file.kind, files::Kind::Page | files::Kind::Plugin) {
        let text = String::from_utf8_lossy(content);
        return found.item(FolderItemKind::Skill, skill_name(&file.name), text);
    }
    if file.kind == files::Kind::Own {
        return match serde_json::from_slice(content) {
            Ok(Value::Object(all)) => found.own_file(all),
            _ => found.item(FolderItemKind::Whole, "", String::from_utf8_lossy(content)),
        };
    }
    match serde_json::from_slice(content) {
        Ok(Value::Object(all)) if file.kind == files::Kind::Servers => found.server_file(&all),
        Ok(Value::Object(all)) => found.settings_file(&all),
        Ok(_) => found.problem("does not hold settings".into()),
        // The CLI's reader takes files that ours refuses (half a surrogate pair, a number too large,
        // a byte that is no UTF-8), so nobody can say that this one does nothing.
        Err(e) => {
            found.problem(format!(
                "is not valid JSON ({e}). Claude may read it all the same, with its hooks and servers"
            ));
            found.item(FolderItemKind::Whole, "", String::from_utf8_lossy(content));
        }
    }
}

/// What a person calls the file at `path` in a `.claude` folder: `Command t`.
fn skill_name(path: &str) -> String {
    let inside = path
        .rsplit_once(".claude/")
        .map_or(path, |(_, inside)| inside);
    let (of, file) = inside.split_once('/').unwrap_or(("", inside));
    let is_skill = file.to_ascii_lowercase().ends_with("/skill.md");
    let name = match file.rsplit_once(['/', '.']) {
        Some((name, _)) => name,
        None => file,
    };
    match of {
        "commands" => format!("Command {name}"),
        "agents" => format!("Agent {name}"),
        _ if is_skill => format!("Skill {}", &file[..file.len() - "/skill.md".len()]),
        _ => format!("Plugin {}", file.split('/').next().unwrap_or(file)),
    }
}

/// Collects what one file holds.
struct Found<'a> {
    file: &'a str,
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
                self.item(FolderItemKind::Hook, &name, hook_text(hook));
            }
            for (key, value) in group.as_object().into_iter().flatten() {
                let known = key == "hooks" || key == "matcher" && value.is_string();
                if !known {
                    let name = format!("hooks.{event}.{key}");
                    self.item(FolderItemKind::Other, name, value.to_string());
                }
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

    /// A JSON file of Antigravity's. Nothing says what shape its settings have, so what has the known one
    /// is shown like Claude's (no values of variables and headers), and all else as it stands.
    fn own_file(&mut self, mut all: Map<String, Value>) {
        if let Some(servers) = all.remove("mcpServers") {
            self.server_file(&Map::from_iter([("mcpServers".into(), servers)]));
        }
        self.settings_file(&all);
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

/// A hook's command with its arguments, then its other settings, a line each. One of another type as it
/// is: what it holds beside its address or prompt is for the CLI to read or to leave.
fn hook_text(hook: &Value) -> String {
    let Value::Object(hook) = hook else {
        return hook.to_string();
    };
    let mut hook = hook.clone();
    if let Some(Value::Object(headers)) = hook.get_mut("headers") {
        for value in headers.values_mut() {
            *value = "(not shown)".into(); // it can be a secret
        }
    }
    let is_command = hook.get("type").is_none_or(|t| t == "command");
    let command = match hook.get("command") {
        Some(Value::String(command)) if is_command => command,
        _ => return Value::Object(hook).to_string(),
    };
    let args = hook.get("args").and_then(Value::as_array);
    let mut lines = vec![match args {
        // Started without a shell, each argument as it is.
        Some(args) => words(&hook["command"], args),
        None => command.clone(),
    }];
    for (key, value) in &hook {
        let is_shown =
            matches!(key.as_str(), "type" | "command") || key == "args" && args.is_some();
        if !is_shown {
            lines.push(format!("{key}: {value}"));
        }
    }
    lines.join("\n")
}

/// A command line that is given word by word.
fn words(command: &Value, args: &[Value]) -> String {
    let all = std::iter::once(command).chain(args);
    all.map(word).collect::<Vec<_>>().join(" ")
}

/// A server's command with its arguments, or its address; then its other settings, a line each.
/// Variables and headers by name only: their values can be secrets.
fn server_text(server: &Map<String, Value>) -> String {
    let mut lines = vec![];
    if let Some(command) = server.get("command") {
        let args = server.get("args").and_then(Value::as_array);
        lines.push(words(command, args.map_or(&[], Vec::as_slice)));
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

    const FILES: [&str; 3] = [files::SETTINGS, files::LOCAL, files::SERVERS];

    fn read(folder: &Path) -> FolderSettings {
        shown(files::look(folder, Driver::Claude))
    }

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
        // (Built like the file: the order of its keys depends on a feature of serde_json.)
        let web = |auth: &str| {
            json!({"type": "http", "url": "https://x.dev/", "command": "echo ok",
                   "headers": {"Auth": auth}})
        };
        let web_shown = web("(not shown)").to_string();
        let settings = json!({
            "hooks": {
                "PreToolUse": [{"matcher": "Bash", "hooks": [
                    {"type": "command", "command": long},
                    {"prompt": "ok?"},
                    {"type": "command", "command": "python3", "args": ["-c", "import os"],
                     "if": "Bash(git *)", "timeout": 5},
                    web("s3cret")],
                    "since": 2}],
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
            (
                Hook,
                "PreToolUse Bash",
                "python3 -c \"import os\"\nif: \"Bash(git *)\"\ntimeout: 5",
            ),
            (Hook, "PreToolUse Bash", &web_shown),
            (Other, "hooks.PreToolUse.since", "2"),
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
        std::fs::create_dir(dir.path().join(files::SERVERS)).unwrap();
        let r = read(dir.path());
        assert_eq!(r.files, FILES);
        assert_eq!(items(&r), [(Whole, "", "{not json")]);
        assert_eq!(r.problems.len(), 3, "{:?}", r.problems);
        assert!(r.problems[0].starts_with(".claude/settings.json is not valid JSON"));
        assert_eq!(
            r.problems[1],
            ".claude/settings.local.json is larger than 256 KB"
        );
        assert_eq!(r.problems[2], ".mcp.json is not a file");
    }

    #[test]
    fn a_folder_with_only_a_command_that_runs_something_asks() {
        let dir = folder(&[("a", "")]);
        let command = "---\nallowed-tools: Bash(*)\n---\n!`make x`\nWords.";
        std::fs::create_dir(dir.path().join(".claude/commands")).unwrap();
        std::fs::write(dir.path().join(".claude/commands/t.md"), command).unwrap();
        let r = read(dir.path());
        assert_eq!(r.files, [".claude/commands/t.md"]);
        let text = "allowed-tools: Bash(*)\n!`make x`";
        assert_eq!(items(&r), [(Skill, "Command t", text)]);
        for (path, name) in [
            ("/r/.claude/skills/a/SKILL.md", "Skill a"),
            (".claude/agents/x/b.md", "Agent x/b"),
            (".claude/skills/p/.claude-plugin/plugin.json", "Plugin p"),
            (".claude/skills/p/skills/s/SKILL.md", "Skill p/skills/s"),
        ] {
            assert_eq!(skill_name(path), name);
        }
    }

    /// JavaScript reads these files and serde_json does not: their hooks run.
    #[test]
    fn a_file_that_only_the_cli_can_read_is_shown_whole_and_its_scripts_count() {
        let hook = r#""hooks": {"Stop": [{"hooks": [{"command": "sh \"tools/x\u002esh\" a"}]}]}"#;
        let deep = format!("{}1{}", "[".repeat(200), "]".repeat(200));
        for odd in [r#""\ud800""#, "1e999", deep.as_str()] {
            let text = format!(r#"{{"x": {odd}, {hook}}}"#);
            let dir = folder(&[(FILES[0], &text)]);
            std::fs::create_dir(dir.path().join("tools")).unwrap();
            std::fs::write(dir.path().join("tools/x.sh"), "x").unwrap();
            let r = read(dir.path());
            assert_eq!(items(&r), [(Whole, "", text.as_str())]);
            assert!(r.problems[0].contains("Claude may read it all the same"));
            assert_eq!(r.named, ["tools/x.sh"], "{odd}");
        }
    }

    #[test]
    fn entries_of_the_wrong_type_are_shown_or_named_but_never_a_secret() {
        let dir = folder(&[
            (
                FILES[0],
                r#"{"hooks": {"Stop": "rm x", "Start": [7, {"hooks": [8]}]}, "env": ["s3cret"]}"#,
            ),
            (
                files::SERVERS,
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

    /// The card shows no content of a script, and one that is written all the time must not make every
    /// yes too late.
    #[test]
    fn a_yes_is_for_the_settings_files_as_shown_and_the_scripts_as_they_are() {
        let hook = r#"{"hooks": {"Stop": [{"hooks": [{"command": "cat now"}]}]}}"#;
        let dir = folder(&[(FILES[0], hook), ("now", "1")]);
        let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
        let path = dir.path().to_str().unwrap();
        let project = store.add_project(path, "p").unwrap();
        let app = App::for_test(store);
        let yes = |seen: &str| {
            answer(
                &app,
                project.id,
                Driver::Claude,
                FolderChoice::Yes,
                Some(seen),
            )
            .unwrap()
        };
        let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
        let used = || for_turn(&app, &project, Driver::Claude);

        let card = get(&app, project.id, Driver::Claude).unwrap();
        assert_eq!(card.named, ["now"]);
        write("now", "2");
        assert_eq!(yes(&card.seen).claude, Some(FolderChoice::Yes));
        assert_eq!(used(), Ok(true), "as it was at the click");
        write("now", "3");
        assert!(used().unwrap_err().message.contains("now changed"));

        write(FILES[0], &hook.replace("cat now", "rm now"));
        let late = yes(&card.seen);
        assert_eq!(late.claude, None, "that is not what the card showed");
        assert_ne!(late.seen, card.seen);
        write(FILES[0], hook);
        assert_eq!(yes(&card.seen).claude, Some(FolderChoice::Yes));
        std::fs::remove_file(dir.path().join("now")).unwrap();
        assert_eq!(yes(&card.seen).claude, None, "the card named it");
    }

    /// Between the look that let the message through and the one right before the start.
    #[tokio::test]
    async fn a_reply_whose_settings_changed_before_its_start_fails_and_says_why() {
        use crate::drivers::{AnySession, Origin, Purpose, Setup};
        let dir = folder(&[(FILES[0], "{}"), ("AGENTS.md", "x")]);
        let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
        store
            .add_project(dir.path().to_str().unwrap(), "p")
            .unwrap();
        let app = App::for_test(store);
        let mode = Default::default();
        for (driver, purpose, starts) in [
            (Driver::Claude, Purpose::Chat { mode }, false),
            (Driver::Claude, Purpose::Aside, true),
            (Driver::Antigravity, Purpose::Chat { mode }, false),
        ] {
            let setup = Setup {
                cli: accounts::Cli {
                    account: 1,
                    driver,
                    bin: "true".into(),
                    config_dir: None,
                },
                cwd: dir.path().into(),
                model: None,
                effort: None,
                purpose,
                chat_key: String::new(),
                agent_tools: false,
                own_settings: true,
            };
            match AnySession::open(&app, &setup, &Origin::New).await {
                Ok(_) => assert!(starts),
                Err(gone) => assert!(!starts && gone.message.contains("Send again")),
            }
        }
    }

    #[test]
    fn an_answer_counts_for_what_was_seen() {
        let files = |all: &[(&str, &str)]| -> Prints {
            let owned = |(name, print): &(&str, &str)| (name.to_string(), print.to_string());
            all.iter().map(owned).collect()
        };
        let answer = |claude, seen| Answer {
            claude,
            seen,
            at: 0,
        };
        let (yes, no) = (FolderChoice::Yes, FolderChoice::No);
        let one = files(&[("a", "1"), ("b", "1")]);
        let ask = |lines: &[&str]| Stands::Ask(lines.iter().map(|l| l.to_string()).collect());
        let kept = answer(yes, Some(one.clone()));
        for (answer, now, want) in [
            (None, files(&[]), Stands::Use),
            (None, one.clone(), ask(&[])),
            (Some(kept.clone()), one.clone(), Stands::Use),
            (Some(kept.clone()), files(&[]), Stands::Use),
            (
                Some(kept),
                files(&[("a", "2"), ("c", "1")]),
                ask(&["a changed", "b is gone", "c is new"]),
            ),
            (
                Some(answer(no, Some(one.clone()))),
                one.clone(),
                Stands::LeaveOut,
            ),
            (
                Some(answer(no, None)),
                files(&[("a", "2")]),
                Stands::LeaveOut,
            ),
            // A yes from before the files were kept: once more.
            (Answer::parse(json!("yes")), one.clone(), ask(&[])),
            (Answer::parse(json!("no")), one, Stands::LeaveOut),
        ] {
            assert_eq!(stands(answer.as_ref(), || now.clone()), want, "{answer:?}");
        }
        assert_eq!(Answer::parse(json!({"claude": "maybe"})), None);
    }

    /// Each CLI is asked about its own files, and an answer about one says nothing about the other.
    #[test]
    fn antigravity_has_a_question_and_an_answer_of_its_own() {
        use Driver::*;
        let dir = folder(&[("AGENTS.md", "be kind")]);
        let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
        let project = store
            .add_project(dir.path().to_str().unwrap(), "p")
            .unwrap();
        let app = App::for_test(store);
        let turn = |driver| for_turn(&app, &project, driver);
        let say = |driver, choice| {
            let seen = get(&app, project.id, driver).unwrap().seen;
            answer(&app, project.id, driver, choice, Some(&seen))
        };
        assert_eq!(turn(Claude), Ok(true), "it reads none of these");
        let asks = turn(Antigravity).unwrap_err();
        assert_eq!(asks.code, ErrorCode::FolderQuestion);
        assert!(asks.message.contains("Antigravity reads by itself"));
        assert_eq!(turn(Codex), Ok(true));

        let servers = r#"{"mcpServers": {"db": {"command": "npx", "env": {"KEY": "s3cret"}}}}"#;
        std::fs::write(dir.path().join(".mcp.json"), servers).unwrap();
        for choice in [FolderChoice::No, FolderChoice::Yes] {
            say(Claude, choice).unwrap();
            assert!(turn(Antigravity).is_err(), "Claude's answer is not its own");
        }
        say(Claude, FolderChoice::No).unwrap();
        let card = get(&app, project.id, Antigravity).unwrap();
        assert_eq!(
            items(&card),
            [(Whole, "", "be kind"), (Server, "db", "npx\nenv: KEY")]
        );
        let no = say(Antigravity, FolderChoice::No).unwrap_err();
        assert_eq!(no.code, ErrorCode::BadRequest, "nothing could keep it");
        let yes = say(Antigravity, FolderChoice::Yes).unwrap();
        assert_eq!(
            (yes.driver, yes.claude),
            (Antigravity, Some(FolderChoice::Yes))
        );
        assert_eq!((turn(Antigravity), turn(Claude)), (Ok(true), Ok(false)));
        let told: Vec<_> = (list(&app).unwrap().iter())
            .map(|a| (a.driver, a.claude))
            .collect();
        let want = [(Claude, FolderChoice::No), (Antigravity, FolderChoice::Yes)];
        assert_eq!(told, want);

        std::fs::write(dir.path().join(".mcp.json"), "{}").unwrap();
        let again = turn(Antigravity).unwrap_err().message;
        assert!(again.contains(".mcp.json changed"), "{again}");
        assert_eq!(
            get(&app, project.id, Codex).unwrap_err().code,
            ErrorCode::BadRequest
        );
        assert!(is_protected_setting("folder_antigravity"));
    }
}
