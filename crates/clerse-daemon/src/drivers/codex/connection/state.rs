//! What the process knows of its threads: their turns, commands and open asks.

use super::super::wire::{
    Answer, FileChange, Item, RateLimits, RequestId, ServerRequest, Status, ThreadEvent, Turn,
    same_turn,
};
use super::Routed;
use crate::drivers::rpc::AskNumber;
use crate::drivers::rpc::inbox::Slot;
use crate::drivers::rpc::link::Error;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use tokio::sync::oneshot;

/// A request of Codex that a chat was asked about.
pub(super) struct OpenAsk {
    pub(super) id: RequestId,
    /// The thread it came from: `root` or a subagent of it.
    pub(super) from: String,
    /// The opened thread it went to.
    pub(super) root: String,
    pub(super) request: ServerRequest,
    /// Kept until Codex confirms, to tell the chat which ask that was.
    pub(super) answered: bool,
}

impl OpenAsk {
    /// The edit it asks about. What that changes is not in the ask itself.
    pub(super) fn edit(&self) -> Option<&str> {
        match &self.request {
            ServerRequest::FileChange(ask) => Some(&ask.item_id),
            _ => None,
        }
    }
}

/// What the running edit `item` of `thread` would change, as Codex said it last.
pub(super) fn edit<'a>(
    turns: &'a HashMap<String, RunningTurn>,
    thread: &str,
    item: &str,
) -> Option<&'a Vec<FileChange>> {
    turns.get(thread)?.edits.get(item)
}

#[derive(Default)]
pub(super) struct RunningTurn {
    /// Empty: a command or an edit came before the turn's start.
    pub(super) id: String,
    pub(super) commands: Vec<RunningCommand>,
    /// By item.
    pub(super) edits: HashMap<String, Vec<FileChange>>,
    /// We asked Codex to stop it.
    pub(super) stopped: bool,
}

#[derive(Clone)]
pub(super) struct RunningCommand {
    pub(super) item_id: String,
    /// Codex's `processId`. A command that needed an ask starts without one, and never gets one
    /// before its end (recorded).
    pub(super) terminal: Option<String>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) threads: HashMap<String, Slot<Routed>>,
    /// Subagent thread → the thread a chat opens to get its messages. Kept when the chat closes:
    /// the subagent works on, and the chat may come back.
    pub(super) children: HashMap<String, String>,
    pub(super) asks: HashMap<AskNumber, OpenAsk>,
    /// By thread, whether or not a chat has it open.
    pub(super) turns: HashMap<String, RunningTurn>,
    /// What runs on after its turn, by thread.
    pub(super) left_running: HashMap<String, Vec<RunningCommand>>,
    /// Commands (thread, item) that we end, of stopped turns and closed chats, and that did not
    /// report their end yet.
    pub(super) stopping: HashSet<(String, String)>,
    /// Threads whose turn we asked for and that did not start yet.
    pub(super) starting: HashSet<String>,
    /// Threads whose chat gave them up. What still starts in them is stopped.
    pub(super) left: HashSet<String>,
    /// Who waits for the new settings of a thread.
    pub(super) settings: HashMap<String, oneshot::Sender<Value>>,
    /// New threads that do not have their access yet ([`Open::widen`]): what they say of it is of no
    /// use to a chat.
    pub(super) narrow: HashSet<String>,
    pub(super) limits: BTreeMap<String, RateLimits>,
}

impl State {
    /// Forgets asks; returns those that still need an answer.
    pub(super) fn take_asks(&mut self, which: impl Fn(&OpenAsk) -> bool) -> Vec<RequestId> {
        (self.asks)
            .extract_if(|_, ask| which(ask))
            .filter(|(_, ask)| !ask.answered)
            .map(|(_, ask)| ask.id)
            .collect()
    }

