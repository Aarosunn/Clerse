//! One session's messages as neutral events (`drivers/rpc/event.rs`). Pure: no clock, no I/O; the
//! same messages always give the same events.
//!
//! Promises to the caller:
//! - every [`Event::ToolStart`] gets exactly one [`Event::ToolEnd`], before the turn's
//!   [`Event::TurnEnd`];
//! - an ask is only ever an event; nothing here answers one;
//! - an ask that does not show all it would allow says so ([`Ask::can_allow`]);
//! - what the agent does while no turn is running is one [`Event::SelfTurn`] and nothing more.

use super::connection::{AskNumber, Message, Said};
use super::diff::{asked_patches, file_patches};
use super::wire::{
    AgentRequest, Chunk, Diff, Field, FieldKind, FormAsk, Kind, NO, PermissionAsk, PromptReply,
    RpcError, SIGNED_OUT, Settings, Shown, StopReason, ToolChange, ToolContent, Update, YES,
};
use crate::drivers::claude::truncate;
use crate::drivers::rpc::event::MAX_OUTPUT_BYTES;
use serde_json::{Value, json};
use std::collections::VecDeque;

pub use crate::drivers::rpc::event::{
    Ask, AskId, AskKind, ChangeKind, Event, Failure, FailureKind, FilePatch, InputOption,
    InputQuestion, Status, Tokens, ToolEnd, ToolKind, ToolOutcome, ToolStart, TurnEnd,
};

/// Ended tool calls whose late updates are known as such.
const ENDED_KEPT: usize = 64;

pub struct Translator {
    /// Turns so far: ACP has no ids for them.
    turns: u64,
    running: bool,
    /// [`Event::SelfTurn`] was said.
    woke: bool,
    open: Vec<Tool>,
    ended: VecDeque<String>,
    /// The message being streamed, by its id if it has one.
    text: Option<Option<String>>,
    thought: Option<Option<String>>,
    /// There was a thought in this turn.
    thought_before: bool,
    /// The last message of the turn that a fork can start after.
    message_id: Option<String>,
    /// Unanswered asks, with the tool call each is about.
    asks: Vec<(AskNumber, Option<String>)>,
    tokens: Option<Tokens>,
    mode: Option<String>,
    model: Option<String>,
}

/// A tool call, put together from all that was said about it.
#[derive(Default)]
struct Tool {
    id: String,
    title: String,
    kind: Kind,
    text: String,
    diffs: Vec<Diff>,
    paths: Vec<String>,
    input: Value,
    output: Value,
    meta: Value,
    started: bool,
    /// Bytes of `text` already sent as live output; `None`: the text was replaced, so the rest
    /// comes with the end.
    sent: Option<usize>,
    /// Something about what it does could not be read.
    unread: bool,
    declined: bool,
}

impl Translator {
    /// `settings`: what the session was opened with.
    pub fn new(settings: &Settings) -> Self {
        Self {
            turns: 0,
            running: false,
            woke: false,
            open: Vec::new(),
            ended: VecDeque::new(),
            text: None,
            thought: None,
            thought_before: false,
            message_id: None,
            asks: Vec::new(),
            tokens: None,
            mode: settings.mode.clone(),
            model: settings.model.clone(),
        }
    }

