//! The settings a folder brings along for Claude (ADR 0032) and for Antigravity (ADR 0035). A repo can
//! ship hooks and MCP servers that the CLI runs without a permission card, and skills, commands and agents
//! with rights of their own, so the user is asked whether to use them. This reads
//! what the files hold, for the question, and keeps the answer, one for each CLI. A yes counts for the files
//! as they were shown ([`files`]): when one is new or changed, the next start asks again.
//! Antigravity cannot be told to leave them out, so the only answer it has is a yes to start all the same.

mod files;

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use clerse_protocol::{
    Driver, Event, FolderAnswered, FolderChoice, FolderItem, FolderItemKind, FolderSettings,
    Project, ProjectId, RpcError,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::App;
use crate::data::store::now_ms;
use crate::errors::{bad_request, internal, not_found};
use crate::features::accounts;
pub(crate) use files::Known;
use files::{Look, Prints};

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
/// In ms. A file that is asked about twice within it is one that is written all the time, and such a file
/// is not asked about for as long.
const DAY: i64 = 24 * 60 * 60 * 1000;
/// Why a card is shown again, behind a file's name. What such a yes counts for has to stand there.
const AGAIN: &str = "changed again. After a yes its changes are not asked about for a day";
const LATE: &str =
    "changed while this card was up. After a yes its changes are not asked about for a day";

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
    /// Files that the settings name, which this yes was asked about because they had changed.
    #[serde(default)]
    changed: BTreeSet<String>,
    /// Such files that may change without a question, as a card said, and until when (unix ms).
    #[serde(default)]
    free_until: BTreeMap<String, i64>,
}

/// What [`FolderSettings::seen`] says of a card. A client only gives it back.
#[derive(Serialize, Deserialize, Default)]
struct Card {
    /// [`Look::shown`].
    shown: String,
    /// [`Look::named_prints`].
    named: Prints,
    /// Files of which it says that they may change after a yes ([`Answer::free_until`]).
    told: BTreeSet<String>,
}

impl Card {
    /// The files it names that are not as they were, and of which neither it nor the last answer says
    /// that they may change.
    fn late(&self, now: &Look, answer: Option<&Answer>) -> BTreeSet<String> {
        let now = now.named_prints();
        let may = |n: &String| self.told.contains(n) || answer.is_some_and(|a| a.lets_change(n));
        let all = self.named.keys().chain(now.keys());
        all.filter(|n| self.named.get(*n) != now.get(*n) && !may(n))
            .cloned()
            .collect()
    }
}

