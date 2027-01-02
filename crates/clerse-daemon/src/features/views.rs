//! Views (ADR 0011).

use crate::App;
use crate::data::store::{Kind, Step, Thing};
use crate::drivers::claude::truncate;
use crate::errors::{bad_request, internal, not_found};
use crate::features::attachments::{MAX_TEXT_BYTES, check_image_data};
use crate::features::{missed, pictures};
use clerse_protocol::{
    AttachmentInput, AttachmentKind, ErrorCode, Event, LeftOutView, MAX_FIGURE_VERSIONS, Node,
    NodeId, NodeStatus, Place, ProjectId, Role, RpcError, TaskStatus, View, ViewId, ViewItem,
    ViewKind, ViewPlace, ViewState,
};
use std::collections::{HashMap, HashSet};

mod reads;
use reads::{is_whole_file, last_read_in};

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

fn check_item(t: &ViewItem) -> Result<(), RpcError> {
    if t.kind == ViewKind::Unknown {
        return Err(bad_request(
            "kind must be diff, file, output, note, image, progress, list or figure",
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
    if t.kind == ViewKind::Figure && t.text.as_ref().is_none_or(|x| x.trim().is_empty()) {
        return Err(bad_request(format!("{}: a figure needs its text", t.title)));
    }
    if t.kind != ViewKind::Figure && !t.versions.is_empty() {
        return Err(bad_request("only a figure has versions"));
    }
    if let Some(d) = &t.data {
        check_image_data(&t.title, t.media_type.as_deref(), d)?;
    }
    Ok(())
}

fn drop_oldest_versions(t: &mut ViewItem) {
    let mut room = MAX_TEXT_BYTES as usize - t.text.as_ref().map_or(0, String::len);
    let newest = t.versions.iter().rev().take(MAX_FIGURE_VERSIONS);
    let kept = newest.map_while(|v| {
        room = room.checked_sub(v.len())?;
        Some(())
    });
    let dropped = t.versions.len() - kept.count();
    t.versions.drain(..dropped);
}

pub(crate) fn check_place(p: ViewPlace) -> Result<(), RpcError> {
    if [p.x, p.y, p.w, p.h].iter().all(|v| v.is_finite()) && p.w > 0. && p.h > 0. {
        Ok(())
    } else {
        Err(bad_request("place needs finite x, y and w, h above 0"))
    }
}

fn same_thing_key(t: &ViewItem) -> Option<(ViewKind, &str)> {
    let has_content = t.tool_use_id.is_some() || t.text.is_some() || t.data.is_some();
    match t.kind {
        ViewKind::Progress if t.node_id.is_none() => Some((t.kind, "")),
        ViewKind::Diff | ViewKind::File | ViewKind::Output if has_content => {
            Some((t.kind, t.path.as_deref().unwrap_or(&t.title)))
        }
        _ => None,
    }
}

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
            && !(v.item.kind == ViewKind::Progress && is_hidden(app, v.node_id)?)
        {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

fn is_hidden(app: &App, node: Option<NodeId>) -> Result<bool, RpcError> {
    match node {
        Some(node) => app.store.is_hidden(node).map_err(internal),
        None => Ok(false),
    }
}

pub(crate) fn create(
    app: &App,
    project_id: ProjectId,
    node_id: Option<NodeId>,
    linked_id: Option<NodeId>,
    state: ViewState,
    mut item: ViewItem,
    seen: &mut Seen,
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
    pictures::keep(&mut item, None)?;
    check_item(&item)?;
    if let Some(n) = item.node_id {
        check_node(app, project_id, n)?;
    }
    drop_oldest_versions(&mut item);
    let mut written = app.view_changes();
    if let Some(mut v) = holder(app, project_id, node_id, &item)? {
        let newer = item.kind != ViewKind::Progress && v.item != item;
        if newer || v.state != state {
            if newer {
                v.item = item;
            }
            v.state = state;
            app.store.save_view(&mut v).map_err(internal)?;
            if newer {
                app.note(Thing::of(Kind::Item, v.id), project_id);
            }
            app.emit(project_id, Event::ViewUpdated { view: v.clone() });
            *written.entry(v.id).or_default() += u64::from(newer);
        }
        seen.insert(v.id, written.get(&v.id).copied().unwrap_or(0));
        return Ok(v);
    }
    let v = app
        .store
        .insert_view(project_id, node_id, linked_id, state, item)
        .map_err(internal)?;
    written.insert(v.id, 0);
    seen.insert(v.id, 0);
    app.emit(project_id, Event::ViewUpdated { view: v.clone() });
    Ok(v)
}

#[derive(Debug, Default)]
pub(crate) struct Patch {
    pub state: Option<ViewState>,
    pub item: Option<ViewItem>,
    pub linked_id: Option<NodeId>,
    pub unlink: bool,
    pub place: Option<ViewPlace>,
    pub tile: bool,
    pub seen: Option<Place>,
}

pub(crate) type Seen = HashMap<ViewId, u64>;

pub(crate) fn update(
    app: &App,
    id: ViewId,
    patch: Patch,
    seen: &mut Seen,
) -> Result<View, RpcError> {
    if patch.unlink && patch.linked_id.is_some() {
        return Err(bad_request("give linked_id or unlink, not both"));
    }
    if patch.tile && patch.place.is_some() {
        return Err(bad_request("give place or tile, not both"));
    }
    let item_changed = patch.item.is_some();
    let counts = patch
        .seen
        .filter(|_| item_changed && !seen.contains_key(&id));
    let _rewrites = counts.is_some().then(|| app.clear_changes());
    let mut written = app.view_changes();
    let times = written.get(&id).copied();
    let as_it_was_made = times == Some(0);
    let times = times.unwrap_or(0);
    let its = Thing::of(Kind::Item, id);
    let mut v = app
        .store
        .get_view(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no view {id}")))?;
    let is_stale = match (seen.get(&id), counts) {
        (Some(read), _) => *read != times,
        (None, Some(seen)) => !missed::has_not_changed(app, its, &seen)?,
        (None, None) => {
            matches!(v.item.kind, ViewKind::Figure | ViewKind::Progress) && !as_it_was_made
        }
    };
    if item_changed && is_stale {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "another window changed this View: read it again",
        ));
    }
    if let Some(s) = patch.state {
        check_state(s)?;
        v.state = s;
    }
    if let Some(mut t) = patch.item {
        pictures::keep(&mut t, Some(&v.item))?;
        check_item(&t)?;
        if (t.kind == ViewKind::Figure) != (v.item.kind == ViewKind::Figure) {
            return Err(bad_request(
                "a figure stays a figure, and no other card becomes one",
            ));
        }
        if let Some(n) = t.node_id.filter(|_| t.node_id != v.item.node_id) {
            check_node(app, v.project_id, n)?;
        }
        drop_oldest_versions(&mut t);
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
        app.note(its, v.project_id);
    }
    app.emit(v.project_id, Event::ViewUpdated { view: v.clone() });
    Ok(v)
}

pub(crate) fn list(
    app: &App,
    project_id: ProjectId,
    seen: &mut Seen,
) -> Result<Vec<View>, RpcError> {
    let written = app.view_changes();
    let views = app.store.list_views(project_id).map_err(internal)?;
    for v in &views {
        seen.insert(v.id, written.get(&v.id).copied().unwrap_or(0));
    }
    Ok(views)
}

pub(crate) fn get(app: &App, id: ViewId, seen: &mut Seen) -> Result<View, RpcError> {
    let written = app.view_changes();
    let view = app.store.get_view(id).map_err(internal)?;
    let view = view.ok_or_else(|| not_found(format!("no view {id}")))?;
    seen.insert(id, written.get(&id).copied().unwrap_or(0));
    Ok(view)
}

pub(crate) fn delete(app: &App, id: ViewId) -> Result<(), RpcError> {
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

pub(crate) fn restore(app: &App, id: ViewId, seen: &mut Seen) -> Result<View, RpcError> {
    let written = app.view_changes();
    let restored = app.store.restore_view(id).map_err(internal)?;
    let v = app
        .store
        .get_view(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no view {id}")))?;
    seen.insert(id, written.get(&id).copied().unwrap_or(0));
    if restored {
        app.emit(v.project_id, Event::ViewUpdated { view: v.clone() });
    }
    Ok(v)
}

pub(crate) fn announce_calls(app: &App, project_id: ProjectId, nodes: &HashSet<NodeId>) {
    match app.store.cards_showing(nodes) {
        Ok(cards) => announce(app, cards),
        Err(e) => could_not_read(project_id, &e),
    }
}

pub(crate) fn announce_plan(app: &App, project_id: ProjectId, node: NodeId) {
    match app.store.views_with_the_plan_of(project_id, node) {
        Ok(views) => announce(app, views),
        Err(e) => could_not_read(project_id, &e),
    }
}

pub(crate) fn note_rewritten(app: &App, views: &[ViewId]) {
    for &id in views {
        match app.store.get_view(id) {
            Ok(Some(view)) => app.note(Thing::of(Kind::Item, id), view.project_id),
            Ok(None) => {}
            Err(_) => app.lose_places(),
        }
    }
}

pub(crate) fn announce(app: &App, views: impl IntoIterator<Item = ViewId>) {
    for id in views {
        let _order = app.view_changes();
        match app.store.get_view(id) {
            Ok(Some(view)) => app.emit(view.project_id, Event::ViewUpdated { view }),
            Ok(None) => {}
            Err(e) => eprintln!("clerse-daemon: could not read View {id}: {e}"),
        }
    }
}

fn could_not_read(project_id: ProjectId, e: &rusqlite::Error) {
    eprintln!("clerse-daemon: could not read the Views of workspace {project_id}: {e}");
}

pub(crate) fn agent_over(app: &App, node: &Node) {
    if node.content.agent_id.is_some() && node.status != NodeStatus::Streaming {
        announce_calls(app, node.project_id, &HashSet::from([node.id]));
    }
}

pub(crate) type Linked = Vec<(ViewId, AttachmentInput)>;

pub(crate) fn linked_context(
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
        for view in left_out.remove(&s.id).unwrap_or_default() {
            sent.entry(view).or_insert(None);
        }
        let read_here = |v: &&View| v.item.kind == ViewKind::File && v.item.node_id == Some(s.id);
        for v in views.iter().filter(read_here) {
            sent.entry(v.id).or_insert(None);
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
        let last = sent.get(&v.id).and_then(Option::as_ref);
        if last.is_none() && is_as_written(app, &v, chain)? {
            continue;
        }
        let same = |sent: &AttachmentInput, now: &AttachmentInput| match v.item.kind {
            ViewKind::Figure => sent.data == now.data,
            _ => sent == now,
        };
        if let Some(a) = render(app, &v, chain, recv_window)?
            && !last.is_some_and(|sent| same(sent, &a))
        {
            out.push((v.id, a));
        }
    }
    Ok(out)
}

#[derive(Default)]
pub(crate) struct Again {
    pub brought: Vec<ViewId>,
    pub linked: Linked,
    pub unread: Vec<LeftOutView>,
}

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

fn has_text_of_its_own(t: &ViewItem) -> bool {
    match t.kind {
        ViewKind::Figure => true,
        ViewKind::File => t.text.is_some(),
        _ => false,
    }
}

fn is_as_written(app: &App, v: &View, chain: &[Step]) -> Result<bool, RpcError> {
    let made_at = (v.item.node_id).filter(|n| chain.iter().any(|step| step.id == *n));
    let Some(made_at) = made_at.filter(|_| has_text_of_its_own(&v.item)) else {
        return Ok(false);
    };
    let Some(reply) = app.store.get_node(made_at).map_err(internal)? else {
        return Ok(false);
    };
    if v.item.kind == ViewKind::Figure {
        return Ok(v.item.is_as_written(&reply.content));
    }
    let (Some(text), Some(read)) = (&v.item.text, last_read_in(&reply.content, &v.item)) else {
        return Ok(false);
    };
    let whole = match read.has_more {
        true => app.store.output(made_at, &read.id).map_err(internal)?,
        false => None,
    };
    let read = whole.map(|w| w.text).or_else(|| read.result.clone());
    Ok(read.is_some_and(|read| is_whole_file(&read, text)))
}

fn render(
    app: &App,
    v: &View,
    chain: &[Step],
    recv_window: Option<NodeId>,
) -> Result<Option<AttachmentInput>, RpcError> {
    let t = &v.item;
    let in_chain = |n: NodeId| chain.iter().any(|c| c.id == n);
    if !has_text_of_its_own(t) && t.node_id.is_some_and(in_chain) {
        return Ok(None);
    }
    if t.kind == ViewKind::Progress
        && let Some(n) = t.node_id.or(v.node_id)
        && (in_chain(n)
            || recv_window.is_some()
                && app.store.window_head(n).map_err(internal)? == recv_window
                && !is_hidden(app, Some(n))?)
    {
        return Ok(None);
    }
    let name = name_of(v);
    let note = |data: String| AttachmentInput {
        kind: AttachmentKind::Note,
        name: name.clone(),
        media_type: None,
        data: truncate(data, MAX_TEXT_BYTES as usize),
        upload: None,
    };
    Ok(match t.kind {
        ViewKind::Unknown => None,
        ViewKind::Note | ViewKind::List | ViewKind::Figure => {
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
                    upload: None,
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
                upload: None,
            })
        }
    })
}

fn progress_text(app: &App, v: &View) -> Result<Option<String>, RpcError> {
    let t = &v.item;
    let mut parts = Vec::new();
    let tasks = match v.node_id {
        Some(node) if t.node_id.is_none() && !is_hidden(app, Some(node))? => {
            let newest = app.store.newest_reply_in_chat(node).map_err(internal)?;
            let plan = app.store.plan_at(newest).map_err(internal)?;
            plan.map_or_default(|(tasks, _)| tasks)
        }
        _ => v.plan.clone(),
    };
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
