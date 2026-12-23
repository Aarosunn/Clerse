//! A chat as text, for a CLI that cannot resume the chat's session: another account goes on, the
//! session is lost, or the last reply ended in an error. What was said goes in whole where it fits,
//! what was done as one line per tool call. Never in it: thinking and tool output.

use crate::App;
use crate::data::store::Step;
use crate::errors::internal;
use crate::features::clear::epoch_suffix;
use clerse_protocol::{
    AccountId, AttachmentId, AttachmentKind, AttachmentRef, FileChange, FilePatch, Node, NodeId,
    NodeStatus, PermissionOutcome, PlanTask, Replayed, Role, RpcError, TaskStatus, ToolCall,
    ToolKind, ToolStop, ViewId,
};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Bytes of history in one replay: about 100,000 tokens at 3 bytes each. One number for every
/// model: it leaves more than half of the smallest context window seen (Codex, 258,400 tokens;
/// Claude reported 400,000 and more), and a longer replay is paid for at full price.
const BUDGET: usize = 300_000;
/// Bytes of one message, its tool lines and attachments included.
const MAX_MESSAGE: usize = 40_000;
/// Bytes of one text attachment.
const MAX_ATTACHMENT: usize = 4_000;
/// Characters of one tool line.
const MAX_LINE: usize = 200;
/// Of a reply with more calls than these together, the ones between are only counted.
const FIRST_CALLS: usize = 10;
const LAST_CALLS: usize = 49;
/// Tasks of a plan that are told.
const MAX_TASKS: usize = 100;
const END: &str = "[End of earlier conversation]";

/// A chain of messages (root first) and what telling it needs. The messages themselves are read one
/// at a time, when they are told: a long chat is many MB.
pub(crate) struct Replay<'a> {
    chain: &'a [Step],
    said: Box<dyn Said + 'a>,
    /// The workspace's folder: paths inside it are told relative to it.
    root: &'a Path,
    /// Who reads it: a reply by another account carries that account's name.
    account: AccountId,
    names: HashMap<AccountId, String>,
    /// The Views that go with the new message once more: here they are only named.
    along: Vec<ViewId>,
    budget: usize,
}

/// Where the messages of a chain are.
trait Said {
    fn node(&self, id: NodeId) -> Result<Option<Node>, RpcError>;
    /// The first part of these text attachments.
    fn texts(&self, ids: &[AttachmentId]) -> Result<HashMap<AttachmentId, String>, RpcError>;
    /// The plan as it stands at a message, whichever agent made it.
    fn plan(&self, at: NodeId) -> Result<Vec<PlanTask>, RpcError>;
}

impl Said for &App {
    fn node(&self, id: NodeId) -> Result<Option<Node>, RpcError> {
        self.store.get_node(id).map_err(internal)
    }

    fn texts(&self, ids: &[AttachmentId]) -> Result<HashMap<AttachmentId, String>, RpcError> {
        // One character more than is told, so a longer text is known to be cut.
        (self.store.attachment_texts(ids, MAX_ATTACHMENT + 1)).map_err(internal)
    }

    fn plan(&self, at: NodeId) -> Result<Vec<PlanTask>, RpcError> {
        let plan = self.store.plan_at(at).map_err(internal)?;
        Ok(plan.map_or_else(Vec::new, |(tasks, _)| tasks))
    }
}

/// What a session is sent. `replayed`: the chat went along as text.
pub(crate) struct Told {
    pub text: String,
    pub replayed: Option<Replayed>,
}

impl Told {
    pub(crate) fn just(prompt: &str) -> Self {
        Told {
            text: prompt.to_owned(),
            replayed: None,
        }
    }
}

/// The last reply in `chain` that another account than `account` gave. What follows it is one
/// unbroken run of `account`'s replies: they share a task list and a plan, which no other agent has.
pub(crate) fn other_agents_last(chain: &[Step], account: AccountId) -> Option<NodeId> {
    let by_other = |s: &&Step| s.role == Role::Assistant && s.account_id != account;
    chain.iter().rfind(by_other).map(|s| s.id)
}

/// What a turn sends once more, to a new session, when the one it goes on from is gone.
pub(crate) enum Retry {
    Text(Told),
    /// `prompt` after the messages down to `last`. They are read only then: it almost never
    /// happens, and a turn would carry up to [`BUDGET`] for as long as it runs.
    History {
        last: NodeId,
        root: PathBuf,
        account: AccountId,
        prompt: String,
    },
}

