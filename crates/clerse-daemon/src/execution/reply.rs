use crate::App;
use crate::control::permissions::PermUpdate;
use crate::data::store::{end_thinking, now_ms};
use crate::drivers::event::{Compacting, ToolEnd, ToolStart};
use clerse_protocol::{
    Compaction, Event, Node, NodeId, PermissionOutcome, RpcError, Thinking, ToolCall,
    ToolPermission,
};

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

/// `permission`: of a request that came before the call.
pub(crate) fn start_tool(
    app: &App,
    node: &mut Node,
    tool: ToolStart,
    permission: Option<ToolPermission>,
) {
    thought_over(node);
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
    let tool = (node.content.tools.iter_mut()).find(|t| t.id == u.tool_use_id);
    let Some(p) = tool.and_then(|t| t.permission.as_mut()) else {
        return false;
    };
    p.outcome = u.outcome;
    p.resolved_at = Some(u.resolved_at.max(p.requested_at));
    p.message.clone_from(&u.message);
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