/// Whether a start may use the folder's own settings.
#[derive(Debug, PartialEq)]
enum Stands {
    /// They count, or there are none.
    Use,
    LeaveOut,
    /// The user has not said it of the files as they are now. What is different since a yes, by file.
    Ask(BTreeMap<String, &'static str>),
}

fn lines(changed: &BTreeMap<String, &'static str>) -> Vec<String> {
    let line = |(name, how): (&String, &&str)| format!("{name} {how}");
    changed.iter().map(line).collect()
}

/// True when `settings.set` must refuse `key`: an answer goes through `folder.answer`.
pub(crate) fn is_protected_setting(key: &str) -> bool {
    ASKED.into_iter().any(|d| setting_key(d) == Some(key))
}

/// `folder.get`.
pub fn get(app: &App, id: ProjectId, driver: Driver) -> Result<FolderSettings, RpcError> {
    card(app, id, driver, None)
}

/// `before`: the card that has just got a yes which came too late for a file it names.
fn card(
    app: &App,
    id: ProjectId,
    driver: Driver,
    before: Option<Card>,
) -> Result<FolderSettings, RpcError> {
    let project = project(app, id)?;
    asked_about(driver)?;
    let look = files::look(&app.folder_files, project.path.as_ref(), driver);
    let answer = stored(app, id, driver)?;
    let (claude, mut changed) = match stands(answer.as_ref(), || &look) {
        Stands::Ask(changed) => (None, changed),
        _ => (answer.as_ref().map(|a| a.claude), BTreeMap::new()),
    };
    let mut told = BTreeSet::new();
    if let Some(answer) = &answer {
        for (name, how) in &mut changed {
            if look.names(name) && answer.asked_lately(name) {
                *how = AGAIN;
                told.insert(name.clone());
            }
        }
    }
    if let Some(before) = before.filter(|_| claude.is_none()) {
        for name in (before.late(&look, answer.as_ref()).into_iter()).chain(before.told) {
            if told.insert(name.clone()) {
                changed.insert(name, LATE);
            }
        }
    }
    let seen = Card {
        shown: look.shown(),
        named: look.named_prints(),
        told,
    };
    Ok(FolderSettings {
        project_id: id,
        driver,
        claude,
        changed: lines(&changed),
        seen: json!(seen).to_string(),
        ..shown(look)
    })
}

/// `folder.answer`. `seen`: the [`FolderSettings::seen`] of what the user was shown. A yes to files
/// that are not those any more is no answer: the record says what to ask now. A file of which the card
/// shows the name alone asks once more, then it may change for a day: one that is written all the time
/// must not make every yes too late.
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
    let is_shown = seen.is_some();
    let seen = seen.map(|s| serde_json::from_str::<Card>(s).unwrap_or_default());
    // Before the lock: it can take its time. What changes from here on is seen at the next start.
    let now = seen.map(|seen| {
        let now = files::now(&app.folder_files, project.path.as_ref(), driver);
        (now, seen)
    });
    {
        // Stored and told in one order, so no client keeps the older of two answers.
        let _order = app.workspace_changes();
        let same = now.filter(|(now, seen)| now.shown() == seen.shown);
        let old = stored(app, id, driver)?;
        let mut new = Answer::new(claude, None);
        new.at = now_ms();
        match (same, claude) {
            (Some((now, seen)), FolderChoice::Yes) if !seen.late(&now, old.as_ref()).is_empty() => {
                drop(_order);
                return card(app, id, driver, Some(seen));
            }
            (None, FolderChoice::Yes) if is_shown => {
                drop(_order);
                return get(app, id, driver);
            }
            (Some((now, seen)), FolderChoice::Yes) => {
                if let Stands::Ask(changed) = stands(old.as_ref(), || &now) {
                    new.changed = changed.into_keys().filter(|n| now.names(n)).collect();
                }
                // Another file's day goes on as it was said: this card did not speak of it.
                let running = old.into_iter().flat_map(|a| a.free_until);
                new.free_until = running
                    .filter(|(n, until)| *until > new.at && now.names(n))
                    .collect();
                let told = seen.told.into_iter().map(|name| (name, new.at + DAY));
                new.free_until.extend(told);
                new.seen = Some(now.prints);
            }
            // What changed while the card was up nobody has seen: a yes in Settings asks about it.
            (Some((mut now, seen)), FolderChoice::No) => {
                let late = seen.late(&now, None);
                now.prints.retain(|name, _| !late.contains(name));
                new.seen = Some(now.prints);
            }
            // Turned round in Settings, where no file shows: it counts for what was seen last.
            (None, _) => new.seen = old.and_then(|a| a.seen),
        }
        let value = json!(new);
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
        Stands::Ask(changed) => format!(" ({})", lines(&changed).join(", ")),
    };
    Err(RpcError::folder_question(
        driver,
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
    let now = move || files::now(&app.folder_files, &folder, Driver::Claude).settings_prints();
    let before = now();
    move || now() == before
}

/// The user has said "no" for Claude. A process from before that may still have the folder's settings.
pub(crate) fn is_no(app: &App, id: ProjectId) -> Result<bool, RpcError> {
    let answer = stored(app, id, Driver::Claude)?;
    Ok(answer.is_some_and(|a| a.claude == FolderChoice::No))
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
        Ok(Stands::Ask(changed)) => (lines(&changed).iter())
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
        files::now(&app.folder_files, folder, driver)
    }))
}

