use super::super::translate::{DEFAULT_LIMIT, limit_windows};
use super::super::wire::{
    Incoming, Item, RateLimits, RequestId, ServerRequest, Status, ThreadEvent, parse_line,
    parse_unread,
};
use super::state::{OpenAsk, edit};
use super::{Message, Routed, Shared, State};
use crate::drivers::rpc::AskNumber;
use crate::drivers::rpc::inbox::{End as ThreadEnd, Slot};
use crate::drivers::rpc::link::{Exit, Link, Peer};
use crate::drivers::rpc::message::REFUSED;
use serde_json::Value;
use std::sync::Arc;

pub(super) fn thread_of(reply: &Value) -> Option<&str> {
    reply["thread"]["id"].as_str()
}

impl Peer for Shared {
    fn link(&self) -> &Link {
        &self.link
    }

    async fn receive(self: &Arc<Self>, line: &[u8]) {
        self.link.reads(line.len());
        self.take_in(parse_line(line)).await;
    }

    async fn receive_cut(self: &Arc<Self>, start: &[u8], end: &[u8]) {
        match parse_unread(start, end) {
            Incoming::Ignored => self.link.skipped(),
            incoming => self.take_in(incoming).await,
        }
    }

    fn ended(&self, exit: &Exit) {
        let mut state = self.state();
        for slot in state.threads.values() {
            slot.end(ThreadEnd::Closed(exit.clone()));
        }
        self.commands_ended.notify_waiters();
        let limits = std::mem::take(&mut state.limits);
        // Dropping the slots wakes the chats.
        *state = State {
            limits,
            ..State::default()
        };
    }
}

impl Shared {
    async fn take_in(self: &Arc<Self>, incoming: Incoming) {
        match incoming {
            Incoming::Reply { id, result } => {
                // Only the reply that opens a thread names one.
                let opened = result.as_ref().ok().and_then(thread_of).map(str::to_owned);
                if !self.link.replied(&id, result)
                    && let Some(thread) = opened
                {
                    self.opened_for_nobody(thread);
                }
            }
            Incoming::Request { id, request } => match (request.thread_id(), &request) {
                (Some(thread_id), _) => self.asked(id, thread_id.to_owned(), request).await,
                (None, ServerRequest::Unsupported { method }) => {
                    self.link.refuse_unserved(id, method);
                }
                (None, _) => self.link.refuse_unread(id),
            },
            Incoming::Event { thread_id, event } => self.happened(thread_id, event).await,
            Incoming::RateLimits(limits) => self.merge_limits(limits),
            Incoming::Unreadable(id) => self.link.refuse_unread(id),
            Incoming::UnreadReply(id) => self.link.replied_unread(&id),
            Incoming::Ignored => {}
        }
    }

    /// Whoever wanted it has given up (a Stop): Codex may unload it again.
    fn opened_for_nobody(self: &Arc<Self>, thread: String) {
        let mut state = self.state();
        if !state.threads.contains_key(&thread) {
            state.left.insert(thread.clone());
        }
        drop(state);
        self.leave(&thread);
    }

    /// An earlier owner loses it.
    pub(super) fn give_thread(&self, thread_id: &str, slot: Slot<Routed>) {
        let mut gone = Vec::new();
        let mut state = self.state();
        state.left.remove(thread_id);
        if let Some(old) = state.threads.insert(thread_id.to_owned(), slot) {
            old.end(ThreadEnd::Replaced);
            gone = state.take_asks(|ask| ask.root == thread_id);
        }
        drop(state);
        self.refuse_unowned(gone);
    }