    /// Appends the events of one message to `out`.
    pub fn push(&mut self, said: Said, out: &mut VecDeque<Event>) {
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

    fn wake(&mut self, out: &mut VecDeque<Event>) {
        if !std::mem::replace(&mut self.woke, true) {
            out.push_back(Event::SelfTurn);
        }
    }

    fn update(&mut self, update: Update, out: &mut VecDeque<Event>) {
        match update {
            // The settings and counts of the session, at any time.
            Update::Commands(commands) => out.push_back(Event::Commands(commands)),
            Update::Mode(mode) => self.mode(Some(mode), out),
            Update::Settings(now) => {
                self.mode(now.mode, out);
                if now.model.is_some() && now.model != self.model {
                    self.model = now.model;
                    out.extend(self.model.clone().map(Event::Model));
                }
            }
            // 0 comes when a session is opened, before anything was counted (recorded).
            Update::Usage { used: 0, .. } => {}
            Update::Usage { used, size } => out.push_back(Event::Context { used, max: size }),
            Update::ToolUpdate(change) if !self.running && self.ended.contains(&change.id) => {}
            _ if !self.running => self.wake(out),
            Update::Text(chunk) => self.text(chunk, out),
            Update::Thought(chunk) => self.thought(chunk, out),
            Update::ToolCall(change) => {
                self.ended.retain(|id| *id != change.id);
                self.tool(change, out);
            }
            // An update to a call we never heard of is taken for its start.
            Update::ToolUpdate(change) if self.ended.contains(&change.id) => {}
            Update::ToolUpdate(change) => self.tool(change, out),
            Update::Plan(steps) => out.push_back(Event::Plan(steps)),
        }
    }

    fn mode(&mut self, mode: Option<String>, out: &mut VecDeque<Event>) {
        if mode.is_some() && mode != self.mode {
            self.mode = mode;
            out.extend(self.mode.clone().map(Event::Mode));
        }
    }

    /// A message without an id ends when something else comes; one with an id goes on.
    fn interrupts(message: &mut Option<Option<String>>) {
        if *message == Some(None) {
            *message = None;
        }
    }

    fn text(&mut self, chunk: Chunk, out: &mut VecDeque<Event>) {
        if chunk.text.is_empty() {
            return;
        }
        Self::interrupts(&mut self.thought);
        if self.text.as_ref() != Some(&chunk.message_id) {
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
        if self.thought.as_ref() != Some(&chunk.message_id) {
            self.thought = Some(chunk.message_id.clone());
            if std::mem::replace(&mut self.thought_before, true) {
                out.push_back(Event::Thinking("\n\n".into()));
            }
        }
        self.message_id = chunk.message_id.or(self.message_id.take());
        out.push_back(Event::Thinking(chunk.text));
    }

    /// The open call `id`, made if it is new.
    fn open_tool(&mut self, id: &str) -> usize {
        Self::interrupts(&mut self.text);
        Self::interrupts(&mut self.thought);
        (self.open.iter().position(|t| t.id == id)).unwrap_or_else(|| {
            self.open.push(Tool {
                id: id.to_owned(),
                sent: Some(0),
                ..Tool::default()
            });
            self.open.len() - 1
        })
    }

    fn tool(&mut self, change: ToolChange, out: &mut VecDeque<Event>) {
        let at = self.open_tool(&change.id);
        let status = change.status.unwrap_or(Status::Pending);
        let tool = &mut self.open[at];
        tool.apply(change);
        // A pending call is often announced before the model has written its input. A row cannot
        // change later, so it waits until there is something to show.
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
        // One that was announced and never shown just goes.
        if tool.started {
            out.push_back(Event::ToolEnd(tool.end(outcome)));
        }
    }

    fn ask(&mut self, ask: AskNumber, request: AgentRequest, out: &mut VecDeque<Event>) {
        let mut can_allow = request.can_allow();
        let (tool_id, what, details) = match request {
            AgentRequest::Permission(a) => {
                let at = self.open_tool(&a.tool_call.id);
                let allow = a.allow_name().map(str::to_owned);
                let PermissionAsk {
                    tool_call, meta, ..
                } = a;
                let tool = &mut self.open[at];
                tool.apply(tool_call);
                tool.start(out);
                let (what, whole) = tool.asked();
                can_allow &= whole && !tool.unread;
                let details = json!({
                    "title": tool.title,
                    "input": tool.input,
                    "paths": tool.paths,
                    "allow": allow,
                    "tool_meta": tool.meta,
                    "meta": meta,
                });
                (Some(tool.id.clone()), what, details)
            }
            AgentRequest::Form(form) => {
                let about = |id: &String| self.open.iter().any(|t| t.started && t.id == *id);
                let tool_id = form.tool_call_id.clone().filter(about);
                let meta = form.meta.clone();
                (tool_id, form_ask(form), meta)
            }
            // Has no session, so the connection has already refused it.
            AgentRequest::Unsupported { .. } => return,
        };
        self.asks.push((ask, tool_id.clone()));
        out.push_back(Event::Ask(Ask {
            id: AskId::Request(ask),
            tool_id,
            can_allow,
            what,
            details,
        }));
    }

    fn ask_gone(&mut self, ask: AskNumber, denied: bool, out: &mut VecDeque<Event>) {
        // Not there: its turn has ended, which said so already.
        let Some(at) = self.asks.iter().position(|(a, _)| *a == ask) else {
            return;
        };
        let (_, about) = self.asks.remove(at);
        if let Some(tool) = self.open.iter_mut().find(|t| Some(&t.id) == about.as_ref()) {
            tool.declined |= denied;
        }
        out.push_back(Event::AskGone(AskId::Request(ask)));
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
                // Both replies of a steered turn can count all of it, so never the sum.
                let more = |t: &Tokens| self.tokens.is_none_or(|now| now.total < t.total);
                self.tokens = reply.tokens().filter(more).or(self.tokens);
                turn_end(reply.stop_reason, stopped)
            }
            // An agent may also end a stopped prompt with an error.
            Err(_) if stopped => TurnEnd::Interrupted,
            Err(error) => TurnEnd::Failed(failure(error)),
        };
        if !last {
            // The turn goes on with the message that steered it.
            if let TurnEnd::Failed(failure) = end {
                out.push_back(Event::Warning(failure.message));
            }
            return;
        }
        self.running = false;
        for tool in std::mem::take(&mut self.open) {
            self.end_tool(tool, Status::Interrupted, out);
        }
        let gone = self.asks.drain(..);
        out.extend(gone.map(|(ask, _)| Event::AskGone(AskId::Request(ask))));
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
        if let Shown::Is(title) = change.title {
            self.title = title;
        }
        if let Shown::Is(kind) = change.kind {
            self.kind = kind;
        }
        if let Shown::Is(locations) = change.locations {
            self.paths = locations.into_iter().map(|l| l.path).collect();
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
            for part in content {
                match part {
                    ToolContent::Text(text) => texts.push(text),
                    ToolContent::Diff(diff) => diffs.push(diff),
                    ToolContent::Unknown => {}
                }
            }
            let text = texts.join("\n");
            self.sent = (self.sent).filter(|sent| text.starts_with(&self.text[..*sent]));
            self.text = text;
            // A result in words does not take back what was changed.
            if !diffs.is_empty() {
                self.diffs = diffs;
            }
        }
    }

