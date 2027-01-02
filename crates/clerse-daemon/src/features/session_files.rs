use super::describe::auto_chat_initial_title;
use super::transcripts::{self, NoProjectDir};
use crate::App;
use crate::data::store::Store;
use crate::drivers::claude::{
    RowOrigin, RowRead, SessionRow, is_only_ours, is_refused, row_origins, session_rows,
};
use crate::errors::{internal, not_found};
use crate::in_time::lock;
use clerse_protocol::{AccountId, Driver, ProjectId, RpcError, Session};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use tokio::sync::oneshot;

/// What the CLI wraps its own `user` rows in (strings in CLI 2.1.358). Any other tag is the person's:
/// prompts often start with one, and a paste stands in `<pasted_content id="…">`.
const CLI_TAGS: &[&str] = &[
    "agent-message",
    "bash-exit-code",
    "bash-stderr",
    "bash-stdout",
    "browser_instruction",
    "cross-session-message",
    "fork-boilerplate",
    "ide_opened_file",
    "ide_selection",
    "local-command-caveat",
    "local-command-stderr",
    "local-command-stdout",
    "mcp-polling-update",
    "mcp-resource-update",
    "relay",
    "remote-review",
    "system-note",
    "system-reminder",
    "task-notification",
    "teammate-message",
    "user-prompt-submit-hook",
    "wake",
];

const CLI_TAGS_WITH_ATTRIBUTE: &[&str] = &[
    "<browser tabGroupId=\"",
    "<channel source=\"",
    "<terminal name=\"",
];

const FILLER_WHEN_A_SESSION_GOES_ON: &str = "No response requested.";
const INTERRUPTION: &str = "[Request interrupted by user";
const PROGRAM_OF_A_SCRIPT: &str = "sdk-cli";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionFile {
    id: String,
    title: Option<String>,
    last_used: i64,
    pub(super) messages: u32,
    entrypoint: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FileStamp {
    size: u64,
    modified: SystemTime,
}

struct CachedFile {
    stamp: FileStamp,
    session: Option<SessionFile>,
}

#[derive(Default)]
pub(crate) struct SessionFiles {
    projects: HashMap<PathBuf, HashMap<String, CachedFile>>,
}

pub(crate) type OfEachProject = HashMap<ProjectId, Arc<tokio::sync::Mutex<SessionFiles>>>;

impl SessionFiles {
    pub(super) fn list(
        &mut self,
        transcripts_dir: &Path,
        project_dir: &Path,
        is_stopped: &dyn Fn() -> bool,
    ) -> io::Result<Vec<SessionFile>> {
        let Some(dir) = sessions_dir(transcripts_dir, project_dir)? else {
            return Ok(Vec::new());
        };

        let cache = self.projects.entry(dir.clone()).or_default();
        let mut known = std::mem::take(cache);
        for entry in std::fs::read_dir(&dir)? {
            if is_stopped() {
                return Err(io::Error::other("nobody waits for the list any more"));
            }
            let entry = entry?;
            let Some(id) = session_id(&entry.file_name()) else {
                continue;
            };
            match read_if_changed(&entry.path(), &id, known.remove(&id)) {
                Ok(Some(file)) => {
                    cache.insert(id, file);
                }
                Ok(None) => {}
                Err(e) => eprintln!("clerse-daemon: could not read the session file {id}: {e}"),
            }
        }

        let mut sessions: Vec<_> = (cache.values()).filter_map(|f| f.session.clone()).collect();
        sessions.sort_by(|a, b| (b.last_used.cmp(&a.last_used)).then_with(|| a.id.cmp(&b.id)));
        Ok(sessions)
    }
}

pub(crate) struct Found {
    sessions: Vec<Session>,
    refused: Option<io::Error>,
}

impl Found {
    pub(crate) fn unknown_to(self, store: &Store) -> Result<Vec<Session>, RpcError> {
        let known = store.known_sessions().map_err(internal)?;
        let mut sessions = self.sessions;
        sessions.retain(|s| !known.contains(&s.session_id));
        match self.refused {
            Some(e) if sessions.is_empty() => {
                Err(internal(format!("the sessions could not be listed: {e}")))
            }
            _ => Ok(sessions),
        }
    }
}

struct Login {
    account: AccountId,
    projects: PathBuf,
}

pub(super) struct RunsIn {
    pub(super) folder: String,
    pub(super) repos: Option<Vec<String>>,
}

pub(super) fn folders(app: &App, project_id: ProjectId) -> Result<Vec<RunsIn>, RpcError> {
    let project = (app.store.get_project(project_id).map_err(internal)?)
        .ok_or_else(|| not_found(format!("no project {project_id}")))?;
    let mut all = vec![RunsIn {
        folder: project.path,
        repos: None,
    }];
    let chats = app.store.repos_in(project_id).map_err(internal)?;
    let repos = chats.into_iter().flat_map(|(_, repos)| repos);
    let repos = repos.map(|folder| (vec![folder.clone()], folder));
    for (repos, folder) in repos.chain(project.home.map(|home| (vec![], home))) {
        if all.iter().all(|known| known.folder != folder) {
            let repos = Some(repos);
            all.push(RunsIn { folder, repos });
        }
    }
    Ok(all)
}

pub(crate) async fn find(app: &App, project_id: ProjectId) -> Result<Found, RpcError> {
    let folders = folders(app, project_id)?;
    let accounts = app.store.accounts().map_err(internal)?.into_iter();
    let logins: Vec<_> = accounts
        .filter(|a| a.driver == Driver::Claude)
        .map(|a| Login {
            account: a.id,
            projects: transcripts::projects_dir(&app.transcripts_dir, a.config_dir.as_deref()),
        })
        .collect();
    let files = (lock(&app.session_files).entry(project_id).or_default()).clone();
    let mut files = files.lock_owned().await;
    let (reader, _waits_for_it) = oneshot::channel::<()>();
    tokio::task::spawn_blocking(move || {
        let is_stopped = || reader.is_closed();
        find_in(&mut files, &logins, &folders, &is_stopped)
    })
    .await
    .map_err(internal)
}

fn find_in(
    files: &mut SessionFiles,
    logins: &[Login],
    folders: &[RunsIn],
    is_stopped: &dyn Fn() -> bool,
) -> Found {
    let (mut found, mut refused, mut listed) = (vec![], None, HashSet::new());
    for Login { account, projects } in logins {
        let is_shared = (projects.canonicalize()).is_ok_and(|real| !listed.insert(real));
        if is_shared {
            continue;
        }
        let mut first = HashSet::new();
        for RunsIn { folder, .. } in folders {
            match files.list(projects, Path::new(folder), is_stopped) {
                Ok(sessions) => {
                    let typed = (sessions.into_iter())
                        .filter(|s| first.insert(s.id.clone()))
                        .filter(|s| s.entrypoint.as_deref() != Some(PROGRAM_OF_A_SCRIPT));
                    found.extend(typed.map(|s| Session {
                        session_id: s.id,
                        account_id: *account,
                        title: s.title,
                        last_used: s.last_used,
                        messages: s.messages,
                    }));
                }
                Err(e) => {
                    eprintln!(
                        "clerse-daemon: could not list the sessions of account {account}: {e}"
                    );
                    refused = Some(e);
                }
            }
        }
    }
    found.sort_by_key(|s| Reverse(s.last_used));
    Found {
        sessions: found,
        refused,
    }
}

fn sessions_dir(transcripts_dir: &Path, project_dir: &Path) -> io::Result<Option<PathBuf>> {
    let cwd = (project_dir.to_str())
        .ok_or_else(|| io::Error::other("the project folder's name is not UTF-8"))?;
    let key = transcripts::cwd_key(cwd);
    match transcripts::project_dir_to_read(transcripts_dir, &key) {
        Ok(dir) => Ok(Some(dir)),
        Err(NoProjectDir::RootMissing | NoProjectDir::ParentMissing) => Ok(None),
        Err(NoProjectDir::Unreadable { why, .. } | NoProjectDir::Refused { why, .. }) => {
            Err(io::Error::other(why))
        }
    }
}

pub(super) fn open_session(
    transcripts_dir: &Path,
    project_dir: &Path,
    id: &str,
) -> io::Result<File> {
    let not_found = |what| io::Error::new(io::ErrorKind::NotFound, what);
    let id = transcripts::parse_canonical_uuid(id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not the id of a session"))?;
    let dir = sessions_dir(transcripts_dir, project_dir)?
        .ok_or_else(|| not_found("the project has no sessions"))?;
    let path = dir.join(format!("{id}.jsonl"));
    if !std::fs::symlink_metadata(&path)?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    open_regular(&path)
}

fn session_id(file_name: &OsStr) -> Option<String> {
    transcripts::parse_canonical_uuid(file_name.to_str()?.strip_suffix(".jsonl")?)
}

fn read_if_changed(
    path: &Path,
    id: &str,
    known: Option<CachedFile>,
) -> io::Result<Option<CachedFile>> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Ok(None);
    }
    let on_disk = stamp(&meta)?;
    if let Some(known) = known
        && known.stamp == on_disk
    {
        return Ok(Some(known));
    }
    let file = open_regular(path)?;
    let stamp = stamp(&file.metadata()?)?;
    let session = parse_session(BufReader::new(file), id, stamp.modified)?;
    Ok(Some(CachedFile { stamp, session }))
}