impl Retry {
    /// `along`: the Views that go with it ([`Replay::along`]). `None`: the chat could not be read
    /// (it says so in the log).
    pub(crate) fn told(self, app: &App, along: Vec<ViewId>) -> Option<Told> {
        let (last, root, account, prompt) = match self {
            Retry::Text(told) => return Some(told),
            Retry::History {
                last,
                root,
                account,
                prompt,
            } => (last, root, account, prompt),
        };
        let told = || {
            let path = app.store.context(last).map_err(internal)?;
            let epoch = path.last().map_or(0, |s| s.session_epoch);
            Replay::load(app, &root, epoch_suffix(&path, epoch), account)?
                .along(along)
                .before(&prompt)
        };
        told()
            .inspect_err(|e| eprintln!("clerse-daemon: node {last}: {}", e.message))
            .ok()
    }
}

impl<'a> Replay<'a> {
    pub(crate) fn load(
        app: &'a App,
        root: &'a Path,
        chain: &'a [Step],
        account: AccountId,
    ) -> Result<Self, RpcError> {
        let names = app.store.accounts().map_err(internal)?;
        Ok(Self {
            chain,
            said: Box::new(app),
            root,
            account,
            names: names.into_iter().map(|a| (a.id, a.name)).collect(),
            along: vec![],
            budget: BUDGET,
        })
    }

    /// Views `along` go with the new message. The text of every other one is told as it was sent,
    /// also of one that is not linked any more: that means no news of it, not that it was never said.
    pub(crate) fn along(self, along: Vec<ViewId>) -> Self {
        Self { along, ..self }
    }

    /// The session of the parent reply `parent` (the chain's last) if this turn can resume it. A
    /// session belongs to the account that made it: another account starts fresh.
    pub(crate) fn session(&self, parent: Option<&Node>) -> Option<String> {
        parent
            .filter(|p| p.role == Role::Assistant && p.status == NodeStatus::Done)
            .filter(|p| p.account_id == self.account)?
            .claude_session_id
            .clone()
    }

    /// The text of a turn that starts afresh: `prompt`, after the history when there is one.
    pub(crate) fn afresh(&self, prompt: &str) -> Result<Told, RpcError> {
        if !self.chain.iter().any(|n| n.role == Role::Assistant) {
            return Ok(Told::just(prompt));
        }
        self.before(prompt)
    }

    /// [`Self::before`] for later. `None`: there is nothing before.
    pub(crate) fn again(&self, prompt: &str) -> Option<Retry> {
        Some(Retry::History {
            last: self.chain.last()?.id,
            root: self.root.to_owned(),
            account: self.account,
            prompt: prompt.to_owned(),
        })
    }

    /// The whole chain before `prompt`, for a session that has none of it.
    pub(crate) fn before(&self, prompt: &str) -> Result<Told, RpcError> {
        let plan = self.plan()?;
        let (said, left_out) = self.messages(0, plan.len())?;
        if said.is_empty() {
            return Ok(Told::just(prompt));
        }
        let text = format!(
            "[Earlier conversation, replayed as text by Clerse: this session does not have it. \
Lines starting with \"[tool]\" say what was already done; the files on disk are as those calls \
left them. Do not write such lines yourself.]\n\n{said}{plan}{END}\n\n{prompt}"
        );
        Ok(Told {
            text,
            replayed: Some(Replayed { left_out }),
        })
    }

    /// The chat's plan, as a session that has nothing of the chat is told it. Empty: it has none.
    fn plan(&self) -> Result<String, RpcError> {
        let Some(last) = self.chain.last() else {
            return Ok(String::new());
        };
        let tasks = self.said.plan(last.id)?;
        if tasks.is_empty() {
            return Ok(String::new());
        }
        let last_reply = self.chain.iter().rfind(|s| s.role == Role::Assistant);
        let list = if tasks.iter().all(|t| t.status == TaskStatus::Completed) {
            "all of it done"
        } else if last_reply.is_some_and(|s| s.account_id != self.account) {
            "not in your own task list: make one if you go on with it"
        } else {
            "it may be in your task list already: look there before you make a new one"
        };
        let mut out = format!("[Plan so far, {list}]\n");
        for t in tasks.iter().take(MAX_TASKS) {
            let status = match t.status {
                TaskStatus::Completed => "done",
                TaskStatus::InProgress => "in progress",
                TaskStatus::Pending | TaskStatus::Unknown => "open",
            };
            let task = format!("{}. {status}: {}", one_line(&t.id), one_line(&t.subject));
            out.push_str(&cut(&task, MAX_LINE));
            out.push('\n');
        }
        if let Some(more) = tasks.len().checked_sub(MAX_TASKS).filter(|n| *n > 0) {
            out.push_str(&format!("[{more} more tasks]\n"));
        }
        out.push('\n');
        Ok(out)
    }

