//! Chat and workspace metadata: title, description, collection, archive.
//!
//! A chat is the tree under a root node, so its metadata lives in the root node's `content_json`
//! (no migration); its `collection` is still free text. A workspace's lives in `projects`
//! columns (its collection is a row of `collections`). Archive is
//! soft: nothing here deletes a row.

use crate::drivers::{Origin, Purpose, Setup};
use crate::errors::{bad_request, internal};
use crate::execution::history::Replay;
use crate::execution::start::check_options;
use crate::features::agents::refuse_agents_chat;
use crate::features::{accounts, btw, collections, folder, mode, views};
use crate::{App, STOP_WAIT};
use clerse_protocol::{
    Author, ChatDescribed, CollectionId, EndReason, ErrorCode, Event, ItemState, Node, NodeContent,
    NodeId, NodeStatus, Project, ProjectId, ProjectPatch, Role, RpcError, TurnOptions, preorder,
};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

const MAX_TITLE: usize = 80;
const MAX_DESCRIPTION: usize = 200;
const MAX_COLLECTION: usize = 60;
const MAX_DISPLAY_TEXT: usize = 1_000_000;
/// Maximum length of an auto-derived branch title from its first message (P12).
pub(crate) const MAX_BRANCH_AUTO_TITLE: usize = 32;
/// Maximum length of a refined auto-title on a chat after a turn completes (P12, `niceTitle`).
pub(crate) const MAX_AUTO_CHAT_TITLE: usize = 46;
/// Maximum length of a Claude-generated chat description (matches `const MAX = 200` in
/// `docs/artifact/versions/v0/index.html`).
pub(crate) const DESCRIBE_MAX: usize = 200;
/// Maximum number of concurrent `chat.describe` aside turns across all chats.
const MAX_DESCRIBING: usize = 2;
/// Fixed prompt for `chat.describe` (ADR 0014): one plain sentence describing the chat.
pub(crate) const DESCRIBE_PROMPT: &str = "Write one plain sentence (at most 200 characters) \
describing what this chat is about. Reply with only that sentence — no quotes, markdown, or preamble.";

pub struct ChatPatch {
    pub title: Option<String>,
    pub tab_named: Option<bool>,
    pub description: Option<String>,
    pub by: Author,
    pub collection: Option<String>,
    pub state: Option<ItemState>,
    pub off_canvas: Option<bool>,
}

fn not_found(what: &str, id: i64) -> RpcError {
    crate::errors::not_found(format!("no {what} {id}"))
}

/// `chat.update`.
pub fn update_chat(
    app: &Arc<App>,
    node_id: clerse_protocol::NodeId,
    p: ChatPatch,
) -> Result<Node, RpcError> {
    // The first attempt at a retried message keeps the chat's or branch's name.
    let node_id = app.store.first_attempt(node_id).map_err(internal)?;
    let node = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found("node", node_id))?;
    refuse_agents_chat(&node)?;
    let is_branch_head = !node.is_chat()
        && node.role == Role::User
        && app.store.is_marked_window_head(node.id).map_err(internal)?;
    if !node.is_chat() && !is_branch_head {
        return Err(bad_request(
            "chat.update takes a chat root or branch head node",
        ));
    }
    if is_branch_head && (p.collection.is_some() || p.state.is_some() || p.off_canvas.is_some()) {
        return Err(bad_request(
            "collection, state and off_canvas require the chat's root node",
        ));
    }
    if p.by == Author::Agent
        && (p.tab_named.is_some()
            || p.collection.is_some()
            || p.state.is_some()
            || p.off_canvas.is_some())
    {
        return Err(bad_request(
            "the agent may only write title and description",
        ));
    }
    // Read, patch and write under one store lock: the agent's title (a turn task) and an owner's
    // edit (a connection task) must not overwrite each other's field.
    let mut changed = false;
    let node = app
        .store
        .patch_node(node_id, |node| {
            let before = node.content.clone();
            let c = &mut node.content;
            if let Some(t) = p.title {
                set_text(&mut c.title, &mut c.title_by, t, p.by, MAX_TITLE)?;
            }
            if let Some(named) = p.tab_named {
                c.tab_named = named;
            }
            if let Some(d) = p.description {
                set_text(
                    &mut c.description,
                    &mut c.described_by,
                    d,
                    p.by,
                    MAX_DESCRIPTION,
                )?;
            }
            if let Some(o) = p.off_canvas {
                c.off_canvas = o;
            }
            if let Some(col) = p.collection {
                c.collection = check_collection(col)?;
            }
            if let Some(st) = p.state {
                c.state = st;
            }
            changed = node.content != before;
            Ok::<(), RpcError>(())
        })
        .map_err(internal)?
        .ok_or_else(|| not_found("node", node_id))??;
    if changed {
        app.emit(node.project_id, Event::NodeUpdated { node: node.clone() });
    }
    Ok(node)
}

