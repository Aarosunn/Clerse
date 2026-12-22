//! Stopping turns that nobody follows, and ending the commands they leave.

use super::{Message, Routed, RunningCommand, Shared, warn};
use crate::drivers::rpc::link::Error;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

impl Shared {
    pub(super) async fn interrupt(&self, thread: &str, turn_id: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread, "turnId": turn_id });
        let limit = self.link.limits.stop;
        (self.link.call("turn/interrupt", params, None, limit))
            .await
            .map(drop)
    }

    /// Stops turns that nobody follows. Never waits. Their ends come as always, and end their
    /// commands.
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

    /// Lets Codex unload a thread that its chat gave up, if nothing of it runs; it stays saved.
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

    /// Ends `commands` of `thread` ([`State::ends`]) beside the reader, which must bring the replies.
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

    /// Ends what an interrupted turn or a closed chat left running, and nothing else. Tells the chat
    /// what may run on: it has already heard that the turn is stopped.
    async fn end_commands(&self, thread: String, commands: Vec<RunningCommand>) {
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
            let routed = Routed {
                thread_id: thread.clone(),
                message: Message::StillRunning(left.clone()),
            };
            // Not the reader: this may wait, and holds nobody back. A chat that does not read for
            // so long loses its place anyway.
            slot.queue(routed, self.link.limits.request).await;
        }
        // Only now: who waits for the end of this finds the word about it in the queue
        // ([`Connection::commands_ended`]). A chat that was closed meanwhile has them ended again.
        let mut state = self.state();
        for id in &left {
            let there = state.left_running.get(&thread);
            if !told || there.is_some_and(|there| there.iter().any(|c| c.item_id == *id)) {
                state.stopping.remove(&item(id));
            }
        }
    }

    /// Returns the items of the commands that are over for sure. One failure does not keep the
    /// others alive.
    async fn end_each(&self, thread: &str, commands: &[RunningCommand]) -> Vec<String> {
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
                // It was not there. If it has ended by itself, it says so.
                Ok(false) => {}
                Err(e) if e.not_served() => return self.end_all_commands(thread, commands).await,
                Err(e) => failed(e),
            }
        }
        ended
    }

    /// What Codex lists as running in the background of `thread`: its name for the terminal, by item.
    pub(super) async fn terminals(&self, thread: &str) -> Result<HashMap<String, String>, Error> {
        let method = "thread/backgroundTerminals/list";
        let listed = self.list(method, json!({ "threadId": thread })).await?;
        let text = |v: &Value| v.as_str().map(str::to_owned);
        let entries = listed.iter();
        Ok(entries
            .filter_map(|t| Some((text(&t["itemId"])?, text(&t["processId"])?)))
            .collect())
    }

    /// Ends one command. `false`: Codex has none of that name.
    pub(super) async fn terminate(&self, thread: &str, terminal: &str) -> Result<bool, Error> {
        let params = json!({ "threadId": thread, "processId": terminal });
        let method = "thread/backgroundTerminals/terminate";
        let reply = self.link.request(method, params).await?;
        Ok(reply["terminated"] == true)
    }

    /// Only for a Codex that cannot end single commands: a stopped turn must not go on working,
    /// even if the thread's older commands end with it.
    async fn end_all_commands(&self, thread: &str, commands: &[RunningCommand]) -> Vec<String> {
        let params = json!({ "threadId": thread });
        let method = "thread/backgroundTerminals/clean";
        match self.link.request(method, params).await {
            Ok(_) => commands.iter().map(|c| c.item_id.clone()).collect(),
            Err(e) => {
                warn("ending all commands", &e);
                Vec::new()
            }
        }
    }
}
