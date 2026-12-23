//! Views (ADR 0011): cards holding one item each, stored so the Views list
//! survives restarts. Clients create and change them; delete is soft (undo).

use crate::App;
use crate::data::store::Step;
use crate::drivers::claude::truncate;
use crate::errors::{bad_request, internal, not_found};
use crate::features::attachments::{MAX_TEXT_BYTES, check_image_data};
use clerse_protocol::{
    AttachmentInput, AttachmentKind, Event, Node, NodeId, NodeStatus, ProjectId, Role, RpcError,
    TaskStatus, View, ViewId, ViewItem, ViewKind, ViewPlace, ViewState,
};
use std::collections::{HashMap, HashSet};

const MAX_TITLE: usize = 200;

/// A node of `project` that is not in a deleted branch.
fn check_node(app: &App, project: ProjectId, id: NodeId) -> Result<(), RpcError> {
    match app.store.get_node(id).map_err(internal)? {
        Some(n) if n.project_id == project => crate::execution::start::not_hidden(app, id),
        _ => Err(not_found(format!("no node {id} in project {project}"))),
    }
}

fn check_state(s: ViewState) -> Result<(), RpcError> {
    match s {
        ViewState::Unknown => Err(bad_request(
            "state must be open, minimised, hidden or closed",
        )),
        _ => Ok(()),
    }
}

fn check_item(app: &App, project: ProjectId, t: &ViewItem) -> Result<(), RpcError> {
    if t.kind == ViewKind::Unknown {
        return Err(bad_request(
            "kind must be diff, file, output, note, image, progress or list",
        ));
    }
    if t.title.chars().count() > MAX_TITLE || t.title.chars().any(char::is_control) {
        return Err(bad_request(format!(
            "title: at most {MAX_TITLE} characters, no control characters"
        )));
    }
    if t.text
        .as_ref()
        .is_some_and(|x| x.len() as u64 > MAX_TEXT_BYTES)
    {
        return Err(bad_request(format!(
            "{}: text over {MAX_TEXT_BYTES} bytes",
            t.title
        )));
    }
    if let Some(d) = &t.data {
        check_image_data(&t.title, t.media_type.as_deref(), d)?;
    }
    if let Some(n) = t.node_id {
        check_node(app, project, n)?;
    }
    Ok(())
}

fn check_place(p: ViewPlace) -> Result<(), RpcError> {
    if [p.x, p.y, p.w, p.h].iter().all(|v| v.is_finite()) && p.w > 0. && p.h > 0. {
        Ok(())
    } else {
        Err(bad_request("place needs finite x, y and w, h above 0"))
    }
}

/// What makes two items the same thing, so that one View holds it: the kind and the file (else
/// the title). Notes, lists, images and empty cards are each their own thing.
fn same_thing_key(t: &ViewItem) -> Option<(ViewKind, &str)> {
    let has_content = t.tool_use_id.is_some() || t.text.is_some() || t.data.is_some();
    match t.kind {
        ViewKind::Progress => Some((t.kind, "")),
        ViewKind::Diff | ViewKind::File | ViewKind::Output if has_content => {
            Some((t.kind, t.path.as_deref().unwrap_or(&t.title)))
        }
        _ => None,
    }
}

