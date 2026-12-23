use crate::App;
use crate::control::permissions::PermUpdate;
use crate::data::store::{end_thinking, now_ms};
use crate::drivers::event::{Compacting, ToolEnd, ToolStart};
use clerse_protocol::{
    Compaction, Event, Node, NodeId, PermissionOutcome, ProjectId, RpcError, Thinking, ToolCall,
    ToolKind, ToolPermission,
};
use std::sync::Arc;
use std::time::Duration;

pub(crate) fn save(app: &App, node: &Node) {
    if let Err(e) = app.store.save_node(node) {
        eprintln!("clerse-daemon: could not save node {}: {e}", node.id);
    }
}

pub(crate) fn thought_over(node: &mut Node) {
    end_thinking(&mut node.content, now_ms());
}

pub(crate) fn start_text(app: &App, node: &mut Node) {
    thought_over(node);
    if !node.content.text.is_empty() {
        push_text(app, node, "\n\n".into());
    }
}

/// How long text that runs is in memory only, at most.
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// Saves the text of the replies and btws that run every [`SAVE_EVERY`]: a crash loses no more. Asleep
/// while nothing comes.
pub(crate) async fn save_running(app: Arc<App>) {
    loop {
        app.store.text_waits().notified().await;
        loop {
            tokio::time::sleep(SAVE_EVERY).await;
            match app.store.save_live_text() {
                Ok(()) => break,
                Err(e) => eprintln!("clerse-daemon: could not save the text that runs: {e}"),
            }
        }
    }
}

/// Syncs the log of the store when [`crate::data::store::Store::to_disk`] rings. Nobody waits for it,
/// and what rings while it writes is one more round.
pub(crate) async fn keep_on_disk(app: Arc<App>) {
    loop {
        app.store.to_disk().notified().await;
        let log = app.store.log_file();
        let sync = move || std::fs::File::open(log)?.sync_data();
        let synced = tokio::task::spawn_blocking(sync).await;
        let synced = synced.unwrap_or_else(|e| Err(e.into()));
        if let Err(e) = &synced {
            eprintln!("clerse-daemon: a power cut now could lose the last messages: {e}");
        }
        #[cfg(test)]
        app.store.synced.lock().unwrap().push(synced.is_ok());
    }
}

/// The store keeps the piece in memory, for reads and for [`save_running`].
pub(crate) fn push_text(app: &App, node: &mut Node, t: String) {
    let offset = u32::try_from(node.content.text.len()).ok();
    node.content.text.push_str(&t);
    app.store.append_live_text(node.id, &t, &node.content.text);
    app.emit(
        node.project_id,
        Event::AssistantDelta {
            node_id: node.id,
            text: t,
            offset,
        },
    );
}

pub(crate) fn push_thinking(app: &App, node: &mut Node, t: String) {
    let c = &mut node.content;
    let new = c.thinking.last().is_none_or(|s| s.finished_at.is_some());
    if new {
        c.thinking.push(Thinking {
            text_offset: u32::try_from(c.text.len()).unwrap_or(u32::MAX),
            tools_before: u32::try_from(c.tools.len()).unwrap_or(u32::MAX),
            started_at: now_ms(),
            ..Default::default()
        });
    }
    let index = c.thinking.len() - 1;
    let open = &mut c.thinking[index];
    let offset = u32::try_from(open.text.len()).ok();
    open.text.push_str(&t);
    let started_at = new.then_some(open.started_at);
    app.store.append_live_thinking(node.id, index, &t, open);
    app.emit(
        node.project_id,
        Event::ThinkingDelta {
            node_id: node.id,
            index: u32::try_from(index).unwrap_or(u32::MAX),
            text: t,
            offset,
            started_at,
        },
    );
}

/// The CLI summarises the chat where the reply stands now, or has.
pub(crate) fn compact(app: &App, node: &mut Node, now: Compacting) {
    thought_over(node);
    let at = now_ms();
    let c = &mut node.content;
    let here = Compaction {
        text_offset: u32::try_from(c.text.len()).unwrap_or(u32::MAX),
        tools_before: u32::try_from(c.tools.len()).unwrap_or(u32::MAX),
        started_at: at,
        ..Default::default()
    };
    let same = (c.compactions.last()).is_some_and(|last| {
        let place = |c: &Compaction| (c.text_offset, c.tools_before);
        let sized = last.before_tokens.is_some() || last.after_tokens.is_some();
        match now {
            Compacting::Began => last.finished_at.is_none(),
            Compacting::Failed => last.finished_at.is_none(),
            Compacting::Done { .. } => place(last) == place(&here) && !last.failed && !sized,
        }
    });
    if !same {
        if now == Compacting::Failed {
            return;
        }
        c.compactions.push(here);
    }
    let index = c.compactions.len() - 1;
    let last = &mut c.compactions[index];
    if now != Compacting::Began {
        last.finished_at.get_or_insert(at.max(last.started_at));
    }
    last.failed = now == Compacting::Failed;
    if let Compacting::Done { before, after } = now {
        (last.before_tokens, last.after_tokens) = (before, after);
    }
    let event = Event::Compaction {
        node_id: node.id,
        index: u32::try_from(index).unwrap_or(u32::MAX),
        compaction: last.clone(),
    };
    if matches!(now, Compacting::Done { .. }) {
        c.context_tokens = None;
    }
    save(app, node);
    app.emit(node.project_id, event);
}