/// `reply.update` (P7, P8): set or clear `hidden` and `display_text` on a finished assistant
/// reply. Original `content.text` and Claude's history are untouched.
pub fn update_reply(
    app: &Arc<App>,
    node_id: NodeId,
    hidden: Option<bool>,
    display_text: Option<String>,
) -> Result<Node, RpcError> {
    crate::execution::start::not_hidden(app, node_id)?;
    if let Some(ref dt) = display_text
        && dt.chars().count() > MAX_DISPLAY_TEXT
    {
        return Err(bad_request(format!(
            "display_text over {MAX_DISPLAY_TEXT} characters"
        )));
    }
    let mut changed = false;
    let node = app
        .store
        .patch_visible_node(node_id, |node| {
            if node.role != Role::Assistant {
                return Err(bad_request("reply.update takes an assistant reply"));
            }
            if node.status == NodeStatus::Streaming {
                return Err(bad_request(
                    "wait for the reply to finish before editing or hiding it",
                ));
            }
            let before = node.content.clone();
            if let Some(h) = hidden {
                node.content.hidden = h;
            }
            if let Some(dt) = display_text {
                let t = dt.trim();
                node.content.display_text = (!t.is_empty()).then(|| t.to_owned());
            }
            changed = node.content != before;
            Ok::<(), RpcError>(())
        })
        .map_err(internal)?
        .ok_or_else(|| not_found("node", node_id))??;
    if changed {
        app.emit(node.project_id, Event::NodeUpdated { node: node.clone() });
    }
    Ok(node)
}

/// `branch.dock` (P9): dock or undock the branch window `node_id` belongs to onto its parent
/// message's version switcher. Persisted in the branch head's `content.docked`; emits
/// `node_updated` when changed.
pub fn dock_branch(app: &Arc<App>, node_id: NodeId, docked: bool) -> Result<Node, RpcError> {
    crate::execution::start::not_hidden(app, node_id)?;
    let head = crate::features::mode::window_head(&app.store, node_id)?;
    let mut changed = false;
    let node = app
        .store
        .patch_visible_node(head, |node| {
            if node.is_chat() {
                return Err(bad_request("cannot dock a root chat"));
            }
            if node.content.docked != docked {
                node.content.docked = docked;
                changed = true;
            }
            Ok::<(), RpcError>(())
        })
        .map_err(internal)?
        .ok_or_else(|| not_found("node", head))??;
    if changed {
        app.emit(node.project_id, Event::NodeUpdated { node: node.clone() });
    }
    Ok(node)
}

/// `node.delete`: the branch that starts at message `node_id`, every attempt at it, once the turns
/// that run in it are stopped.
pub async fn delete_branch(app: &App, node_id: NodeId) -> Result<(), RpcError> {
    let _in_turn = app.undo_order.lock().await;
    let first = app.store.first_attempt(node_id).map_err(internal)?;
    let node =
        (app.store.get_node(first).map_err(internal)?).ok_or_else(|| not_found("node", node_id))?;
    crate::execution::start::not_hidden(app, node_id)?;
    refuse_agents_chat(&node)?;
    if node.is_chat() {
        return Err(bad_request(
            "a chat goes to the archive: chat.update with state \"archived\"",
        ));
    }
    let by = tokio::time::Instant::now() + STOP_WAIT;
    loop {
        let running = {
            // No turn starts in the branch between the look and the delete.
            let _order = app.clear_changes();
            let attempts = app.store.attempts(node_id).map_err(internal)?;
            let under = nodes_under(app, &attempts)?;
            let ids: HashSet<NodeId> = under.iter().map(|n| n.id).collect();
            // Its windows (a turn that has no node yet too), and, when `node_id` is a message in
            // the middle of a window, that one if its reply is among them.
            let mut running = app.busy_windows(&ids);
            for n in under.iter().filter(|n| n.status == NodeStatus::Streaming) {
                let head = mode::window_head(&app.store, n.id)?;
                if app.is_window_busy(head) {
                    running.push(head);
                }
            }
            if running.is_empty() {
                app.store.soft_delete_node(node_id).map_err(internal)?;
                // The cards get their content before the nodes that had it go.
                views::announce_calls(app, node.project_id, &ids)?;
                for node_id in attempts {
                    app.emit(node.project_id, Event::NodeDeleted { node_id });
                }
                return Ok(());
            }
            running
        };
        app.stop_turns(&running, by).await?;
    }
}

/// The messages `attempts` and everything after them.
fn nodes_under(app: &App, attempts: &[NodeId]) -> Result<Vec<Node>, RpcError> {
    let mut under = vec![];
    for &a in attempts {
        under.extend(app.store.subtree(a).map_err(internal)?);
    }
    Ok(under)
}