pub(super) fn stamp(meta: &std::fs::Metadata) -> io::Result<FileStamp> {
    Ok(FileStamp {
        size: meta.len(),
        modified: meta.modified()?,
    })
}

pub(super) fn open_regular(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    Ok(file)
}

fn parse_session(
    file: impl BufRead + Seek,
    id: &str,
    modified: SystemTime,
) -> io::Result<Option<SessionFile>> {
    Ok(read_rows(file, Rows::add)?.finish(id, modified))
}

pub(super) fn read_rows<S: Default>(
    mut file: impl BufRead + Seek,
    add: impl Fn(&mut S, SessionRow),
) -> io::Result<S> {
    let mut written_again = HashMap::new();
    let read = read_once(&mut file, &add, &mut written_again)?;
    if written_again.is_empty() {
        return Ok(read);
    }
    file.rewind()?;
    read_once(&mut file, &add, &mut written_again)
}

fn read_once<S: Default>(
    file: &mut impl BufRead,
    add: impl Fn(&mut S, SessionRow),
    written_again: &mut HashMap<String, SessionRow>,
) -> io::Result<S> {
    let mut whole = std::mem::take(written_again);
    let is_first_time = whole.is_empty();
    let (mut read, mut cut) = (S::default(), HashSet::new());
    let (mut line, mut written) = (vec![], 0);
    while file.read_until(b'\n', &mut line)? > 0 {
        for mut row in session_rows(&line) {
            row.written = written;
            written += 1;
            let uuid = row.uuid.as_str().unwrap_or_default();
            if row.read == RowRead::Broken {
                match whole.remove(uuid) {
                    Some(whole) => row = whole,
                    None => _ = cut.insert(uuid.to_owned()),
                }
            } else if is_first_time && !uuid.is_empty() && cut.contains(uuid) {
                written_again.entry(uuid.to_owned()).or_insert(row);
                continue;
            }
            if row.is_sidechain != true && row.kind != "session-owner" {
                add(&mut read, row);
            }
        }
        line.clear();
    }
    Ok(read)
}

#[derive(Default)]
pub(super) struct GivenNames {
    by_user: Option<String>,
    by_claude: Option<String>,
}

impl GivenNames {
    pub(super) fn add(&mut self, row: &SessionRow) {
        match row.kind.as_str() {
            Some("custom-title") => replace(&mut self.by_user, &row.custom_title),
            Some("ai-title") => replace(&mut self.by_claude, &row.ai_title),
            _ => {}
        }
    }

    pub(super) fn first(self) -> Option<String> {
        self.by_user.or(self.by_claude)
    }
}

#[derive(Default)]
struct Rows {
    names: GivenNames,
    first_text: Option<String>,
    first_command: Option<String>,
    last_used: Option<i64>,
    thread: Thread<()>,
    entrypoint: Option<String>,
}

impl Rows {
    fn add(&mut self, row: SessionRow) {
        self.last_used = self.last_used.max(timestamp_ms(&row.timestamp));
        if self.entrypoint.is_none() {
            self.entrypoint = entrypoint(&row);
        }
        self.names.add(&row);
        let says = what_it_says(&row);
        let typed = says.iter().find_map(|says| match says {
            Says::Person(parts) => words_first(parts),
            _ => None,
        });
        match typed {
            Some(Typed::Text(text)) if self.first_text.is_none() => {
                self.first_text = auto_chat_initial_title(&without_paste_tags(text));
            }
            Some(Typed::Command(command)) if self.first_command.is_none() => {
                self.first_command = auto_chat_initial_title(&without_paste_tags(command));
            }
            _ => {}
        }
        self.thread.add(&row, says, |_| ());
    }

    fn finish(self, id: &str, modified: SystemTime) -> Option<SessionFile> {
        let messages = u32::try_from(self.thread.into_chat().messages.len()).unwrap_or(u32::MAX);
        (messages > 0).then(|| SessionFile {
            id: id.to_owned(),
            title: (self.names.first())
                .or(self.first_text)
                .or(self.first_command),
            last_used: self.last_used.unwrap_or_else(|| system_time_ms(modified)),
            messages,
            entrypoint: self.entrypoint,
        })
    }
}

fn replace(title: &mut Option<String>, new: &Value) {
    if let Some(new) = new.as_str().and_then(auto_chat_initial_title) {
        *title = Some(new);
    }
}

pub(super) fn entrypoint(row: &SessionRow) -> Option<String> {
    row.entrypoint.as_str().map(str::to_owned)
}

pub(super) enum Written {
    OnlyByUs(FileStamp),
    ByAnotherProgram,
}

pub(super) fn who_wrote(path: &Path, after: Option<i64>) -> io::Result<Written> {
    let file = open_regular(path)?;
    let before = stamp(&file.metadata()?)?;
    let last_change = system_time_ms(before.modified);
    let counts = |row: &RowOrigin| {
        let written = || timestamp_ms(&row.timestamp).unwrap_or(last_change);
        is_message_of_another_program(row) && after.is_none_or(|after| written() > after)
    };
    let (mut file, mut line) = (BufReader::new(file), vec![]);
    while file.read_until(b'\n', &mut line)? > 0 {
        if row_origins(&line).iter().any(counts) {
            return Ok(Written::ByAnotherProgram);
        }
        line.clear();
    }
    Ok(Written::OnlyByUs(before))
}