    /// The messages from `from` on before `prompt`, for a session that has the ones before.
    pub(crate) fn since(&self, from: usize, prompt: &str) -> Result<String, RpcError> {
        let (said, _) = self.messages(from, 0)?;
        if said.is_empty() {
            return Ok(prompt.to_owned());
        }
        Ok(format!(
            "[The main chat has continued since your last reply. Lines starting with \"[tool]\" \
say what was done there. Do not write such lines yourself.]\n\n{said}{END}\n\n{prompt}"
        ))
    }

    /// The messages from `from` on, within the budget: the first thing the user said always (it
    /// says what the chat is about), then whole messages from the newest backwards. Also how many
    /// did not fit. `taken`: bytes of the budget that something else needs.
    fn messages(&self, from: usize, taken: usize) -> Result<(String, u32), RpcError> {
        let chain = &self.chain[from..];
        let mut first = None;
        for (i, s) in chain.iter().enumerate() {
            if s.role == Role::User
                && let Some(text) = self.message(s.id)?
            {
                first = Some((i, text));
                break;
            }
        }
        let first_at = first.as_ref().map(|(i, _)| *i);
        let taken = taken + first.as_ref().map_or(0, |(_, t)| t.len());
        let mut room = self.budget.saturating_sub(taken);
        let mut told: Vec<(usize, String)> = first.into_iter().collect();
        let (mut left_out, mut oldest) = (0, 0);
        for (i, s) in chain.iter().enumerate().rev() {
            if Some(i) == first_at {
                continue;
            }
            let Some(text) = self.message(s.id)? else {
                continue;
            };
            match room.checked_sub(text.len()) {
                Some(left) if left_out == 0 => {
                    room = left;
                    told.push((i, text));
                }
                _ => (left_out, oldest) = (left_out + 1, i),
            }
        }
        if left_out > 0 {
            told.push((
                oldest,
                format!("[{left_out} earlier messages left out]\n\n"),
            ));
        }
        told.sort_unstable_by_key(|(i, _)| *i);
        Ok((told.into_iter().map(|(_, text)| text).collect(), left_out))
    }

    /// One message, as its sender wrote it (never the user's display edit, ADR 0019), with a blank
    /// line after it. `None`: there is nothing to tell.
    fn message(&self, id: NodeId) -> Result<Option<String>, RpcError> {
        let Some(n) = self.said.node(id)? else {
            return Ok(None);
        };
        let c = &n.content;
        if c.text.trim().is_empty() && c.tools.is_empty() && c.attachments.is_empty() {
            return Ok(None);
        }
        let texts: Vec<AttachmentId> = (c.attachments.iter())
            .filter(|a| a.kind != AttachmentKind::Image)
            .filter(|a| a.view_id.is_none_or(|v| !self.along.contains(&v)))
            .map(|a| a.id)
            .collect();
        let texts = self.said.texts(&texts)?;
        let mut out = match (n.role, self.names.get(&n.account_id)) {
            (Role::User, _) => "User:".to_owned(),
            (_, Some(name)) if n.account_id != self.account => format!("Assistant ({name}):"),
            _ => "Assistant:".to_owned(),
        };
        let speaker = out.len();
        // Words start beside the speaker's name, everything else on a line of its own.
        let mut say = |text: &str, words: bool| {
            let text = text.trim_end().trim_start_matches(['\n', '\r']);
            if !text.trim().is_empty() {
                let beside = words && out.len() == speaker;
                out.push(if beside { ' ' } else { '\n' });
                out.push_str(text);
            }
        };

        let calls = c.tools.len();
        let counted = if calls > FIRST_CALLS + LAST_CALLS + 1 {
            FIRST_CALLS..calls - LAST_CALLS
        } else {
            0..0
        };
        let mut at = 0;
        for (i, t) in c.tools.iter().enumerate() {
            // An old row does not say where the call fell: after the text.
            let to = t.text_offset.map_or(c.text.len(), |o| {
                c.text.floor_char_boundary(o as usize).max(at)
            });
            say(&guarded(&c.text[at..to]), true);
            at = to;
            if !counted.contains(&i) {
                say(&self.tool_line(t, n.status), false);
            } else if i == counted.start {
                say(&format!("[tool] {} more calls", counted.len()), false);
            }
        }
        say(&guarded(&c.text[at..]), true);

        for a in &c.attachments {
            let name = one_line(&a.name);
            say(&format!("[attached {}: {name}]", kind_word(a)), false);
            if let Some(text) = texts.get(&a.id) {
                let end = text.floor_char_boundary(MAX_ATTACHMENT);
                say(&guarded(&text[..end]), false);
                if end < text.len() {
                    say("[cut]", false);
                }
            }
        }
        let mut out = cut_message(out);
        out.push_str("\n\n");
        Ok(Some(out))
    }