/// The live View (not deleted, not closed) of `node_id`'s chat or branch that holds the same
/// thing as `item`.
fn holder(
    app: &App,
    project_id: ProjectId,
    node_id: Option<NodeId>,
    item: &ViewItem,
) -> Result<Option<View>, RpcError> {
    let Some(key) = same_thing_key(item) else {
        return Ok(None);
    };
    let window = |n: Option<NodeId>| match n {
        Some(n) => app.store.window_head(n).map_err(internal),
        None => Ok(None),
    };
    let here = window(node_id)?;
    for v in app.store.list_views(project_id).map_err(internal)? {
        if v.state != ViewState::Closed
            && same_thing_key(&v.item) == Some(key)
            && window(v.node_id)? == here
        {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

/// `view.create`. The same thing twice is one View: it is returned (in `state`), and a newer
/// content of it (a later edit of a file) replaces what it shows.
pub fn create(
    app: &App,
    project_id: ProjectId,
    node_id: Option<NodeId>,
    linked_id: Option<NodeId>,
    state: ViewState,
    item: ViewItem,
) -> Result<View, RpcError> {
    if app
        .store
        .get_project(project_id)
        .map_err(internal)?
        .is_none()
    {
        return Err(not_found(format!("no project {project_id}")));
    }
    check_state(state)?;
    for n in node_id.iter().chain(linked_id.iter()) {
        check_node(app, project_id, *n)?;
    }
    check_item(app, project_id, &item)?;
    let _order = app.view_changes();
    if let Some(mut v) = holder(app, project_id, node_id, &item)? {
        // The progress card's text is the user's own steps: asking for it again changes nothing.
        let newer = item.kind != ViewKind::Progress && v.item != item;
        if newer || v.state != state {
            if newer {
                v.item = item;
            }
            v.state = state;
            app.store.save_view(&mut v).map_err(internal)?;
            app.emit(project_id, Event::ViewUpdated { view: v.clone() });
        }
        return Ok(v);
    }
    let v = app
        .store
        .insert_view(project_id, node_id, linked_id, state, item)
        .map_err(internal)?;
    app.emit(project_id, Event::ViewUpdated { view: v.clone() });
    Ok(v)
}

/// What `view.update` changes; only what is given.
#[derive(Debug, Default)]
pub struct Patch {
    pub state: Option<ViewState>,
    pub item: Option<ViewItem>,
    pub linked_id: Option<NodeId>,
    pub unlink: bool,
    pub place: Option<ViewPlace>,
    pub tile: bool,
}

/// `view.update`: sets what is given.
pub fn update(app: &App, id: ViewId, patch: Patch) -> Result<View, RpcError> {
    if patch.unlink && patch.linked_id.is_some() {
        return Err(bad_request("give linked_id or unlink, not both"));
    }
    if patch.tile && patch.place.is_some() {
        return Err(bad_request("give place or tile, not both"));
    }
    let _order = app.view_changes();
    let mut v = app
        .store
        .get_view(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no view {id}")))?;
    if let Some(s) = patch.state {
        check_state(s)?;
        v.state = s;
    }
    if let Some(t) = patch.item {
        check_item(app, v.project_id, &t)?;
        v.item = t;
    }
    if let Some(n) = patch.linked_id {
        check_node(app, v.project_id, n)?;
        v.linked_id = Some(n);
    }
    if patch.unlink {
        v.linked_id = None;
    }
    if let Some(p) = patch.place {
        check_place(p)?;
        v.place = Some(p);
    }
    if patch.tile {
        v.place = None;
    }
    app.store.save_view(&mut v).map_err(internal)?;
    app.emit(v.project_id, Event::ViewUpdated { view: v.clone() });
    Ok(v)
}

/// `view.delete`: soft.
pub fn delete(app: &App, id: ViewId) -> Result<(), RpcError> {
    let _order = app.view_changes();
    let v = app
        .store
        .get_view(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no view {id}")))?;
    app.store.soft_delete_view(id).map_err(internal)?;
    app.emit(v.project_id, Event::ViewDeleted { view_id: id });
    Ok(())
}

/// `view.restore`: undo `view.delete` (no event when it was not deleted).
pub fn restore(app: &App, id: ViewId) -> Result<View, RpcError> {
    let _order = app.view_changes();
    let restored = app.store.restore_view(id).map_err(internal)?;
    let v = app
        .store
        .get_view(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no view {id}")))?;
    if restored {
        app.emit(v.project_id, Event::ViewUpdated { view: v.clone() });
    }
    Ok(v)
}

/// The replies `nodes` were just hidden or brought back (`node.delete`, `node.restore`): tell
/// clients what the cards made from their tool calls hold now ([`View::call`]). What was asked is
/// done by then, so Views that cannot be read are no reason to refuse it.
pub(crate) fn announce_calls(app: &App, project_id: ProjectId, nodes: &HashSet<NodeId>) {
    let failed = |e: rusqlite::Error| {
        eprintln!("clerse-daemon: could not read the Views of workspace {project_id}: {e}");
    };
    let views = app.store.list_views(project_id).map_err(failed);
    for view in views.unwrap_or_default() {
        let made_there = view.item.node_id.is_some_and(|n| nodes.contains(&n));
        if !made_there || view.item.tool_use_id.is_none() {
            continue;
        }
        // It may have been changed or deleted since the list was read.
        let _order = app.view_changes();
        if let Ok(Some(view)) = app.store.get_view(view.id).map_err(failed) {
            app.emit(project_id, Event::ViewUpdated { view });
        }
    }
}

/// Views, and what each adds to a message.
pub type Linked = Vec<(ViewId, AttachmentInput)>;

/// What linked Views add to a message: every View linked to one of
/// `windows` (the chat/branch nodes on the new message's path) whose rendering differs from what
/// `chain` last sent for it, read back from the chain's own attachments. So a fork from before a
/// View was sent gets it again, and an unchanged View is sent once. Unlinked Views send nothing.
pub fn linked_context(
    app: &App,
    project_id: ProjectId,
    windows: &[NodeId],
    chain: &[Step],
) -> Result<Linked, RpcError> {
    let views: Vec<View> = app
        .store
        .list_views(project_id)
        .map_err(internal)?
        .into_iter()
        .filter(|v| v.linked_id.is_some_and(|l| windows.contains(&l)))
        .collect();
    if views.is_empty() {
        return Ok(vec![]);
    }
    // The newest send of each View.
    // ponytail: one query per user node of the chain. Ceiling: very long chains; index by
    // (view_id, node) if it ever shows.
    let mut sent: HashMap<ViewId, AttachmentInput> = HashMap::new();
    // A message whose reply failed or was stopped never reached Claude's session (its rows are
    // written before the process starts): its attachments do not count as sent.
    let answered = |i: usize| {
        chain
            .get(i + 1)
            .is_some_and(|r| r.status != NodeStatus::Error)
    };
    let users = chain.iter().enumerate().rev();
    for (_, s) in users.filter(|&(i, n)| n.role == Role::User && answered(i)) {
        if views.iter().all(|v| sent.contains_key(&v.id)) {
            break;
        }
        let Some(n) = app.store.get_node(s.id).map_err(internal)? else {
            continue;
        };
        let ids: Vec<_> = n.content.attachments.iter().map(|a| a.id).collect();
        if ids.is_empty() {
            continue;
        }
        for (v, a) in app.store.view_attachments(&ids).map_err(internal)? {
            sent.entry(v).or_insert(a);
        }
    }
    // The window the message lands in: `windows` ends at the node sent on (on a draft branch's
    // first turn, the draft, which `chain` does not hold yet; after `/clear`, `chain` is empty).
    let recv = windows
        .last()
        .copied()
        .or_else(|| chain.last().map(|n| n.id));
    let recv_window = match recv {
        Some(id) => app.store.window_head(id).map_err(internal)?,
        None => None,
    };
    let mut out = vec![];
    for v in views {
        if let Some(a) = render(app, &v, chain, recv_window)?
            && sent.get(&v.id) != Some(&a)
        {
            out.push((v.id, a));
        }
    }
    Ok(out)
}

/// For a session that turned out not to have what came before message `id`: the Views the message
/// brings itself, and the other linked ones.
pub(crate) fn linked_again(app: &App, id: NodeId) -> Result<(Vec<ViewId>, Linked), RpcError> {
    let Some(n) = app.store.get_node(id).map_err(internal)? else {
        return Ok((vec![], vec![]));
    };
    let path = app.store.path(id).map_err(internal)?;
    let windows: Vec<NodeId> = path.iter().map(|s| s.first).collect();
    let brought: Vec<ViewId> = (n.content.attachments.iter())
        .filter_map(|a| a.view_id)
        .collect();
    let mut linked = linked_context(app, n.project_id, &windows, &[])?;
    linked.retain(|(v, _)| !brought.contains(v));
    Ok((brought, linked))
}

/// A View as an attachment. One made by a reply already in `chain` is skipped because this
/// chat's session already has it; so is the progress card whose originating window
/// (`window_head`) is the receiving one (a branch's plan linked to the main chat still goes
/// there). Blank notes, empty cards and Views whose tool call is gone add nothing.
/// The progress card holds the originating chat's plan items plus the user's own steps.
fn render(
    app: &App,
    v: &View,
    chain: &[Step],
    recv_window: Option<NodeId>,
) -> Result<Option<AttachmentInput>, RpcError> {
    let t = &v.item;
    let in_chain = |n: NodeId| chain.iter().any(|c| c.id == n);
    if t.node_id.is_some_and(in_chain) {
        return Ok(None);
    }
    if t.kind == ViewKind::Progress
        && let Some(n) = t.node_id.or(v.node_id)
        && (in_chain(n)
            || recv_window.is_some() && app.store.window_head(n).map_err(internal)? == recv_window)
    {
        return Ok(None);
    }
    let name = if t.title.trim().is_empty() {
        format!("View {}", v.id)
    } else {
        t.title.clone()
    };
    let note = |data: String| AttachmentInput {
        kind: AttachmentKind::Note,
        name: name.clone(),
        media_type: None,
        data: truncate(data, MAX_TEXT_BYTES as usize),
    };
    Ok(match t.kind {
        ViewKind::Unknown => None,
        // A note nobody has written in yet (the Add menu makes it empty) has nothing to send.
        ViewKind::Note | ViewKind::List => {
            t.text.clone().filter(|x| !x.trim().is_empty()).map(note)
        }
        ViewKind::Progress => progress_text(app, v)?.map(note),
        ViewKind::Image => {
            t.data
                .as_deref()
                .filter(|d| !d.is_empty())
                .map(|data| AttachmentInput {
                    kind: AttachmentKind::Image,
                    name,
                    media_type: t.media_type.clone(),
                    data: data.to_owned(),
                })
        }
        kind @ (ViewKind::Diff | ViewKind::File | ViewKind::Output) => {
            let text = match t.text.as_deref().filter(|s| !s.is_empty()) {
                Some(own) => Some(own.to_owned()),
                None => tool_text(app, t)?.filter(|s| !s.is_empty()),
            };
            text.map(|text| AttachmentInput {
                kind: if kind == ViewKind::Diff {
                    AttachmentKind::Diff
                } else {
                    AttachmentKind::File
                },
                name,
                media_type: None,
                data: truncate(text, MAX_TEXT_BYTES as usize),
            })
        }
    })
}

/// The progress card's content: the originating chat's current plan items (if any) plus the
/// user's own checklist steps in its text. Returns `None` when neither has anything.
fn progress_text(app: &App, v: &View) -> Result<Option<String>, RpcError> {
    let t = &v.item;
    let mut parts = Vec::new();
    let plan_node = t.node_id.or(v.node_id);
    if let Some(node) = plan_node
        && !app.store.is_hidden(node).map_err(internal)?
    {
        let tip = app.store.line_tip(node).map_err(internal)?.unwrap_or(node);
        if let Some((tasks, _)) = app.store.plan_at(tip).map_err(internal)? {
            for task in tasks {
                let mark = match task.status {
                    TaskStatus::Completed => "x",
                    TaskStatus::InProgress => "~",
                    TaskStatus::Pending | TaskStatus::Unknown => " ",
                };
                if task.description.trim().is_empty() {
                    parts.push(format!("- [{mark}] #{} {}", task.id, task.subject));
                } else {
                    parts.push(format!(
                        "- [{mark}] #{} {}: {}",
                        task.id, task.subject, task.description
                    ));
                }
            }
        }
    }
    if let Some(text) = t.text.as_deref() {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed.to_owned());
        }
    }
    Ok((!parts.is_empty()).then(|| parts.join("\n")))
}

/// A Claude-made item's content from its tool call in the DAG: the inputs of the edits its diff
/// shows ([`clerse_protocol::NodeContent::diff_of`]), else the result (or the written `content`).
/// Returns `None` when the node is missing or soft-deleted.
fn tool_text(app: &App, t: &ViewItem) -> Result<Option<String>, RpcError> {
    let Some(node_id) = t.node_id else {
        return Ok(None);
    };
    if app.store.is_hidden(node_id).map_err(internal)? {
        return Ok(None);
    }
    let node = app.store.get_node(node_id).map_err(internal)?;
    Ok(node.and_then(|node| call_text(&node, t)))
}

fn call_text(node: &Node, t: &ViewItem) -> Option<String> {
    let tools = &node.content.tools;
    let at = (tools.iter()).position(|x| Some(&x.id) == t.tool_use_id.as_ref())?;
    let tool = &tools[at];
    match t.kind {
        ViewKind::Diff => (node.content.diff_of(at).into_iter())
            .map(|i| serde_json::to_string_pretty(&tools[i].input).ok())
            .collect::<Option<Vec<_>>>()
            .map(|edits| edits.join("\n")),
        _ => tool
            .result
            .clone()
            .or_else(|| tool.input["content"].as_str().map(str::to_owned)),
    }
}

#[cfg(test)]
mod tests;