/// `node.restore`: undoes [`delete_branch`]. What came back, in preorder: a deeper branch deleted
/// on its own stays deleted.
pub async fn restore_branch(app: &App, node_id: NodeId) -> Result<Vec<Node>, RpcError> {
    let _in_turn = app.undo_order.lock().await;
    let node = (app.store.get_node(node_id).map_err(internal)?)
        .ok_or_else(|| not_found("node", node_id))?;
    if !app.store.restore_node(node_id).map_err(internal)? {
        return Ok(vec![]);
    }
    let attempts = app.store.attempts(node_id).map_err(internal)?;
    let under: HashSet<NodeId> = (nodes_under(app, &attempts)?.iter())
        .map(|n| n.id)
        .collect();
    let nodes = (app.store.list_visible_nodes(node.project_id)).map_err(internal)?;
    let back: Vec<Node> = (preorder(&nodes).into_iter())
        .map(|(i, _)| nodes[i].clone())
        .filter(|n| under.contains(&n.id))
        .collect();
    for n in &back {
        app.emit(node.project_id, Event::NodeCreated { node: n.clone() });
    }
    views::announce_calls(app, node.project_id, &under)?;
    Ok(back)
}

/// `branch.create`: an empty branch window (a draft user node) under the reply `parent_id`, beside
/// the message `message_id` (with the context that has: none for a chat's first message, so that
/// branch is a root), or, with neither, a new chat. `options` are kept on the draft.
pub fn create_branch(
    app: &App,
    project_id: ProjectId,
    parent_id: Option<NodeId>,
    message_id: Option<NodeId>,
    options: TurnOptions,
) -> Result<Node, RpcError> {
    check_options(app, &options)?;
    let visible = |id: NodeId| {
        let node = app.store.get_node(id).map_err(internal)?;
        let node = node
            .filter(|n| n.project_id == project_id)
            .ok_or_else(|| not_found(&format!("node in project {project_id}:"), id))?;
        crate::execution::start::not_hidden(app, id)?;
        refuse_agents_chat(&node)?;
        Ok::<Node, RpcError>(node)
    };
    // A branch keeps the mode of the chat window it is made from (ADR 0023).
    let mode = (parent_id.or(message_id))
        .map(|id| mode::of_window(&app.store, id))
        .transpose()?;
    let (parent, account, branch_of, epoch) = match (parent_id, message_id) {
        (Some(_), Some(_)) => {
            return Err(bad_request("give parent_id or message_id, not both"));
        }
        (None, Some(id)) => {
            let m = visible(id)?;
            if m.role != Role::User || m.status == NodeStatus::Draft {
                return Err(bad_request("message_id takes a sent user message"));
            }
            let parent = m.parent_id.map(visible).transpose()?;
            (
                parent,
                Some(m.account_id),
                Some(m.content.resend_of.unwrap_or(m.id)),
                // Its own, not its parent's: the first message after a `/clear` has no context.
                m.content.session_epoch,
            )
        }
        (Some(id), None) => {
            let p = visible(id)?;
            let epoch = p.content.session_epoch;
            (Some(p), None, next_message(app, id)?, epoch)
        }
        (None, None) => (None, None, None, 0),
    };
    let content = NodeContent {
        session_epoch: epoch,
        branch_head: parent_id.is_some() || message_id.is_some(),
        branch_of,
        model: options.model,
        effort: options.effort,
        ..Default::default()
    };
    let parent_id = parent.map(|p| p.id);
    let node = app
        .store
        .insert_node_as(
            options.account_id.or(account),
            project_id,
            parent_id,
            Role::User,
            NodeStatus::Draft,
            content,
        )
        .map_err(internal)?;
    if let Some(mode) = mode {
        mode::mark_window_head(&app.store, node.id, mode)?;
    }
    app.emit(project_id, Event::NodeCreated { node: node.clone() });
    mode::announce(app, &node, mode.unwrap_or_default());
    Ok(node)
}

/// The message a new branch at reply `parent` stands beside (`content.branch_of`): the one that
/// continues its window, if any does.
pub(crate) fn next_message(app: &App, parent: NodeId) -> Result<Option<NodeId>, RpcError> {
    app.store.window_continuation(parent).map_err(internal)
}

/// Owner beats agent; `""` clears. An agent's overlong text is cut, an owner's is refused.
fn set_text(
    slot: &mut Option<String>,
    who: &mut Option<Author>,
    v: String,
    by: Author,
    max: usize,
) -> Result<(), RpcError> {
    if by == Author::Agent && *who == Some(Author::Owner) {
        return Ok(()); // not an error: the agent path must never fail a turn
    }
    let v = v.trim();
    let v = if v.chars().count() > max {
        if by == Author::Owner {
            return Err(bad_request(format!("text over {max} characters")));
        }
        shorten(v, max)
    } else {
        v.to_owned()
    };
    if v.is_empty() {
        *slot = None;
        *who = None;
    } else {
        *slot = Some(v);
        *who = Some(by);
    }
    Ok(())
}