    /// What to send for `answer` to `ask`, if that is open in the opened thread `root` and can be
    /// answered so now. After a Stop only a no can.
    pub(super) fn answer(
        &self,
        root: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<Value, Error> {
        let open = self.asks.get(&ask);
        let open = open.filter(|o| o.root == root && !o.answered);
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

    /// The same, for what is sent now: no other answer to it counts any more.
    pub(super) fn take_answer(
        &mut self,
        root: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<Value, Error> {
        let line = self.answer(root, ask, answer)?;
        if let Some(open) = self.asks.get_mut(&ask) {
            open.answered = true;
        }
        Ok(line)
    }

    /// The thread whose owner gets the messages of `thread_id`.
    pub(super) fn root(&self, thread_id: &str) -> String {
        let parent = match self.threads.contains_key(thread_id) {
            true => None,
            false => self.children.get(thread_id),
        };
        parent.map_or(thread_id, String::as_str).to_owned()
    }

    /// A subagent's own thread is only ever named in its parent's messages (recorded), and after a
    /// restart maybe only when the parent writes to it.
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

    /// Keeps the turns, their commands and their edits. Returns the asks that a new turn leaves without an
    /// answer. The translator goes by the same rules (`turn_start`).
    pub(super) fn note(&mut self, thread_id: &str, event: &ThreadEvent) -> Vec<RequestId> {
        match event {
            ThreadEvent::TurnStarted { turn_id } => {
                let turn = self.turns.entry(thread_id.to_owned()).or_default();
                if !same_turn(&turn.id, turn_id) {
                    // The end of the turn before was lost. Its commands are not this one's.
                    let new = RunningTurn {
                        id: turn_id.clone(),
                        ..RunningTurn::default()
                    };
                    let old = std::mem::replace(turn, new);
                    self.leave_running(thread_id, old.commands);
                    return self.take_asks(|ask| ask.from == thread_id);
                }
                if !turn_id.is_empty() {
                    turn.id = turn_id.clone();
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
        Vec::new()
    }

    /// Codex now says that the edit `item` changes something else than before. A yes to what a card
    /// showed must not count for that, also not one that is on its way. So every ask about it that
    /// has no answer yet goes on under a new number, and is asked again. Returns both numbers.
    pub(super) fn ask_again(
        &mut self,
        thread_id: &str,
        item: &str,
    ) -> Vec<(AskNumber, AskNumber, ServerRequest)> {
        let about =
            |ask: &OpenAsk| !ask.answered && ask.from == thread_id && ask.edit() == Some(item);
        let asks: Vec<_> = self.asks.extract_if(|_, ask| about(ask)).collect();
        let renew = |(old, ask): (AskNumber, OpenAsk)| {
            let (new, request) = (AskNumber::next(), ask.request.clone());
            self.asks.insert(new, ask);
            (old, new, request)
        };
        asks.into_iter().map(renew).collect()
    }

    /// `commands` of `thread` go on without a turn.
    pub(super) fn leave_running(&mut self, thread: &str, commands: Vec<RunningCommand>) {
        if !commands.is_empty() {
            let left = self.left_running.entry(thread.to_owned()).or_default();
            left.extend(commands);
        }
    }

    /// What was left running in an opened thread and its subagents, by thread, to be ended.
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

    /// From now on we end `commands` of `thread`.
    pub(super) fn ends(&mut self, thread: &str, commands: &[RunningCommand]) {
        let items = commands.iter().map(|c| c.item_id.clone());
        (self.stopping).extend(items.map(|item| (thread.to_owned(), item)));
    }

    /// The turns (thread, turn) that run in an opened thread and its subagents, to be stopped.
    pub(super) fn stop_all(&mut self, root: &str) -> Vec<(String, String)> {
        let threads: Vec<_> = (self.turns.keys())
            .filter(|thread| self.root(thread) == root)
            .cloned()
            .collect();
        (threads.iter())
            .filter_map(|thread| self.stop(thread))
            .collect()
    }

    /// The turn that runs in `thread`, to be stopped. `None`: there is none, or it was stopped
    /// before, or its start is still to come.
    pub(super) fn stop(&mut self, thread: &str) -> Option<(String, String)> {
        let turn = self.turns.get_mut(thread)?;
        if turn.stopped || turn.id.is_empty() {
            return None;
        }
        turn.stopped = true;
        Some((thread.to_owned(), turn.id.clone()))
    }

    /// Does nobody follow a turn that starts now in `thread`? Its chat gave it up, or it is a
    /// subagent whose parent has no turn any more.
    pub(super) fn unfollowed(&self, thread: &str, root: &str) -> bool {
        self.left.contains(root) || (thread != root && !self.turns.contains_key(root))
    }

    /// May Codex unload this thread? While something of it runs we still need its messages: they
    /// end its commands.
    pub(super) fn done_with(&self, root: &str) -> bool {
        self.left.contains(root)
            && !self.starting.contains(root)
            && !self.turns.keys().any(|thread| self.root(thread) == root)
            && !self.is_stopping(root)
    }

    /// Are commands of this opened thread, or of its subagents, being ended?
    pub(super) fn is_stopping(&self, root: &str) -> bool {
        (self.stopping.iter()).any(|(thread, _)| self.root(thread) == root)
    }

    /// Is `end` the end of the running turn, unreadable, after we asked for a stop?
    pub(super) fn was_stopped(&self, thread_id: &str, end: &Turn) -> bool {
        let running = self.turns.get(thread_id);
        end.status == Status::Unknown && running.is_some_and(|now| now.stopped && end.ends(&now.id))
    }

    /// The commands the turn leaves running, and its asks without an answer. `None`: it is not the
    /// end of the running turn.
    pub(super) fn end_turn(
        &mut self,
        thread_id: &str,
        end: &Turn,
    ) -> Option<(Vec<RunningCommand>, Vec<RequestId>)> {
        if (self.turns.get(thread_id)).is_some_and(|now| !end.ends(&now.id)) {
            return None;
        }
        let turn = self.turns.remove(thread_id);
        let asks = self.take_asks(|ask| ask.from == thread_id);
        Some((turn.map(|t| t.commands).unwrap_or_default(), asks))
    }
}