    fn has_input(&self) -> bool {
        !self.input.is_null() || !self.diffs.is_empty() || !self.text.is_empty()
    }

    fn start(&mut self, out: &mut VecDeque<Event>) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        out.push_back(Event::ToolStart(ToolStart {
            id: self.id.clone(),
            kind: self.tool_kind(),
            name: self.name(),
            input: self.shown_input(),
            files: file_patches(&self.diffs),
        }));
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
        let code = |name: &str| self.output[name].as_i64();
        let exit_code = code("exitCode").or(code("exit_code"));
        let output = match &self.output {
            _ if !self.text.is_empty() || !self.diffs.is_empty() => self.text,
            Value::Null => String::new(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        ToolEnd {
            id: self.id,
            outcome,
            output: truncate(output, MAX_OUTPUT_BYTES),
            exit_code,
            files: file_patches(&self.diffs),
        }
    }

    fn tool_kind(&self) -> ToolKind {
        match self.kind {
            Kind::Read => ToolKind::Read,
            Kind::Edit | Kind::Delete | Kind::Move => ToolKind::Edit,
            Kind::Search => ToolKind::Search,
            Kind::Execute => ToolKind::Command,
            Kind::Fetch => ToolKind::Web,
            Kind::Other if !self.diffs.is_empty() => ToolKind::Edit,
            Kind::Think | Kind::SwitchMode | Kind::Other => ToolKind::Other,
        }
    }

    /// ACP has no tool names, only a title for people.
    fn name(&self) -> String {
        match self.title.is_empty() {
            true => "tool".into(),
            false => self.title.clone(),
        }
    }

    /// Its command, if the input has one under a name we know, or else its title.
    fn command(&self) -> &str {
        (["command", "CommandLine", "command_line", "cmd"].iter())
            .find_map(|name| self.input[*name].as_str())
            .unwrap_or(&self.title)
    }

    fn cwd(&self) -> Option<&str> {
        ["cwd", "Cwd", "working_directory"]
            .iter()
            .find_map(|name| self.input[*name].as_str())
    }

    /// The input with the keys the rows of every driver have.
    fn shown_input(&self) -> Value {
        let mut input = match &self.input {
            Value::Object(fields) => fields.clone(),
            Value::Null => Default::default(),
            other => [("input".to_owned(), other.clone())].into_iter().collect(),
        };
        let paths = match self.diffs.is_empty() {
            true => self.paths.clone(),
            false => self.diffs.iter().map(|d| d.path.clone()).collect(),
        };
        let (key, value) = match self.tool_kind() {
            ToolKind::Command => ("command", json!(self.command())),
            ToolKind::Edit => ("files", json!(paths)),
            ToolKind::Read if !paths.is_empty() => ("path", json!(paths[0])),
            _ => return Value::Object(input),
        };
        input.entry(key).or_insert(value);
        Value::Object(input)
    }

    /// What the user is asked to allow, and whether that shows all of it.
    fn asked(&self) -> (AskKind, bool) {
        let named = !self.title.trim().is_empty();
        if self.kind == Kind::Execute {
            let command = self.command();
            let whole = !command.trim().is_empty();
            let kind = AskKind::Command {
                input: false,
                command: Some(command.to_owned()),
                cwd: self.cwd().map(str::to_owned),
                reason: (named && self.title != command).then(|| self.title.clone()),
                network: None,
                permissions: Value::Null,
            };
            return (kind, whole);
        }
        if self.kind == Kind::Edit || !self.diffs.is_empty() {
            let files = asked_patches(&self.diffs);
            // An edit without a visible change would hide what it does.
            let shown = |f: &FilePatch| {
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
        let kind = AskKind::Tool {
            kind: self.tool_kind(),
            name: self.name(),
            input: self.shown_input(),
        };
        (kind, named)
    }
}

fn form_ask(form: FormAsk) -> AskKind {
    let fields = match form.fields {
        Shown::Is(fields) if !fields.is_empty() => fields,
        // A question of yes or no; or one we cannot read, which can only be declined.
        _ => {
            return AskKind::Server {
                server: String::new(),
                message: form.message,
                url: None,
                meta: form.meta,
            };
        }
    };
    let mut message = Some(form.message).filter(|m| !m.trim().is_empty());
    let questions = (fields.into_iter())
        .map(|field| question(field, message.take()))
        .collect();
    AskKind::Question(questions)
}

/// `message`: what the whole form is about, said with its first field.
fn question(field: Field, message: Option<String>) -> InputQuestion {
    let option = |label: &str| InputOption {
        label: label.to_owned(),
        description: String::new(),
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
        options,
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

/// agy says what went wrong (a model, a quota) only in words.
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