fn check_collection(c: String) -> Result<Option<String>, RpcError> {
    let c = c.trim();
    if c.chars().count() > MAX_COLLECTION {
        return Err(bad_request(format!(
            "collection over {MAX_COLLECTION} characters"
        )));
    }
    Ok((!c.is_empty()).then(|| c.to_owned()))
}

/// `project.update`: the collection it moves to (one that exists and is not deleted), its state.
pub fn update_project(
    app: &Arc<App>,
    id: ProjectId,
    collection_id: Option<CollectionId>,
    state: Option<ItemState>,
) -> Result<Project, RpcError> {
    // Events in store order, with collection.delete / restore moving the same workspace.
    let _order = app.workspace_changes();
    let (p, changed) = app
        .store
        .update_project(id, collection_id, state)
        .map_err(internal)?
        .map_err(collections::refused)?;
    if changed {
        app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
    }
    Ok(p)
}

/// `project.add` of the canonical folder `path`: its workspace, made now when it has none
/// (`project_updated`), brought back when it is archived ([`restore`]). `collection_id` files a
/// new one only.
pub fn add_project(
    app: &Arc<App>,
    path: &str,
    name: &str,
    collection_id: Option<CollectionId>,
) -> Result<Project, RpcError> {
    let known = {
        // Held from the look-up to the event: a second add of the folder waits, and sees it.
        let _order = app.workspace_changes();
        match app.store.project_at(path).map_err(internal)? {
            Some(p) => p,
            None => {
                let p = match collection_id {
                    // The Hub's New: a new workspace lands in the collection it views (H8a).
                    Some(c) => app
                        .store
                        .add_project_in(path, name, c)
                        .map_err(internal)?
                        .map_err(collections::refused)?,
                    None => app.store.add_project(path, name).map_err(internal)?,
                };
                app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
                return Ok(p);
            }
        }
    };
    // Adding an archived workspace again brings it back to the top of Recent (picking its folder
    // restores it, menu.js).
    if known.state == ItemState::Archived {
        return restore(app, known.id);
    }
    Ok(known)
}

/// A message sent in an archived workspace brings it back to the top of Recent:
/// see [`restore`]. An active workspace is left alone (no event).
pub fn restore_on_send(app: &Arc<App>, project: &Project) -> Result<(), RpcError> {
    if project.state == ItemState::Archived {
        restore(app, project.id)?;
    }
    Ok(())
}

/// Bring archived workspace `id` back (adding its folder again, a send in it): active again, in
/// the collection it had, stamped `restored_at` so the Hub's Recent shows it on top (even when a
/// send was refused as busy and made no node), with the same `project_updated` as
/// `project.update`. An active workspace is returned as it is, no event. Not an archive's undo:
/// that is `project.update`, which keeps the canvas's old place.
pub fn restore(app: &Arc<App>, id: ProjectId) -> Result<Project, RpcError> {
    // Events in store order, with collection.delete / restore moving the same workspace.
    let _order = app.workspace_changes();
    let (p, changed) = app
        .store
        .restore_project(id)
        .map_err(internal)?
        .ok_or_else(|| not_found("workspace", id))?;
    if changed {
        app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
    }
    Ok(p)
}

/// `project.update_many`: every patch or none (one store transaction), then one
/// `project_updated` per workspace that changed, in order. A workspace named twice is a
/// `bad_request`: which of its patches should win is the caller's to say. No patches: `[]`, no
/// event.
pub fn update_projects(app: &Arc<App>, patches: &[ProjectPatch]) -> Result<Vec<Project>, RpcError> {
    let mut seen = std::collections::HashSet::new();
    if let Some(p) = patches.iter().find(|p| !seen.insert(p.project_id)) {
        return Err(bad_request(format!(
            "workspace {} is named twice",
            p.project_id
        )));
    }
    // Events in store order, with collection.delete / restore moving the same workspace.
    let _order = app.workspace_changes();
    let done = app
        .store
        .update_projects(patches)
        .map_err(internal)?
        .map_err(collections::refused)?;
    for (p, changed) in &done {
        if *changed {
            app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
        }
    }
    Ok(done.into_iter().map(|(p, _)| p).collect())
}

/// Frees the per-chat `chat.describe` slot however the call ends.
struct DescribeSlot(Arc<App>, NodeId);
impl Drop for DescribeSlot {
    fn drop(&mut self) {
        self.0
            .describing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
    }
}

