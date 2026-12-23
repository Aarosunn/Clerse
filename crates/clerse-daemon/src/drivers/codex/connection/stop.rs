use super::super::wire::same_turn;
use super::{Message, Routed, RunningCommand, Shared, warn};
use crate::drivers::rpc::inbox::Slot;
use crate::drivers::rpc::link::Error;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::sleep;

/// Twice as long each time (ADR 0029).
const ASK_AGAIN: Duration = Duration::from_millis(500);
const ASK_AGAIN_MAX: Duration = Duration::from_secs(30);

impl Shared {
    /// A Stop holds until the turn is over: if that does not follow, also because Codex refused, it
    /// is asked again, whether or not the chat still has the thread.
    pub(super) async fn interrupt(
        self: &Arc<Self>,
        thread: &str,
        turn_id: &str,
    ) -> Result<(), Error> {
        let reply = self.ask_to_stop(thread, turn_id).await;
        if self.runs(thread, turn_id) {
            let (shared, thread, turn) = (self.clone(), thread.to_owned(), turn_id.to_owned());
            (self.runtime).spawn(async move { shared.insist(&thread, &turn).await });
        }
        reply
    }

    /// Does not keep the process: once that has ended, no turn runs.
    async fn insist(&self, thread: &str, turn_id: &str) {
        let mut pause = ASK_AGAIN;
        loop {
            sleep(pause).await;
            if !self.runs(thread, turn_id) {
                return;
            }
            eprintln!("clerse-daemon: warn: codex: a stopped turn still runs; asked again");
            let _ = self.ask_to_stop(thread, turn_id).await;
            pause = (pause * 2).min(ASK_AGAIN_MAX);
        }
    }

    fn runs(&self, thread: &str, turn_id: &str) -> bool {
        let state = self.state();
        (state.turns.get(thread)).is_some_and(|turn| same_turn(&turn.id, turn_id))
    }