pub(crate) fn end_block(app: &App, node: &mut Node) {
    thought_over(node);
    save(app, node);
}

/// The call whose input the model writes now, or that it is given up.
pub(crate) fn coming(app: &App, node: &mut Node, tool: Option<ToolStart>) {
    if tool.is_none() && node.content.coming.is_none() {
        return;
    }
    if tool.is_some() {
        thought_over(node);
    }
    let since = (node.content.coming.take())
        .filter(|was| tool.as_ref().is_some_and(|t| t.id == was.id))
        .and_then(|was| was.started_at);
    let call = tool.map(|tool| {
        Box::new(ToolCall {
            id: tool.id,
            name: tool.name,
            kind: tool.kind,
            input: tool.input,
            started_at: since.or_else(|| Some(now_ms())),
            text_offset: u32::try_from(node.content.text.len()).ok(),
            ..Default::default()
        })
    });
    node.content.coming.clone_from(&call);
    app.store.set_coming(node.id, call.clone());
    app.emit(
        node.project_id,
        Event::ToolComing {
            node_id: node.id,
            call,
        },
    );
}

/// The event that follows says it to the clients.
pub(crate) fn none_comes(app: &App, node: &mut Node) {
    node.content.coming = None;
    app.store.set_coming(node.id, None);
}

/// `permission`: of a request that came before the call.
pub(crate) fn start_tool(
    app: &App,
    node: &mut Node,
    tool: ToolStart,
    permission: Option<ToolPermission>,
) {
    thought_over(node);
    none_comes(app, node);
    let started_at = Some(now_ms());
    let text_offset = u32::try_from(node.content.text.len()).ok();
    node.content.tools.push(ToolCall {
        id: tool.id.clone(),
        name: tool.name.clone(),
        kind: tool.kind,
        input: tool.input.clone(),
        started_at,
        permission,
        text_offset,
        ..Default::default()
    });
    save(app, node);
    app.emit(
        node.project_id,
        Event::ToolUse {
            node_id: node.id,
            id: tool.id,
            name: tool.name,
            kind: tool.kind,
            input: tool.input,
            started_at,
            text_offset,
        },
    );
}

pub(crate) fn end_tool(app: &App, node: &mut Node, tool: ToolEnd) {
    let now = now_ms();
    let mut finished_at = Some(now);
    if let Some(t) = (node.content.tools.iter_mut()).find(|t| t.id == tool.id) {
        finished_at = Some(now.max(t.started_at.unwrap_or(now)));
        t.result = Some(tool.output.clone());
        t.is_error = tool.is_error;
        t.stopped = tool.stopped;
        t.files = tool.files.clone();
        t.finished_at = finished_at;
    }
    save(app, node);
    app.emit(
        node.project_id,
        Event::ToolResult {
            node_id: node.id,
            tool_use_id: tool.id,
            content: tool.output,
            is_error: tool.is_error,
            stopped: tool.stopped,
            finished_at,
            files: tool.files,
        },
    );
}

/// False: the reply has no such call.
pub(crate) fn ask_tool(app: &App, node: &mut Node, tool_id: &str) -> bool {
    let Some(t) = (node.content.tools.iter_mut()).find(|t| t.id == tool_id) else {
        return false;
    };
    t.permission = Some(ToolPermission {
        outcome: PermissionOutcome::Pending,
        requested_at: now_ms(),
        resolved_at: None,
        message: None,
    });
    save(app, node);
    true
}

/// False: the request is for none of the reply's calls.
pub(crate) fn answer_tool(app: &App, node: &mut Node, u: &PermUpdate) -> bool {
    let found = set_answer(node, u);
    if found {
        save(app, node);
    }
    found
}