    /// What one call of a reply did, in one line and by its kind (PROTOCOL.md says where each kind
    /// keeps what is shown). Its output is never told.
    fn tool_line(&self, t: &ToolCall, reply: NodeStatus) -> String {
        const LEAD: &str = "[tool] ";
        let end = ending(t, reply);
        let max = MAX_LINE - LEAD.len() - end.chars().count();
        let arg = |key: &str| {
            let text = t.input.get(key).and_then(Value::as_str).map(one_line);
            text.filter(|s| !s.is_empty())
        };
        let what = match t.kind {
            ToolKind::Command => None, // below, as for any call that ran a command
            ToolKind::Edit => self.edited(t, max),
            ToolKind::Read => arg("file_path").map(|p| format!("read {}", self.relative(&p))),
            ToolKind::Search => arg("pattern").map(|p| format!("searched: \"{p}\"")),
            ToolKind::Web => (arg("url").or_else(|| arg("query"))).map(|w| format!("web: {w}")),
            ToolKind::Agent => {
                (arg("description").or_else(|| arg("prompt"))).map(|d| format!("agent: {d}"))
            }
            ToolKind::Question => asked(t),
            ToolKind::Other => Some(one_line(&t.name)),
        };
        // A CLI that reads and searches through its shell has a command there.
        let what = what
            .or_else(|| arg("command").map(|c| format!("ran: {c}")))
            .unwrap_or_else(|| one_line(&t.name));
        format!("{LEAD}{}{end}", cut(&what, max))
    }

    /// "edited a.rs (+3 -1), b.rs (new) and 4 more": as many files as fit in `max` characters.
    fn edited(&self, t: &ToolCall, max: usize) -> Option<String> {
        const AND_MORE: usize = " and 10000 more".len();
        let told = |f: &FilePatch| format!("{}{}", self.relative(&one_line(&f.path)), change(f));
        let files: Vec<String> = if t.files.is_empty() {
            let path = t.input.get("file_path").and_then(Value::as_str)?;
            vec![self.relative(&one_line(path))]
        } else {
            t.files.iter().map(told).collect()
        };
        let mut out = "edited ".to_owned();
        out.push_str(&cut(&files[0], max - out.len() - AND_MORE));
        for (i, f) in files.iter().enumerate().skip(1) {
            if out.chars().count() + ", ".len() + f.chars().count() + AND_MORE > max {
                out.push_str(&format!(" and {} more", files.len() - i));
                break;
            }
            out.push_str(", ");
            out.push_str(f);
        }
        Some(out)
    }

    fn relative(&self, path: &str) -> String {
        match Path::new(path).strip_prefix(self.root) {
            Ok(inside) if inside != Path::new("") => inside.to_string_lossy().into_owned(),
            _ => path.to_owned(),
        }
    }
}

/// How a call ended, when it did not just work.
fn ending(t: &ToolCall, reply: NodeStatus) -> String {
    let asked = t.permission.as_ref();
    let over = reply != NodeStatus::Streaming;
    match asked.map(|p| p.outcome) {
        Some(PermissionOutcome::Denied) => match asked.and_then(|p| p.message.as_deref()) {
            Some(m) => format!(" (the user said no: {})", cut(&one_line(m), MAX_LINE / 2)),
            None => " (the user said no)".into(),
        },
        Some(PermissionOutcome::Deferred) => " (the user put it off)".into(),
        Some(PermissionOutcome::TimedOut) => " (the user did not answer)".into(),
        // Asked at the end of a turn: the next message is the answer.
        None if t.kind == ToolKind::Question && t.result.is_none() && over => String::new(),
        _ => match t.stop(over) {
            Some(ToolStop::BeforeRun) => " (stopped before it ran)".into(),
            Some(ToolStop::DuringRun) => " (stopped while it ran)".into(),
            None if t.is_error => " (failed)".into(),
            None if t.result.is_some() => String::new(),
            // A side question can be asked while the reply is still being written.
            None => " (still running)".into(),
        },
    }
}