    async fn ask_to_stop(&self, thread: &str, turn_id: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread, "turnId": turn_id });
        let limit = self.link.limits.stop;
        (self.link.call("turn/interrupt", params, None, limit))
            .await
            .map(drop)
    }

    /// Never waits.
    pub(super) fn stop_turns(self: &Arc<Self>, turns: Vec<(String, String)>) {
        for (thread, turn) in turns {
            let shared = self.clone();
            self.runtime.spawn(async move {
                match shared.interrupt(&thread, &turn).await {
                    Ok(()) | Err(Error::Closed(_)) => {}
                    Err(e) => warn("a turn that nobody follows may go on", &e),
                }
            });
        }
    }

    /// If nothing of it runs; it stays saved.
    pub(super) fn leave(self: &Arc<Self>, root: &str) {
        if !self.state().done_with(root) {
            return;
        }
        let (shared, root) = (self.clone(), root.to_owned());
        self.runtime.spawn(async move {
            // It may have been opened again meanwhile.
            if !shared.state().done_with(&root) {
                return;
            }
            let params = json!({ "threadId": root });
            match shared.link.request("thread/unsubscribe", params).await {
                Ok(_) | Err(Error::Closed(_)) => {}
                Err(e) => warn("unloading a thread", &e),
            }
        });
    }

    /// Beside the reader, which must bring the replies.
    pub(super) fn end_soon(
        self: &Arc<Self>,
        root: String,
        thread: String,
        commands: Vec<RunningCommand>,
    ) {
        let shared = self.clone();
        self.runtime.spawn(async move {
            shared.end_commands(thread, commands).await;
            shared.commands_ended.notify_waiters();
            shared.leave(&root);
        });
    }

    /// The chat has already heard that the turn is stopped, so it is told what may run on.
    async fn end_commands(self: &Arc<Self>, thread: String, commands: Vec<RunningCommand>) {
        let ended = self.end_each(&thread, &commands).await;
        let item = |id: &str| (thread.clone(), id.to_owned());
        let (left, slot) = {
            let mut state = self.state();
            for id in &ended {
                state.stopping.remove(&item(id));
            }
            // Gone from there: it reported its own end meanwhile, or the process is gone.
            let left: Vec<_> = (commands.into_iter())
                .filter(|c| state.stopping.contains(&item(&c.item_id)))
                .collect();
            let slot = state.threads.get(&state.root(&thread)).cloned();
            if slot.is_some() {
                state.leave_running(&thread, left.clone());
            }
            let left: Vec<_> = left.into_iter().map(|c| c.item_id).collect();
            (left, slot)
        };
        if left.is_empty() {
            return;
        }
        eprintln!("clerse-daemon: warn: codex: ended commands may run on: {left:?}");
        let told = slot.is_some();
        if let Some(slot) = slot {
            self.tell(slot, &thread, Message::StillRunning(left.clone()))
                .await;
            // Not the reader, so this may wait.
        }
        // Who waits for the end of this finds the word about it in the queue
        // ([`Connection::commands_ended`]).
        let mut state = self.state();
        for id in &left {
            let there = state.left_running.get(&thread);
            if !told || there.is_some_and(|there| there.iter().any(|c| c.item_id == *id)) {
                state.stopping.remove(&item(id));
            }
        }
    }

    /// Returns the items of the commands that are over for sure.
    /// Tells the chat of `slot` something of `thread`, from beside the reader: this may wait, and holds
    /// nobody back. A chat that does not hear it loses the thread, and what still runs is ended.
    async fn tell(self: &Arc<Self>, slot: Slot<Routed>, thread: &str, message: Message) {
        let routed = Routed {
            thread_id: thread.to_owned(),
            message,
        };
        if !slot.queue(routed, self.link.limits.request).await {
            self.forget_thread(|s| s.same(&slot));
        }
    }

    async fn end_each(self: &Arc<Self>, thread: &str, commands: &[RunningCommand]) -> Vec<String> {
        let mut named = Vec::new();
        let mut unnamed = Vec::new();
        for RunningCommand { item_id, terminal } in commands {
            match terminal {
                Some(terminal) => named.push((item_id.clone(), terminal.clone())),
                None => unnamed.push(item_id),
            }
        }
        let failed = |e: Error| warn("ending a command", &e);
        if !unnamed.is_empty() {
            match self.terminals(thread).await {
                Ok(mut listed) => named.extend(
                    (unnamed.into_iter()).filter_map(|item| listed.remove_entry(item.as_str())),
                ),
                Err(e) if e.not_served() => return self.end_all_commands(thread, commands).await,
                Err(e) => failed(e),
            }
        }
        let mut ended = Vec::new();
        for (item, terminal) in named {
            match self.terminate(thread, &terminal).await {
                Ok(true) => ended.push(item),
                // If it has ended by itself, it says so.
                Ok(false) => {}
                Err(e) if e.not_served() => return self.end_all_commands(thread, commands).await,
                Err(e) => failed(e),
            }
        }
        ended
    }

    /// Codex's name for the terminal, by item.
    pub(super) async fn terminals(&self, thread: &str) -> Result<HashMap<String, String>, Error> {
        let method = "thread/backgroundTerminals/list";
        let listed = self.list(method, json!({ "threadId": thread })).await?;
        let text = |v: &Value| v.as_str().map(str::to_owned);
        let entries = listed.iter();
        Ok(entries
            .filter_map(|t| Some((text(&t["itemId"])?, text(&t["processId"])?)))
            .collect())
    }

    /// `false`: Codex has none of that name.
    pub(super) async fn terminate(&self, thread: &str, terminal: &str) -> Result<bool, Error> {
        let params = json!({ "threadId": thread, "processId": terminal });
        let method = "thread/backgroundTerminals/terminate";
        let reply = self.link.request(method, params).await?;
        Ok(reply["terminated"] == true)
    }

    /// Only for a Codex that cannot end single commands: the thread's older commands end with it.
    /// even if the thread's older commands end with it. The chat is told how many those are.
    async fn end_all_commands(
        self: &Arc<Self>,
        thread: &str,
        commands: &[RunningCommand],
    ) -> Vec<String> {
        let (others, slot) = {
            let state = self.state();
            let left = state.left_running.get(thread).into_iter().flatten();
            let others = left.filter(|c| commands.iter().all(|mine| mine.item_id != c.item_id));
            let slot = state.threads.get(&state.root(thread)).cloned();
            (others.count(), slot)
        };
        let params = json!({ "threadId": thread });
        let method = "thread/backgroundTerminals/clean";
        match self.link.request(method, params).await {
            Ok(_) => {
                if let Some(slot) = slot.filter(|_| others > 0) {
                    self.tell(slot, thread, Message::OthersEnded(others)).await;
                }
                commands.iter().map(|c| c.item_id.clone()).collect()
            }
            Err(e) => {
                warn("ending all commands", &e);
                Vec::new()
            }
        }
    }
}