/// `chat.describe` (ADR 0014): run a one-shot no-tools aside turn over `node_id`'s chat session to
/// write a one-sentence description (at most [`DESCRIBE_MAX`] characters), store it on the chat's
/// root node with `described_by = agent` (emitting `node_updated` when changed), and return it.
/// `node_id` may be any node in the chat (resolved to its root, including resends). Not recorded
/// in btw history (`aside.list`); costs are recorded like an aside's.
pub async fn describe(app: &Arc<App>, node_id: NodeId) -> Result<ChatDescribed, RpcError> {
    crate::execution::start::not_hidden(app, node_id)?;
    let chat_id = crate::execution::start::root_of(app, node_id)?;
    crate::execution::start::not_hidden(app, chat_id)?;
    let root = app
        .store
        .get_node(chat_id)
        .map_err(internal)?
        .ok_or_else(|| not_found("chat", chat_id))?;
    refuse_agents_chat(&root)?;
    let started_desc = root.content.description.clone();
    let started_by = root.content.described_by;
    let project = app
        .store
        .get_project(root.project_id)
        .map_err(internal)?
        .ok_or_else(|| internal("chat's project is missing"))?;

    let chain =
        describe_chain(app, chat_id)?.ok_or_else(|| bad_request("nothing to describe yet"))?;
    let fork = btw::resolve_fork(app, &chain)?;
    if fork.resume.is_none() {
        return Err(bad_request("nothing to describe yet"));
    }

    // One describe per chat at a time, capped across chats so repeated clicks cannot flood CLI spawns.
    {
        let mut active = app.describing.lock().unwrap_or_else(|e| e.into_inner());
        app.not_stopping()?;
        if active.contains(&chat_id) {
            return Err(RpcError::new(
                ErrorCode::Busy,
                "this chat is already being described",
            ));
        }
        if active.len() >= MAX_DESCRIBING {
            return Err(RpcError::new(
                ErrorCode::Busy,
                format!("{MAX_DESCRIBING} descriptions are already running"),
            ));
        }
        active.insert(chat_id);
    }
    let _slot = DescribeSlot(app.clone(), chat_id);

    let history = Replay::load(app, Path::new(&project.path), &chain, fork.account)?;
    let (text, fallback) = btw::compose_prompt(&history, fork.fork_idx, DESCRIBE_PROMPT);
    let cli = accounts::cli(app, fork.account)?;
    let own_settings = folder::for_side_run(app, &project, cli.driver)?;
    let setup = Setup {
        cli,
        cwd: project.path.into(),
        model: fork.model,
        effort: None,
        purpose: Purpose::Describe,
        chat_key: String::new(),
        agent_tools: false,
        own_settings,
    };
    let origin = Origin::from(fork.resume, fork.resume_at);

    let out = btw::run_one_shot(app, &setup, origin, text, Some(fallback), fork.cost_base).await;

    // Record spend like an aside's (even if the answer was empty or errored after billing),
    // invisible to btw history (`status = 'internal'`).
    if (out.content.cost_usd.is_some() || out.content.usage.is_some())
        && let Err(e) = app.store.record_internal_aside_cost(
            project.id,
            chat_id,
            fork.resume_node,
            &out.content,
        )
    {
        eprintln!("clerse-daemon: could not record chat.describe cost for {chat_id}: {e}");
    }

    if out.end != EndReason::Completed {
        return Err(RpcError::new(
            ErrorCode::Internal,
            out.error
                .unwrap_or_else(|| "claude failed to describe the chat".into()),
        ));
    }

    let Some(description) = clean_description(&out.text, DESCRIBE_MAX) else {
        return Err(RpcError::new(
            ErrorCode::Internal,
            "claude returned an empty description",
        ));
    };

    store_agent_description(
        app,
        chat_id,
        &description,
        started_desc.as_deref(),
        started_by,
    )?;
    Ok(ChatDescribed { description })
}

/// Find the chain of `chat_id` ending at a node that reaches a finished assistant session:
/// prefers the chat's main line (`line_tip`), falling back to the newest live finished reply in
/// its subtree (e.g. when the first branch errored and a retry branch succeeded).
fn describe_chain(app: &Arc<App>, chat_id: NodeId) -> Result<Option<Vec<Node>>, RpcError> {
    let epoch = app.store.window_epoch(chat_id).map_err(internal)?;
    if let Some(tip_id) = app.store.line_tip(chat_id).map_err(internal)?
        && let Some(tip) = app.store.get_node(tip_id).map_err(internal)?
    {
        let mut chain = app.store.ancestors(tip.id).map_err(internal)?;
        chain.push(tip);
        let epoch_chain = crate::features::clear::epoch_suffix(&chain, epoch);
        if btw::fork_point(&epoch_chain).is_some() {
            return Ok(Some(epoch_chain));
        }
    }
    let mut sub = app.store.subtree(chat_id).map_err(internal)?;
    sub.sort_by_key(|a| std::cmp::Reverse(a.id));
    for n in sub {
        if n.role == Role::Assistant
            && n.status == NodeStatus::Done
            && n.content.session_epoch == epoch
            && n.claude_session_id.is_some()
            && !app.store.is_hidden(n.id).map_err(internal)?
        {
            let mut chain = app.store.ancestors(n.id).map_err(internal)?;
            chain.push(n);
            return Ok(Some(crate::features::clear::epoch_suffix(&chain, epoch)));
        }
    }
    Ok(None)
}

