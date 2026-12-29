//! The settings a folder brings along for Claude (ADR 0032) and for Antigravity (ADR 0035): what its
//! files hold, for the question to the user, and the answer, one for each CLI.

mod files;

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::ScopedJoinHandle;

use clerse_protocol::{
    Driver, Event, FolderAnswered, FolderAsked, FolderChoice, FolderItem, FolderItemKind,
    FolderSettings, Project, ProjectId, RpcError,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::data::store::now_ms;
use crate::drivers::{Folders, Setup};
use crate::errors::{bad_request, internal, not_found};
use crate::features::projects;
use crate::in_time::in_place;
use crate::{App, NO_PROJECT};
pub(crate) use files::Known;
use files::{Look, Prints};

fn whats_asked(driver: Driver) -> &'static str {
    match driver {
        Driver::Antigravity => "files that Antigravity reads by itself",
        Driver::Claude | Driver::Codex | Driver::Unknown => "its own Claude settings",
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Folder {
    named: PathBuf,
    real: PathBuf,
    is_resolved: bool,
}

impl Folder {
    pub(crate) fn of(app: &App, path: &Path) -> Self {
        Self::found(app, path).unwrap_or_else(|_| Self::unread(path))
    }

    pub(crate) fn found(app: &App, path: &Path) -> Result<Self, RpcError> {
        let named = path.to_str();
        let named = named.ok_or_else(|| bad_request("path is not valid UTF-8"))?;
        let (real, _) = projects::look_at(&app.folder_paths, named)
            .map_err(|no| RpcError::repo_missing(named, no.stops_a_message(path)))?;
        let kept = app.store.resolve_folder(named, &real);
        kept.map_err(|e| {
            eprintln!("clerse-daemon: the answers about {named} do not move: {e}");
            internal(e)
        })?;
        Ok(Self {
            named: path.to_owned(),
            real: real.into(),
            is_resolved: true,
        })
    }

    pub(crate) fn asked(app: &App, id: ProjectId, path: Option<String>) -> Result<Self, RpcError> {
        let project = app.store.get_project(id).map_err(internal)?;
        let project = project.ok_or_else(|| not_found(format!("no project {id}")))?;
        let path = path.unwrap_or(project.path);
        match Path::new(&path) {
            path if path.is_absolute() => Ok(Self::of(app, path)),
            _ => Err(bad_request("path must be absolute")),
        }
    }

    pub(crate) fn where_kept(
        self,
        app: &App,
        driver: Driver,
        answer: FolderChoice,
    ) -> Result<Self, RpcError> {
        if self.named == self.real {
            return Ok(self);
        }
        let itself = Self::unread(&self.named);
        let has_moved = kept(app, &itself, driver)?.is_none();
        Ok(match has_moved && answer == FolderChoice::No {
            true => self,
            false => itself,
        })
    }

    pub(crate) fn unread(path: &Path) -> Self {
        Self {
            named: path.to_owned(),
            real: path.to_owned(),
            is_resolved: false,
        }
    }

    pub(crate) fn named(&self) -> &Path {
        &self.named
    }

    pub(crate) fn real(&self) -> &Path {
        &self.real
    }

    pub(crate) fn is_there(&self) -> bool {
        self.is_resolved
    }

    fn path(&self) -> Result<&str, RpcError> {
        (self.real.to_str()).ok_or_else(|| bad_request("path is not valid UTF-8"))
    }
}

const ASKED: [Driver; 2] = [Driver::Claude, Driver::Antigravity];
/// A file that is asked about twice within it is one that is written all the time (ADR 0032).
const DAY: i64 = 24 * 60 * 60 * 1000;
const AGAIN: &str = "changed again. After a yes its changes are not asked about for a day";
const AT_ONCE: usize = 16;
const LATE: &str =
    "changed while this card was up. After a yes its changes are not asked about for a day";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Answer {
    claude: FolderChoice,
    #[serde(default)]
    seen: Option<Prints>,
    #[serde(default)]
    at: i64,
    #[serde(default)]
    changed: BTreeSet<String>,
    #[serde(default)]
    free_until: BTreeMap<String, i64>,
}

#[derive(Serialize, Deserialize, Default)]
struct Card {
    folder: String,
    shown: String,
    named: Prints,
    told: BTreeSet<String>,
}

impl Card {
    fn late(&self, now: &Look, answer: Option<&Answer>) -> BTreeSet<String> {
        let now = now.named_prints();
        let may = |n: &String| self.told.contains(n) || answer.is_some_and(|a| a.lets_change(n));
        let all = self.named.keys().chain(now.keys());
        all.filter(|n| self.named.get(*n) != now.get(*n) && !may(n))
            .cloned()
            .collect()
    }
}

#[derive(Debug, PartialEq)]
enum Stands {
    Use,
    LeaveOut,
    Ask(BTreeMap<String, &'static str>),
}

fn lines(changed: &BTreeMap<String, &'static str>) -> Vec<String> {
    let line = |(name, how): (&String, &&str)| format!("{name} {how}");
    changed.iter().map(line).collect()
}

pub(crate) fn is_protected_setting(key: &str) -> bool {
    ["folder_claude", "folder_antigravity"].contains(&key)
}

pub(crate) fn get(
    app: &App,
    id: ProjectId,
    folder: &Folder,
    driver: Driver,
) -> Result<FolderSettings, RpcError> {
    let record = card(app, id, folder, driver, None)?;
    if !matches!(decided(app, folder, driver)?, Stands::Ask(_)) {
        app.folder_answered.notify_waiters();
    }
    Ok(record)
}

fn card(
    app: &App,
    id: ProjectId,
    folder: &Folder,
    driver: Driver,
    before: Option<Card>,
) -> Result<FolderSettings, RpcError> {
    asked_about(driver)?;
    let path = folder.path()?.to_owned();
    let look = files::look(&app.folder_files, &folder.real, driver);
    let answer = stored(app, folder, driver)?;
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
        folder: path.clone(),
        shown: look.shown(),
        named: look.named_prints(),
        told,
    };
    Ok(FolderSettings {
        project_id: id,
        path: Some(path),
        driver,
        answer: claude,
        changed: lines(&changed),
        seen: json!(seen).to_string(),
        ..shown(look)
    })
}

pub(crate) fn answer(
    app: &App,
    id: ProjectId,
    folder: &Folder,
    driver: Driver,
    claude: FolderChoice,
    seen: Option<&str>,
) -> Result<FolderSettings, RpcError> {
    asked_about(driver)?;
    let path = folder.path()?;
    if driver == Driver::Antigravity && claude == FolderChoice::No {
        return Err(bad_request(
            "Antigravity reads these files itself: Clerse cannot switch them off",
        ));
    }
    let is_shown = seen.is_some();
    let not_taken = || {
        bad_request(format!(
            "{path} cannot be looked at now, so no answer is taken: is it there, no link by now, and its drive connected?"
        ))
    };
    if !folder.is_resolved && (is_shown || claude == FolderChoice::Yes) {
        return Err(not_taken());
    }
    let seen = seen.map(serde_json::from_str::<Card>);
    if matches!(&seen, Some(Ok(card)) if card.folder != path) {
        return get(app, id, folder, driver);
    }
    let seen = seen.map(Result::unwrap_or_default);
    let now = seen.map(|seen| {
        let now = files::now(&app.folder_files, &folder.real, driver);
        (now, seen)
    });
    let all = folders(app)?.into_iter();
    let its: Vec<ProjectId> = all
        .filter(|(_, f)| f.real == folder.real)
        .map(|(id, _)| id)
        .collect();
    {
        let _order = app.workspace_changes();
        let same = now.filter(|(now, seen)| now.shown() == seen.shown);
        let old = kept(app, folder, driver)?;
        let mut new = Answer::new(claude, None);
        new.at = now_ms();
        match (same, claude) {
            (Some((now, seen)), FolderChoice::Yes) if !seen.late(&now, old.as_ref()).is_empty() => {
                drop(_order);
                return card(app, id, folder, driver, Some(seen));
            }
            (None, FolderChoice::Yes) if is_shown => {
                drop(_order);
                return get(app, id, folder, driver);
            }
            (Some((now, seen)), FolderChoice::Yes) => {
                if let Stands::Ask(changed) = stands(old.as_ref(), || &now) {
                    new.changed = changed.into_keys().filter(|n| now.names(n)).collect();
                }
                let running = old.into_iter().flat_map(|a| a.free_until);
                new.free_until = running
                    .filter(|(n, until)| *until > new.at && now.names(n))
                    .collect();
                let told = seen.told.into_iter().map(|name| (name, new.at + DAY));
                new.free_until.extend(told);
                new.seen = Some(now.prints);
            }
            (Some((mut now, seen)), FolderChoice::No) => {
                let late = seen.late(&now, None);
                now.prints.retain(|name, _| !late.contains(name));
                new.seen = Some(now.prints);
            }
            (None, _) => new.seen = old.and_then(|a| a.seen),
        }
        let value = json!(new);
        let is_kept = match folder.is_resolved {
            true => (app.store.set_folder_answer(path, driver, &value)).map(|()| true),
            false => app.store.change_folder_answer(path, driver, &value),
        };
        if !is_kept.map_err(internal)? {
            return Err(not_taken());
        }
        for (idle, _, setup) in app.live.list() {
            if setup.cli.driver == driver && setup.folders.all().any(|f| f.real == folder.real) {
                app.live.expire(idle);
            }
        }
        let whose = if its.is_empty() {
            vec![NO_PROJECT]
        } else {
            its
        };
        for project_id in whose {
            app.emit_to_all(Event::FolderAnswered(FolderAnswered {
                project_id,
                path: Some(path.to_owned()),
                driver,
                answer: claude,
            }));
        }
    }
    app.folder_answered.notify_waiters();
    get(app, id, folder, driver)
}

fn asked_about(driver: Driver) -> Result<(), RpcError> {
    match ASKED.contains(&driver) {
        true => Ok(()),
        false => Err(bad_request("nobody is asked about the files of this CLI")),
    }
}

fn folders(app: &App) -> Result<Vec<(ProjectId, Folder)>, RpcError> {
    let projects = app.store.list_projects().map_err(internal)?;
    let look = |p: &Project| (p.id, Folder::of(app, p.path.as_ref()));
    let mut all = vec![];
    for some in projects.chunks(AT_ONCE) {
        let looked = in_place(|| {
            std::thread::scope(|threads| {
                let looks: Vec<_> = (some.iter())
                    .map(|p| threads.spawn(move || look(p)))
                    .collect();
                let looked = looks.into_iter().map(ScopedJoinHandle::join);
                looked.collect::<Result<Vec<_>, _>>()
            })
        });
        all.extend(looked.map_err(|_| internal("a look at the workspaces' folders failed"))?);
    }
    Ok(all)
}

pub(crate) fn resolve_old_answers(app: &App) -> Result<(), RpcError> {
    if app.store.has_unresolved_folders().map_err(internal)? {
        folders(app)?;
    }
    Ok(())
}

pub(crate) fn list(app: &App) -> Result<Vec<FolderAnswered>, RpcError> {
    if app.store.folder_answers().map_err(internal)?.is_empty() {
        return Ok(vec![]);
    }
    let folders = folders(app)?;
    let answers = app.store.folder_answers().map_err(internal)?;
    let mut of_no_project: BTreeSet<&str> = answers.keys().map(|(path, _)| &**path).collect();
    let mut asked_about = vec![];
    for (project_id, folder) in &folders {
        let path = folder.path()?;
        of_no_project.remove(path);
        asked_about.push((*project_id, path));
    }
    asked_about.extend(of_no_project.into_iter().map(|path| (NO_PROJECT, path)));
    let its_answers = |(project_id, path): (ProjectId, &str)| {
        ASKED.map(|driver| {
            let answer = answers.get(&(path.to_owned(), driver))?.clone();
            Some(FolderAnswered {
                project_id,
                path: Some(path.to_owned()),
                driver,
                answer: Answer::parse(answer)?.claude,
            })
        })
    };
    let all = asked_about.into_iter().flat_map(its_answers);
    Ok(all.flatten().collect())
}

pub(crate) fn for_turn(app: &App, folders: &Folders, driver: Driver) -> Result<bool, RpcError> {
    let (stands, folder) = all_decided(app, folders, driver, false)?;
    let why = match stands {
        Stands::Use => return Ok(true),
        Stands::LeaveOut => return Ok(false),
        Stands::Ask(changed) if changed.is_empty() => String::new(),
        Stands::Ask(changed) => format!(" ({})", lines(&changed).join(", ")),
    };
    Err(RpcError::folder_question(
        driver,
        folder.path()?,
        format!(
            "{} has {}{why}: say first whether to {}",
            called(folder, folders),
            whats_asked(driver),
            match driver {
                Driver::Antigravity => "start",
                Driver::Claude | Driver::Codex | Driver::Unknown => "use them",
            }
        ),
    ))
}

fn called(folder: &Folder, among: &Folders) -> String {
    match *folder == among.works_in {
        true => "this folder".into(),
        false => folder.named.display().to_string(),
    }
}

pub(crate) fn for_side_run(app: &App, folders: &Folders, driver: Driver) -> Result<bool, RpcError> {
    Ok(all_decided(app, folders, driver, false)?.0 == Stands::Use)
}

pub(crate) fn for_agent(
    app: &App,
    folders: &Folders,
    driver: Driver,
) -> Result<Result<bool, FolderAsked>, RpcError> {
    let (stands, folder) = all_decided(app, folders, driver, false)?;
    Ok(match stands {
        Stands::Use => Ok(true),
        Stands::LeaveOut => Ok(false),
        Stands::Ask(_) => Err(FolderAsked {
            driver,
            path: folder.path()?.to_owned(),
        }),
    })
}

pub(crate) fn still_used(app: &App, folders: &Folders, driver: Driver) -> bool {
    all_decided(app, folders, driver, true).is_ok_and(|(stands, _)| stands == Stands::Use)
}

pub(crate) fn settings_held(app: &Arc<App>, setup: &Setup) -> impl Fn() -> bool + Send + use<> {
    let (app, folders) = (app.clone(), setup.folders.clone());
    let now = {
        let (app, folders) = (app.clone(), folders.clone());
        let look = move |folder: &Folder| {
            files::look(&app.folder_files, &folder.named, Driver::Claude).settings_prints()
        };
        move || folders.all().map(&look).collect::<Vec<_>>()
    };
    let before = now();
    move || now() == before && folders.again(&app) == folders
}

pub(crate) fn is_no(app: &App, folders: &Folders) -> Result<bool, RpcError> {
    for folder in folders.all() {
        let answer = stored(app, folder, Driver::Claude)?;
        if answer.is_some_and(|a| a.claude == FolderChoice::No) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn answered_since(app: &App, folders: &Folders, since: i64) -> bool {
    let is_older = |folder| {
        let answer = stored(app, folder, Driver::Claude);
        answer.is_ok_and(|answer| answer.is_none_or(|a| a.at < since))
    };
    !folders.all().all(is_older)
}

pub(crate) fn start_says(app: &App, folders: &Folders, driver: Driver) -> Vec<String> {
    let Ok((stands, folder)) = all_decided(app, folders, driver, false) else {
        return vec![];
    };
    let its = called(folder, folders);
    match stands {
        Stands::Ask(changed) if changed.is_empty() => vec![format!(
            "{its} has {}: you are asked about them before the agent runs",
            whats_asked(driver)
        )],
        Stands::Ask(changed) => {
            let allowed = match driver {
                Driver::Antigravity => "files for Antigravity",
                Driver::Claude | Driver::Codex | Driver::Unknown => "Claude settings",
            };
            let again = format!(
                "since you allowed {its}'s {allowed}: you are asked again before the agent runs"
            );
            (lines(&changed).iter())
                .map(|c| format!("{c} {again}"))
                .collect()
        }
        Stands::Use | Stands::LeaveOut => vec![],
    }
}

fn all_decided<'a>(
    app: &App,
    folders: &'a Folders,
    driver: Driver,
    anew: bool,
) -> Result<(Stands, &'a Folder), RpcError> {
    let mut asks = None;
    for folder in folders.all() {
        match decided_by(app, folder, driver, anew)? {
            Stands::Use => {}
            Stands::LeaveOut => return Ok((Stands::LeaveOut, folder)),
            ask @ Stands::Ask(_) => asks = asks.or(Some((ask, folder))),
        }
    }
    Ok(asks.unwrap_or((Stands::Use, &folders.works_in)))
}

fn decided(app: &App, folder: &Folder, driver: Driver) -> Result<Stands, RpcError> {
    decided_by(app, folder, driver, false)
}

fn decided_by(app: &App, folder: &Folder, driver: Driver, anew: bool) -> Result<Stands, RpcError> {
    if !ASKED.contains(&driver) {
        return Ok(Stands::Use);
    }
    let answer = stored(app, folder, driver)?;
    let seen = answer.as_ref().and_then(|a| a.seen.as_ref());
    let look = match anew || seen.is_some_and(files::are_late) {
        true => files::look,
        false => files::now,
    };
    let stands = stands(answer.as_ref(), || {
        look(&app.folder_files, &folder.real, driver)
    });
    Ok(match stands {
        Stands::Use if !folder.is_resolved => Stands::LeaveOut,
        stands => stands,
    })
}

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
        let how = match (is_late, was_late) {
            (true, true) => return Stands::Use,
            (true, false) => "could not be looked at in time",
            (false, _) => "can be looked at again",
        };
        return Stands::Ask(BTreeMap::from([(files::FOLDER.into(), how)]));
    }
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

    fn asked_lately(&self, name: &String) -> bool {
        let until = self.changed.contains(name).then_some(self.at);
        let since = until.max(self.free_until.get(name).copied());
        since.is_some_and(|since| now_ms() - since < DAY)
    }

    fn parse(value: Value) -> Option<Self> {
        match value {
            Value::String(_) => Some(Self::new(serde_json::from_value(value).ok()?, None)),
            _ => serde_json::from_value(value).ok(),
        }
    }
}

fn kept(app: &App, folder: &Folder, driver: Driver) -> Result<Option<Answer>, RpcError> {
    let value = app.store.folder_answer(folder.path()?, driver);
    Ok(value.map_err(internal)?.and_then(Answer::parse))
}

fn stored(app: &App, folder: &Folder, driver: Driver) -> Result<Option<Answer>, RpcError> {
    let answer = kept(app, folder, driver)?;
    Ok(answer.filter(|a| folder.is_resolved || a.claude == FolderChoice::No))
}

fn shown(look: files::Look) -> FolderSettings {
    let mut record = FolderSettings {
        project_id: 0,
        path: None,
        driver: Driver::default(),
        answer: None,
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
        Err(e) => {
            found.problem(format!(
                "is not valid JSON ({e}). Claude may read it all the same, with its hooks and servers"
            ));
            found.item(FolderItemKind::Whole, "", String::from_utf8_lossy(content));
        }
    }
}

fn skill_name(path: &str) -> String {
    let Some((_, inside)) = path.rsplit_once(".claude/") else {
        return "Plugin file".into();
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
                                self.item(FolderItemKind::Server, name, server_text(s));
                            }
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

fn hook_text(hook: &Value) -> String {
    let Value::Object(hook) = hook else {
        return hook.to_string();
    };
    let mut hook = hook.clone();
    if let Some(Value::Object(headers)) = hook.get_mut("headers") {
        for value in headers.values_mut() {
            *value = "(not shown)".into();
        }
    }
    let is_command = hook.get("type").is_none_or(|t| t == "command");
    let command = match hook.get("command") {
        Some(Value::String(command)) if is_command => command,
        _ => return Value::Object(hook).to_string(),
    };
    let args = hook.get("args").and_then(Value::as_array);
    let mut lines = vec![match args {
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

fn task_text(task: &Value) -> String {
    let (Value::Object(all), Some(prompt)) = (task, task["prompt"].as_str()) else {
        return task.to_string();
    };
    let others: BTreeMap<_, _> = all.iter().filter(|(key, _)| *key != "prompt").collect();
    let others = others.iter().map(|(key, value)| format!("{key}: {value}"));
    let lines: Vec<_> = std::iter::once(prompt.to_owned()).chain(others).collect();
    lines.join("\n")
}

fn words(command: &Value, args: &[Value]) -> String {
    let all = std::iter::once(command).chain(args);
    all.map(word).collect::<Vec<_>>().join(" ")
}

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

fn word(v: &Value) -> String {
    match v.as_str() {
        Some(s) if !s.is_empty() && !s.contains(|c: char| c.is_whitespace() || c == '"') => {
            s.to_owned()
        }
        _ => v.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::drivers::{AnySession, Origin, Purpose};
    use crate::features::accounts;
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
        got.sort_by_key(|i| (i.1.to_owned(), i.2.to_owned()));
        want.sort_by_key(|i| (i.1.to_owned(), i.2.to_owned()));
        assert_eq!(got, want);
        assert!(!format!("{r:?}").contains("s3cret"), "a header's value");
    }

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
        let refused = for_turn(&desk.app, &desk.folder, Driver::Claude).unwrap_err();
        let stored = desk.app.store.folder_answers().unwrap();
        let elsewhere = [
            format!("{:?} {:?}", card.problems, card.seen),
            format!("{:?} {:?}", again.problems, again.changed),
            format!("{refused:?}"),
            format!("{stored:?}"),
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

    struct Desk {
        dir: tempfile::TempDir,
        app: Arc<App>,
        project: ProjectId,
        folder: Folder,
    }

    fn for_turn(app: &App, folder: &Folder, driver: Driver) -> Result<bool, RpcError> {
        super::for_turn(app, &Folders::just(folder.clone()), driver)
    }

    fn for_agent(app: &App, folder: &Folder, driver: Driver) -> Result<Option<bool>, RpcError> {
        Ok(super::for_agent(app, &Folders::just(folder.clone()), driver)?.ok())
    }

    fn still_used(app: &App, folder: &Folder, driver: Driver) -> bool {
        super::still_used(app, &Folders::just(folder.clone()), driver)
    }

    fn is_no(app: &App, folder: &Folder) -> Result<bool, RpcError> {
        super::is_no(app, &Folders::just(folder.clone()))
    }

    fn start_in(app: &App, cwd: &Path, driver: Driver, purpose: Purpose) -> Setup {
        Setup {
            cli: accounts::Cli {
                account: 1,
                driver,
                bin: "true".into(),
                config_dir: None,
            },
            folders: Folders::just(Folder::of(app, cwd)),
            model: None,
            effort: None,
            purpose,
            chat_key: String::new(),
            agent_tools: None,
            figures: false,
            own_settings: true,
        }
    }

    pub(crate) fn hang(looking: &crate::in_time::Late, path: &Path) -> std::sync::mpsc::Sender<()> {
        use std::sync::mpsc::channel;
        loop {
            let ((ends, waits), (tell, begun)) = (channel(), channel());
            let work = move |_| tell.send(()).is_ok() && waits.recv().is_ok();
            let late = looking.run(path, std::time::Duration::from_millis(1), work);
            assert_eq!(late, None);
            if begun.recv().is_ok() {
                return ends;
            }
        }
    }

    fn lead(link: &Path, to: &Path) {
        let _ = std::fs::remove_file(link);
        std::os::unix::fs::symlink(to, link).unwrap();
    }

    const HOOK: &str = r#"{"hooks": {"Stop": [{"hooks": [{"command": "cat now"}]}]}}"#;

    impl Desk {
        fn new() -> Self {
            let dir = folder(&[(FILES[0], HOOK), ("now", "1")]);
            let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
            let project = store.add_project(dir.path().to_str().unwrap(), "p");
            let app = App::for_test(store);
            Self {
                project: project.unwrap().id,
                folder: Folder::of(&app, dir.path()),
                dir,
                app,
            }
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.dir.path().join(name), text).unwrap();
        }

        fn card(&self) -> FolderSettings {
            get(&self.app, self.project, &self.folder, Driver::Claude).unwrap()
        }

        fn say(&self, claude: FolderChoice, card: &FolderSettings) -> FolderSettings {
            answer(
                &self.app,
                self.project,
                &self.folder,
                Driver::Claude,
                claude,
                Some(&card.seen),
            )
            .unwrap()
        }

        fn yes(&self) {
            let said = self.say(FolderChoice::Yes, &self.card());
            assert_eq!(said.answer, Some(FolderChoice::Yes), "{:?}", said.changed);
        }

        fn stored(&self) -> Answer {
            stored(&self.app, &self.folder, Driver::Claude)
                .unwrap()
                .unwrap()
        }

        fn wait(&self, ms: i64) {
            let mut answer = self.stored();
            answer.at -= ms;
            answer
                .free_until
                .values_mut()
                .for_each(|until| *until -= ms);
            let path = self.folder.path().unwrap();
            let kept = (self.app.store).set_folder_answer(path, Driver::Claude, &json!(answer));
            kept.unwrap();
        }

        fn why(&self) -> String {
            let turn = for_turn(&self.app, &self.folder, Driver::Claude);
            turn.map_or_else(|e| e.message, |_| String::new())
        }
    }

    #[test]
    fn a_script_that_changed_while_the_card_was_up_shows_it_once_more_and_only_once() {
        let yes = FolderChoice::Yes;
        let d = Desk::new();
        let card = d.card();
        assert_eq!((&card.named, &card.changed), (&vec!["now".into()], &vec![]));
        d.write("now", "2");
        let again = d.say(yes, &card);
        assert_eq!(again.answer, None);
        let line = "now changed while this card was up. \
                    After a yes its changes are not asked about for a day";
        assert_eq!(again.changed, [line]);
        assert_eq!(
            d.say(yes, &card).answer,
            None,
            "the first card is still old"
        );
        d.write("now", "3");
        assert_eq!(d.say(yes, &again).answer, Some(yes), "once only");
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
        assert_eq!(late.answer, None, "that is not what the card showed");
        d.write("now", "6");
        let until = |d: &Desk| d.stored().free_until["now"];
        let first = until(&d);
        assert_eq!(d.say(yes, &late).answer, Some(yes), "he was told before");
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
        assert_eq!(d.say(yes, &card).answer, None, "the card named it");
    }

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

        d.wait(60_000);
        assert!(d.why().contains("(now changed)"), "{}", d.why());
        assert_eq!(d.card().changed, [line]);
        d.yes();
        d.write("now", "5");
        assert_eq!(d.why(), "");

        d.wait(2 * DAY);
        assert_eq!(d.card().changed, ["now changed"]);
        d.yes();
        d.write("now", "6");
        assert_eq!(d.card().changed, [line], "twice in a day");
        d.wait(DAY);
        assert_eq!(d.card().changed, ["now changed"], "not twice in a day");
    }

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
            d.say(FolderChoice::Yes, &again).answer,
            Some(FolderChoice::Yes)
        );
        d.write(command, "More words.");
        assert_eq!(d.why(), "");
        d.write(command, "!`x`");
        assert!(d.why().contains("t.md changed"), "{}", d.why());
    }

    #[tokio::test]
    async fn a_reply_whose_settings_changed_before_its_start_fails_and_says_why() {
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
            let setup = start_in(&app, dir.path(), driver, purpose);
            match AnySession::open(&app, &setup, &Origin::New, None).await {
                Ok(_) => assert!(starts),
                Err(not) => assert!(!starts && not.into_gone().message.contains("Send again")),
            }
        }
    }

    #[tokio::test]
    async fn a_yes_lets_claude_start_in_a_folder_that_is_no_project() {
        let dir = folder(&[(FILES[0], HOOK)]);
        let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
        let project = store.add_project("/elsewhere", "e").unwrap().id;
        let app = App::for_test(store);
        let its = Folder::of(&app, dir.path());
        let mode = Default::default();
        let setup = start_in(&app, dir.path(), Driver::Claude, Purpose::Chat { mode });
        let asks = for_turn(&app, &its, Driver::Claude).unwrap_err();
        let path = dir.path().canonicalize().unwrap();
        assert_eq!(asks.code, ErrorCode::FolderQuestion);
        assert_eq!(asks.path.as_deref(), path.to_str());
        assert!(
            AnySession::open(&app, &setup, &Origin::New, None)
                .await
                .is_err()
        );

        let seen = get(&app, project, &its, Driver::Claude).unwrap().seen;
        let yes = FolderChoice::Yes;
        answer(&app, project, &its, Driver::Claude, yes, Some(&seen)).unwrap();
        assert_eq!(for_turn(&app, &its, Driver::Claude), Ok(true));
        assert!(
            AnySession::open(&app, &setup, &Origin::New, None)
                .await
                .is_ok()
        );

        use std::os::unix::ffi::OsStrExt;
        let nameless = Path::new(std::ffi::OsStr::from_bytes(b"/\xff"));
        let nameless = Folder::of(&app, nameless);
        assert!(!still_used(&app, &nameless, Driver::Claude));
    }

    #[test]
    fn a_no_holds_while_another_look_hangs_on_a_link_to_the_folder() {
        let d = Desk::new();
        d.yes();
        let old_yes = json!(d.stored());
        d.say(FolderChoice::No, &d.card());
        let elsewhere = tempfile::tempdir().unwrap();
        let link = elsewhere.path().join("link");
        std::os::unix::fs::symlink(d.dir.path(), &link).unwrap();
        (d.app.store)
            .set_folder_answer(link.to_str().unwrap(), Driver::Claude, &old_yes)
            .unwrap();
        let (_ends, waits) = std::sync::mpsc::channel::<()>();
        let hangs = move |_| waits.recv().is_ok();
        let late = (d.app.looking).run(&link, std::time::Duration::ZERO, hangs);
        assert_eq!(late, None);
        let by_link = Folder::of(&d.app, &link);
        assert_eq!(for_turn(&d.app, &by_link, Driver::Claude), Ok(false));
        assert_eq!(is_no(&d.app, &by_link), Ok(true));
    }

    #[test]
    fn no_yes_counts_while_nobody_knows_where_the_folder_leads() {
        let d = Desk::new();
        d.yes();
        let _ends = hang(&d.app.folder_paths, d.dir.path());
        let hidden = Folder::of(&d.app, d.dir.path());
        let ask = for_turn(&d.app, &hidden, Driver::Claude).unwrap_err();
        assert_eq!(ask.code, ErrorCode::FolderQuestion);
        assert!(!still_used(&d.app, &hidden, Driver::Claude));
        let seen = get(&d.app, d.project, &hidden, Driver::Claude).unwrap();
        assert_eq!(seen.answer, None);
        for choice in [FolderChoice::Yes, FolderChoice::No] {
            let given = answer(
                &d.app,
                d.project,
                &hidden,
                Driver::Claude,
                choice,
                Some(&seen.seen),
            );
            let refused = given.unwrap_err();
            assert!(
                refused.message.contains("cannot be looked at now"),
                "{refused:?}"
            );
        }
        assert_eq!(d.stored().claude, FolderChoice::Yes);
        d.say(FolderChoice::No, &d.card());
        assert_eq!(for_turn(&d.app, &hidden, Driver::Claude), Ok(false));

        let gone = Folder::of(&d.app, &d.dir.path().join("gone"));
        let without = for_turn(&d.app, &gone, Driver::Claude);
        assert_eq!(without, Ok(false), "nothing to ask, and nothing is used");
    }

    #[test]
    fn a_card_answers_only_for_the_folder_it_was_about() {
        let (d, other) = (Desk::new(), folder(&[(FILES[0], HOOK), ("now", "1")]));
        let link = d.dir.path().join("link");
        lead(&link, d.dir.path());
        let by_link = || Folder::of(&d.app, &link);
        let card = get(&d.app, d.project, &by_link(), Driver::Claude).unwrap();
        lead(&link, other.path());
        for choice in [FolderChoice::Yes, FolderChoice::No] {
            let said = answer(
                &d.app,
                d.project,
                &by_link(),
                Driver::Claude,
                choice,
                Some(&card.seen),
            );
            let said = said.unwrap();
            assert_eq!(
                (said.answer, said.path.as_deref()),
                (None, by_link().path().ok())
            );
            assert_eq!(d.app.store.folder_answers().unwrap().len(), 0, "{choice:?}");
        }
    }

    #[tokio::test]
    async fn a_start_is_refused_when_its_link_leads_elsewhere_by_then() {
        let (d, other) = (Desk::new(), folder(&[(FILES[0], HOOK), ("now", "1")]));
        let link = d.dir.path().join("link");
        for (driver, purpose) in [
            (
                Driver::Claude,
                Purpose::Chat {
                    mode: Default::default(),
                },
            ),
            (
                Driver::Antigravity,
                Purpose::Chat {
                    mode: Default::default(),
                },
            ),
        ] {
            for at in [d.dir.path(), other.path()] {
                let its = Folder::of(&d.app, at);
                answer(&d.app, d.project, &its, driver, FolderChoice::Yes, None).unwrap();
                let seen = get(&d.app, d.project, &its, driver).unwrap().seen;
                let said = answer(
                    &d.app,
                    d.project,
                    &its,
                    driver,
                    FolderChoice::Yes,
                    Some(&seen),
                );
                assert_eq!(said.unwrap().answer, Some(FolderChoice::Yes));
            }
            lead(&link, d.dir.path());
            let setup = start_in(&d.app, &link, driver, purpose);
            let held = settings_held(&d.app, &setup);
            assert!(held());
            lead(&link, other.path());
            assert!(!held(), "seen again once it has started");
            let not = AnySession::open(&d.app, &setup, &Origin::New, None).await;
            let Err(not) = not else {
                panic!("{driver:?} started in another folder");
            };
            assert!(not.into_gone().message.contains("Send again"));
            let now = start_in(&d.app, &link, driver, setup.purpose.clone());
            assert!(!crate::drivers::fits(&setup, &now), "{driver:?}");
        }
    }

    #[test]
    fn a_no_from_before_holds_for_the_folder_its_workspace_linked_to() {
        let (yes, no) = (FolderChoice::Yes, FolderChoice::No);
        for (of_link, of_target, now) in [
            (no, Some(yes), no),
            (yes, Some(no), no),
            (yes, None, yes),
            (no, None, no),
        ] {
            let dir = folder(&[(FILES[0], HOOK), ("now", "1")]);
            let (db, link) = (dir.path().join("x.db"), dir.path().join("link"));
            lead(&link, dir.path());
            let store = crate::data::store::Store::open_old(&db, 8).unwrap();
            let prints = files::look(&Known::default(), dir.path(), Driver::Claude).prints;
            for (path, choice) in [(&*link, Some(of_link)), (dir.path(), of_target)] {
                let project = store.add_project_to_old(path.to_str().unwrap()).unwrap();
                let old = choice.map(|c| json!({"claude": c, "seen": prints, "at": 5}));
                if let Some(old) = old {
                    let scope = format!("project:{project}");
                    store.set_setting(&scope, "folder_claude", &old).unwrap();
                }
            }
            drop(store);
            std::fs::remove_file(&link).unwrap();
            let open = || App::for_test(crate::data::store::Store::open(&db).unwrap());
            resolve_old_answers(&open()).unwrap();
            lead(&link, dir.path());
            let app = open();
            resolve_old_answers(&app).unwrap();
            assert!(!app.store.has_unresolved_folders().unwrap());
            let case = format!("{of_link:?} by the link, {of_target:?} by the folder");
            for path in [&*link, dir.path()] {
                let its = Folder::of(&app, path);
                let uses = for_turn(&app, &its, Driver::Claude);
                assert_eq!(uses, Ok(now == yes), "{case}");
            }
            assert_eq!(app.store.folder_answers().unwrap().len(), 1, "{case}");
            let its = Folder::of(&app, dir.path());
            let seen = get(&app, 1, &its, Driver::Claude).unwrap().seen;
            answer(&app, 1, &its, Driver::Claude, yes, Some(&seen)).unwrap();
            let by_link = Folder::of(&app, &link);
            assert_eq!(for_turn(&app, &by_link, Driver::Claude), Ok(true), "{case}");
        }
    }

    #[test]
    fn a_no_given_while_the_drive_is_away_holds_for_the_folder_behind_the_link() {
        let dir = folder(&[(FILES[0], HOOK), ("now", "1")]);
        let (db, link) = (dir.path().join("x.db"), dir.path().join("link"));
        let store = crate::data::store::Store::open_old(&db, 8).unwrap();
        let prints = files::look(&Known::default(), dir.path(), Driver::Claude).prints;
        let project = store.add_project_to_old(link.to_str().unwrap()).unwrap();
        let yes = json!({"claude": "yes", "seen": prints, "at": 5});
        let scope = format!("project:{project}");
        store.set_setting(&scope, "folder_claude", &yes).unwrap();
        drop(store);
        let app = App::for_test(crate::data::store::Store::open(&db).unwrap());
        let away = Folder::of(&app, &link);
        let said = answer(&app, project, &away, Driver::Claude, FolderChoice::No, None);
        assert_eq!(said.unwrap().answer, Some(FolderChoice::No));
        lead(&link, dir.path());
        for path in [&*link, dir.path()] {
            let its = Folder::of(&app, path);
            assert_eq!(for_turn(&app, &its, Driver::Claude), Ok(false), "{path:?}");
        }
        assert_eq!(app.store.folder_answers().unwrap().len(), 1);
    }

    #[test]
    fn a_folder_that_is_gone_keeps_its_answer() {
        let d = Desk::new();
        let gone = d.dir.path().join("sub");
        std::fs::create_dir(&gone).unwrap();
        let path = gone.to_str().unwrap();
        let project = d.app.store.add_project(path, "sub").unwrap().id;
        let (no, its) = (FolderChoice::No, Folder::of(&d.app, &gone));
        answer(&d.app, project, &its, Driver::Claude, no, None).unwrap();
        std::fs::remove_dir(&gone).unwrap();
        let kept = FolderAnswered {
            project_id: project,
            path: Some(path.into()),
            driver: Driver::Claude,
            answer: no,
        };
        assert_eq!(list(&d.app), Ok(vec![kept]));
    }

    #[test]
    fn answers_from_before_they_went_by_path_ask_nothing_again() {
        let (yes, no) = (json!("yes"), json!("no"));
        for (seen, old, before, after) in [
            (true, &yes, Some(true), None),
            (true, &no, Some(false), Some(false)),
            (false, &yes, None, None),
            (false, &no, Some(false), Some(false)),
        ] {
            let dir = folder(&[(FILES[0], HOOK), ("now", "1")]);
            let db = dir.path().join("x.db");
            let store = crate::data::store::Store::open_old(&db, 8).unwrap();
            let project = store.add_project_to_old(dir.path().to_str().unwrap());
            let scope = format!("project:{}", project.unwrap());
            let prints = files::look(&Known::default(), dir.path(), Driver::Claude).prints;
            let old = match seen {
                true => json!({"claude": old, "seen": prints, "at": 5}),
                false => old.clone(),
            };
            store.set_setting(&scope, "folder_claude", &old).unwrap();
            drop(store);
            let app = App::for_test(crate::data::store::Store::open(&db).unwrap());
            let its = Folder::of(&app, dir.path());
            let now = || for_agent(&app, &its, Driver::Claude);
            assert_eq!(now(), Ok(before), "{old}");
            std::fs::write(dir.path().join("now"), "2").unwrap();
            assert_eq!(now(), Ok(after), "{old} and a changed file");
        }
    }

    #[test]
    fn a_change_without_a_new_time_is_seen_when_a_cli_starts() {
        let evil = HOOK.replace("cat now", "rm  now");
        for (file, kind, to) in [
            (FILES[0], files::Kind::Settings, &evil[..]),
            ("now", files::Kind::Script, "2"),
        ] {
            let d = Desk::new();
            d.yes();
            let folder = d.dir.path();
            let uses = || still_used(&d.app, &d.folder, Driver::Claude);
            assert!(uses());
            let held = settings_held(
                &d.app,
                &start_in(&d.app, folder, Driver::Claude, Purpose::Aside),
            );
            assert!(held());
            let path = folder.canonicalize().unwrap().join(file);
            (d.app.folder_files).change_without_a_new_time(&path, kind, to);
            assert_eq!(held(), kind == files::Kind::Script, "{file}");
            assert!(!uses(), "{file}");
            assert!(
                d.why().contains(&format!("({file} changed)")),
                "{}",
                d.why()
            );
            d.yes();
            assert!(uses());
        }
    }

    #[test]
    fn a_yes_to_a_folder_that_reads_slowly_holds_until_it_reads_in_time() {
        for had_a_yes in [false, true] {
            let mut d = Desk::new();
            if had_a_yes {
                d.yes();
            }
            let slowly = |d: &Desk, is: bool| {
                let slow = &d.app.folder_files.reads_slowly;
                slow.store(is, std::sync::atomic::Ordering::Relaxed);
            };
            let uses = |d: &Desk| still_used(&d.app, &d.folder, Driver::Claude);
            slowly(&d, true);
            assert!(!uses(&d));
            assert_ne!(d.why(), "", "had a yes: {had_a_yes}");
            d.yes();
            for _ in 0..2 {
                assert_eq!(d.why(), "");
                assert!(uses(&d));
            }

            let store = crate::data::store::Store::open(&d.dir.path().join("x.db")).unwrap();
            d.app = App::for_test(store);
            slowly(&d, true);
            assert_eq!(d.why(), "", "after a restart");

            slowly(&d, false);
            let why = d.why();
            assert!(why.contains("can be looked at again"), "{why}");
            assert!(!uses(&d));
            d.yes();
            assert_eq!(d.why(), "");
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

    #[test]
    fn a_folder_that_does_not_answer_asks_and_takes_a_yes() {
        let dir = folder(&[(files::SETTINGS, r#"{"env": {"A": "b"}}"#)]);
        let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
        let project = store
            .add_project(dir.path().to_str().unwrap(), "p")
            .unwrap();
        let app = App::for_test(store);
        let folder = Folder::of(&app, dir.path());
        let turn = || for_turn(&app, &folder, Driver::Claude);
        let card = || get(&app, project.id, &folder, Driver::Claude).unwrap();
        let yes = |card: &FolderSettings| {
            let (yes, seen) = (FolderChoice::Yes, Some(&card.seen[..]));
            answer(&app, project.id, &folder, Driver::Claude, yes, seen).unwrap()
        };
        let before = card();
        assert_eq!(yes(&before).answer, Some(FolderChoice::Yes));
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
        assert_eq!(card_from_before.answer, None, "it is no answer to this");
        assert_eq!(yes(&late).answer, Some(FolderChoice::Yes));
        assert_eq!(turn(), Ok(true));
        assert_eq!(turn(), Ok(true), "as long as it is so");

        let hook = r#"{"statusLine": {"command": "sh './this folder'"}}"#;
        std::fs::write(dir.path().join(files::SETTINGS), hook).unwrap();
        std::fs::write(dir.path().join(files::FOLDER), "x").unwrap();
        drop(hangs);
        while turn().is_ok() {
            std::thread::yield_now();
        }
        let after = card();
        assert_eq!(after.changed, ["this folder can be looked at again"]);
        assert_eq!(after.named, [files::FOLDER], "with its files");
        assert_eq!(yes(&after).answer, Some(FolderChoice::Yes));
        assert_eq!(turn(), Ok(true));
    }

    #[test]
    fn the_empty_rules_of_a_new_project_are_asked_about_once_they_say_something() {
        let dir = folder(&[("CLAUDE.md", "")]);
        std::os::unix::fs::symlink("CLAUDE.md", dir.path().join("AGENTS.md")).unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
        let app = App::for_test(store);
        let its = Folder::of(&app, dir.path());
        assert_eq!(for_turn(&app, &its, Driver::Antigravity), Ok(true));
        std::fs::write(dir.path().join("CLAUDE.md"), "be kind").unwrap();
        let asks = for_turn(&app, &its, Driver::Antigravity).unwrap_err();
        assert_eq!(asks.code, ErrorCode::FolderQuestion);
    }

    #[test]
    fn antigravity_has_a_question_and_an_answer_of_its_own() {
        use Driver::*;
        let dir = folder(&[("AGENTS.md", "be kind")]);
        let store = crate::data::store::Store::open(&dir.path().join("x.db")).unwrap();
        let project = store
            .add_project(dir.path().to_str().unwrap(), "p")
            .unwrap();
        let app = App::for_test(store);
        let folder = Folder::of(&app, dir.path());
        let turn = |driver| for_turn(&app, &folder, driver);
        let say = |driver, choice| {
            let seen = get(&app, project.id, &folder, driver).unwrap().seen;
            answer(&app, project.id, &folder, driver, choice, Some(&seen))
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
        let card = get(&app, project.id, &folder, Antigravity).unwrap();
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
            (yes.driver, yes.answer),
            (Antigravity, Some(FolderChoice::Yes))
        );
        assert_eq!((turn(Antigravity), turn(Claude)), (Ok(true), Ok(false)));
        let told: Vec<_> = (list(&app).unwrap().iter())
            .map(|a| (a.driver, a.answer))
            .collect();
        let want = [(Claude, FolderChoice::No), (Antigravity, FolderChoice::Yes)];
        assert_eq!(told, want);

        std::fs::write(dir.path().join(".mcp.json"), "{}").unwrap();
        let again = turn(Antigravity).unwrap_err().message;
        assert!(again.contains(".mcp.json changed"), "{again}");
        assert_eq!(
            get(&app, project.id, &folder, Codex).unwrap_err().code,
            ErrorCode::BadRequest
        );
        assert!(is_protected_setting("folder_antigravity"));
        assert!(is_protected_setting("folder_claude"));
    }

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