fn is_message_of_another_program(row: &RowOrigin) -> bool {
    let is_another = (row.entrypoint.as_str()).is_some_and(|program| !is_only_ours(program));
    let may_be_message = match row.kind.as_str() {
        Some("user" | "assistant") => true,
        Some("attachment") if row.is_broken && row.attachment.is_null() => true,
        Some("attachment") => is_typed_into_reply(&row.attachment),
        Some(_) => false,
        None => row.is_broken,
    };
    is_another && may_be_message && row.is_sidechain != true
}

pub(super) fn timestamp_ms(v: &Value) -> Option<i64> {
    let at: jiff::Timestamp = v.as_str()?.parse().ok()?;
    Some(at.as_millisecond())
}

fn is_compaction(row: &SessionRow) -> bool {
    row.kind == "system" && row.subtype == "compact_boundary"
}

fn is_interruption(row: &SessionRow) -> bool {
    let content = &row.message["content"];
    let blocks = content.as_array().into_iter().flatten();
    let mut texts = (blocks.filter_map(|block| block["text"].as_str())).chain(content.as_str());
    row.kind == "user" && texts.any(|text| text.starts_with(INTERRUPTION))
}

fn is_filler(row: &SessionRow) -> bool {
    row.message["model"] == "<synthetic>"
        && row.message["content"][0]["text"] == FILLER_WHEN_A_SESSION_GOES_ON
}

fn is_typed_into_reply(attachment: &Value) -> bool {
    attachment["type"] == "queued_command" && attachment["commandMode"] == "prompt"
}

pub(super) enum Typed<'a> {
    Text(&'a str),
    Command(String),
    Attachment(&'a Value),
}

fn words_first<'p, 'a>(parts: &'p [Typed<'a>]) -> Option<&'p Typed<'a>> {
    let is_attachment = |part: &&Typed| matches!(part, Typed::Attachment(_));
    parts.iter().min_by_key(is_attachment)
}

pub(super) enum Says<'a> {
    Compacted,
    Interrupted,
    Person(Vec<Typed<'a>>),
    Reply {
        message: Option<&'a str>,
        calls: Vec<&'a str>,
    },
    Results(Vec<ResultOf<'a>>),
}

pub(super) struct ResultOf<'a> {
    pub call: &'a str,
    is_refused: bool,
}

pub(super) fn what_it_says(row: &SessionRow) -> Vec<Says<'_>> {
    let blocks = |kind: &'static str| {
        let content = row.message["content"].as_array();
        content
            .into_iter()
            .flatten()
            .filter(move |block| block["type"] == kind)
    };
    match row.kind.as_str() {
        _ if is_compaction(row) => vec![Says::Compacted],
        Some("assistant") if is_filler(row) => vec![],
        Some("assistant") => vec![Says::Reply {
            message: row.message["id"].as_str(),
            calls: (blocks("tool_use").filter_map(|block| block["id"].as_str())).collect(),
        }],
        Some("user" | "attachment") => {
            let results: Vec<_> = blocks("tool_result")
                .filter_map(|block| {
                    Some(ResultOf {
                        call: block["tool_use_id"].as_str()?,
                        is_refused: is_refused(block),
                    })
                })
                .collect();
            let typed = typed_parts(row);
            let results = (!results.is_empty()).then_some(Says::Results(results));
            let stop = is_interruption(row).then_some(Says::Interrupted);
            let typed = (!typed.is_empty()).then_some(Says::Person(typed));
            [results, stop, typed].into_iter().flatten().collect()
        }
        _ => vec![],
    }
}

fn typed_parts(row: &SessionRow) -> Vec<Typed<'_>> {
    let content = match row.kind.as_str() {
        Some("user") if row.is_meta != true && row.is_compact_summary != true => {
            &row.message["content"]
        }
        Some("attachment") if is_typed_into_reply(&row.attachment) => &row.attachment["prompt"],
        _ => return vec![],
    };
    if let Some(text) = content.as_str() {
        return typed_text(text).into_iter().collect();
    }
    let blocks = content.as_array().map_or(&[][..], Vec::as_slice);
    (blocks.iter().filter(|block| block["type"] != "tool_result"))
        .filter_map(typed_block)
        .collect()
}

fn typed_block(block: &Value) -> Option<Typed<'_>> {
    match block["text"].as_str() {
        Some(text) => typed_text(text),
        None => (block["type"] != "text").then_some(Typed::Attachment(block)),
    }
}

fn typed_text(typed: &str) -> Option<Typed<'_>> {
    let text = typed.trim();
    if text.is_empty()
        || text.starts_with(INTERRUPTION)
        || (CLI_TAGS_WITH_ATTRIBUTE.iter()).any(|opening| text.starts_with(opening))
    {
        return None;
    }
    match leading_tag(text) {
        Some("command-name" | "command-message") => {
            let name = inside(text, "command-name")?;
            Some(Typed::Command(match inside(text, "command-args") {
                Some(args) if !args.is_empty() => format!("{name} {args}"),
                _ => name.to_owned(),
            }))
        }
        Some("bash-input") => Some(Typed::Command(format!("! {}", inside(text, "bash-input")?))),
        Some(tag) if CLI_TAGS.contains(&tag) => None,
        _ => Some(Typed::Text(typed)),
    }
}

fn leading_tag(text: &str) -> Option<&str> {
    let (tag, _) = (text.strip_prefix('<')?).split_once(|c: char| c == '>' || c.is_whitespace())?;
    Some(tag)
}

pub(super) fn without_paste_tags(text: &str) -> String {
    let mut parts = text.split('<');
    let mut kept = parts.next().unwrap_or("").to_owned();
    for part in parts {
        if let Some(after) = after_paste_tag(part) {
            kept.push_str(after);
        } else {
            kept.push('<');
            kept.push_str(part);
        }
    }
    kept
}

fn after_paste_tag(part: &str) -> Option<&str> {
    let (_, after) = (part.strip_prefix('/').unwrap_or(part))
        .strip_prefix("pasted_content id=\"")?
        .split_once("\">")?;
    Some(after.strip_prefix('\n').unwrap_or(after))
}

fn inside<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    let (inner, _) = rest.split_once(&format!("</{tag}>"))?;
    Some(inner)
}