/// Write an explicitly requested Claude description (`chat.describe`) on the chat's root node with
/// `described_by = agent` and emit `node_updated` if anything changed. Unlike passive `chat.update`
/// with `by: agent`, this replaces a prior owner-written description because the owner asked Claude
/// to write it — UNLESS the owner edited the description while `chat.describe` was running (in
/// which case `described_by` is `Owner` and differs from `(started_desc, started_by)`), returning
/// `busy` without overwriting.
fn store_agent_description(
    app: &Arc<App>,
    chat_id: NodeId,
    description: &str,
    started_desc: Option<&str>,
    started_by: Option<Author>,
) -> Result<Node, RpcError> {
    let mut changed = false;
    let node = app
        .store
        .patch_visible_node(chat_id, |node| {
            if node.content.described_by == Some(Author::Owner)
                && (
                    node.content.description.as_deref(),
                    node.content.described_by,
                ) != (started_desc, started_by)
            {
                return Err(RpcError::new(
                    ErrorCode::Busy,
                    "owner edited the description while chat.describe was running",
                ));
            }
            let before = node.content.clone();
            node.content.description = Some(description.to_owned());
            node.content.described_by = Some(Author::Agent);
            changed = node.content != before;
            Ok::<(), RpcError>(())
        })
        .map_err(internal)?
        .ok_or_else(|| not_found("chat", chat_id))??;
    if changed {
        app.emit(node.project_id, Event::NodeUpdated { node: node.clone() });
    }
    Ok(node)
}

/// Trim, collapse whitespace, and cut to at most `max` characters at a word boundary (ending with
/// `…`). Returns `None` when empty after cleaning.
pub(crate) fn clean_description(raw: &str, max: usize) -> Option<String> {
    if max == 0 {
        return None;
    }
    let s = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() {
        return None;
    }
    if s.chars().count() <= max {
        return Some(s);
    }
    if max == 1 {
        return Some("…".into());
    }
    let cut: String = s.chars().take(max - 1).collect();
    let at_word_end = s.chars().nth(max - 1) == Some(' ');
    let slice = if at_word_end {
        cut.as_str()
    } else {
        match cut.rfind(' ') {
            Some(i) if cut[..i].chars().count() > max * 6 / 10 => &cut[..i],
            _ => cut.as_str(),
        }
    };
    let trimmed = slice.trim_end_matches([',', ';', ':', '.', ' ']);
    if trimmed.is_empty() {
        return None;
    }
    Some(format!("{trimmed}…"))
}

/// At most `max` characters, cut at a word and ended with "…".
pub(crate) fn shorten(s: &str, max: usize) -> String {
    clean_description(s, max).unwrap_or_default()
}

/// Initial auto-title for a chat from its first message (at most 80 characters, P12).
pub(crate) fn auto_chat_initial_title(prompt: &str) -> Option<String> {
    clean_description(prompt, MAX_TITLE)
}

/// Auto-title for a branch from its first message (at most 32 characters, P12).
pub(crate) fn auto_branch_title(prompt: &str) -> Option<String> {
    clean_description(prompt, MAX_BRANCH_AUTO_TITLE)
}

/// Auto-description for a branch from its first message (at most 200 characters, P13).
pub(crate) fn auto_branch_description(prompt: &str) -> Option<String> {
    clean_description(prompt, MAX_DESCRIPTION)
}

/// Short auto-title for a chat after its turn completes (at most 46 characters; matches `niceTitle`
/// in `docs/artifact/versions/ux/index.html`, P12).
pub(crate) fn nice_title(prompt: &str) -> Option<String> {
    let collapsed = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    // First sentence: split before whitespace immediately following `.`, `!`, or `?`.
    let first_sentence = {
        let bytes = collapsed.as_bytes();
        let mut end = collapsed.len();
        for i in 0..bytes.len().saturating_sub(1) {
            if matches!(bytes[i], b'.' | b'!' | b'?') && bytes[i + 1] == b' ' {
                end = i + 1;
                break;
            }
        }
        &collapsed[..end]
    };
    const PREFIXES: &[&str] = &[
        "i want you to ",
        "i need you to ",
        "i want to ",
        "i need to ",
        "help me to ",
        "help me ",
        "could you ",
        "would you ",
        "can you ",
        "please ",
        "let's ",
        "lets ",
        "pls ",
    ];
    let mut stripped = first_sentence;
    loop {
        let lower = stripped.to_ascii_lowercase();
        let Some(next) = PREFIXES
            .iter()
            .find_map(|p| lower.starts_with(p).then(|| &stripped[p.len()..]))
        else {
            break;
        };
        stripped = next.trim_start();
    }
    let trimmed = stripped.trim_end_matches(['?', '.', '!', ' ']).trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    let mut titled = String::with_capacity(trimmed.len());
    titled.extend(first.to_uppercase());
    titled.push_str(chars.as_str());
    clean_description(&titled, MAX_AUTO_CHAT_TITLE)
}

