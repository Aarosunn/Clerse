//! Views (V010-SPEC 4, ADR 0011): floating windows with tabs, stored so the collection panel
//! survives restarts. Clients create and change them; delete is soft (undo).

use crate::App;
use crate::drivers::claude::{
    IMAGE_TYPES, MAX_IMAGE_BYTES, MAX_TEXT_BYTES, bad_request, base64_len, internal, not_found,
    truncate,
};
use clerse_protocol::{
    AttachmentInput, AttachmentKind, Event, Node, NodeId, NodeStatus, ProjectId, Role, RpcError,
    View, ViewId, ViewKind, ViewState, ViewTab,
};
use std::collections::HashMap;

const MAX_TABS: usize = 32;
const MAX_TITLE: usize = 200;

/// A node of `project` that is not in a deleted branch.
fn check_node(app: &App, project: ProjectId, id: NodeId) -> Result<(), RpcError> {
    match app.store.get_node(id).map_err(internal)? {
        Some(n) if n.project_id == project => crate::drivers::claude::not_hidden(app, id),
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

fn check_tabs(app: &App, project: ProjectId, tabs: &[ViewTab]) -> Result<(), RpcError> {
    if tabs.len() > MAX_TABS {
        return Err(bad_request(format!("at most {MAX_TABS} tabs per View")));
    }
    for t in tabs {
        if t.kind == ViewKind::Unknown {
            return Err(bad_request(
                "tab kind must be diff, file, output, note, image or progress",
            ));
        }
        if t.title.chars().count() > MAX_TITLE || t.title.chars().any(char::is_control) {
            return Err(bad_request(format!(
                "tab title: at most {MAX_TITLE} characters, no control characters"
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
            if !t
                .media_type
                .as_deref()
                .is_some_and(|m| IMAGE_TYPES.contains(&m))
            {
                return Err(bad_request(format!(
                    "{}: media_type must be one of {}",
                    t.title,
                    IMAGE_TYPES.join(", ")
                )));
            }
            if !base64_len(d).is_some_and(|n| n > 0 && n <= MAX_IMAGE_BYTES) {
                return Err(bad_request(format!(
                    "{}: image data must be base64, at most {MAX_IMAGE_BYTES} bytes",
                    t.title
                )));
            }
        }
        if let Some(n) = t.node_id {
            check_node(app, project, n)?;
        }
    }
    Ok(())
}

/// `view.create`.
pub fn create(
    app: &App,
    project_id: ProjectId,
    node_id: Option<NodeId>,
    linked_id: Option<NodeId>,
    state: ViewState,
    tabs: Vec<ViewTab>,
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
    check_tabs(app, project_id, &tabs)?;
    let v = app
        .store
        .insert_view(project_id, node_id, linked_id, state, tabs)
        .map_err(internal)?;
    app.emit(project_id, Event::ViewUpdated { view: v.clone() });
    Ok(v)
}

/// `view.update`: sets what is given.
pub fn update(
    app: &App,
    id: ViewId,
    state: Option<ViewState>,
    tabs: Option<Vec<ViewTab>>,
    linked_id: Option<NodeId>,
    unlink: bool,
) -> Result<View, RpcError> {
    if unlink && linked_id.is_some() {
        return Err(bad_request("give linked_id or unlink, not both"));
    }
    let mut v = app
        .store
        .get_view(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no view {id}")))?;
    if let Some(s) = state {
        check_state(s)?;
        v.state = s;
    }
    if let Some(t) = tabs {
        check_tabs(app, v.project_id, &t)?;
        v.tabs = t;
    }
    if let Some(n) = linked_id {
        check_node(app, v.project_id, n)?;
        v.linked_id = Some(n);
    }
    if unlink {
        v.linked_id = None;
    }
    // ponytail: read-change-write without a lock; two clients editing one View at once: last wins.
    app.store.save_view(&mut v).map_err(internal)?;
    app.emit(v.project_id, Event::ViewUpdated { view: v.clone() });
    Ok(v)
}

/// `view.delete`: soft.
pub fn delete(app: &App, id: ViewId) -> Result<(), RpcError> {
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

/// What linked Views add to a message (V010-SPEC 4 "Link"): every tab of a View linked to one of
/// `windows` (the chat/branch nodes on the new message's path) whose rendering differs from what
/// `chain` last sent for that tab, read back from the chain's own attachments. So a fork from
/// before a View was sent gets it again, an unchanged tab is sent once, and editing one tab does
/// not re-send the others. Unlinked Views send nothing.
pub fn linked_context(
    app: &App,
    project_id: ProjectId,
    windows: &[NodeId],
    chain: &[Node],
) -> Result<Vec<(ViewId, AttachmentInput)>, RpcError> {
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
    // A tab is known by (View, tab title): the newest send with that title wins.
    // ponytail: two tabs with one title share a key; editing one re-sends the other once.
    // ponytail: one query per user node of the chain. Ceiling: very long chains; index by
    // (view_id, node) if it ever shows.
    let mut sent: HashMap<(ViewId, String), Vec<AttachmentInput>> = HashMap::new();
    // A message whose reply failed or was stopped never reached Claude's session (its rows are
    // written before the process starts): its attachments do not count as sent (review-p4).
    let answered = |i: usize| {
        chain
            .get(i + 1)
            .is_some_and(|r| r.status != NodeStatus::Error)
    };
    let users = chain.iter().enumerate().rev();
    for (_, n) in users.filter(|&(i, n)| n.role == Role::User && answered(i)) {
        let ids: Vec<_> = n.content.attachments.iter().map(|a| a.id).collect();
        if ids.is_empty() {
            continue;
        }
        let mut here: HashMap<(ViewId, String), Vec<AttachmentInput>> = HashMap::new();
        for (v, a) in app.store.view_attachments(&ids).map_err(internal)? {
            here.entry((v, a.name.clone())).or_default().push(a);
        }
        for (k, atts) in here {
            sent.entry(k).or_insert(atts);
        }
    }
    let mut out = vec![];
    for v in views {
        for a in render(app, &v) {
            if !sent
                .get(&(v.id, a.name.clone()))
                .is_some_and(|s| s.contains(&a))
            {
                out.push((v.id, a));
            }
        }
    }
    Ok(out)
}

/// A View as attachments, one per tab. Progress tabs send nothing (the plan is Claude's own);
/// a tab whose tool call is gone and a blank note are left out.
fn render(app: &App, v: &View) -> Vec<AttachmentInput> {
    render_with(v, |t| tool_text(app, t))
}

/// [`render`] with the DAG lookup of a Claude-made tab's text passed in.
fn render_with(v: &View, tool_text: impl Fn(&ViewTab) -> Option<String>) -> Vec<AttachmentInput> {
    let mut out = vec![];
    for t in &v.tabs {
        let name = if t.title.trim().is_empty() {
            format!("View {}", v.id)
        } else {
            t.title.clone()
        };
        let a = match t.kind {
            ViewKind::Progress | ViewKind::Unknown => None,
            // A note nobody has written in yet (the Add menu makes it empty) has nothing to send.
            ViewKind::Note if t.text.as_deref().is_none_or(|x| x.trim().is_empty()) => None,
            ViewKind::Image => t.data.clone().map(|data| AttachmentInput {
                kind: AttachmentKind::Image,
                name,
                media_type: t.media_type.clone(),
                data,
            }),
            kind => t
                .text
                .clone()
                .or_else(|| tool_text(t))
                .map(|text| AttachmentInput {
                    kind: match kind {
                        ViewKind::Diff => AttachmentKind::Diff,
                        ViewKind::Note => AttachmentKind::Note,
                        _ => AttachmentKind::File,
                    },
                    name,
                    media_type: None,
                    data: truncate(text, MAX_TEXT_BYTES as usize),
                }),
        };
        out.extend(a);
    }
    out
}

/// A Claude-made tab's content from its tool call in the DAG: a diff's input (the edit), else
/// the result (or the written `content`).
fn tool_text(app: &App, t: &ViewTab) -> Option<String> {
    let node = app.store.get_node(t.node_id?).ok()??;
    let tool = node
        .content
        .tools
        .into_iter()
        .find(|x| Some(&x.id) == t.tool_use_id.as_ref())?;
    match t.kind {
        ViewKind::Diff => serde_json::to_string_pretty(&tool.input).ok(),
        _ => tool
            .result
            .or_else(|| tool.input["content"].as_str().map(str::to_owned)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(kind: ViewKind, text: Option<&str>) -> ViewTab {
        ViewTab {
            kind,
            title: "t".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: text.map(str::to_owned),
            media_type: None,
            data: None,
        }
    }

    fn view(tabs: Vec<ViewTab>) -> View {
        View {
            id: 1,
            project_id: 1,
            node_id: None,
            linked_id: None,
            state: ViewState::Open,
            tabs,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn a_blank_note_is_not_rendered_but_a_written_one_is() {
        let none = |_: &ViewTab| None;
        for blank in [None, Some(""), Some("  \n")] {
            let v = view(vec![tab(ViewKind::Note, blank)]);
            assert!(render_with(&v, none).is_empty(), "{blank:?}");
        }
        let v = view(vec![tab(ViewKind::Note, Some("try x"))]);
        let out = render_with(&v, none);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].kind, AttachmentKind::Note);
        assert_eq!(out[0].data, "try x");
    }
}