fn change(f: &FilePatch) -> String {
    let count = |sign: char| {
        let lines = f.hunks.iter().flat_map(|h| &h.lines);
        lines.filter(|l| l.starts_with(sign)).count()
    };
    match f.change {
        FileChange::Added => " (new)".into(),
        FileChange::Deleted => " (deleted)".into(),
        _ if f.hunks.is_empty() => String::new(),
        _ => format!(" (+{} -{})", count('+'), count('-')),
    }
}

/// "asked the user: Which DB? -> SQLite": the answers are the user's words, not tool output.
fn asked(t: &ToolCall) -> Option<String> {
    let questions = t.input.get("questions")?.as_array()?.iter();
    let told: Vec<String> = questions
        .filter_map(|q| q.get("question")?.as_str())
        .map(|q| match answer(t, q) {
            Some(a) => format!("{} -> {}", one_line(q), one_line(&a)),
            None => one_line(q),
        })
        .collect();
    (!told.is_empty()).then(|| format!("asked the user: {}", told.join("; ")))
}

/// The answer to `question`: in the input when it was kept there, else as Claude is told it, in a
/// result that reads `"<question>"="<answer>"` (recorded: `ask.ndjson`).
fn answer<'a>(t: &'a ToolCall, question: &str) -> Option<Cow<'a, str>> {
    let kept = match t.input.get("answers").and_then(|a| a.get(question)) {
        Some(Value::String(said)) => Some(Cow::Borrowed(&said[..])),
        // Of several each stands in quotes: a label can hold a comma.
        Some(Value::Array(all)) if !all.is_empty() => {
            let all: Vec<_> = all.iter().map(Value::to_string).collect();
            Some(Cow::Owned(all.join(", ")))
        }
        _ => None,
    };
    kept.or_else(|| {
        let (_, after) = t
            .result
            .as_deref()?
            .split_once(&format!("\"{question}\"=\""))?;
        after.split('"').next().map(Cow::Borrowed)
    })
}

fn kind_word(a: &AttachmentRef) -> &'static str {
    match a.kind {
        AttachmentKind::Image => "image",
        AttachmentKind::File | AttachmentKind::Unknown => "file",
        AttachmentKind::Diff => "diff",
        AttachmentKind::Note => "note",
    }
}

/// `text` with a space before each line that reads like one of ours: what was said, or stands in an
/// attached file, can neither end the history nor speak as somebody else.
fn guarded(text: &str) -> Cow<'_, str> {
    let breaks = ['\n', '\r'];
    if !text.split(breaks).any(reads_like_ours) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    for line in text.split_inclusive(breaks) {
        if reads_like_ours(line) {
            out.push(' ');
        }
        out.push_str(line);
    }
    Cow::Owned(out)
}

fn reads_like_ours(line: &str) -> bool {
    const OURS: [&str; 13] = [
        "User:",
        "Assistant:",
        "Assistant (",
        "[tool]",
        "[cut]",
        "[attached ",
        "[Plan so far",
        "[Earlier conversation",
        "[The main chat has continued",
        "[Side question from the user",
        "[This chat's task list is shared",
        "[Written by Clerse",
        END,
    ];
    let left_out = || {
        let rest = line
            .strip_prefix('[')?
            .trim_start_matches(|c: char| c.is_ascii_digit());
        Some(rest.starts_with(" earlier messages left out]"))
    };
    OURS.iter().any(|o| line.starts_with(o)) || left_out() == Some(true)
}

/// A message in at most [`MAX_MESSAGE`] bytes, without its middle. What is left of the line that the cut
/// ends in begins with "…": its rest alone could read like one of ours.
fn cut_message(mut s: String) -> String {
    const MARK: &str = "\n[cut]\n…";
    if s.len() > MAX_MESSAGE {
        let half = (MAX_MESSAGE - MARK.len()) / 2;
        let (from, to) = (
            s.floor_char_boundary(half),
            s.ceil_char_boundary(s.len() - half),
        );
        s.replace_range(from..to, MARK);
    }
    s
}

/// `s` on one line: every run of spaces, line breaks and control characters is one space.
fn one_line(s: &str) -> String {
    let words = s.split(|c: char| c.is_whitespace() || c.is_control());
    words
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// At most `max` characters of `s`.
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    s.chars()
        .take(max - 1)
        .chain(std::iter::once('…'))
        .collect()
}

#[cfg(test)]
mod tests;
