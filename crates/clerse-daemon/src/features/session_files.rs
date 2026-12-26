use super::describe::auto_chat_initial_title;
use super::transcripts::{self, NoProjectDir};
use crate::drivers::claude::{RowRead, SessionRow, session_rows};
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFile {
    pub id: String,
    pub title: Option<String>,
    pub last_used: i64,
    pub messages: u32,
    pub entrypoint: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    size: u64,
    modified: SystemTime,
}

struct CachedFile {
    stamp: FileStamp,
    session: Option<SessionFile>,
}

#[derive(Default)]
pub struct SessionFiles {
    projects: HashMap<PathBuf, HashMap<String, CachedFile>>,
}

impl SessionFiles {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn list(
        &mut self,
        transcripts_dir: &Path,
        project_dir: &Path,
    ) -> io::Result<Vec<SessionFile>> {
        let Some(dir) = sessions_dir(transcripts_dir, project_dir)? else {
            return Ok(Vec::new());
        };

        let cache = self.projects.entry(dir.clone()).or_default();
        let mut known = std::mem::take(cache);
        for entry in std::fs::read_dir(&dir)? {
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

fn sessions_dir(transcripts_dir: &Path, project_dir: &Path) -> io::Result<Option<PathBuf>> {
    let cwd = (project_dir.to_str())
        .ok_or_else(|| io::Error::other("the project folder's name is not UTF-8"))?;
    let key = transcripts::cwd_key(cwd);
    match transcripts::validated_project_dir(transcripts_dir, &key) {
        Ok(dir) => Ok(Some(dir)),
        Err(NoProjectDir::RootMissing | NoProjectDir::ParentMissing) => Ok(None),
        Err(NoProjectDir::Refused { why, .. }) => Err(io::Error::other(why)),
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

fn stamp(meta: &std::fs::Metadata) -> io::Result<FileStamp> {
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
    file: impl BufRead,
    id: &str,
    modified: SystemTime,
) -> io::Result<Option<SessionFile>> {
    let mut rows = Rows::default();
    each_row(file, |row| rows.add(row))?;
    Ok(rows.finish(id, modified))
}

pub(super) fn each_row(mut file: impl BufRead, mut see: impl FnMut(SessionRow)) -> io::Result<()> {
    let mut line = vec![];
    while file.read_until(b'\n', &mut line)? > 0 {
        (session_rows(&line).into_iter())
            .filter(|row| row.is_sidechain != true && row.kind != "session-owner")
            .for_each(&mut see);
        line.clear();
    }
    Ok(())
}

#[derive(Default)]
struct Rows {
    custom_title: Option<String>,
    ai_title: Option<String>,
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
            self.entrypoint = row.entrypoint.as_str().map(str::to_owned);
        }
        match row.kind.as_str() {
            Some("custom-title") => replace(&mut self.custom_title, &row.custom_title),
            Some("ai-title") => replace(&mut self.ai_title, &row.ai_title),
            _ => {}
        }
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
            title: (self.custom_title)
                .or(self.ai_title)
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
    Results(Vec<&'a str>),
}

pub(super) fn what_it_says(row: &SessionRow) -> Vec<Says<'_>> {
    let ids = |kind: &str, id: &str| -> Vec<&str> {
        let content = row.message["content"].as_array();
        let blocks = content.into_iter().flatten().filter(|b| b["type"] == *kind);
        blocks.filter_map(|block| block[id].as_str()).collect()
    };
    match row.kind.as_str() {
        _ if is_compaction(row) => vec![Says::Compacted],
        Some("assistant") if is_filler(row) => vec![],
        Some("assistant") => vec![Says::Reply {
            message: row.message["id"].as_str(),
            calls: ids("tool_use", "id"),
        }],
        Some("user" | "attachment") => {
            let results = ids("tool_result", "tool_use_id");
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
    if blocks.iter().any(|b| b["type"] == "tool_result") {
        return vec![];
    }
    blocks.iter().filter_map(typed_block).collect()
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
    Reply { first_of_message: usize },
    Results { called_by: Option<usize> },
}

struct ThreadRow<T> {
    parent: Parent,
    said: Option<(Part, T)>,
    read: RowRead,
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
    fn begun(at: usize, rows: Vec<T>) -> Self {
        Self {
            first: at,
            last: at,
            rows,
        }
    }
}

pub(super) struct Chat<T> {
    pub messages: Vec<Message<T>>,
    pub places: HashMap<String, usize>,
    pub gaps: Vec<usize>,
}

impl<T> Thread<T> {
    pub(super) fn add<'a>(
        &mut self,
        row: &SessionRow,
        says: Vec<Says<'a>>,
        mut keep: impl FnMut(Says<'a>) -> T,
    ) {
        let at = self.rows.len();
        let is_broken = row.read == RowRead::Broken;
        if is_broken {
            self.gaps.push(at);
        }
        let uuid = row.uuid.as_str();
        if let Some(cut) = uuid.and_then(|uuid| self.places.get(uuid).copied()) {
            if is_broken || self.rows[cut].read != RowRead::Broken {
                return;
            }
            if !(cut + 1..at).any(|later| self.rows[later].parent.of(later) == Some(cut)) {
                self.gaps.retain(|gap| *gap != cut);
            }
        }
        if uuid.is_none() && says.is_empty() && !is_broken {
            return;
        }
        let parts: Vec<_> = (says.into_iter())
            .flat_map(|says| self.parts_of(says))
            .collect();
        let mut parent = match self.parent_of(row) {
            Parent::Missing => Parent::Missing,
            _ if parts.iter().any(|(part, _)| self.is_late(part)) => Parent::RowBefore,
            named => named,
        };
        let mut push = |said| {
            self.rows.push(ThreadRow {
                parent: std::mem::replace(&mut parent, Parent::RowBefore),
                said,
                read: row.read,
            });
        };
        if parts.is_empty() {
            push(None);
        }
        for (part, says) in parts {
            push(Some((part, keep(says))));
        }
        let last = self.rows.len() - 1;
        self.places.extend(uuid.map(|uuid| (uuid.to_owned(), last)));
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
        let part = match &says {
            Says::Compacted => Part::Compacted,
            Says::Interrupted => Part::Interrupted,
            Says::Person(_) => Part::Person,
            Says::Reply { message, calls } => {
                (self.calls).extend(calls.iter().map(|call| ((*call).to_owned(), at)));
                Part::Reply {
                    first_of_message: message
                        .map_or(at, |id| *self.messages.entry(id.to_owned()).or_insert(at)),
                }
            }
            Says::Results(calls) => return self.results_by_message(calls),
        };
        vec![(part, says)]
    }

    fn results_by_message<'a>(&self, calls: &[&'a str]) -> Vec<(Part, Says<'a>)> {
        let mut by_message: Vec<(Option<usize>, Part, Vec<&str>)> = vec![];
        for call in calls {
            let called_by = self.calls.get(*call).copied();
            let part = Part::Results { called_by };
            let message = self.first_of_message(&part);
            match by_message.iter_mut().find(|(of, ..)| *of == message) {
                Some((.., calls)) => calls.push(call),
                None => by_message.push((message, part, vec![call])),
            }
        }
        if by_message.iter().any(|(message, ..)| message.is_some()) {
            by_message.retain(|(message, ..)| message.is_some());
        }
        let parts = by_message.into_iter();
        (parts.map(|(_, part, calls)| (part, Says::Results(calls)))).collect()
    }

    pub(super) fn into_chat(mut self) -> Chat<T> {
        let mut in_chat = self.newest_line();
        self.add_what_hangs_beside(&mut in_chat);
        (self.places).retain(|_, at| in_chat[*at] && self.rows[*at].read != RowRead::Broken);

        let mut messages: Vec<Message<T>> = vec![];
        let mut reply_of: Vec<Option<usize>> = vec![None; in_chat.len()];
        let (mut open_reply, mut before_reply) = (None, vec![]);
        let rows = self.rows.into_iter().zip(in_chat).enumerate();
        for (at, (row, _)) in rows.filter(|(_, (_, is_in))| *is_in) {
            let reply_before = row.parent.of(at).and_then(|parent| reply_of[parent]);
            if matches!(row.parent, Parent::Missing) {
                self.gaps.push(at);
            }
            let Some((part, kept)) = row.said else {
                reply_of[at] = reply_before;
                continue;
            };
            if row.read == RowRead::Mended {
                self.gaps.push(at);
            }
            let message = match part {
                Part::Compacted => match open_reply {
                    Some(reply) => reply,
                    None => {
                        before_reply.push(kept);
                        continue;
                    }
                },
                Part::Interrupted => match reply_before.or(open_reply) {
                    Some(reply) => reply,
                    None => continue,
                },
                Part::Person => {
                    open_reply = None;
                    messages.push(Message::begun(at, vec![kept]));
                    continue;
                }
                Part::Reply { first_of_message } => {
                    let begun = reply_of[first_of_message].or(open_reply);
                    begun.unwrap_or_else(|| {
                        messages.push(Message::begun(at, std::mem::take(&mut before_reply)));
                        open_reply = Some(messages.len() - 1);
                        messages.len() - 1
                    })
                }
                Part::Results { called_by } => {
                    let Some(reply) = called_by.and_then(|call| reply_of[call]) else {
                        self.gaps.push(at);
                        continue;
                    };
                    reply
                }
            };
            reply_of[at] = Some(message);
            messages[message].last = at;
            messages[message].rows.push(kept);
        }
        Chat {
            messages,
            places: self.places,
            gaps: self.gaps,
        }
    }

    fn newest_line(&self) -> Vec<bool> {
        let mut line = vec![false; self.rows.len()];
        let mut next = self.rows.iter().rposition(|row| row.said.is_some());
        while let Some(at) = next {
            line[at] = true;
            next = self.rows[at].parent.of(at);
        }
        line
    }

    fn first_of_message(&self, part: &Part) -> Option<usize> {
        match part {
            Part::Reply { first_of_message } => Some(*first_of_message),
            Part::Results { called_by } => {
                self.first_of_message(&self.rows[(*called_by)?].said.as_ref()?.0)
            }
            _ => None,
        }
    }

    fn is_late(&self, part: &Part) -> bool {
        let message = match part {
            Part::Results { .. } => self.first_of_message(part),
            _ => None,
        };
        let Some(message) = message else {
            return false;
        };
        let line = std::iter::successors(self.rows.len().checked_sub(1), |at| {
            self.rows[*at].parent.of(*at)
        });
        (line.take_while(|at| *at >= message))
            .filter_map(|at| self.rows[at].said.as_ref())
            .any(|(part, _)| self.first_of_message(part) == Some(message))
    }

    fn add_what_hangs_beside(&self, in_chat: &mut [bool]) {
        let mut is_message_in = vec![false; in_chat.len()];
        for (row, is_in) in self.rows.iter().zip(&*in_chat) {
            if let Some((Part::Reply { first_of_message }, _)) = row.said {
                is_message_in[first_of_message] |= *is_in;
            }
        }
        for (at, row) in self.rows.iter().enumerate() {
            in_chat[at] |= match (&row.said, &row.parent) {
                (Some((Part::Reply { first_of_message }, _)), _) => {
                    is_message_in[*first_of_message]
                }
                (Some((Part::Results { called_by }, _)), _) => {
                    called_by.is_some_and(|call| in_chat[call])
                }
                (None, Parent::Row(parent)) => in_chat[*parent],
                _ => false,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::features::transcripts::cwd_key;
    use crate::{SessionFile, SessionFiles};
    use proptest::prelude::*;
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

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT)).unwrap();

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

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT)).unwrap();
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

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT)).unwrap();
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

        let got = SessionFiles::new().list(&root, Path::new(PROJECT)).unwrap();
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

        let got = SessionFiles::new().list(&root, Path::new(PROJECT)).unwrap();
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

        let got = SessionFiles::new().list(&root, Path::new(PROJECT)).unwrap();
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

        let got = SessionFiles::new().list(&root, Path::new(PROJECT)).unwrap();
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

        let got = SessionFiles::new().list(&root, Path::new(PROJECT)).unwrap();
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

        let got = SessionFiles::new().list(&root, Path::new(PROJECT)).unwrap();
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

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT)).unwrap();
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

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT)).unwrap();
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

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT)).unwrap();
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

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT)).unwrap();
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

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT)).unwrap();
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
            assert!(cache.list(&root, Path::new(linked_proj)).is_err());
        }
    }

    #[test]
    fn a_missing_folder_has_no_sessions() {
        let (_guard, root, _pdir) = setup_dir();
        let mut cache = SessionFiles::new();
        let elsewhere = Path::new("/tmp/does-not-exist-proj");
        assert_eq!(cache.list(&root, elsewhere).unwrap(), []);
        assert_eq!(cache.list(&root.join("gone"), elsewhere).unwrap(), []);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_read_is_an_error() {
        use std::os::unix::fs::PermissionsExt;

        let (_guard, root, pdir) = setup_dir();
        let link = root.join("linked-projects");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let mut cache = SessionFiles::new();
        let linked = cache.list(&link, Path::new(PROJECT)).unwrap_err();
        assert!(linked.to_string().contains("linked-projects"), "{linked}");

        std::fs::set_permissions(&pdir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let locked = cache.list(&root, Path::new(PROJECT));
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

        let mut cache = SessionFiles::new();
        let got = cache.list(&root, Path::new(PROJECT)).unwrap();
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

        let mut cache = SessionFiles::new();
        let first = cache.list(&root, Path::new(PROJECT)).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].messages, 2);

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(std::fs::File::open(&file).is_err());

        let second = cache.list(&root, Path::new(PROJECT)).unwrap();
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

        let third = cache.list(&root, Path::new(PROJECT)).unwrap();
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].messages, 4);
        assert_eq!(third[0].last_used, ts_ms("2026-12-25T10:01:05.000Z"));

        std::fs::remove_file(&file).unwrap();
        assert_eq!(cache.list(&root, Path::new(PROJECT)).unwrap(), []);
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
            let mut cache = SessionFiles::new();
            prop_assert!(cache.list(&root, Path::new(PROJECT)).is_ok());
        }
    }
}