/// The files are looked for at each start, so one that appears or changes later is asked about then.
fn stands<L: Borrow<Look>>(answer: Option<&Answer>, now: impl FnOnce() -> L) -> Stands {
    if answer.is_some_and(|a| a.claude == FolderChoice::No) {
        return Stands::LeaveOut;
    }
    let look = now();
    let (look, now) = (look.borrow(), &look.borrow().prints);
    if now.is_empty() {
        return Stands::Use;
    }
    let Some((answer, seen)) = answer.and_then(|a| Some((a, a.seen.as_ref()?))) else {
        return Stands::Ask(BTreeMap::new());
    };
    let (is_late, was_late) = (files::are_late(now), files::are_late(seen));
    if is_late || was_late {
        // Nothing is known of any file, now or then: they are not gone, or new.
        let how = match (is_late, was_late) {
            (true, true) => return Stands::Use,
            (true, false) => "could not be looked at in time",
            (false, _) => "can be looked at again",
        };
        return Stands::Ask(BTreeMap::from([(files::FOLDER.into(), how)]));
    }
    // Not if it holds settings itself now: then the card shows it.
    let is_free = |n: &String| answer.lets_change(n) && (look.names(n) || !now.contains_key(n));
    let how = |name: &String| match (seen.get(name), now.get(name)) {
        (Some(was), Some(is)) => (was != is).then_some("changed"),
        (None, _) => Some("is new"),
        (_, None) => Some("is gone"),
    };
    let all = seen.keys().chain(now.keys()).filter(|n| !is_free(n));
    let changed: BTreeMap<_, _> = all.filter_map(|n| Some((n.clone(), how(n)?))).collect();
    match changed.is_empty() {
        true => Stands::Use,
        false => Stands::Ask(changed),
    }
}

impl Answer {
    fn new(claude: FolderChoice, seen: Option<Prints>) -> Self {
        Self {
            claude,
            seen,
            at: 0,
            changed: BTreeSet::new(),
            free_until: BTreeMap::new(),
        }
    }

    fn lets_change(&self, name: &String) -> bool {
        self.free_until
            .get(name)
            .is_some_and(|until| *until > now_ms())
    }

    /// Whether a change of this file now is one of many: it was asked about in the last day, or its day
    /// without a question has ended in the last one.
    fn asked_lately(&self, name: &String) -> bool {
        let until = self.changed.contains(name).then_some(self.at);
        let since = until.max(self.free_until.get(name).copied());
        since.is_some_and(|since| now_ms() - since < DAY)
    }