    async fn asked(self: &Arc<Self>, id: RequestId, from: String, request: ServerRequest) {
        if self.asked_twice(&id).await {
            return;
        }
        let ask = AskNumber::next();
        let slot = {
            let mut state = self.state();
            let root = state.root(&from);
            let slot = state.threads.get(&root).cloned();
            if slot.is_some() {
                let open = OpenAsk {
                    id: id.clone(),
                    from: from.clone(),
                    root,
                    request: request.clone(),
                    answer: None,
                };
                state.asks.insert(ask, open);
            }
            slot
        };
        match slot {
            Some(slot) => self.deliver(slot, from, Message::Ask(ask, request)).await,
            None => self.refuse_unowned(vec![id]),
        }
    }

    async fn happened(self: &Arc<Self>, thread_id: String, mut event: ThreadEvent) {
        if let ThreadEvent::Settings(settings) = &event {
            let mut state = self.state();
            if let Some(tell) = state.settings.remove(&thread_id) {
                // From here on every change is for the chat.
                state.narrow.remove(&thread_id);
                let _ = tell.send(settings.clone());
                return;
            }
            if state.narrow.contains(&thread_id) {
                return;
            }
        }
        if let ThreadEvent::ItemStarted(Item::CommandExecution { .. })
        | ThreadEvent::ItemCompleted(Item::CommandExecution { .. }) = &event
        {
            self.link.command_changes();
        }
        let turn_over = matches!(event, ThreadEvent::TurnCompleted(_));
        let mut asks;
        let mut stop = Vec::new();
        let mut end = None;
        let (root, slot, messages) = {
            let mut state = self.state();
            let root = state.root(&thread_id);
            state.note_child(&root, &event);
            let changed = match &event {
                ThreadEvent::ItemStarted(Item::FileChange { id, changes, .. })
                | ThreadEvent::PatchUpdated {
                    item_id: id,
                    changes,
                } => (edit(&state.turns, &thread_id, id) != Some(changes)).then(|| id.clone()),
                _ => None,
            };
            asks = state.note(&thread_id, &event);
            let again = changed.map(|item| state.ask_again(&thread_id, &item));
            if matches!(event, ThreadEvent::TurnStarted { .. }) {
                state.starting.remove(&thread_id);
                if state.unfollowed(&thread_id, &root) {
                    // A subagent may start its turn just when its parent's ends.
                    stop.extend(state.stop(&thread_id));
                }
            }
            if let ThreadEvent::TurnCompleted(turn) = &mut event {
                if turn.id.is_empty() {
                    eprintln!("clerse-daemon: warn: codex: the end of a turn cannot be read");
                }
                if state.was_stopped(&thread_id, turn) {
                    turn.status = Status::Interrupted;
                }
            }
            if let ThreadEvent::TurnCompleted(turn) = &event
                && let Some((commands, unanswered)) = state.end_turn(&thread_id, turn)
            {
                asks = unanswered;
                if thread_id == root {
                    // For the chat its subagents are over with this turn.
                    stop = state.stop_all(&root);
                }
                // A turn can end by itself just when its chat is closed.
                if turn.status == Status::Interrupted || state.left.contains(&root) {
                    state.ends(&thread_id, &commands);
                    end = Some(commands).filter(|commands| !commands.is_empty());
                } else {
                    state.leave_running(&thread_id, commands);
                }
            }
            let mut messages = Vec::new();
            match event {
                ThreadEvent::RequestResolved(id) => {
                    let gone = state.asks.extract_if(|_, ask| ask.id == id).next();
                    if let Some((number, ask)) = gone {
                        let is_question = matches!(ask.request, ServerRequest::UserInput(_));
                        let answer = ask.answer.filter(|_| is_question);
                        let answer = answer.map(|answer| Message::Answered(number, answer));
                        messages.extend(answer);
                        messages.push(Message::AskGone(number));
                    }
                }
                event => messages.push(Message::Event(event)),
            }
            // The card goes, the edit changes, and the new card shows that.
            for (old, new, request) in again.into_iter().flatten() {
                messages.insert(0, Message::AskGone(old));
                messages.push(Message::Ask(new, request));
            }
            let slot = state.threads.get(&root).cloned();
            (root, slot, messages)
        };
        for id in asks {
            self.link.refuse(id, REFUSED, "the turn is over");
        }
        self.stop_turns(stop);
        if let Some(commands) = end {
            self.end_soon(root.clone(), thread_id.clone(), commands);
        }
        if turn_over {
            self.leave(&root);
        }
        if let Some(slot) = slot {
            for message in messages {
                (self.deliver(slot.clone(), thread_id.clone(), message)).await;
            }
        }
    }