fn system_time_ms(t: SystemTime) -> i64 {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

enum Parent {
    None,
    RowBefore,
    Row(usize),
    Missing,
}

impl Parent {
    fn of(&self, at: usize) -> Option<usize> {
        match self {
            Self::None => None,
            Self::Row(parent) => Some(*parent),
            Self::RowBefore | Self::Missing => at.checked_sub(1),
        }
    }
}

enum Part {
    Compacted,
    Interrupted,
    Person,
    Reply {
        first_of_message: usize,
    },
    Results {
        called_by: Option<usize>,
        is_refused: bool,
    },
}

struct ThreadRow<T> {
    parent: Parent,
    said: Vec<(Part, T)>,
    read: RowRead,
    written: usize,
}

pub(super) struct Thread<T> {
    rows: Vec<ThreadRow<T>>,
    places: HashMap<String, usize>,
    messages: HashMap<String, usize>,
    calls: HashMap<String, usize>,
    gaps: Vec<usize>,
}

impl<T> Default for Thread<T> {
    fn default() -> Self {
        Self {
            rows: vec![],
            places: HashMap::new(),
            messages: HashMap::new(),
            calls: HashMap::new(),
            gaps: vec![],
        }
    }
}

pub(super) struct Message<T> {
    pub first: usize,
    pub last: usize,
    pub rows: Vec<T>,
}

impl<T> Message<T> {
    fn begun(written: usize) -> Self {
        Self {
            first: written,
            last: written,
            rows: vec![],
        }
    }

    fn push(&mut self, written: usize, kept: T) {
        self.last = self.last.max(written);
        self.rows.push(kept);
    }
}

pub(super) struct Place {
    at: usize,
    pub written: usize,
}

pub(super) struct Chat<T> {
    pub messages: Vec<Message<T>>,
    pub places: HashMap<String, Place>,
    pub gaps: Vec<usize>,
    pub left: Vec<T>,
}

impl<T> Chat<T> {
    pub(super) fn known(&self, uuid: &str) -> Option<usize> {
        let known = self.places.get(uuid)?;
        let came_before_it_later =
            |other: &Place| other.at < known.at && other.written > known.written;
        (!self.places.values().any(came_before_it_later)).then_some(known.written)
    }
}

impl<T: Clone> Thread<T> {
    pub(super) fn add<'a>(
        &mut self,
        row: &SessionRow,
        says: Vec<Says<'a>>,
        mut keep: impl FnMut(Says<'a>) -> T,
    ) {
        let is_broken = row.read == RowRead::Broken;
        let uuid = row.uuid.as_str();
        if uuid.is_some_and(|uuid| self.places.contains_key(uuid)) {
            return;
        }
        if is_broken {
            self.gaps.push(row.written);
        }
        if uuid.is_none() && says.is_empty() && !is_broken {
            return;
        }
        let parts: Vec<_> = (says.into_iter())
            .flat_map(|says| self.parts_of(says))
            .collect();
        let parent = match self.parent_of(row) {
            Parent::Missing => Parent::Missing,
            _ if parts.iter().any(|(part, _)| self.is_late(part)) => Parent::RowBefore,
            named => named,
        };
        (self.places).extend(uuid.map(|uuid| (uuid.to_owned(), self.rows.len())));
        self.rows.push(ThreadRow {
            parent,
            said: (parts.into_iter())
                .map(|(part, says)| (part, keep(says)))
                .collect(),
            read: row.read,
            written: row.written,
        });
    }

    fn parent_of(&self, row: &SessionRow) -> Parent {
        let named = row.parent_uuid.as_ref().and_then(Value::as_str);
        match named.or_else(|| row.logical_parent_uuid.as_str()) {
            Some(uuid) => (self.places.get(uuid)).map_or(Parent::Missing, |at| Parent::Row(*at)),
            None if row.parent_uuid.is_some() => Parent::None,
            None => Parent::RowBefore,
        }
    }

    fn parts_of<'a>(&mut self, says: Says<'a>) -> Vec<(Part, Says<'a>)> {
        let at = self.rows.len();
        match says {
            Says::Compacted => vec![(Part::Compacted, says)],
            Says::Interrupted => vec![(Part::Interrupted, says)],
            Says::Person(_) => vec![(Part::Person, says)],
            Says::Results(results) => self.results_by_message(results),
            Says::Reply { message, ref calls } => {
                (self.calls).extend(calls.iter().map(|call| ((*call).to_owned(), at)));
                let first_of_message =
                    message.map_or(at, |id| *self.messages.entry(id.to_owned()).or_insert(at));
                vec![(Part::Reply { first_of_message }, says)]
            }
        }
    }

    fn results_by_message<'a>(&self, results: Vec<ResultOf<'a>>) -> Vec<(Part, Says<'a>)> {
        let mut by_message: Vec<(Option<usize>, Option<usize>, Vec<ResultOf>)> = vec![];
        for result in results {
            let called_by = self.calls.get(result.call).copied();
            let message = called_by.and_then(|call| self.first_of_message(call));
            match by_message.iter_mut().find(|(of, ..)| *of == message) {
                Some((.., results)) => results.push(result),
                None => by_message.push((message, called_by, vec![result])),
            }
        }
        let part = |(_, called_by, results): (_, _, Vec<ResultOf<'a>>)| {
            let is_refused = results.iter().any(|result| result.is_refused);
            let part = Part::Results {
                called_by,
                is_refused,
            };
            (part, Says::Results(results))
        };
        by_message.into_iter().map(part).collect()
    }

    pub(super) fn into_chat(mut self) -> Chat<T> {
        let line = self.newest_line();
        let in_chat = self.with_what_hangs_beside(&line);
        let places = (self.places.into_iter())
            .filter(|(_, at)| in_chat[*at] && self.rows[*at].read != RowRead::Broken)
            .map(|(uuid, at)| {
                let written = self.rows[at].written;
                (uuid, Place { at, written })
            })
            .collect();

        let mut messages: Vec<Message<T>> = vec![];
        let mut reply_of: Vec<Option<usize>> = vec![None; in_chat.len()];
        let (mut open_reply, mut before_reply): (Option<usize>, _) = (None, vec![]);
        let mut refused: Vec<Option<usize>> = vec![];
        let rows = self.rows.into_iter().enumerate();
        let mut left = vec![];
        for (at, row) in rows {
            if !in_chat[at] {
                if row.read != RowRead::Broken {
                    left.extend(row.said.into_iter().map(|(_, kept)| kept));
                }
                continue;
            }
            let written = row.written;
            let mut about = row.parent.of(at).and_then(|parent| reply_of[parent]);
            if matches!(row.parent, Parent::Missing)
                || (row.read == RowRead::Mended && !row.said.is_empty())
            {
                self.gaps.push(written);
            }
            let refused_before = refused.len();
            let given = (row.said.iter())
                .filter_map(|(part, _)| match part {
                    Part::Results { called_by, .. } => reply_of[(*called_by)?],
                    _ => None,
                })
                .max();
            for (part, kept) in row.said {
                match part {
                    Part::Compacted => match open_reply {
                        Some(reply) => {
                            messages[reply].push(written, kept);
                            about = open_reply;
                        }
                        None => before_reply.push((written, kept)),
                    },
                    Part::Interrupted => {
                        let mut stopped = match line[at] {
                            true => std::mem::take(&mut refused),
                            false => refused.split_off(refused_before),
                        };
                        if stopped.is_empty() && line[at] {
                            stopped.push(about.or(open_reply));
                        }
                        stopped.sort_unstable();
                        stopped.dedup();
                        for reply in stopped.into_iter().flatten() {
                            messages[reply].push(written, kept.clone());
                            about = Some(reply);
                        }
                    }
                    Part::Person if line[at] => {
                        (open_reply, about) = (None, None);
                        refused.clear();
                        let mut typed = Message::begun(written);
                        typed.push(written, kept);
                        messages.push(typed);
                    }
                    Part::Person => {}
                    Part::Reply { first_of_message } => {
                        let reply = reply_of[first_of_message].or(open_reply);
                        let reply = reply.unwrap_or_else(|| {
                            let mut begun = Message::begun(written);
                            for (written, kept) in before_reply.drain(..) {
                                begun.push(written, kept);
                            }
                            messages.push(begun);
                            open_reply = Some(messages.len() - 1);
                            messages.len() - 1
                        });
                        messages[reply].push(written, kept);
                        about = Some(reply);
                        refused.clear();
                    }
                    Part::Results {
                        called_by,
                        is_refused,
                    } => {
                        let reply = called_by.and_then(|call| reply_of[call]);
                        if is_refused {
                            let is_unknown = called_by.is_none() && given.is_none();
                            let ends = reply.or(about.or(open_reply).filter(|_| is_unknown));
                            if ends.is_some() || line[at] {
                                refused.push(ends);
                            }
                        }
                        if let Some(reply) = reply {
                            messages[reply].push(written, kept);
                            about = given;
                        } else if given.is_none() {
                            self.gaps.push(written);
                        }
                    }
                }
            }
            reply_of[at] = about;
        }
        Chat {
            messages,
            places,
            gaps: self.gaps,
            left,
        }
    }

    fn newest_line(&self) -> Vec<bool> {
        let mut line = vec![false; self.rows.len()];
        let mut next = self.rows.iter().rposition(|row| !row.said.is_empty());
        while let Some(at) = next {
            line[at] = true;
            next = self.rows[at].parent.of(at);
        }
        line
    }

    fn first_of_message(&self, at: usize) -> Option<usize> {
        self.rows[at].said.iter().find_map(|(part, _)| match part {
            Part::Reply { first_of_message } => Some(*first_of_message),
            _ => None,
        })
    }

    fn is_late(&self, part: &Part) -> bool {
        let Some(message) = self.message_of_results(part) else {
            return false;
        };
        let line = std::iter::successors(self.rows.len().checked_sub(1), |at| {
            self.rows[*at].parent.of(*at)
        });
        (line.take_while(|at| *at >= message)).any(|at| {
            self.first_of_message(at) == Some(message)
                || (self.rows[at].said.iter())
                    .any(|(part, _)| self.message_of_results(part) == Some(message))
        })
    }

    fn message_of_results(&self, part: &Part) -> Option<usize> {
        match part {
            Part::Results { called_by, .. } => self.first_of_message((*called_by)?),
            _ => None,
        }
    }

    fn with_what_hangs_beside(&self, line: &[bool]) -> Vec<bool> {
        let mut in_chat = line.to_vec();
        let mut is_message_in = vec![false; line.len()];
        for at in (0..line.len()).filter(|at| line[*at]) {
            if let Some(first) = self.first_of_message(at) {
                is_message_in[first] = true;
            }
        }
        for (at, row) in self.rows.iter().enumerate() {
            in_chat[at] |= match row.parent {
                Parent::Row(parent) if row.said.is_empty() => in_chat[parent],
                _ => row.said.iter().any(|(part, _)| match part {
                    Part::Reply { first_of_message } => is_message_in[*first_of_message],
                    Part::Results { called_by, .. } => called_by.is_some_and(|call| in_chat[call]),
                    _ => false,
                }),
            };
        }
        in_chat
    }
}

