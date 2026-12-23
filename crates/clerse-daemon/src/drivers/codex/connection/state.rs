use super::super::wire::{
    Answer, FileChange, Item, RateLimits, RequestId, ServerRequest, Status, ThreadEvent, Turn,
    goes_on,
};
use super::{Message, Routed};
use crate::drivers::rpc::AskNumber;
use crate::drivers::rpc::inbox::Slot;
use crate::drivers::rpc::link::Error;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use tokio::sync::oneshot;

pub(super) struct OpenAsk {
    pub(super) id: RequestId,
    pub(super) from: String,
    pub(super) root: String,
    pub(super) request: ServerRequest,
    pub(super) answer: Option<Answer>,
}

impl OpenAsk {
    pub(super) fn edit(&self) -> Option<&str> {
        match &self.request {
            ServerRequest::FileChange(ask) => Some(&ask.item_id),
            _ => None,
        }
    }

    fn holds(&self, thread: &str, item: &str) -> bool {
        let of = match &self.request {
            ServerRequest::Command(a) => &a.item_id,
            ServerRequest::Permissions(a) => &a.item_id,
            ServerRequest::UserInput(a) => &a.item_id,
            _ => return false,
        };
        self.from == thread && of == item && self.answer != Some(Answer::Allow)
    }
}

/// What one line of Codex changes: the asks to refuse, the turns to stop, the commands to end,
/// and what the chat is told.
#[derive(Default)]
pub(super) struct Taken {
    pub(super) asks: Vec<RequestId>,
    pub(super) stop: Vec<(String, String)>,
    pub(super) end: Option<Vec<RunningCommand>>,
    pub(super) messages: Vec<Message>,
}

pub(super) fn edit<'a>(
    turns: &'a HashMap<String, RunningTurn>,
    thread: &str,
    item: &str,
) -> Option<&'a Vec<FileChange>> {
    turns.get(thread)?.edits.get(item)
}

#[derive(Default)]
pub(super) struct RunningTurn {
    pub(super) id: String,
    pub(super) commands: Vec<RunningCommand>,
    pub(super) edits: HashMap<String, Vec<FileChange>>,
    pub(super) stopped: bool,
}

#[derive(Clone)]
pub(super) struct RunningCommand {
    pub(super) item_id: String,
    pub(super) terminal: Option<String>,
}

#[derive(Default)]
pub(in crate::drivers::codex) struct State {
    pub(super) threads: HashMap<String, Slot<Routed>>,
    pub(super) children: HashMap<String, String>,
    pub(super) asks: HashMap<AskNumber, OpenAsk>,
    pub(super) turns: HashMap<String, RunningTurn>,
    pub(super) left_running: HashMap<String, Vec<RunningCommand>>,
    pub(super) stopping: HashSet<(String, String)>,
    pub(super) starting: HashSet<String>,
    pub(super) left: HashSet<String>,
    pub(super) settings: HashMap<String, oneshot::Sender<Value>>,
    pub(super) narrow: HashSet<String>,
    pub(super) limits: BTreeMap<String, RateLimits>,
}

impl State {
    pub(super) fn take_asks(&mut self, which: impl Fn(&OpenAsk) -> bool) -> Vec<RequestId> {
        (self.asks)
            .extract_if(|_, ask| which(ask))
            .filter(|(_, ask)| ask.answer.is_none())
            .map(|(_, ask)| ask.id)
            .collect()
    }