    /// A yes to one of the two could be taken for the other, so both are refused. An answered id is
    /// free.
    async fn asked_twice(self: &Arc<Self>, id: &RequestId) -> bool {
        let (first, unanswered) = {
            let mut state = self.state();
            let mut asks = state.asks.iter();
            let Some((&number, open)) =
                asks.find(|(_, open)| open.id == *id && open.answer.is_none())
            else {
                return false;
            };
            let slot = state.threads.get(&open.root).cloned();
            let first = slot.map(|slot| (slot, open.from.clone(), Message::AskGone(number)));
            (
                first,
                state.take_asks(|open| open.id == *id && open.answer.is_none()),
            )
        };
        eprintln!("clerse-daemon: warn: codex: two asks with one id; both refused");
        for id in unanswered.into_iter().chain([id.clone()]) {
            (self.link).refuse(id, REFUSED, "this id is in use for another request");
        }
        if let Some((slot, from, gone)) = first {
            self.deliver(slot, from, gone).await;
        }
        true
    }

    pub(super) async fn deliver(
        self: &Arc<Self>,
        slot: Slot<Routed>,
        thread_id: String,
        message: Message,
    ) {
        let routed = Routed { thread_id, message };
        if !slot.deliver(routed, &self.link).await {
            // An owner that is gone gave the thread up, asks included; unless this ask came in
            // between.
            self.forget_thread(|s| s.same(&slot));
        }
    }

    /// Refuses what still waits for its owner, stops what still works for them, and lets Codex
    /// unload the thread after that.
    pub(super) fn forget_thread(self: &Arc<Self>, owned: impl Fn(&Slot<Routed>) -> bool) {
        let mut state = self.state();
        let Some(thread_id) = (state.threads.iter())
            .find(|(_, slot)| owned(slot))
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        state.threads.remove(&thread_id);
        state.left.insert(thread_id.clone());
        state.settings.remove(&thread_id);
        state.narrow.remove(&thread_id);
        let gone = state.take_asks(|ask| ask.root == thread_id);
        let turns = state.stop_all(&thread_id);
        let left = state.end_left(&thread_id);
        drop(state);
        self.refuse_unowned(gone);
        self.stop_turns(turns);
        for (thread, commands) in left {
            self.end_soon(thread_id.clone(), thread, commands);
        }
        self.leave(&thread_id);
    }

    fn refuse_unowned(&self, asks: Vec<RequestId>) {
        for id in asks {
            (self.link).refuse(id, REFUSED, "no chat has this thread open");
        }
    }

    pub(super) fn merge_limits(&self, new: RateLimits) {
        let mut state = self.state();
        let id = new.limit_id.clone().unwrap_or(DEFAULT_LIMIT.into());
        let kept = state.limits.entry(id).or_default();
        // An update leaves out what it does not know; that does not mean it is gone.
        *kept = RateLimits {
            limit_id: new.limit_id.or(kept.limit_id.take()),
            limit_name: new.limit_name.or(kept.limit_name.take()),
            primary: new.primary.or(kept.primary.take()),
            secondary: new.secondary.or(kept.secondary.take()),
        };
        let windows: Vec<_> = state.limits.values().flat_map(limit_windows).collect();
        // Comes after every request to the model, mostly unchanged.
        self.windows.send_if_modified(|now| {
            let changed = *now != windows;
            *now = windows;
            changed
        });
    }
}
