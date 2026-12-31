//! One session's messages as neutral events. Pure. Every tool that starts gets one [`Event::ToolEnd`],
//! before the turn's [`Event::TurnEnd`]; one of ours starts again when its input changes. What the
//! agent does while no turn is running is one [`Event::SelfTurn`] and nothing more.

use super::connection::{AskNumber, Message, Said};
use super::diff::{asked_patches, file_patches};
use super::shared::NAME;
use super::wire::{
    AgentRequest, Chunk, Diff, Field, FieldKind, FormAsk, Kind, Location, NO, PermissionAsk,
    PromptReply, RpcError, SIGNED_OUT, Settings, Shown, StopReason, ToolChange, ToolContent,
    Update, YES, with_place,
};
use crate::drivers::claude::{kept_and_whole, truncate};
use crate::drivers::rpc::event::{AskedPatch, ChangeKind, MAX_OUTPUT_BYTES};
use crate::features::agent_tools;
use clerse_protocol::{FileChange, FilePatch};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) use crate::drivers::rpc::event::{
    Ask, AskKind, Event, Failure, FailureKind, InputOption, InputQuestion, Status, Tokens, ToolEnd,
    ToolOutcome, ToolStart, TurnEnd,
};
pub(super) use clerse_protocol::ToolKind;

const ENDED_KEPT: usize = 64;
const LAZY_CALL: &str = "call_mcp_tool";
const LAZY_FIELDS: [&str; 3] = ["ServerName", "ToolName", "Arguments"];

pub(super) struct Translator {
    has_our_tools: bool,
    turns: u64,
    running: bool,
    woke: bool,
    open: Vec<Tool>,
    ended: VecDeque<String>,
    text: Option<Option<String>>,
    thought: Option<Option<String>>,
    writing: Option<Block>,
    thought_before: bool,
    message_id: Option<String>,
    asks: Vec<WaitingAsk>,
    tokens: Option<Tokens>,
    mode: Option<String>,
    model: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Text,
    Thought,
}

struct WaitingAsk {
    number: AskNumber,
    tool_id: Option<String>,
    may_allow: Arc<AtomicBool>,
}

