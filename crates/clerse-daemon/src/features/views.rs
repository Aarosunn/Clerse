//! Views (ADR 0011).

use crate::App;
use crate::data::store::Step;
use crate::drivers::claude::truncate;
use crate::errors::{bad_request, internal, not_found};
use crate::features::attachments::{MAX_TEXT_BYTES, check_image_data};
use clerse_protocol::{
    AttachmentInput, AttachmentKind, ErrorCode, Event, LeftOutView, Node, NodeId, NodeStatus,
    ProjectId, Role, RpcError, TaskStatus, View, ViewId, ViewItem, ViewKind, ViewPlace, ViewState,
};
use std::collections::{HashMap, HashSet};

const MAX_TITLE: usize = 200;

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

#[derive(Debug, Default)]
pub struct Patch {
    pub state: Option<ViewState>,
    pub item: Option<ViewItem>,
    pub linked_id: Option<NodeId>,
    pub unlink: bool,
    pub place: Option<ViewPlace>,
    pub tile: bool,
}

/// Of `App::view_changes`, what one connection has read or stored itself.
pub type Seen = HashMap<ViewId, u64>;

pub fn update(app: &App, id: ViewId, patch: Patch, seen: &mut Seen) -> Result<View, RpcError> {
    if patch.unlink && patch.linked_id.is_some() {
        return Err(bad_request("give linked_id or unlink, not both"));
    }
    if patch.tile && patch.place.is_some() {
        return Err(bad_request("give place or tile, not both"));
    }
    let mut written = app.view_changes();
    let times = written.get(&id).copied().unwrap_or(0);
    let item_changed = patch.item.is_some();
    if item_changed && seen.get(&id).is_some_and(|s| *s != times) {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "another window changed this View: read it again",
        ));
    }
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
    if item_changed {
        written.insert(id, times + 1);
        seen.insert(id, times + 1);
    }
    app.emit(v.project_id, Event::ViewUpdated { view: v.clone() });
    Ok(v)
}

/// The project's Views, each marked as read by the connection whose `seen` it is.
pub fn list(app: &App, project_id: ProjectId, seen: &mut Seen) -> Result<Vec<View>, RpcError> {
    let written = app.view_changes();
    let views = app.store.list_views(project_id).map_err(internal)?;
    for v in &views {
        seen.insert(v.id, written.get(&v.id).copied().unwrap_or(0));
    }
    Ok(views)
}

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

/// The end of an agent's reply, for the Views that show its calls: a client has the agent's messages
/// only while its window is open.
pub(crate) fn agent_over(app: &App, node: &Node) {
    if node.content.agent_id.is_some() && node.status != NodeStatus::Streaming {
        announce_calls(app, node.project_id, &HashSet::from([node.id]));
    }
}

pub type Linked = Vec<(ViewId, AttachmentInput)>;

/// Every View linked to one of `windows` whose rendering differs from what `chain` last sent for it.
/// So a fork from before a View was sent gets it again, and an unchanged one is sent once, unless a
/// session that was lost since has left it out.
pub fn linked_context(
    app: &App,
    project_id: ProjectId,
    windows: &[NodeId],
    chain: &[Step],
) -> Result<Linked, RpcError> {
    let views = linked_to(app, project_id, windows)?;
    if views.is_empty() {
        return Ok(vec![]);
    }
    let mut sent: HashMap<ViewId, Option<AttachmentInput>> = HashMap::new();
    let replies = chain.iter().filter(|s| s.role == Role::Assistant);
    let replies: Vec<NodeId> = replies.map(|s| s.id).collect();
    let mut left_out = app.store.views_left_out(&replies).map_err(internal)?;
    let answered = |i: usize| {
        chain
            .get(i + 1)
            .is_some_and(|r| r.status != NodeStatus::Error)
    };
    for (i, s) in chain.iter().enumerate().rev() {
        if views.iter().all(|v| sent.contains_key(&v.id)) {
            break;
        }
        // The message above the reply has what it brought itself: it is not among these.
        for view in left_out.remove(&s.id).unwrap_or_default() {
            sent.entry(view).or_insert(None);
        }
        if s.role != Role::User || !answered(i) {
            continue;
        }
        let Some(n) = app.store.get_node(s.id).map_err(internal)? else {
            continue;
        };
        let ids: Vec<_> = n.content.attachments.iter().map(|a| a.id).collect();
        if ids.is_empty() {
            continue;
        }
        for (v, a) in app.store.view_attachments(&ids).map_err(internal)? {
            sent.entry(v).or_insert(Some(a));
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
            && sent.get(&v.id).and_then(Option::as_ref) != Some(&a)
        {
            out.push((v.id, a));
        }
    }
    Ok(out)
}

#[derive(Default)]
pub(crate) struct Again {
    /// The Views the message brings itself.
    pub brought: Vec<ViewId>,
    pub linked: Linked,
    /// Linked ones that could not be read.
    pub unread: Vec<LeftOutView>,
}

/// For a session that turned out not to have what came before message `id`.
pub(crate) fn linked_again(app: &App, id: NodeId) -> Result<Again, RpcError> {
    let Some(n) = app.store.get_node(id).map_err(internal)? else {
        return Ok(Again::default());
    };
    let path = app.store.path(id).map_err(internal)?;
    let windows: Vec<NodeId> = path.iter().map(|s| s.first).collect();
    let recv_window = match windows.last() {
        Some(&recv) => app.store.window_head(recv).map_err(internal)?,
        None => None,
    };
    let mut again = Again {
        brought: (n.content.attachments.iter())
            .filter_map(|a| a.view_id)
            .collect(),
        ..Default::default()
    };
    for v in linked_to(app, n.project_id, &windows)? {
        if again.brought.contains(&v.id) {
            continue;
        }
        match render(app, &v, &[], recv_window) {
            Ok(Some(a)) => again.linked.push((v.id, a)),
            Ok(None) => {}
            Err(e) => {
                eprintln!("clerse-daemon: node {id}: View {}: {}", v.id, e.message);
                again.unread.push(LeftOutView {
                    view_id: v.id,
                    name: name_of(&v),
                });
            }
        }
    }
    Ok(again)
}

fn linked_to(app: &App, project_id: ProjectId, windows: &[NodeId]) -> Result<Vec<View>, RpcError> {
    let mut views = app.store.list_views(project_id).map_err(internal)?;
    views.retain(|v| v.linked_id.is_some_and(|l| windows.contains(&l)));
    Ok(views)
}

fn name_of(v: &View) -> String {
    match v.item.title.trim().is_empty() {
        true => format!("View {}", v.id),
        false => v.item.title.clone(),
    }
}

/// `None`: nothing to send, or the receiving chat has it: the View was made by a reply in `chain`, or
/// is the progress card of the receiving window itself.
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
    let name = name_of(v);
    let note = |data: String| AttachmentInput {
        kind: AttachmentKind::Note,
        name: name.clone(),
        media_type: None,
        data: truncate(data, MAX_TEXT_BYTES as usize),
    };
    Ok(match t.kind {
        ViewKind::Unknown => None,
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