/// Apply initial auto-title (and for branches, auto-description) to a window head node when its
/// first message is sent. Never overwrites an owner-written title or description.
pub(crate) fn apply_initial_auto_meta(head: &mut Node, prompt: &str) {
    let is_chat = head.is_chat();
    if head.content.title.is_none() && head.content.title_by != Some(Author::Owner) {
        let auto = if is_chat {
            auto_chat_initial_title(prompt)
        } else {
            auto_branch_title(prompt)
        };
        if let Some(t) = auto {
            head.content.title = Some(t);
            head.content.title_by = Some(Author::Agent);
        }
    }
    if !is_chat
        && head.content.description.is_none()
        && head.content.described_by != Some(Author::Owner)
        && let Some(d) = auto_branch_description(prompt)
    {
        head.content.description = Some(d);
        head.content.described_by = Some(Author::Agent);
    }
}

/// Called when a turn completes successfully on `window_head`: refines a chat's auto-title
/// using [`nice_title`] unless the owner has already renamed the chat (P12).
pub(crate) fn on_turn_completed(app: &Arc<App>, window_head: NodeId) {
    let Ok(Some(head)) = app.store.get_node(window_head) else {
        return;
    };
    if !head.is_chat() || head.content.title_by == Some(Author::Owner) {
        return;
    }
    let Ok(epoch) = app.store.window_epoch(window_head) else {
        return;
    };
    let Ok(line) = app.store.window_line_ids(window_head) else {
        return;
    };
    let mut nodes = (line.into_iter()).filter_map(|id| app.store.get_node(id).ok().flatten());
    let Some(first_user) = nodes.find(|n| {
        n.role == Role::User && n.status != NodeStatus::Draft && n.content.session_epoch == epoch
    }) else {
        return;
    };
    let Some(nt) = nice_title(&first_user.content.text) else {
        return;
    };
    let mut changed = false;
    let Ok(Some(Ok(updated))) = app.store.patch_visible_node(window_head, |node| {
        if node.content.title_by == Some(Author::Owner) {
            return Ok::<(), RpcError>(());
        }
        if node.content.title.as_deref() != Some(nt.as_str()) {
            node.content.title = Some(nt.clone());
            node.content.title_by = Some(Author::Agent);
            changed = true;
        }
        Ok::<(), RpcError>(())
    }) else {
        return;
    };
    if changed {
        app.emit(updated.project_id, Event::NodeUpdated { node: updated });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::start::restore_attempt;
    use clerse_protocol::NodeContent;

    /// Undo and then redo, pressed while the turn still runs: the undo has to stop it first.
    #[tokio::test]
    async fn the_later_of_two_undo_steps_holds_though_the_first_had_to_wait() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let project = store.add_project("/tmp/undo", "demo").unwrap().id;
        let app = App::for_test(store);
        let node = |parent, role, content| {
            let n = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
            n.unwrap().id
        };
        let chat = node(None, Role::User, NodeContent::default());
        let reply = node(Some(chat), Role::Assistant, NodeContent::default());

        let message = node(Some(reply), Role::User, NodeContent::default());
        let again = NodeContent {
            resend_of: Some(message),
            ..Default::default()
        };
        let retry = node(Some(reply), Role::User, again);
        let runs = app.claim_turn(Some(chat), 1).unwrap();
        let (undo, redo) = (restore_attempt(&app, message), restore_attempt(&app, retry));
        let (undone, redone, ()) = tokio::join!(undo, redo, async { drop(runs) });
        assert!(undone.is_ok() && redone.is_ok());
        assert_eq!(app.store.standing(message).unwrap(), retry);

        let head = NodeContent {
            branch_head: true,
            ..Default::default()
        };
        let branch = node(Some(reply), Role::User, head);
        mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
        let runs = app.claim_turn(Some(branch), 1).unwrap();
        let (undo, redo) = (delete_branch(&app, branch), restore_branch(&app, branch));
        let (undone, redone, ()) = tokio::join!(undo, redo, async { drop(runs) });
        assert!(undone.is_ok());
        assert_eq!(redone.unwrap().len(), 1, "it came back");
        assert!(!app.store.is_hidden(branch).unwrap());
    }

    #[test]
    fn shorten_cuts_at_a_word() {
        assert_eq!(shorten("short", 10), "short");
        let s = shorten("alpha beta gamma delta epsilon", 20);
        assert!(s.ends_with('…') && s.chars().count() <= 20, "{s}");
        assert_eq!(s, "alpha beta gamma…");
    }

    #[test]
    fn clean_description_trims_collapses_and_rejects_empty() {
        assert_eq!(clean_description("", DESCRIBE_MAX), None);
        assert_eq!(clean_description("   \n\t  \r\n ", DESCRIBE_MAX), None);
        assert_eq!(
            clean_description(
                "  Debugging\n\tthe   Unix   socket reconnect loop.  ",
                DESCRIBE_MAX
            )
            .as_deref(),
            Some("Debugging the Unix socket reconnect loop.")
        );
    }

    #[test]
    fn clean_description_cuts_to_max_at_word_boundary() {
        // Exact boundary stays untouched without ellipsis.
        let exact = "a".repeat(DESCRIBE_MAX);
        assert_eq!(
            clean_description(&exact, DESCRIBE_MAX).as_deref(),
            Some(exact.as_str())
        );

        // Over MAX cuts at a word boundary, strips trailing punctuation, and fits within MAX.
        let long = "Investigating why the daemon socket reconnects twice after waking from suspend \
                    when multiple chats are streaming concurrently and a linked View has pending \
                    changes waiting to be flushed to disk right now.";
        assert!(long.chars().count() > DESCRIBE_MAX);
        let out = clean_description(long, DESCRIBE_MAX).unwrap();
        assert!(out.ends_with('…'), "{out}");
        assert!(out.chars().count() <= DESCRIBE_MAX, "{out}");
        // Must not end mid-word: the text before '…' is a prefix ending on a word boundary.
        let body = out.trim_end_matches('…');
        assert!(long.starts_with(body), "{out}");
        assert!(
            matches!(
                long[body.len()..].chars().next(),
                Some(' ' | ',' | ';' | ':' | '.')
            ),
            "cut mid-word: {out}"
        );

        // Exact word boundary right before the ellipsis keeps the complete word.
        assert_eq!(
            clean_description("one two three four five", 19).as_deref(),
            Some("one two three four…")
        );

        // Single overlong token with no spaces hard-cuts cleanly.
        let token = "x".repeat(30);
        let cut = clean_description(&token, 10).unwrap();
        assert_eq!(cut.chars().count(), 10);
        assert!(cut.ends_with('…'));

        // Multi-byte UTF-8 characters are counted by char, never panicking.
        let utf8 = "Café résumé naïve — debugging Unicode handling across multiple workspaces";
        let cut = clean_description(utf8, 25).unwrap();
        assert!(cut.chars().count() <= 25, "{cut}");
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn describe_prompt_asks_for_one_sentence_within_max() {
        assert!(DESCRIBE_PROMPT.contains("one"));
        assert!(DESCRIBE_PROMPT.contains("sentence"));
        assert!(DESCRIBE_PROMPT.contains(&DESCRIBE_MAX.to_string()));
    }

    #[tokio::test]
    async fn describe_refuses_soft_deleted_node_before_running() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/describe-hidden", "demo").unwrap();
        let app = App::for_test(store);
        let root = app
            .store
            .insert_node(
                proj.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        let a1 = app
            .store
            .insert_node(
                proj.id,
                Some(root.id),
                Role::Assistant,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        app.store.soft_delete_node(a1.id).unwrap();

        let err = describe(&app, a1.id).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound, "{err:?}");

        app.store.soft_delete_node(root.id).unwrap();
        let err_root = describe(&app, root.id).await.unwrap_err();
        assert_eq!(err_root.code, ErrorCode::NotFound, "{err_root:?}");
    }

    #[test]
    fn store_agent_description_refuses_to_overwrite_concurrent_owner_edit() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/describe-race", "demo").unwrap();
        let app = App::for_test(store);
        let root = app
            .store
            .insert_node(
                proj.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();

        // Owner types a description while `chat.describe` is in flight (started with None/None).
        update_chat(
            &app,
            root.id,
            ChatPatch {
                title: None,
                tab_named: None,
                description: Some("Typed by owner".into()),
                by: Author::Owner,
                collection: None,
                state: None,
                off_canvas: None,
            },
        )
        .unwrap();

        let err = store_agent_description(&app, root.id, "Claude summary", None, None).unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy, "{err:?}");
        let stored = app.store.get_node(root.id).unwrap().unwrap();
        assert_eq!(
            stored.content.description.as_deref(),
            Some("Typed by owner")
        );
        assert_eq!(stored.content.described_by, Some(Author::Owner));

        // If the owner had already written that text BEFORE `chat.describe` started and did not
        // change it while running, the explicit describe replaces it.
        let updated = store_agent_description(
            &app,
            root.id,
            "Claude summary",
            Some("Typed by owner"),
            Some(Author::Owner),
        )
        .unwrap();
        assert_eq!(
            updated.content.description.as_deref(),
            Some("Claude summary")
        );
        assert_eq!(updated.content.described_by, Some(Author::Agent));

        // If the chat was soft-deleted while `chat.describe` was running, storing refuses with
        // NotFound and does not overwrite.
        app.store.soft_delete_node(root.id).unwrap();
        let err_deleted = store_agent_description(
            &app,
            root.id,
            "After delete",
            Some("Claude summary"),
            Some(Author::Agent),
        )
        .unwrap_err();
        assert_eq!(err_deleted.code, ErrorCode::NotFound, "{err_deleted:?}");
        let stored_after = app.store.get_node(root.id).unwrap().unwrap();
        assert_eq!(
            stored_after.content.description.as_deref(),
            Some("Claude summary")
        );
    }
}