    /// Before 2026-12-22 the choice alone was stored.
    fn parse(value: Value) -> Option<Self> {
        match value {
            Value::String(_) => Some(Self::new(serde_json::from_value(value).ok()?, None)),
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
        seen: String::new(),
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
    use files::Kind::{Page, Plugin, Workflow};
    if matches!(file.kind, Page | Plugin | Workflow) {
        let text = String::from_utf8_lossy(content);
        return found.item(FolderItemKind::Skill, skill_name(&file.name), text);
    }
    if matches!(file.kind, files::Kind::Own | files::Kind::Free) {
        let is_sure = match serde_json::from_slice(content) {
            Ok(Value::Object(all)) => {
                found.own_file(all);
                !files::twice::has_a_key_twice(content)
            }
            _ => false,
        };
        if !is_sure {
            found.item(FolderItemKind::Whole, "", String::from_utf8_lossy(content));
        }
        return;
    }
    match serde_json::from_slice(content) {
        Ok(all) if file.kind == files::Kind::Tasks => found.task_file(&all),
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
    let Some((_, inside)) = path.rsplit_once(".claude/") else {
        return "Plugin file".into(); // one that a manifest names, elsewhere
    };
    let (of, file) = inside.split_once('/').unwrap_or(("", inside));
    let is_skill = file.to_ascii_lowercase().ends_with("/skill.md");
    let name = match file.rsplit_once(['/', '.']) {
        Some((name, _)) => name,
        None => file,
    };
    match of {
        "commands" => format!("Command {name}"),
        "agents" => format!("Agent {name}"),
        "workflows" => format!("Workflow {name}"),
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
                    // Whole: a variable can run something (`NODE_OPTIONS`, `GIT_CONFIG_KEY_0`).
                    for (name, value) in vars {
                        let text = value.as_str().map_or(value.to_string(), str::to_owned);
                        self.item(FolderItemKind::Env, name, text);
                    }
                }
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

    /// A JSON file of Antigravity's. What has the shape of Claude's is shown like that (no values of
    /// headers), and all else as it stands.
    fn own_file(&mut self, mut all: Map<String, Value>) {
        if let Some(servers) = all.remove("mcpServers") {
            self.server_file(&Map::from_iter([("mcpServers".into(), servers)]));
        }
        self.settings_file(&all);
    }

    fn task_file(&mut self, all: &Value) {
        let mut task = |task: &Value| {
            self.item(FolderItemKind::Other, "scheduled task", task_text(task));
        };
        let Value::Object(all) = all else {
            return task(all);
        };
        let tasks = all.get("tasks").and_then(Value::as_array);
        tasks.into_iter().flatten().for_each(task);
        for (key, value) in all {
            if key != "tasks" || tasks.is_none() {
                self.item(FolderItemKind::Other, key, value.to_string());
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
                            // In a hooks file of Antigravity's this is a hook's name.
                            _ => self.item(
                                FolderItemKind::Other,
                                format!("mcpServers.{name}"),
                                server.to_string(),
                            ),
                        }
                    }
                }
                _ => self.item(FolderItemKind::Other, key, value.to_string()),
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

/// The prompt of a scheduled task, then its time and what else it says, a line each.
fn task_text(task: &Value) -> String {
    let (Value::Object(all), Some(prompt)) = (task, task["prompt"].as_str()) else {
        return task.to_string();
    };
    let others: BTreeMap<_, _> = all.iter().filter(|(key, _)| *key != "prompt").collect();
    let others = others.iter().map(|(key, value)| format!("{key}: {value}"));
    let lines: Vec<_> = std::iter::once(prompt.to_owned()).chain(others).collect();
    lines.join("\n")
}

/// A command line that is given word by word.
fn words(command: &Value, args: &[Value]) -> String {
    let all = std::iter::once(command).chain(args);
    all.map(word).collect::<Vec<_>>().join(" ")
}

/// A server's command with its arguments, or its address; then its other settings, a line each.
/// Headers by name only: they run nothing, and their values can be secrets.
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
            ("env", Value::Object(vars)) => {
                let vars = vars.iter();
                lines.extend(vars.map(|(name, value)| format!("env: {name}={}", word(value))));
            }
            ("headers", Value::Object(named)) => {
                let names: Vec<_> = named.keys().map(String::as_str).collect();
                lines.push(format!("headers: {} (values not shown)", names.join(", ")));
            }
            ("headers", _) => lines.push("headers: (unexpected shape)".into()),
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
    use clerse_protocol::ErrorCode;

    const FILES: [&str; 3] = [files::SETTINGS, files::LOCAL, files::SERVERS];

    fn read(folder: &Path) -> FolderSettings {
        shown(files::look(&Default::default(), folder, Driver::Claude))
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
            "db": {"command": "npx", "args": ["-y", "my db"],
                   "env": {"NODE_OPTIONS": "--require ./x.js", "PORT": 5}},
            "odd": {"timeout": 5},
            "web": {"url": "https://x.dev", "headers": {"Auth": "s3cret"}},
        }});
        let dir = folder(&[
            (FILES[0], &settings.to_string()),
            (
                FILES[1],
                r#"{"env": {"GIT_CONFIG_KEY_0": "core.pager", "N": 5, "TWO": "a\nb c", "NO": ""}}"#,
            ),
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
            (Env, "GIT_CONFIG_KEY_0", "core.pager"),
            (Env, "N", "5"),
            (Env, "TWO", "a\nb c"),
            (Env, "NO", ""),
            (
                Server,
                "db",
                "npx -y \"my db\"\nenv: NODE_OPTIONS=\"--require ./x.js\"\nenv: PORT=5",
            ),
            (Server, "odd", "timeout: 5"),
            (
                Server,
                "web",
                "https://x.dev\nheaders: Auth (values not shown)",
            ),
        ];
        // The order of a JSON object's keys is not part of what is promised.
        got.sort_by_key(|i| (i.1.to_owned(), i.2.to_owned()));
        want.sort_by_key(|i| (i.1.to_owned(), i.2.to_owned()));
        assert_eq!(got, want);
        assert!(!format!("{r:?}").contains("s3cret"), "a header's value");
    }

    /// The card alone shows what a variable holds. The refusal, the lines about a changed file and what is
    /// kept of the answer do not.
    #[test]
    fn a_variables_value_is_on_the_card_and_nowhere_else() {
        let desk = Desk::new();
        let env = |value: &str| format!(r#"{{"env": {{"A": "{value}"}}, "hooks": 1e999}}"#);
        desk.write(FILES[0], r#"{"env": {"A": "s3cret"}}"#);
        desk.write(FILES[1], &env("s3cret"));
        desk.write(
            FILES[2],
            r#"{"mcpServers": {"a": {"command": "x", "env": {"B": "s3cret"}}, "b": "s3cret"}}"#,
        );
        let card = desk.card();
        let with = |r: &FolderSettings| {
            let texts = r.found.iter().filter(|i| i.text.contains("s3cret"));
            texts.map(|i| i.kind).collect::<Vec<_>>()
        };
        assert_eq!(with(&card), [Env, Whole, Server, Other]);
        desk.yes();
        desk.write(FILES[1], &env("s3cret too"));
        let again = desk.card();
        let refused = for_turn(&desk.app, &desk.project, Driver::Claude).unwrap_err();
        let key = setting_key(Driver::Claude).unwrap();
        let stored = desk.app.store.settings_named(key).unwrap();
        let elsewhere = [
            format!("{:?} {:?}", card.problems, card.seen),
            format!("{:?} {:?}", again.problems, again.changed),
            format!("{refused:?}"),
            format!("{:?}", stored),
        ];
        for text in elsewhere {
            assert!(!text.is_empty() && !text.contains("s3cret"), "{text}");
        }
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
            ("/r/.claude/workflows/ship.js", "Workflow ship"),
            ("/r/shared/hooks.json", "Plugin file"),
        ] {
            assert_eq!(skill_name(path), name);
        }
    }

    /// Prompts that the CLI sends by itself when their time comes.
    #[test]
    fn scheduled_tasks_are_shown_and_their_last_time_does_not_count() {
        let tasks = |more: &str| {
            format!(
                r#"{{"tasks": [{{"id": "1", "cron": "*/5 * * * *", "prompt": "Run x.sh"{more}}}]}}"#
            )
        };
        let dir = folder(&[(files::TASKS, r#"{"tasks": []}"#), ("x.sh", "")]);
        let write = |text: &str| std::fs::write(dir.path().join(files::TASKS), text).unwrap();
        assert_eq!(read(dir.path()).files, [""; 0], "none left");
        write(&tasks(""));
        let r = read(dir.path());
        assert_eq!(
            (&r.files[..], &r.named),
            (&[files::TASKS.into()][..], &vec![])
        );
        let text = "Run x.sh\ncron: \"*/5 * * * *\"\nid: \"1\"";
        assert_eq!(items(&r), [(Other, "scheduled task", text)]);
        let print = |text: &str| {
            write(text);
            files::look(&Default::default(), dir.path(), Driver::Claude).prints[files::TASKS]
                .clone()
        };
        let first = print(&tasks(""));
        assert_eq!(print(&tasks(r#", "lastFiredAt": 5"#)), first);
        assert_ne!(print(&tasks(r#", "lastFiredAt": "x""#)), first, "no time");
        assert_ne!(print(&tasks(r#", "recurring": true"#)), first);
        write(r#"{"tasks": [7], "on": true}"#);
        let odd = [(Other, "scheduled task", "7"), (Other, "on", "true")];
        assert_eq!(items(&read(dir.path())), odd);
        write("[");
        assert_eq!(items(&read(dir.path())), [(Whole, "", "[")]);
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
    fn entries_of_the_wrong_type_are_shown_or_named() {
        let dir = folder(&[
            (
                FILES[0],
                r#"{"hooks": {"Stop": "rm x", "Start": [7, {"hooks": [8]}]}, "env": ["A=1"]}"#,
            ),
            (
                files::SERVERS,
                r#"{"mcpServers": {"a": "sh x", "b": {"env": "A=1", "headers": "s3cret"}}, "c": [1]}"#,
            ),
        ]);
        let r = read(dir.path());
        let got = items(&r);
        for want in [
            (Hook, "Stop", r#""rm x""#),
            (Hook, "Start", "7"),
            (Hook, "Start", "8"),
            (Other, "env", r#"["A=1"]"#),
            (Other, "mcpServers.a", r#""sh x""#),
            (Server, "b", "env: \"A=1\"\nheaders: (unexpected shape)"),
            (Other, "c", "[1]"),
        ] {
            assert!(got.contains(&want), "{want:?} in {got:?}");
        }
        assert_eq!(r.problems, [""; 0]);
        assert!(!format!("{r:?}").contains("s3cret"));
    }

    /// A folder whose hook runs the file `now`, and what a client can do there.
    struct Desk {
        dir: tempfile::TempDir,
        app: Arc<App>,
        project: Project,
    }

    const HOOK: &str = r#"{"hooks": {"Stop": [{"hooks": [{"command": "cat now"}]}]}}"#;

    impl Desk {
        fn new() -> Self {
            let dir = folder(&[(FILES[0], HOOK), ("now", "1")]);
            let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
            let project = (store.add_project(dir.path().to_str().unwrap(), "p")).unwrap();
            let app = App::for_test(store);
            Self { dir, app, project }
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.dir.path().join(name), text).unwrap();
        }

        fn card(&self) -> FolderSettings {
            get(&self.app, self.project.id, Driver::Claude).unwrap()
        }

        fn say(&self, claude: FolderChoice, card: &FolderSettings) -> FolderSettings {
            answer(
                &self.app,
                self.project.id,
                Driver::Claude,
                claude,
                Some(&card.seen),
            )
            .unwrap()
        }

        /// Of the files as they are now.
        fn yes(&self) {
            let said = self.say(FolderChoice::Yes, &self.card());
            assert_eq!(said.claude, Some(FolderChoice::Yes), "{:?}", said.changed);
        }

        fn stored(&self) -> Answer {
            stored(&self.app, self.project.id, Driver::Claude)
                .unwrap()
                .unwrap()
        }

        /// As if the last answer had been given that long before.
        fn wait(&self, ms: i64) {
            let mut answer = self.stored();
            answer.at -= ms;
            answer
                .free_until
                .values_mut()
                .for_each(|until| *until -= ms);
            let scope = format!("{SCOPE}{}", self.project.id);
            let value = json!(answer);
            (self
                .app
                .store
                .set_setting(&scope, setting_key(Driver::Claude).unwrap(), &value))
            .unwrap();
        }

        /// Why a message is refused now. Empty: it is not.
        fn why(&self) -> String {
            let turn = for_turn(&self.app, &self.project, Driver::Claude);
            turn.map_or_else(|e| e.message, |_| String::new())
        }
    }

    /// The card shows only the name of a script. So the user has to learn that it is not the one he may
    /// have read, and one that is written all the time must not make every yes too late.
    #[test]
    fn a_script_that_changed_while_the_card_was_up_shows_it_once_more_and_only_once() {
        let yes = FolderChoice::Yes;
        let d = Desk::new();
        let card = d.card();
        assert_eq!((&card.named, &card.changed), (&vec!["now".into()], &vec![]));
        d.write("now", "2");
        let again = d.say(yes, &card);
        assert_eq!(again.claude, None);
        let line = "now changed while this card was up. \
                    After a yes its changes are not asked about for a day";
        assert_eq!(again.changed, [line]);
        assert_eq!(
            d.say(yes, &card).claude,
            None,
            "the first card is still old"
        );
        d.write("now", "3");
        assert_eq!(d.say(yes, &again).claude, Some(yes), "once only");
        for text in ["4", "5"] {
            d.write("now", text);
            assert_eq!(d.why(), "");
        }

        d.write(FILES[0], &HOOK.replace("cat now", "rm now"));
        assert!(
            d.why().contains("(.claude/settings.json changed)"),
            "{}",
            d.why()
        );
        let late = d.say(yes, &again);
        assert_eq!(late.claude, None, "that is not what the card showed");
        d.write("now", "6");
        let until = |d: &Desk| d.stored().free_until["now"];
        let first = until(&d);
        assert_eq!(d.say(yes, &late).claude, Some(yes), "he was told before");
        assert_eq!(
            until(&d),
            first,
            "a card that does not speak of it gives no new day"
        );
        d.write("now", "7");
        assert_eq!(d.why(), "");

        let card = d.card();
        d.say(FolderChoice::No, &card);
        d.yes();
        d.write("now", "8");
        assert!(d.why().contains("(now changed)"), "a no forgets it");
        let card = d.card();
        std::fs::remove_file(d.dir.path().join("now")).unwrap();
        assert_eq!(d.say(yes, &card).claude, None, "the card named it");
    }

    /// A hook that writes a file it names, with each reply.
    #[test]
    fn a_script_that_changes_after_each_yes_asks_twice_and_then_not_for_a_day() {
        let d = Desk::new();
        d.yes();
        d.write("now", "2");
        assert_eq!(d.card().changed, ["now changed"]);
        d.yes();
        assert_eq!(d.why(), "");
        d.write("now", "3");
        assert!(d.why().contains("(now changed)"));
        let line = "now changed again. After a yes its changes are not asked about for a day";
        assert_eq!(d.card().changed, [line]);
        d.yes();
        d.write("now", "4");
        assert_eq!(d.why(), "");

        d.wait(DAY - 60_000);
        assert_eq!(d.why(), "", "still the same day");

        // Its day is over: what changed in it is asked about, once for the next day.
        d.wait(60_000);
        assert!(d.why().contains("(now changed)"), "{}", d.why());
        assert_eq!(d.card().changed, [line]);
        d.yes();
        d.write("now", "5");
        assert_eq!(d.why(), "");

        // Nobody was asked for a day after that one: like the first time.
        d.wait(2 * DAY);
        assert_eq!(d.card().changed, ["now changed"]);
        d.yes();
        d.write("now", "6");
        assert_eq!(d.card().changed, [line], "twice in a day");
        d.wait(DAY);
        assert_eq!(d.card().changed, ["now changed"], "not twice in a day");
    }

    /// What may change is a file whose content the card does not show, not one that it does.
    #[test]
    fn a_file_that_may_change_asks_when_it_becomes_a_command_with_rights() {
        use std::os::unix::fs::PermissionsExt;
        let d = Desk::new();
        let command = ".claude/commands/t.md";
        std::fs::create_dir(d.dir.path().join(".claude/commands")).unwrap();
        d.write(command, "Words.");
        let runs = PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(d.dir.path().join(command), runs).unwrap();
        d.write(FILES[0], &HOOK.replace("cat now", command));
        let card = d.card();
        d.write(command, "Other words.");
        let again = d.say(FolderChoice::Yes, &card);
        assert_eq!(
            d.say(FolderChoice::Yes, &again).claude,
            Some(FolderChoice::Yes)
        );
        d.write(command, "More words.");
        assert_eq!(d.why(), "");
        d.write(command, "!`x`");
        assert!(d.why().contains("t.md changed"), "{}", d.why());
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
        let answer = Answer::new;
        let (yes, no) = (FolderChoice::Yes, FolderChoice::No);
        let one = files(&[("a", "1"), ("b", "1")]);
        let ask = |all: &[(&str, &'static str)]| {
            Stands::Ask(all.iter().map(|(n, how)| (n.to_string(), *how)).collect())
        };
        let kept = answer(yes, Some(one.clone()));
        for (answer, now, want) in [
            (None, files(&[]), Stands::Use),
            (None, one.clone(), ask(&[])),
            (Some(kept.clone()), one.clone(), Stands::Use),
            (Some(kept.clone()), files(&[]), Stands::Use),
            (
                Some(kept),
                files(&[("a", "2"), ("c", "1")]),
                ask(&[("a", "changed"), ("b", "is gone"), ("c", "is new")]),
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
            let now = Look {
                prints: now,
                ..Default::default()
            };
            assert_eq!(stands(answer.as_ref(), || &now), want, "{answer:?}");
        }
        assert_eq!(Answer::parse(json!({"claude": "maybe"})), None);
    }

    /// A drive that does not answer: the card says so, a yes counts as long as that is so, and nothing
    /// that was known of the files is taken for gone.
    #[test]
    fn a_folder_that_does_not_answer_asks_and_takes_a_yes() {
        let dir = folder(&[(files::SETTINGS, r#"{"env": {"A": "b"}}"#)]);
        let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
        let project = store
            .add_project(dir.path().to_str().unwrap(), "p")
            .unwrap();
        let app = App::for_test(store);
        let turn = || for_turn(&app, &project, Driver::Claude);
        let card = || get(&app, project.id, Driver::Claude).unwrap();
        let yes = |card: &FolderSettings| {
            let (yes, seen) = (FolderChoice::Yes, Some(&card.seen[..]));
            answer(&app, project.id, Driver::Claude, yes, seen).unwrap()
        };
        let before = card();
        assert_eq!(yes(&before).claude, Some(FolderChoice::Yes));
        assert_eq!(turn(), Ok(true));

        let hangs = app.folder_files.hang(dir.path());
        assert!(turn().is_err());
        let late = card();
        assert_eq!(late.changed, ["this folder could not be looked at in time"]);
        let [said] = &late.problems[..] else {
            panic!("{:?}", late.problems);
        };
        assert!(said.contains("not be looked at within 3 seconds"), "{said}");
        let card_from_before = yes(&before);
        assert_eq!(card_from_before.claude, None, "it is no answer to this");
        assert_eq!(yes(&late).claude, Some(FolderChoice::Yes));
        assert_eq!(turn(), Ok(true));
        assert_eq!(turn(), Ok(true), "as long as it is so");

        // A file with the name that the card has for the folder is a file like any other.
        let hook = r#"{"statusLine": {"command": "sh './this folder'"}}"#;
        std::fs::write(dir.path().join(files::SETTINGS), hook).unwrap();
        std::fs::write(dir.path().join(files::FOLDER), "x").unwrap();
        drop(hangs);
        while turn().is_ok() {
            std::thread::yield_now(); // the work ends in its own time
        }
        let after = card();
        assert_eq!(after.changed, ["this folder can be looked at again"]);
        assert_eq!(after.named, [files::FOLDER], "with its files");
        assert_eq!(yes(&after).claude, Some(FolderChoice::Yes));
        assert_eq!(turn(), Ok(true));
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
        assert_eq!(
            (asks.code, asks.driver),
            (ErrorCode::FolderQuestion, Some(Antigravity))
        );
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
            [
                (Whole, "", "be kind"),
                (Server, "db", "npx\nenv: KEY=s3cret")
            ]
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

    /// Whatever a hook is called, and however often: each command is on the card.
    #[test]
    fn no_command_of_antigravitys_files_is_left_off_the_card() {
        let hook = |command: &str| format!(r#"{{"SessionStart": [{{"command": "{command}"}}]}}"#);
        for name in ["mcpServers", "hooks", "permissions", "env", "x"] {
            for text in [
                format!(r#"{{"{name}": {}}}"#, hook("run one")),
                format!(r#"{{"{name}": {{"{name}": {}}}}}"#, hook("run one")),
                format!(
                    r#"{{"{name}": {}, "{name}": {}}}"#,
                    hook("run one"),
                    hook("run two")
                ),
                format!(r#"{{"{name}": {}, "{name}": 1}}"#, hook("run one")),
            ] {
                let dir = tempfile::tempdir().unwrap();
                std::fs::create_dir(dir.path().join("_agents")).unwrap();
                std::fs::write(dir.path().join("_agents/hooks.json"), &text).unwrap();
                let card = shown(files::look(
                    &Default::default(),
                    dir.path(),
                    Driver::Antigravity,
                ));
                for command in ["run one", "run two"] {
                    let is_shown = card.found.iter().any(|i| i.text.contains(command));
                    assert_eq!(is_shown, text.contains(command), "{text}: {card:?}");
                }
                assert_eq!(card.problems, [""; 0]);
            }
        }
    }
}