    pub(super) fn answer(
        &self,
        root: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<Value, Error> {
        let open = self.asks.get(&ask);
        let open = open.filter(|o| o.root == root && o.answer.is_none());
        let stopped = |of: &str| self.turns.get(of).is_some_and(|turn| turn.stopped);
        let late = |o: &OpenAsk| stopped(&o.from) || stopped(&o.root);
        let open = open.filter(|o| *answer == Answer::Deny || !late(o));
        let open = open.ok_or(Error::AskGone)?;
        let over = |item| edit(&self.turns, &open.from, item).is_none();
        if *answer == Answer::Allow && open.edit().is_some_and(over) {
            return Err(Error::WrongAnswer);
        }
        let result = open.request.result(answer).ok_or(Error::WrongAnswer)?;
        Ok(json!({ "id": open.id, "result": result }))
    }

    pub(super) fn take_answer(
        &mut self,
        root: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<Value, Error> {
        let line = self.answer(root, ask, answer)?;
        if let Some(open) = self.asks.get_mut(&ask) {
            open.answer = Some(answer.clone());
        }
        Ok(line)
    }

    pub(super) fn root(&self, thread_id: &str) -> String {
        let parent = match self.threads.contains_key(thread_id) {
            true => None,
            false => self.children.get(thread_id),
        };
        parent.map_or(thread_id, String::as_str).to_owned()
    }

    pub(super) fn note_child(&mut self, root: &str, event: &ThreadEvent) {
        if let ThreadEvent::ItemStarted(item) | ThreadEvent::ItemCompleted(item) = event
            && let Item::SubAgentActivity {
                agent_thread_id: child,
                ..
            } = item
            && child != root
            && !self.threads.contains_key(child)
        {
            self.children.insert(child.clone(), root.to_owned());
        }
    }

    pub(super) fn happened(&mut self, thread_id: &str, event: ThreadEvent) -> Taken {
        let root = self.root(thread_id);
        self.note_child(&root, &event);
        let changed = match &event {
            ThreadEvent::ItemStarted(Item::FileChange { id, changes, .. })
            | ThreadEvent::PatchUpdated {
                item_id: id,
                changes,
            } => (edit(&self.turns, thread_id, id) != Some(changes)).then(|| id.clone()),
            _ => None,
        };
        let mut taken = Taken::default();
        if let Some((running, asks)) = self.note(thread_id, &event) {
            taken.asks = asks;
            let running = running.into_iter().map(|c| c.item_id).collect();
            (taken.messages).push(Message::TurnOver { end: None, running });
        }
        let again = changed.map(|item| self.ask_again(thread_id, &item));
        if matches!(event, ThreadEvent::TurnStarted { .. }) {
            self.starting.remove(thread_id);
            if self.unfollowed(thread_id, &root) {
                taken.stop.extend(self.stop(thread_id));
            }
        }
        match event {
            ThreadEvent::TurnCompleted(mut turn) => {
                if turn.id.is_empty() {
                    eprintln!("clerse-daemon: warn: codex: the end of a turn cannot be read");
                }
                if self.was_stopped(thread_id, &turn) {
                    turn.status = Status::Interrupted;
                }
                if let Some(running) = self.turn_ended(thread_id, &root, &turn, &mut taken) {
                    let end = Some(turn);
                    (taken.messages).push(Message::TurnOver { end, running });
                }
            }
            ThreadEvent::RequestResolved(id) => {
                let gone = self.asks.extract_if(|_, ask| ask.id == id).next();
                if let Some((number, ask)) = gone {
                    let is_question = matches!(ask.request, ServerRequest::UserInput(_));
                    let answer = ask.answer.filter(|_| is_question);
                    let answer = answer.map(|answer| Message::Answered(number, answer));
                    taken.messages.extend(answer);
                    taken.messages.push(Message::AskGone(number));
                }
            }
            event => taken.messages.push(Message::Event(event)),
        }
        for (old, new, request) in again.into_iter().flatten() {
            taken.messages.insert(0, Message::AskGone(old));
            taken.messages.push(Message::Ask(new, request));
        }
        taken
    }

    fn turn_ended(
        &mut self,
        thread_id: &str,
        root: &str,
        turn: &Turn,
        taken: &mut Taken,
    ) -> Option<Vec<String>> {
        let (commands, unanswered) = self.end_turn(thread_id, turn)?;
        taken.asks = unanswered;
        if thread_id == root {
            taken.stop = self.stop_all(root);
        }
        if turn.status == Status::Interrupted || self.left.contains(root) {
            self.ends(thread_id, &commands);
            taken.end = Some(commands).filter(|commands| !commands.is_empty());
            return Some(Vec::new());
        }
        let running = commands.iter().map(|c| c.item_id.clone()).collect();
        self.leave_running(thread_id, commands);
        Some(running)
    }

    fn runs_on(&self, thread: &str, commands: Vec<RunningCommand>) -> Vec<RunningCommand> {
        let held = |c: &RunningCommand| self.asks.values().any(|a| a.holds(thread, &c.item_id));
        commands.into_iter().filter(|c| !held(c)).collect()
    }

    fn note(
        &mut self,
        thread_id: &str,
        event: &ThreadEvent,
    ) -> Option<(Vec<RunningCommand>, Vec<RequestId>)> {
        match event {
            ThreadEvent::TurnStarted { turn_id } => {
                let turn = self.turns.entry(thread_id.to_owned()).or_default();
                if !goes_on(&mut turn.id, turn_id) {
                    let new = RunningTurn {
                        id: turn_id.clone(),
                        ..RunningTurn::default()
                    };
                    let old = std::mem::replace(turn, new);
                    let running = self.runs_on(thread_id, old.commands);
                    self.leave_running(thread_id, running.clone());
                    return Some((running, self.take_asks(|ask| ask.from == thread_id)));
                }
            }
            ThreadEvent::ItemStarted(Item::CommandExecution { id, process_id, .. }) => {
                let turn = self.turns.entry(thread_id.to_owned()).or_default();
                turn.commands.retain(|c| c.item_id != *id);
                turn.commands.push(RunningCommand {
                    item_id: id.clone(),
                    terminal: process_id.clone(),
                });
            }
            ThreadEvent::ItemStarted(Item::FileChange { id, changes, .. }) => {
                let turn = self.turns.entry(thread_id.to_owned()).or_default();
                turn.edits.insert(id.clone(), changes.clone());
            }
            ThreadEvent::PatchUpdated { item_id, changes } => {
                let turn = self.turns.get_mut(thread_id);
                if let Some(edit) = turn.and_then(|t| t.edits.get_mut(item_id)) {
                    edit.clone_from(changes);
                }
            }
            ThreadEvent::ItemCompleted(Item::FileChange { id, .. }) => {
                if let Some(turn) = self.turns.get_mut(thread_id) {
                    turn.edits.remove(id);
                }
            }
            ThreadEvent::ItemCompleted(Item::CommandExecution { id, .. }) => {
                self.stopping.remove(&(thread_id.to_owned(), id.clone()));
                if let Some(left) = self.left_running.get_mut(thread_id) {
                    left.retain(|c| c.item_id != *id);
                }
                if let Some(turn) = self.turns.get_mut(thread_id) {
                    turn.commands.retain(|c| c.item_id != *id);
                }
            }
            _ => {}
        }
        None
    }

    fn ask_again(
        &mut self,
        thread_id: &str,
        item: &str,
    ) -> Vec<(AskNumber, AskNumber, ServerRequest)> {
        let about = |ask: &OpenAsk| {
            ask.answer.is_none() && ask.from == thread_id && ask.edit() == Some(item)
        };
        let asks: Vec<_> = self.asks.extract_if(|_, ask| about(ask)).collect();
        let renew = |(old, ask): (AskNumber, OpenAsk)| {
            let (new, request) = (AskNumber::next(), ask.request.clone());
            self.asks.insert(new, ask);
            (old, new, request)
        };
        asks.into_iter().map(renew).collect()
    }

    pub(super) fn leave_running(&mut self, thread: &str, commands: Vec<RunningCommand>) {
        if !commands.is_empty() {
            let left = self.left_running.entry(thread.to_owned()).or_default();
            left.extend(commands);
        }
    }

    pub(super) fn end_left(&mut self, root: &str) -> Vec<(String, Vec<RunningCommand>)> {
        let threads: Vec<_> = (self.left_running.keys())
            .filter(|thread| self.root(thread) == root)
            .cloned()
            .collect();
        let left: Vec<_> = (threads.iter())
            .filter_map(|thread| self.left_running.remove_entry(thread))
            .filter(|(_, commands)| !commands.is_empty())
            .collect();
        for (thread, commands) in &left {
            self.ends(thread, commands);
        }
        left
    }

    pub(super) fn ends(&mut self, thread: &str, commands: &[RunningCommand]) {
        let items = commands.iter().map(|c| c.item_id.clone());
        (self.stopping).extend(items.map(|item| (thread.to_owned(), item)));
    }

    pub(super) fn stop_all(&mut self, root: &str) -> Vec<(String, String)> {
        let threads: Vec<_> = (self.turns.keys())
            .filter(|thread| self.root(thread) == root)
            .cloned()
            .collect();
        (threads.iter())
            .filter_map(|thread| self.stop(thread))
            .collect()
    }

    pub(super) fn stop(&mut self, thread: &str) -> Option<(String, String)> {
        let turn = self.turns.get_mut(thread)?;
        if turn.stopped || turn.id.is_empty() {
            return None;
        }
        turn.stopped = true;
        Some((thread.to_owned(), turn.id.clone()))
    }

    pub(super) fn unfollowed(&self, thread: &str, root: &str) -> bool {
        self.left.contains(root) || (thread != root && !self.turns.contains_key(root))
    }

    pub(super) fn done_with(&self, root: &str) -> bool {
        self.left.contains(root)
            && !self.starting.contains(root)
            && !self.turns.keys().any(|thread| self.root(thread) == root)
            && !self.is_stopping(root)
    }

    pub(super) fn is_stopping(&self, root: &str) -> bool {
        (self.stopping.iter()).any(|(thread, _)| self.root(thread) == root)
    }

    pub(super) fn was_stopped(&self, thread_id: &str, end: &Turn) -> bool {
        let running = self.turns.get(thread_id);
        end.status == Status::Unknown && running.is_some_and(|now| now.stopped && end.ends(&now.id))
    }

    fn end_turn(
        &mut self,
        thread_id: &str,
        end: &Turn,
    ) -> Option<(Vec<RunningCommand>, Vec<RequestId>)> {
        if (self.turns.get(thread_id)).is_some_and(|now| !end.ends(&now.id)) {
            return None;
        }
        let turn = self.turns.remove(thread_id);
        let commands = self.runs_on(thread_id, turn.map(|t| t.commands).unwrap_or_default());
        let asks = self.take_asks(|ask| ask.from == thread_id);
        Some((commands, asks))
    }
}

#[cfg(test)]
impl State {
    /// What a chat that has every thread open is handed for one line of Codex.
    pub(in crate::drivers::codex) fn route(
        &mut self,
        incoming: super::super::wire::Incoming,
    ) -> Vec<Routed> {
        use super::super::wire::Incoming;
        let (thread_id, messages) = match incoming {
            Incoming::Event { thread_id, event } => {
                let messages = self.happened(&thread_id, event).messages;
                (thread_id, messages)
            }
            Incoming::Request { id, request } => {
                let Some(from) = request.thread_id().map(str::to_owned) else {
                    return Vec::new();
                };
                let ask = AskNumber::next();
                let open = OpenAsk {
                    id,
                    from: from.clone(),
                    root: self.root(&from),
                    request: request.clone(),
                    answer: None,
                };
                self.asks.insert(ask, open);
                (from, vec![Message::Ask(ask, request)])
            }
            _ => return Vec::new(),
        };
        let routed = |message| Routed {
            thread_id: thread_id.clone(),
            message,
        };
        messages.into_iter().map(routed).collect()
    }
}