impl WaitingAsk {
    fn changed(&self) {
        self.may_allow.store(false, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Tool {
    id: String,
    may_be_ours: bool,
    told_as_ours: Option<ToolStart>,
    title: String,
    kind: Kind,
    text: String,
    diffs: Vec<Diff>,
    locations: Vec<Location>,
    input: Value,
    output: Value,
    meta: Value,
    rest: Map<String, Value>,
    rest_of_content: Map<String, Value>,
    started: bool,
    sent: Option<usize>,
    unread: bool,
    declined: bool,
}

impl Translator {
    pub(super) fn new(settings: &Settings, has_our_tools: bool) -> Self {
        Self {
            has_our_tools,
            turns: 0,
            running: false,
            woke: false,
            open: Vec::new(),
            ended: VecDeque::new(),
            text: None,
            thought: None,
            writing: None,
            thought_before: false,
            message_id: None,
            asks: Vec::new(),
            tokens: None,
            mode: settings.mode.clone(),
            model: settings.model.clone(),
        }
    }

    pub(super) fn push(&mut self, said: Said, out: &mut VecDeque<Event>) {
        if said.in_turn && !self.running && !matches!(said.message, Message::AskGone { .. }) {
            self.running = true;
            self.woke = false;
            self.turns += 1;
            let turn_id = self.turns.to_string();
            out.push_back(Event::TurnStart { turn_id });
        }
        match said.message {
            Message::Update(update) => self.update(update, out),
            Message::Ask(ask, request) => self.ask(ask, request, out),
            Message::AskGone { ask, denied } => self.ask_gone(ask, denied, out),
            Message::PromptEnd {
                reply,
                stopped,
                last,
            } => self.prompt_end(reply, stopped, last, out),
            Message::Woke => self.wake(out),
        }
    }

    pub(super) fn may_allow(&self, ask: AskNumber) -> Option<Arc<AtomicBool>> {
        let ask = self.asks.iter().find(|a| a.number == ask);
        ask.map(|a| a.may_allow.clone())
    }

    #[cfg(test)]
    pub(super) fn can_allow(&self, ask: AskNumber) -> Option<bool> {
        Some(self.may_allow(ask)?.load(Ordering::SeqCst))
    }

    fn wake(&mut self, out: &mut VecDeque<Event>) {
        if !std::mem::replace(&mut self.woke, true) {
            out.push_back(Event::SelfTurn);
        }
    }

    fn update(&mut self, update: Update, out: &mut VecDeque<Event>) {
        match update {
            Update::Commands(commands) => out.push_back(Event::Commands(commands)),
            Update::Mode(mode) => self.mode(Some(mode), out),
            Update::Settings(now) => {
                self.mode(now.mode, out);
                if now.model.is_some() && now.model != self.model {
                    self.model = now.model;
                    out.extend(self.model.clone().map(Event::Model));
                }
            }
            Update::Usage { used, size, turn } => {
                self.count(turn.filter(|_| self.running));
                if used > 0 {
                    out.push_back(Event::Context { used, max: size });
                }
            }
            Update::Unreadable => {
                self.open.iter_mut().for_each(|tool| tool.unread = true);
                self.asks.iter().for_each(WaitingAsk::changed);
            }
            Update::ToolChanged(change) if !self.running && self.ended.contains(&change.id) => {}
            _ if !self.running => self.wake(out),
            Update::Text(chunk) => self.text(chunk, out),
            Update::Thought(chunk) => self.thought(chunk, out),
            Update::ToolCall(change) => {
                self.ended.retain(|id| *id != change.id);
                self.tool(*change, out);
            }
            Update::ToolChanged(change) if self.ended.contains(&change.id) => {}
            Update::ToolChanged(change) => self.tool(*change, out),
            Update::Plan(steps) => out.push_back(Event::Plan(steps)),
        }
    }

    fn count(&mut self, tokens: Option<Tokens>) {
        let more = |t: &Tokens| self.tokens.is_none_or(|now| now.total < t.total);
        self.tokens = tokens.filter(more).or(self.tokens);
    }

    fn mode(&mut self, mode: Option<String>, out: &mut VecDeque<Event>) {
        if mode.is_some() && mode != self.mode {
            self.mode = mode;
            out.extend(self.mode.clone().map(Event::Mode));
        }
    }

    fn interrupts(message: &mut Option<Option<String>>) {
        if *message == Some(None) {
            *message = None;
        }
    }

    fn block_end(&mut self, out: &mut VecDeque<Event>) {
        if self.writing.take().is_some() {
            out.push_back(Event::BlockEnd);
        }
    }

    fn text(&mut self, chunk: Chunk, out: &mut VecDeque<Event>) {
        if chunk.text.is_empty() {
            return;
        }
        Self::interrupts(&mut self.thought);
        let new = self.text.as_ref() != Some(&chunk.message_id);
        if new || self.writing != Some(Block::Text) {
            self.block_end(out);
            self.writing = Some(Block::Text);
        }
        if new {
            self.text = Some(chunk.message_id.clone());
            out.push_back(Event::TextStart);
        }
        self.message_id = chunk.message_id.or(self.message_id.take());
        out.push_back(Event::Text(chunk.text));
    }

    fn thought(&mut self, chunk: Chunk, out: &mut VecDeque<Event>) {
        if chunk.text.is_empty() {
            return;
        }
        Self::interrupts(&mut self.text);
        let new = self.thought.as_ref() != Some(&chunk.message_id);
        if new || self.writing != Some(Block::Thought) {
            self.block_end(out);
            self.writing = Some(Block::Thought);
        }
        if new {
            self.thought = Some(chunk.message_id.clone());
            if std::mem::replace(&mut self.thought_before, true) {
                out.push_back(Event::Thinking("\n\n".into()));
            }
        }
        self.message_id = chunk.message_id.or(self.message_id.take());
        out.push_back(Event::Thinking(chunk.text));
    }

    fn open_tool(&mut self, id: &str, out: &mut VecDeque<Event>) -> usize {
        self.block_end(out);
        Self::interrupts(&mut self.text);
        Self::interrupts(&mut self.thought);
        (self.open.iter().position(|t| t.id == id)).unwrap_or_else(|| {
            self.open.push(Tool {
                id: id.to_owned(),
                may_be_ours: self.has_our_tools,
                sent: Some(0),
                ..Tool::default()
            });
            self.open.len() - 1
        })
    }

    fn tool(&mut self, change: ToolChange, out: &mut VecDeque<Event>) {
        let at = self.open_tool(&change.id, out);
        let status = change.status().and_then(Result::ok);
        let status = status.unwrap_or(Status::Pending);
        let tool = &mut self.open[at];
        let id = tool.id.clone();
        let about = |ask: &WaitingAsk| ask.tool_id.as_ref() == Some(&id);
        let asked = self.asks.iter().any(about);
        let shown = asked.then(|| tool.asked_about());
        tool.apply(change);
        if asked && (tool.unread || shown != Some(tool.asked_about())) {
            let asks = self.asks.iter().filter(|ask| about(ask));
            asks.for_each(WaitingAsk::changed);
        }
        if status != Status::Pending || tool.has_input() {
            tool.start(out);
        }
        match status {
            Status::Completed | Status::Failed => {
                let tool = self.open.remove(at);
                self.end_tool(tool, status, out);
            }
            _ => tool.live_output(out),
        }
    }

    fn end_tool(&mut self, tool: Tool, status: Status, out: &mut VecDeque<Event>) {
        let outcome = match status {
            Status::Completed => ToolOutcome::Done,
            Status::Failed if tool.declined => ToolOutcome::Declined,
            Status::Failed => ToolOutcome::Failed,
            _ => ToolOutcome::Stopped,
        };
        if self.ended.len() == ENDED_KEPT {
            self.ended.pop_front();
        }
        self.ended.push_back(tool.id.clone());
        if tool.started {
            out.push_back(Event::ToolEnd(tool.end(outcome)));
        }
    }

    fn ask(&mut self, ask: AskNumber, request: AgentRequest, out: &mut VecDeque<Event>) {
        let mut can_allow = request.can_allow();
        let (tool_id, what, details) = match request {
            AgentRequest::Permission(a) => {
                let at = self.open_tool(&a.tool_call.id, out);
                let allow = a.allow_name().map(str::to_owned);
                let unknown = a.unknown();
                let PermissionAsk {
                    tool_call, meta, ..
                } = *a;
                let tool = &mut self.open[at];
                let shown = tool.asked_about();
                tool.apply(tool_call);
                if tool.unread || shown != tool.asked_about() {
                    let earlier = |a: &&WaitingAsk| a.tool_id.as_ref() == Some(&tool.id);
                    let earlier = self.asks.iter().filter(earlier);
                    earlier.for_each(WaitingAsk::changed);
                }
                tool.start(out);
                let (what, whole) = tool.asked();
                can_allow &= whole && !tool.unread;
                let details = json!({
                    "title": tool.title,
                    "text": tool.text,
                    "input": tool.input_as_said(),
                    "paths": tool.paths().collect::<Vec<_>>(),
                    "allow": allow,
                    "output": tool.output,
                    "tool_meta": tool.meta,
                    "tool_unknown": tool.unknown(),
                    "meta": meta,
                    "unknown": unknown,
                });
                (Some(tool.id.clone()), what, details)
            }
            AgentRequest::Form(form) => {
                let about = |id: &String| self.open.iter().any(|t| t.started && t.id == *id);
                let tool_id = form.tool_call_id.clone().filter(about);
                let beside = form.beside();
                (tool_id, form_ask(*form, beside.clone()), beside)
            }
            AgentRequest::Unsupported { .. } => return,
        };
        self.asks.push(WaitingAsk {
            number: ask,
            tool_id: tool_id.clone(),
            may_allow: Arc::new(AtomicBool::new(can_allow)),
        });
        out.push_back(Event::Ask(Ask {
            id: ask,
            tool_id,
            can_allow,
            what,
            details,
        }));
    }

    fn ask_gone(&mut self, ask: AskNumber, denied: bool, out: &mut VecDeque<Event>) {
        let Some(at) = self.asks.iter().position(|a| a.number == ask) else {
            return;
        };
        let about = self.asks.remove(at).tool_id;
        if let Some(tool) = self.open.iter_mut().find(|t| Some(&t.id) == about.as_ref()) {
            tool.declined |= denied;
        }
        out.push_back(Event::AskGone(ask));
    }

    fn prompt_end(
        &mut self,
        reply: Result<Value, RpcError>,
        stopped: bool,
        last: bool,
        out: &mut VecDeque<Event>,
    ) {
        let end = match reply {
            Ok(reply) => {
                let reply = PromptReply::parse(reply);
                self.count(reply.tokens());
                turn_end(reply.stop_reason, stopped)
            }
            Err(_) if stopped => TurnEnd::Interrupted,
            Err(error) => TurnEnd::Failed(failure(error)),
        };
        if !last {
            if let TurnEnd::Failed(failure) = end {
                out.push_back(Event::Warning(Some(failure.kind)));
            }
            return;
        }
        self.running = false;
        self.block_end(out);
        for tool in std::mem::take(&mut self.open) {
            self.end_tool(tool, Status::Interrupted, out);
        }
        let gone = self.asks.drain(..);
        out.extend(gone.map(|ask| Event::AskGone(ask.number)));
        (self.text, self.thought, self.thought_before) = (None, None, false);
        let resume_at = self.message_id.take();
        if !matches!(end, TurnEnd::Failed(_)) {
            out.extend(resume_at.map(Event::ResumeAt));
        }
        out.push_back(Event::TurnEnd {
            end,
            tokens: self.tokens.take(),
            duration_ms: None,
        });
    }
}

impl Tool {
    fn apply(&mut self, change: ToolChange) {
        self.unread |= !change.readable();
        match change.status() {
            Some(Err(status)) => self.rest.insert("status".into(), status.clone()),
            Some(Ok(_)) => self.rest.remove("status"),
            None => None,
        };
        self.rest.extend(with_place("", &change.rest));
        if let Shown::Is(title) = change.title {
            self.title = title;
        }
        if let Shown::Is(kind) = change.kind {
            self.kind = kind;
        }
        if let Shown::Is(locations) = change.locations {
            self.locations = locations;
        }
        for (now, new) in [
            (&mut self.input, change.raw_input),
            (&mut self.output, change.raw_output),
            (&mut self.meta, change.meta),
        ] {
            if !new.is_null() {
                *now = new;
            }
        }
        if let Shown::Is(content) = change.content {
            let mut texts = Vec::new();
            let mut diffs = Vec::new();
            self.rest_of_content = Map::new();
            for (n, part) in (1..).zip(content) {
                let place = format!("content {n}: ");
                match part {
                    ToolContent::Text { text, rest } => {
                        texts.push(text);
                        self.rest_of_content.extend(with_place(&place, &rest));
                    }
                    ToolContent::Diff(diff) => {
                        self.rest_of_content.extend(with_place(&place, &diff.rest));
                        diffs.push(diff);
                    }
                    ToolContent::Unknown => {}
                }
            }
            let text = texts.join("\n");
            self.sent = (self.sent).filter(|sent| text.starts_with(&self.text[..*sent]));
            self.text = text;
            if !diffs.is_empty() {
                self.diffs = diffs;
            }
        }
    }

    fn unknown(&self) -> Map<String, Value> {
        let repeats_input = |name: &str, value: &Value| name == "args" && *value == self.input;
        let mut unknown = self.rest.clone();
        unknown.retain(|name, value| !repeats_input(name, value));
        if self.our_call().is_some() {
            unknown.remove("name");
        }
        if let Kind::Unknown(kind) = &self.kind {
            unknown.insert("kind".into(), json!(kind));
        }
        for (n, location) in (1..).zip(&self.locations) {
            unknown.extend(with_place(&format!("location {n}: "), &location.rest));
        }
        unknown.extend(self.rest_of_content.clone());
        unknown
    }

    fn paths(&self) -> impl Iterator<Item = &String> {
        self.locations.iter().map(|l| &l.path)
    }

    fn has_input(&self) -> bool {
        !self.input.is_null() || !self.diffs.is_empty() || !self.text.is_empty()
    }

    fn start(&mut self, out: &mut VecDeque<Event>) {
        let is_ours = self.our_call().is_some();
        if std::mem::replace(&mut self.started, true) && !is_ours && self.told_as_ours.is_none() {
            return;
        }
        let start = ToolStart {
            id: self.id.clone(),
            kind: self.tool_kind(),
            name: self.name(),
            input: self.input_of_row(),
        };
        if self.told_as_ours.as_ref() == Some(&start) {
            return;
        }
        self.told_as_ours = is_ours.then(|| start.clone());
        out.push_back(Event::ToolStart(start));
    }

    fn live_output(&mut self, out: &mut VecDeque<Event>) {
        if let Some(sent) = self.sent
            && self.started
            && sent < self.text.len()
        {
            out.push_back(Event::ToolOutput {
                id: self.id.clone(),
                text: self.text[sent..].to_owned(),
            });
            self.sent = Some(self.text.len());
        }
    }

    fn end(self, outcome: ToolOutcome) -> ToolEnd {
        let files = match outcome {
            ToolOutcome::Done => self.changed_files(),
            _ => Vec::new(),
        };
        let code = |name: &str| self.output[name].as_i64();
        let exit_code = code("exitCode").or(code("exit_code"));
        let is_command = self.tool_kind() == ToolKind::Command;
        let output = match &self.output {
            _ if !self.text.is_empty() || !self.diffs.is_empty() => self.text,
            Value::Null => String::new(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        let (output, whole) = kept_and_whole(output, is_command);
        ToolEnd {
            id: self.id,
            outcome,
            output,
            whole,
            exit_code,
            files,
        }
    }

    fn changed_files(&self) -> Vec<FilePatch> {
        let change = match &self.kind {
            _ if !self.diffs.is_empty() => return file_patches(&self.diffs),
            Kind::Delete => FileChange::Deleted,
            Kind::Edit | Kind::Move => FileChange::Unknown,
            _ => return Vec::new(),
        };
        let file = |path: &String| FilePatch {
            path: path.clone(),
            change,
            ..Default::default()
        };
        self.paths().map(file).collect()
    }

    fn our_call(&self) -> Option<(&str, &Value)> {
        let name = self.rest.get("name").filter(|_| self.may_be_ours)?;
        let (tool, input) = match name.as_str()? {
            LAZY_CALL => {
                let [server, tool, input] = LAZY_FIELDS.map(|field| &self.input[field]);
                (
                    tool.as_str().filter(|_| server == agent_tools::SERVER)?,
                    input,
                )
            }
            name => {
                let name = name.strip_prefix("mcp_")?;
                let tool = name.strip_prefix(agent_tools::SERVER)?.strip_prefix('_')?;
                (tool, &self.input)
            }
        };
        agent_tools::row(tool, &Value::Null).map(|_| (tool, input))
    }

    fn input_as_said(&self) -> Value {
        let mut input = self.input.clone();
        if let (Some(_), Some(input)) = (self.our_call(), input.as_object_mut()) {
            input.retain(|name, _| !LAZY_FIELDS.contains(&name.as_str()));
        }
        input
    }

    fn tool_kind(&self) -> ToolKind {
        match &self.kind {
            _ if self.our_call().is_some() => ToolKind::Other,
            Kind::Read => ToolKind::Read,
            Kind::Edit | Kind::Delete | Kind::Move => ToolKind::Edit,
            Kind::Search => ToolKind::Search,
            Kind::Execute => ToolKind::Command,
            Kind::Fetch => ToolKind::Web,
            Kind::Other | Kind::Unknown(_) if !self.diffs.is_empty() => ToolKind::Edit,
            Kind::Think | Kind::SwitchMode | Kind::Other | Kind::Unknown(_) => ToolKind::Other,
        }
    }

    fn name(&self) -> String {
        let is_like_ours = |title: &str| {
            agent_tools::ours(title).is_some() || agent_tools::acting_tool_of(title).is_some()
        };
        match (self.our_call(), &self.title[..]) {
            (Some((tool, _)), _) => agent_tools::full_name(tool),
            (None, "") => "tool".into(),
            (None, title) if is_like_ours(title) => format!("{NAME}: {title}"),
            (None, title) => title.to_owned(),
        }
    }

    fn input_text(&self, names: &[&str]) -> Option<&str> {
        (names.iter())
            .find_map(|name| self.input[*name].as_str())
            .filter(|text| !text.is_empty())
    }

    fn command(&self) -> Option<&str> {
        self.input_text(&["command", "CommandLine", "command_line", "cmd"])
    }

    fn cwd(&self) -> Option<&str> {
        self.input_text(&["cwd", "Cwd", "working_directory"])
    }

    fn shown_input(&self) -> Value {
        if let Some((_, input)) = self.our_call() {
            return input.clone();
        }
        let mut input = match &self.input {
            Value::Object(fields) => fields.clone(),
            Value::Null => Default::default(),
            other => [("input".to_owned(), other.clone())].into_iter().collect(),
        };
        let paths: Vec<&String> = match self.diffs.is_empty() {
            true => self.paths().collect(),
            false => self.diffs.iter().map(|d| &d.path).collect(),
        };
        let file = || {
            let names = ["file_path", "path", "Path", "AbsolutePath", "TargetFile"];
            let first = paths.first().map(|path| path.as_str());
            first.or_else(|| self.input_text(&names))
        };
        let known = match self.tool_kind() {
            ToolKind::Command => Some(("command", self.command())),
            ToolKind::Edit | ToolKind::Read => Some(("file_path", file())),
            ToolKind::Search => {
                let names = ["pattern", "query", "Query", "Pattern"];
                Some(("pattern", self.input_text(&names)))
            }
            ToolKind::Web => match self.input_text(&["url", "Url"]) {
                Some(url) => Some(("url", Some(url))),
                None => Some(("query", self.input_text(&["query", "Query"]))),
            },
            _ => None,
        };
        if let Some((name, Some(text))) = known {
            input.insert(name.to_owned(), json!(text));
        }
        if self.tool_kind() == ToolKind::Edit {
            input.insert("files".to_owned(), json!(paths));
        }
        Value::Object(input)
    }

    fn input_of_row(&self) -> Value {
        let mut input = self.shown_input();
        let named = |name: &str| input[name].as_str().is_some_and(|text| !text.is_empty());
        let name = match self.tool_kind() {
            ToolKind::Command => "command",
            ToolKind::Edit | ToolKind::Read => "file_path",
            ToolKind::Search => "pattern",
            ToolKind::Web if !named("url") => "query",
            _ => return input,
        };
        if !named(name) {
            input[name] = json!(self.title);
        }
        input
    }

    fn asked_about(&self) -> (AskKind, [String; 2], [Value; 3], Vec<String>) {
        let (what, _) = self.asked();
        let words = [self.title.clone(), self.text.clone()];
        let mut unknown = self.unknown();
        unknown.remove("status");
        let unknown = Value::Object(unknown);
        let values = [self.input.clone(), self.meta.clone(), unknown];
        (what, words, values, self.paths().cloned().collect())
    }

    fn asked(&self) -> (AskKind, bool) {
        let named = !self.title.trim().is_empty();
        let tool = || AskKind::Tool {
            kind: self.tool_kind(),
            name: self.name(),
            input: self.shown_input(),
        };
        if self.our_call().is_some() {
            return (tool(), self.diffs.is_empty());
        }
        if self.kind == Kind::Execute {
            let command = self.command();
            let whole = match command {
                Some(command) => !command.trim().is_empty(),
                None => named,
            };
            let kind = AskKind::Command {
                input: false,
                command: command.map(str::to_owned),
                cwd: self.cwd().map(str::to_owned),
                reason: (named && Some(&self.title[..]) != command).then(|| self.title.clone()),
                network: None,
                permissions: Value::Null,
            };
            return (kind, whole);
        }
        if self.kind == Kind::Edit || !self.diffs.is_empty() {
            let files = asked_patches(&self.diffs);
            let shown = |f: &AskedPatch| {
                let changes = f.hunks.as_ref().is_some_and(|h| !h.is_empty());
                !f.path.is_empty() && (changes || f.kind == ChangeKind::Add)
            };
            let whole = !files.is_empty() && files.iter().all(shown);
            let kind = AskKind::Edit {
                files,
                reason: named.then(|| self.title.clone()),
                grant_root: None,
            };
            return (kind, whole);
        }
        (tool(), named)
    }
}

fn form_ask(form: FormAsk, beside: Value) -> AskKind {
    let fields = match form.schema.fields {
        Shown::Is(fields) if !fields.is_empty() => fields,
        _ => {
            return AskKind::Server {
                server: String::new(),
                message: form.message,
                url: None,
                meta: beside,
            };
        }
    };
    let mut message = Some(form.message).filter(|m| !m.trim().is_empty());
    let questions = (fields.into_iter())
        .map(|field| question(field, message.take()))
        .collect();
    AskKind::Question(questions)
}

fn question(field: Field, message: Option<String>) -> InputQuestion {
    let option = |label: &str| InputOption {
        label: label.to_owned(),
        description: String::new(),
        rest: Default::default(),
    };
    let (options, multiple) = match &field.kind {
        FieldKind::Bool => (vec![option(YES), option(NO)], false),
        FieldKind::Choice { options, multiple } => (
            options.iter().map(|o| option(&o.label)).collect(),
            *multiple,
        ),
        _ => (Vec::new(), false),
    };
    let own = Some(field.description).filter(|d| !d.is_empty());
    let parts: Vec<String> = message.into_iter().chain(own).collect();
    InputQuestion {
        id: field.key,
        question: match parts.is_empty() {
            true => field.title.clone(),
            false => parts.join("\n"),
        },
        header: field.title,
        is_other: matches!(
            field.kind,
            FieldKind::Text | FieldKind::Number | FieldKind::Integer
        ),
        is_secret: false,
        multiple,
        optional: !field.required,
        options,
        rest: Default::default(),
    }
}

fn turn_end(reason: StopReason, stopped: bool) -> TurnEnd {
    let failed = |kind, message: &str| {
        TurnEnd::Failed(Failure {
            kind,
            message: message.into(),
        })
    };
    match reason {
        StopReason::EndTurn => TurnEnd::Completed,
        StopReason::Cancelled => TurnEnd::Interrupted,
        StopReason::MaxTokens => failed(FailureKind::Other, "the reply reached the length limit"),
        StopReason::MaxTurnRequests => {
            failed(FailureKind::Other, "the turn reached the limit of requests")
        }
        StopReason::Refusal => failed(FailureKind::Policy, "the agent refused to go on"),
        StopReason::Unknown if stopped => TurnEnd::Interrupted,
        StopReason::Unknown => TurnEnd::Completed,
    }
}

pub(super) fn unanswered_kind(said: &str) -> FailureKind {
    let said = said.to_lowercase();
    match said.contains("quota") || said.contains("rate limit") {
        true => FailureKind::UsageLimit,
        false => FailureKind::Other,
    }
}

fn failure(error: RpcError) -> Failure {
    let details = match &error.data {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        data => Some(
            (data["details"].as_str().or(data["message"].as_str()))
                .map_or_else(|| data.to_string(), str::to_owned),
        ),
    };
    let message = match details {
        Some(details) if !details.is_empty() && !error.message.contains(&details) => {
            format!("{}\n{details}", error.message)
        }
        _ => error.message,
    };
    Failure {
        kind: match error.code {
            SIGNED_OUT => FailureKind::SignedOut,
            _ => FailureKind::Other,
        },
        message: truncate(message, MAX_OUTPUT_BYTES),
    }
}