#[cfg(test)]
mod tests {
    use super::{SessionFile, SessionFiles, find};
    use crate::App;
    use crate::data::store::Store;
    use crate::features::session_messages::{SessionRead, SessionSaid, read_session_messages};
    use crate::features::transcripts::cwd_key;
    use proptest::prelude::*;
    use serde_json::json;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    const UUID_1: &str = "11111111-1111-4111-8111-111111111111";
    const UUID_2: &str = "22222222-2222-4222-8222-222222222222";
    const UUID_3: &str = "33333333-3333-4333-8333-333333333333";
    const UUID_MID: &str = "55555555-5555-4555-8555-555555555555";
    const UUID_HI: &str = "ffffffff-ffff-4fff-8fff-ffffffffffff";
    const UUID_LO: &str = "00000000-0000-4000-8000-000000000000";

    const PROJECT: &str = "/tmp/clerse-session-files-proj";

    fn setup_dir() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let pdir = root.join(cwd_key(PROJECT));
        std::fs::create_dir_all(&pdir).unwrap();
        (dir, root, pdir)
    }

    fn write_jsonl(pdir: &Path, id: &str, lines: &[&str]) -> PathBuf {
        let path = pdir.join(format!("{id}.jsonl"));
        let mut body = lines.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        std::fs::write(&path, body).unwrap();
        path
    }

    fn ts_ms(iso: &str) -> i64 {
        iso.parse::<jiff::Timestamp>().unwrap().as_millisecond()
    }

    #[test]
    fn titles_prefer_user_then_claude_then_first_typed_message_and_sort_newest_first() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"first typed prompt"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"reply"}]}}"#,
                r#"{"type":"custom-title","customTitle":"Earlier name","timestamp":"2026-12-25T10:00:06.000Z"}"#,
                r#"{"type":"custom-title","customTitle":"My renamed session","timestamp":"2026-12-25T10:00:07.000Z"}"#,
                r#"{"type":"ai-title","aiTitle":"Claude auto name","timestamp":"2026-12-25T10:00:08.000Z"}"#,
            ],
        );

        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"user","entrypoint":"sdk-cli","timestamp":"2026-12-25T12:00:00.000Z","message":{"role":"user","content":"script prompt"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T12:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"done"}]}}"#,
                r#"{"type":"ai-title","aiTitle":"Claude generated title","timestamp":"2026-12-25T12:00:06.000Z"}"#,
            ],
        );

        write_jsonl(
            &pdir,
            UUID_3,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T11:00:00.000Z","message":{"role":"user","content":"  Fix the   parser\n\nwith care  "}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T11:00:02.000Z","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}"#,
            ],
        );

        let long_prompt = format!("{} café", "word ".repeat(30));
        let long_row = serde_json::json!({
            "type": "user",
            "timestamp": "2026-12-25T09:00:00.000Z",
            "message": {"role": "user", "content": long_prompt}
        })
        .to_string();
        write_jsonl(&pdir, UUID_LO, &[&long_row]);

        let mut cache = SessionFiles::default();
        let got = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();

        assert_eq!(got.len(), 4);
        assert_eq!(
            got[..3],
            [
                SessionFile {
                    id: UUID_2.into(),
                    title: Some("Claude generated title".into()),
                    last_used: ts_ms("2026-12-25T12:00:06.000Z"),
                    messages: 2,
                    entrypoint: Some("sdk-cli".into()),
                },
                SessionFile {
                    id: UUID_3.into(),
                    title: Some("Fix the parser with care".into()),
                    last_used: ts_ms("2026-12-25T11:00:02.000Z"),
                    messages: 2,
                    entrypoint: None,
                },
                SessionFile {
                    id: UUID_1.into(),
                    title: Some("My renamed session".into()),
                    last_used: ts_ms("2026-12-25T10:00:08.000Z"),
                    messages: 2,
                    entrypoint: Some("cli".into()),
                },
            ]
        );
        assert_eq!(got[3].id, UUID_LO);
        let long_title = got[3].title.as_deref().unwrap();
        assert!(long_title.chars().count() <= 80);
        assert!(long_title.ends_with('…'));
        assert!(long_title.starts_with("word word"));
    }

    #[test]
    fn missing_timestamp_falls_back_to_file_mtime_and_image_only_has_no_title() {
        let (_guard, root, pdir) = setup_dir();
        let file = write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":[{"type":"image","source":{"type":"base64","data":"AAAA"}}]}}"#,
            ],
        );
        let mtime = file
            .metadata()
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        let mut cache = SessionFiles::default();
        let got = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 1);
        assert_eq!(got[0].title, None);
        assert!((got[0].last_used - mtime).abs() <= 1);
    }

    #[test]
    fn tool_results_and_multi_row_replies_count_each_message_once() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","isMeta":true,"timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"<local-command-caveat>ignored</local-command-caveat>"}}"#,
                r#"{"type":"user","entrypoint":"clerse","timestamp":"2026-12-25T10:00:01.000Z","message":{"role":"user","content":"Read lib.rs and explain"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:02.000Z","message":{"id":"msg_1","role":"assistant","content":[{"type":"thinking","thinking":"let me check"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:03.000Z","message":{"id":"msg_1","role":"assistant","content":[{"type":"text","text":"Reading it now."}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:04.000Z","message":{"id":"msg_1","role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Read","input":{"file_path":"lib.rs"}}]}}"#,
                r#"{"type":"user","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"fn main() {}"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:06.000Z","message":{"id":"msg_2","role":"assistant","content":[{"type":"thinking","thinking":"got it"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:07.000Z","message":{"id":"msg_2","role":"assistant","content":[{"type":"text","text":"It defines main."}]}}"#,
                r#"{"type":"user","isCompactSummary":true,"timestamp":"2026-12-25T10:00:08.000Z","message":{"role":"user","content":"summary of earlier chat"}}"#,
                r#"{"type":"user","timestamp":"2026-12-25T10:00:09.000Z","message":{"role":"user","content":[{"type":"text","text":"Now add tests"},{"type":"image","source":{"type":"base64","data":"AAAA"}}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:10.000Z","message":{"id":"msg_3","role":"assistant","content":[{"type":"text","text":"Added."}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:11.000Z","message":{"id":"msg_3","role":"assistant","content":[{"type":"text","text":"All green."}]}}"#,
            ],
        );

        let mut cache = SessionFiles::default();
        let got = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 4);
        assert_eq!(got[0].title.as_deref(), Some("Read lib.rs and explain"));
        assert_eq!(got[0].entrypoint.as_deref(), Some("clerse"));
    }

    #[test]
    fn rows_the_cli_writes_itself_are_no_messages() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<local-command-stdout>Set model</local-command-stdout>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"<ide_opened_file>lib.rs</ide_opened_file>"},{"type":"text","text":"<terminal name=\"zsh\">npm ERR!</terminal>"},{"type":"text","text":"<browser tabGroupId=\"7\">docs</browser>"},{"type":"text","text":"<browser_instruction>Use the tab</browser_instruction>"},{"type":"text","text":"Fix the parser"}]}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Started."}]}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<task-notification>\n<task-id>b1</task-id>\n</task-notification>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<mcp-polling-update type=\"tool\" server=\"ci\" tool=\"status\"></mcp-polling-update>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<remote-review>No findings</remote-review>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<fork-boilerplate>You are a fork</fork-boilerplate>"}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"The build is done."}]}}"#,
                r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<button> stays grey, why?"}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Read"}]}}"#,
                r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}"#,
            ],
        );

        let got = SessionFiles::default()
            .list(&root, Path::new(PROJECT), &|| false)
            .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 4);
        assert_eq!(got[0].title.as_deref(), Some("Fix the parser"));
    }

    #[test]
    fn a_message_typed_into_a_running_reply_counts_but_a_queued_notification_does_not() {
        let (_guard, root, pdir) = setup_dir();
        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":"Fix the parser"}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Read"}]}}"#,
                r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"fn main() {}"}]}}"#,
                r#"{"type":"attachment","attachment":{"type":"queued_command","commandMode":"prompt","origin":{"kind":"human"},"prompt":[{"type":"text","text":"Are you able to run the tests?"}]}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Yes, they pass."}]}}"#,
                r#"{"type":"attachment","attachment":{"type":"queued_command","commandMode":"task-notification","origin":{"kind":"task-notification"},"prompt":"The build is done"}}"#,
                r#"{"type":"attachment","attachment":{"type":"date","prompt":"2026-12-26"}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"The build is done too."}]}}"#,
            ],
        );

        let got = SessionFiles::default()
            .list(&root, Path::new(PROJECT), &|| false)
            .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 4);
        assert_eq!(got[0].title.as_deref(), Some("Fix the parser"));
    }

    #[test]
    fn after_a_rewind_only_the_messages_of_the_newest_line_count() {
        let (_guard, root, pdir) = setup_dir();
        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","uuid":"u1","parentUuid":null,"message":{"role":"user","content":"Start"}}"#,
                r#"{"type":"assistant","uuid":"a1","parentUuid":"u1","message":{"id":"m1","role":"assistant","content":[{"type":"text","text":"Started"}]}}"#,
                r#"{"type":"user","uuid":"u2","parentUuid":"a1","message":{"role":"user","content":"The wrong way"}}"#,
                r#"{"type":"assistant","uuid":"a2","parentUuid":"u2","message":{"id":"m2","role":"assistant","content":[{"type":"text","text":"Went wrong"}]}}"#,
                r#"{"type":"user","uuid":"u3","parentUuid":"a1","message":{"role":"user","content":"The right way"}}"#,
            ],
        );

        let got = SessionFiles::default()
            .list(&root, Path::new(PROJECT), &|| false)
            .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 3);
        assert_eq!(got[0].title.as_deref(), Some("Start"));
    }

    #[test]
    fn pasted_text_counts_as_typed_and_its_tags_stay_out_of_the_title() {
        let (_guard, root, pdir) = setup_dir();
        let reply = r#"{"type":"assistant","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}"#;

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":"\n\n<pasted_content id=\"2daa\">\nerror: cannot find value foo\n</pasted_content id=\"2daa\">\n"}}"#,
                reply,
                r#"{"type":"user","message":{"role":"user","content":"\n\n<pasted_content id=\"2daa\">\n<task-notification> in a log\n</pasted_content id=\"2daa\">\n"}}"#,
                reply,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"user","message":{"role":"user","content":"Why does \n\n<pasted_content id=\"67e3\" path=\"a.log\">\nVec<u8> fail\n</pasted_content id=\"67e3\">\n\n here?"}}"#,
                reply,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_3,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<command-name>/review</command-name>\n<command-args>\n\n<pasted_content id=\"9c69\">\nsrc/lib.rs\n</pasted_content id=\"9c69\">\n</command-args>"}}"#,
                reply,
            ],
        );

        let got = SessionFiles::default()
            .list(&root, Path::new(PROJECT), &|| false)
            .unwrap();
        let seen: Vec<_> = (got.iter())
            .map(|s| (s.id.as_str(), s.messages, s.title.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                (UUID_1, 4, Some("error: cannot find value foo")),
                (UUID_2, 2, Some("Why does Vec<u8> fail here?")),
                (UUID_3, 2, Some("/review src/lib.rs")),
            ]
        );
    }

    #[test]
    fn a_typed_message_may_start_with_a_tag_of_its_own() {
        let (_guard, root, pdir) = setup_dir();
        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<code_style>short</code_style> Fix the parser"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<terminal> npm ERR! </terminal> What is this?"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<channel> has no title in my feed"}}"#,
            ],
        );

        let got = SessionFiles::default()
            .list(&root, Path::new(PROJECT), &|| false)
            .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 3);
        assert_eq!(
            got[0].title.as_deref(),
            Some("<code_style>short</code_style> Fix the parser")
        );
    }

    #[test]
    fn a_command_counts_once_and_is_the_title_only_when_nothing_else_was_typed() {
        let (_guard, root, pdir) = setup_dir();
        let reply = r#"{"type":"assistant","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}"#;

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<command-name>/model</command-name>\n            <command-message>model</command-message>\n            <command-args></command-args>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<local-command-stdout>Set model</local-command-stdout>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"Fix the parser"}}"#,
                reply,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<command-message>review</command-message>\n<command-name>/review</command-name>\n<command-args>src/lib.rs</command-args>"}}"#,
                reply,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_3,
            &[
                r#"{"type":"user","message":{"role":"user","content":"<bash-input>git status</bash-input>"}}"#,
                r#"{"type":"user","message":{"role":"user","content":"<bash-stdout>clean</bash-stdout><bash-stderr></bash-stderr>"}}"#,
                reply,
            ],
        );

        let got = SessionFiles::default()
            .list(&root, Path::new(PROJECT), &|| false)
            .unwrap();
        let seen: Vec<_> = (got.iter())
            .map(|s| (s.id.as_str(), s.messages, s.title.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                (UUID_1, 3, Some("Fix the parser")),
                (UUID_2, 2, Some("/review src/lib.rs")),
                (UUID_3, 2, Some("! git status")),
            ]
        );
    }

    #[test]
    fn subagent_sidechain_rows_are_ignored() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","isSidechain":true,"entrypoint":"sdk-cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"subagent first prompt"}}"#,
                r#"{"type":"custom-title","isSidechain":true,"customTitle":"Subagent title"}"#,
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:01.000Z","message":{"role":"user","content":"Main prompt"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:02.000Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Agent"}]}}"#,
                r#"{"type":"user","isSidechain":true,"timestamp":"2026-12-25T10:00:03.000Z","message":{"role":"user","content":"Explore the codebase"}}"#,
                r#"{"type":"assistant","isSidechain":true,"timestamp":"2026-12-25T10:00:04.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Found it"}]}}"#,
                r#"{"type":"user","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"Found it"}]}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:06.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Done"}]}}"#,
            ],
        );

        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"user","isSidechain":true,"timestamp":"2026-12-25T10:00:01.000Z","message":{"role":"user","content":"Only a subagent"}}"#,
                r#"{"type":"assistant","isSidechain":true,"timestamp":"2026-12-25T10:00:02.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Subagent reply"}]}}"#,
            ],
        );

        let mut cache = SessionFiles::default();
        let got = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, UUID_1);
        assert_eq!(got[0].messages, 2);
        assert_eq!(got[0].title.as_deref(), Some("Main prompt"));
        assert_eq!(got[0].entrypoint.as_deref(), Some("cli"));
    }

    #[test]
    fn unknown_rows_and_session_owner_are_skipped() {
        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"session-owner","accountId":"acct_secret_999","email":"secret@example.invalid","entrypoint":"leaked","timestamp":"2026-12-25T23:59:59.000Z"}"#,
                r#"{"type":"file-history-snapshot","messageId":"m0","snapshot":{"trackedFileBackups":{}}}"#,
                r#"{"type":"future-v9-event","nested":{"a":[1,2,3]},"extra":true}"#,
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","unknownField":42,"message":{"role":"user","content":"Hello world"}}"#,
                r#"{"type":"progress","data":{"type":"hook_progress"}}"#,
                r#"{"type":"assistant","timestamp":12345,"entrypoint":null,"message":{"role":"assistant","content":[{"type":"text","text":"Hi!"}]}}"#,
            ],
        );

        let mut cache = SessionFiles::default();
        let got = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 2);
        assert_eq!(got[0].title.as_deref(), Some("Hello world"));
        assert_eq!(got[0].entrypoint.as_deref(), Some("cli"));
        assert_eq!(got[0].last_used, ts_ms("2026-12-25T10:00:00.000Z"));
        let debug = format!("{:?}", got[0]);
        assert!(!debug.contains("acct_secret_999"));
        assert!(!debug.contains("secret@example.invalid"));
        assert!(!debug.contains("leaked"));
    }

    #[test]
    fn cut_last_line_and_broken_json_are_skipped() {
        let (_guard, root, pdir) = setup_dir();

        let path = pdir.join(format!("{UUID_1}.jsonl"));
        let raw = concat!(
            r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Still readable"}}"#,
            "\n",
            "{not valid json at all\n",
            r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Yes"}]}}"#,
            "\n",
            r#"{"type":"user","message":{"role":"user","content":"half written last lin"#,
        );
        std::fs::write(&path, raw).unwrap();

        let mut cache = SessionFiles::default();
        let got = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].messages, 2);
        assert_eq!(got[0].title.as_deref(), Some("Still readable"));
        assert_eq!(got[0].last_used, ts_ms("2026-12-25T10:00:05.000Z"));
    }

    #[test]
    fn empty_and_bookkeeping_only_files_are_omitted() {
        let (_guard, root, pdir) = setup_dir();

        std::fs::write(pdir.join(format!("{UUID_1}.jsonl")), "").unwrap();
        write_jsonl(
            &pdir,
            UUID_2,
            &[
                r#"{"type":"queue-operation","operation":"enqueue"}"#,
                r#"{"type":"file-history-snapshot","snapshot":{}}"#,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_3,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Real session"}}"#,
            ],
        );

        let mut cache = SessionFiles::default();
        let got = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, UUID_3);
        assert_eq!(got[0].messages, 1);
    }

    #[test]
    fn symlinks_wrong_names_and_symlinked_project_dir_are_left_alone() {
        let (_guard, root, pdir) = setup_dir();

        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("outside.jsonl");
        std::fs::write(
            &secret,
            r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Outside secret"}}"#,
        )
        .unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(&secret, pdir.join(format!("{UUID_2}.jsonl"))).unwrap();

        std::fs::create_dir(pdir.join(format!("{UUID_3}.jsonl"))).unwrap();

        for bad_name in [
            ".credentials.json",
            "sessions-index.json",
            "not-a-uuid.jsonl",
            &format!("{}.jsonl", UUID_1.to_ascii_uppercase()),
            &format!("agent-{UUID_1}.jsonl"),
            &format!("{UUID_1}.json"),
        ] {
            std::fs::write(
                pdir.join(bad_name),
                r#"{"type":"user","message":{"role":"user","content":"Wrong name"}}"#,
            )
            .unwrap();
        }

        write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Valid regular file"}}"#,
            ],
        );

        let mut cache = SessionFiles::default();
        let got = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, UUID_1);

        #[cfg(unix)]
        {
            let linked_proj = "/tmp/clerse-symlinked-proj";
            std::os::unix::fs::symlink(outside.path(), root.join(cwd_key(linked_proj))).unwrap();
            let linked_file = outside.path().join(format!("{UUID_1}.jsonl"));
            std::fs::write(
                &linked_file,
                r#"{"type":"user","message":{"role":"user","content":"Escaped"}}"#,
            )
            .unwrap();
            assert!(
                cache
                    .list(&root, Path::new(linked_proj), &|| false)
                    .is_err()
            );
        }
    }

    #[test]
    fn a_missing_folder_has_no_sessions() {
        let (_guard, root, _pdir) = setup_dir();
        let mut cache = SessionFiles::default();
        let elsewhere = Path::new("/tmp/does-not-exist-proj");
        assert_eq!(cache.list(&root, elsewhere, &|| false).unwrap(), []);
        assert_eq!(
            cache
                .list(&root.join("gone"), elsewhere, &|| false)
                .unwrap(),
            []
        );
    }

    #[test]
    fn the_session_of_a_project_with_a_long_path_is_listed_and_read() {
        let (_guard, root, _pdir) = setup_dir();
        let kept = "x".repeat(189);
        for (end, hash, id, said) in [
            ("a", "3j2vpa", UUID_1, "in the first folder"),
            ("b", "3j2vpb", UUID_2, "in the second folder"),
        ] {
            let folder = root.join(format!("-home-user-{kept}-{hash}"));
            std::fs::create_dir(&folder).unwrap();
            let row = json!({
                "type": "user", "uuid": UUID_MID, "timestamp": "2026-09-01T10:00:00Z",
                "message": {"role": "user", "content": said},
            });
            write_jsonl(&folder, id, &[&row.to_string()]);

            let project = PathBuf::from(format!("/home/user/{kept}xxxxxxxxx{end}"));
            let listed = (SessionFiles::default().list(&root, &project, &|| false)).unwrap();
            let listed: Vec<_> = (listed.iter())
                .map(|s| (s.id.as_str(), s.title.as_deref(), s.messages))
                .collect();
            assert_eq!(listed, [(id, Some(said), 1)]);

            let read = read_session_messages(&root, &project, id, None).unwrap();
            let SessionRead::Messages(read) = read else {
                panic!("a whole session is always found");
            };
            let read: Vec<_> = read.new.into_iter().map(|m| m.said).collect();
            assert_eq!(
                read,
                [SessionSaid::Person {
                    text: said.into(),
                    attachments: vec![]
                }]
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_read_is_an_error() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();
        let link = root.join("linked-projects");
        std::os::unix::fs::symlink(root.join("unplugged"), &link).unwrap();
        let mut cache = SessionFiles::default();
        let linked = cache
            .list(&link, Path::new(PROJECT), &|| false)
            .unwrap_err();
        assert!(linked.to_string().contains("linked-projects"), "{linked}");

        std::fs::set_permissions(&pdir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let locked = cache.list(&root, Path::new(PROJECT), &|| false);
        std::fs::set_permissions(&pdir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            locked.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_between_two_good_ones_does_not_spoil_list() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();

        write_jsonl(
            &pdir,
            UUID_LO,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"First good"}}"#,
            ],
        );
        let mid = write_jsonl(
            &pdir,
            UUID_MID,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T11:00:00.000Z","message":{"role":"user","content":"Unreadable middle"}}"#,
            ],
        );
        write_jsonl(
            &pdir,
            UUID_HI,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T12:00:00.000Z","message":{"role":"user","content":"Second good"}}"#,
            ],
        );

        std::fs::set_permissions(&mid, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(std::fs::File::open(&mid).is_err());

        let mut cache = SessionFiles::default();
        let got = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        let ids: Vec<&str> = got.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec![UUID_HI, UUID_LO]);
    }

    #[cfg(unix)]
    #[test]
    fn second_listing_reuses_cache_for_unchanged_file_and_rereads_grown_file() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();
        let file = write_jsonl(
            &pdir,
            UUID_1,
            &[
                r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Turn one"}}"#,
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Reply one"}]}}"#,
            ],
        );

        let mut cache = SessionFiles::default();
        let first = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].messages, 2);

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(std::fs::File::open(&file).is_err());

        let second = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(second, first);

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut f = OpenOptions::new().append(true).open(&file).unwrap();
        writeln!(
            f,
            r#"{{"type":"user","timestamp":"2026-12-25T10:01:00.000Z","message":{{"role":"user","content":"Turn two"}}}}"#
        )
        .unwrap();
        writeln!(
            f,
            r#"{{"type":"assistant","timestamp":"2026-12-25T10:01:05.000Z","message":{{"role":"assistant","content":[{{"type":"text","text":"Reply two"}}]}}}}"#
        )
        .unwrap();
        drop(f);

        let third = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].messages, 4);
        assert_eq!(third[0].last_used, ts_ms("2026-12-25T10:01:05.000Z"));

        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            cache.list(&root, Path::new(PROJECT), &|| false).unwrap(),
            []
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_reading_that_is_told_to_stop_ends_after_the_file_it_is_at() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();
        let row = r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Hi"}}"#;
        let files = [UUID_1, UUID_2, UUID_3].map(|id| write_jsonl(&pdir, id, &[row]));
        let asked = std::cell::Cell::new(0);
        let is_stopped = || asked.replace(asked.get() + 1) == 1;
        let mut cache = SessionFiles::default();
        let stopped = cache.list(&root, Path::new(PROJECT), &is_stopped);
        assert!(stopped.is_err(), "no list that looks whole");

        for file in files {
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o000)).unwrap();
        }
        let kept = cache.list(&root, Path::new(PROJECT), &|| false).unwrap();
        assert_eq!(kept.len(), 1, "read before the stop");
    }

    #[cfg(unix)]
    #[test]
    fn a_reading_nobody_waits_for_any_more_reads_no_file() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();
        let row = r#"{"type":"user","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"Hi"}}"#;
        let files = [UUID_1, UUID_2, UUID_3].map(|id| write_jsonl(&pdir, id, &[row]));
        let store = Store::open(&root.join("clerse.db")).unwrap();
        let project = store.add_project(PROJECT, "p").unwrap().id;
        let app = std::sync::Arc::new(App {
            transcripts_dir: root,
            ..App::idle_for_test(store)
        });

        let one_thread_for_files = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        one_thread_for_files.block_on(async {
            let (let_go, wait) = std::sync::mpsc::channel::<()>();
            let before = tokio::task::spawn_blocking(move || wait.recv());
            let mut tasks = tokio::task::JoinSet::new();
            let its = app.clone();
            tasks.spawn(async move { find(&its, project).await.map(drop) });
            tokio::task::yield_now().await;
            tasks.shutdown().await;
            drop(let_go);
            assert!(before.await.unwrap().is_err());
            tokio::task::spawn_blocking(|| ()).await.unwrap();

            for file in files {
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o000)).unwrap();
            }
            let kept = find(&app, project).await.unwrap();
            assert_eq!(kept.unknown_to(&app.store).unwrap(), []);
        });
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]

        #[test]
        fn random_cut_and_mixed_bytes_never_panic(
            prefix in prop::collection::vec(any::<u8>(), 0..512),
            cut in 0usize..512,
            suffix in prop::collection::vec(any::<u8>(), 0..512),
        ) {
            let (_guard, root, pdir) = setup_dir();
            let valid = concat!(
                r#"{"type":"user","entrypoint":"cli","timestamp":"2026-12-25T10:00:00.000Z","message":{"role":"user","content":"hello"}}"#,
                "\n",
                r#"{"type":"assistant","timestamp":"2026-12-25T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"text","text":"world"}]}}"#,
                "\n",
            ).as_bytes();
            let cut = cut.min(valid.len());
            let mut mixed = Vec::with_capacity(prefix.len() + cut + suffix.len() + 2);
            mixed.extend_from_slice(&prefix);
            mixed.push(b'\n');
            mixed.extend_from_slice(&valid[..cut]);
            mixed.extend_from_slice(&suffix);
            std::fs::write(pdir.join(format!("{UUID_1}.jsonl")), &mixed).unwrap();
            let mut cache = SessionFiles::default();
            prop_assert!(cache.list(&root, Path::new(PROJECT), &|| false).is_ok());
        }
    }
}