fn set_answer(node: &mut Node, u: &PermUpdate) -> bool {
    let Some(tool) = (node.content.tools.iter_mut()).find(|t| t.id == u.tool_use_id) else {
        return false;
    };
    let Some(p) = tool.permission.as_mut() else {
        return false;
    };
    p.outcome = u.outcome;
    p.resolved_at = Some(u.resolved_at.max(p.requested_at));
    p.message.clone_from(&u.message);
    if tool.kind == ToolKind::Question
        && let Some(input) = tool.input.as_object_mut()
    {
        input.remove("answers");
        input.extend(u.answers.clone().map(|a| ("answers".to_owned(), a)));
    }
    true
}

pub(crate) fn answer_late(app: &App, node_id: NodeId, u: &PermUpdate) {
    change_late(app, node_id, |node| set_answer(node, u));
}

/// For a reply whose turn is over: nobody holds it any more. `change` says whether it did.
pub(crate) fn change_late(app: &App, node_id: NodeId, change: impl FnOnce(&mut Node) -> bool) {
    let mut changed = false;
    let patched = app.store.patch_node(node_id, |node| {
        changed = change(node);
        Ok::<(), RpcError>(())
    });
    match patched {
        Ok(Some(Ok(node))) if changed => tell_late(app, node),
        Ok(_) => {}
        Err(e) => eprintln!("clerse-daemon: could not save node {node_id}: {e}"),
    }
}

/// Not for a node in a deleted branch: an update would bring it back in the clients.
pub(crate) fn tell_late(app: &App, node: Node) {
    let _order = app.clear_changes();
    match app.store.is_hidden(node.id) {
        Ok(false) => app.emit(node.project_id, Event::NodeUpdated { node }),
        Ok(true) => {}
        Err(e) => eprintln!("clerse-daemon: could not read node {}: {e}", node.id),
    }
}

/// Tells every client `text`, which is about no reply that still runs.
pub(crate) fn notice(app: &App, project: ProjectId, text: String) {
    eprintln!("clerse-daemon: {text}");
    let error = Event::Error {
        node_id: None,
        message: text,
        reason: None,
    };
    app.emit(project, error);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use clerse_protocol::{NodeStatus, Role};
    use rusqlite::Connection;

    /// 1200 pieces in a minute, then none: the row, which is what a crash leaves, is never more than
    /// 5 s behind, and is written about every 5 s.
    #[tokio::test(start_paused = true)]
    async fn the_text_that_runs_is_in_the_row_soon_with_few_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let store = Store::open(&path).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let running = NodeStatus::Streaming;
        let node = store.insert_node(project, None, Role::Assistant, running, Default::default());
        let mut node = node.unwrap();
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch(
            "CREATE TABLE writes (id INTEGER);
             CREATE TRIGGER count AFTER UPDATE ON nodes
             BEGIN INSERT INTO writes VALUES (NEW.id); END",
        )
        .unwrap();
        let number = |sql: &str| raw.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        let writes = || number("SELECT count(*) FROM writes");
        let stored =
            || number("SELECT length(json_extract(content_json, '$.text')) FROM nodes") as usize;
        let app = App::for_test(store);
        app.spawn(save_running(app.clone()));
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(writes(), 0);
        for n in 1..=1200_usize {
            push_text(&app, &mut node, "x".into());
            tokio::time::sleep(Duration::from_millis(50)).await;
            if n > 101 {
                assert!(n - stored() <= 101, "{n}: {}", stored());
            }
        }
        tokio::time::sleep(SAVE_EVERY).await;
        assert_eq!(stored(), 1200, "the last pieces too");
        assert!((11..=13).contains(&writes()), "{}", writes());
        let before = writes();
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(writes(), before);
    }

    #[tokio::test]
    async fn the_log_is_synced_once_for_two_that_come_together_and_again_after_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(Store::open(&dir.path().join("clerse.db")).unwrap());
        app.spawn(keep_on_disk(app.clone()));
        let (log, away) = (app.store.log_file(), dir.path().join("away"));
        let ring = || app.store.to_disk().notify_one();
        let went = async |want: &[bool]| {
            let there = async {
                while app.store.synced.lock().unwrap().len() < want.len() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            };
            let in_time = tokio::time::timeout(Duration::from_secs(10), there).await;
            in_time.expect("it was synced");
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert_eq!(*app.store.synced.lock().unwrap(), want);
        };
        ring();
        ring();
        went(&[true]).await;
        std::fs::rename(&log, &away).unwrap();
        ring();
        went(&[true, false]).await;
        std::fs::rename(&away, &log).unwrap();
        ring();
        went(&[true, false, true]).await;
    }
}
