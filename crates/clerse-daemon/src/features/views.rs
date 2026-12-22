//! Views (ADR 0011): cards holding one item each, stored so the Views list
//! survives restarts. Clients create and change them; delete is soft (undo).

use crate::App;
use crate::data::store::Step;
use crate::drivers::claude::truncate;
use crate::errors::{bad_request, internal, not_found};
use crate::features::attachments::{MAX_TEXT_BYTES, check_image_data};
use clerse_protocol::{
    AttachmentInput, AttachmentKind, Event, NodeId, NodeStatus, ProjectId, Role, RpcError,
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

/// The replies `nodes` were just hidden or brought back (`node.delete`, `node.restore`): tell
/// clients what the cards made from their tool calls hold now ([`View::call`]). What was asked is
/// done by then, so Views that cannot be read are no reason to refuse it.
pub(crate) fn announce_calls(app: &App, project_id: ProjectId, nodes: &HashSet<NodeId>) {
    let views = app.store.list_views(project_id).unwrap_or_else(|e| {
        eprintln!("clerse-daemon: could not read the Views of workspace {project_id}: {e}");
        vec![]
    });
    for view in views {
        let made_there = view.item.node_id.is_some_and(|n| nodes.contains(&n));
        if made_there && view.item.tool_use_id.is_some() {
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
    // written before the process starts): its attachments do not count as sent (review-p4).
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
    let recv_window = windows
        .last()
        .copied()
        .or_else(|| chain.last().map(|n| n.id))
        .and_then(|id| app.store.window_head(id).ok().flatten());
    let mut out = vec![];
    for v in views {
        if let Some(a) = render(app, &v, chain, recv_window)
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
) -> Option<AttachmentInput> {
    let t = &v.item;
    if t.node_id.is_some_and(|n| chain.iter().any(|c| c.id == n)) {
        return None;
    }
    if t.kind == ViewKind::Progress
        && t.node_id.or(v.node_id).is_some_and(|n| {
            chain.iter().any(|c| c.id == n)
                || recv_window.is_some_and(|w| app.store.window_head(n).ok().flatten() == Some(w))
        })
    {
        return None;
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
    match t.kind {
        ViewKind::Unknown => None,
        // A note nobody has written in yet (the Add menu makes it empty) has nothing to send.
        ViewKind::Note | ViewKind::List => {
            t.text.clone().filter(|x| !x.trim().is_empty()).map(note)
        }
        ViewKind::Progress => progress_text(app, v).map(note),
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
        kind @ (ViewKind::Diff | ViewKind::File | ViewKind::Output) => t
            .text
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| tool_text(app, t).filter(|s| !s.is_empty()))
            .map(|text| AttachmentInput {
                kind: if kind == ViewKind::Diff {
                    AttachmentKind::Diff
                } else {
                    AttachmentKind::File
                },
                name,
                media_type: None,
                data: truncate(text, MAX_TEXT_BYTES as usize),
            }),
    }
}

/// The progress card's content: the originating chat's current plan items (if any) plus the
/// user's own checklist steps in its text. Returns `None` when neither has anything.
fn progress_text(app: &App, v: &View) -> Option<String> {
    let t = &v.item;
    let mut parts = Vec::new();
    let plan_node = t.node_id.or(v.node_id);
    if let Some(node) = plan_node
        && !app.store.is_hidden(node).ok().unwrap_or(true)
    {
        let tip = app.store.line_tip(node).ok().flatten().unwrap_or(node);
        if let Some((tasks, _)) = app.store.plan_at(tip).ok().flatten() {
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
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

/// A Claude-made item's content from its tool call in the DAG: the inputs of the edits its diff
/// shows ([`clerse_protocol::NodeContent::diff_of`]), else the result (or the written `content`).
/// Returns `None` when the node is missing or soft-deleted.
fn tool_text(app: &App, t: &ViewItem) -> Option<String> {
    let node_id = t.node_id?;
    if app.store.is_hidden(node_id).ok().unwrap_or(true) {
        return None;
    }
    let node = app.store.get_node(node_id).ok()??;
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
mod tests {
    use clerse_protocol::Node;

    /// What [`Store::path`] gives of these messages.
    fn steps(chain: &[Node]) -> Vec<Step> {
        (chain.iter())
            .map(|n| Step {
                id: n.id,
                first: n.content.resend_of.unwrap_or(n.id),
                role: n.role,
                status: n.status,
                account_id: n.account_id,
                session_epoch: n.content.session_epoch,
                has_session: n.claude_session_id.is_some(),
            })
            .collect()
    }

    use super::*;
    use crate::data::store::Store;
    use clerse_protocol::{NodeContent, PlanTask, TaskStatus, ToolCall};
    use serde_json::json;

    struct Fixture {
        _dir: tempfile::TempDir,
        app: std::sync::Arc<App>,
        pid: ProjectId,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("clerse.db")).unwrap();
            let proj = store.add_project("/tmp/views-test", "demo").unwrap();
            let app = App::for_test(store);
            Self {
                _dir: dir,
                app,
                pid: proj.id,
            }
        }

        fn node(&self, parent: Option<NodeId>, role: Role, content: NodeContent) -> Node {
            self.app
                .store
                .insert_node(self.pid, parent, role, NodeStatus::Done, content)
                .unwrap()
        }

        /// Simulate sending a turn from `parent` (recording whatever `linked_context` returns on
        /// the new user node) and returning `(sent_attachments, user_node, assistant_node)`.
        fn send_turn(
            &self,
            chain: &[Node],
            epoch_chain: &[Node],
        ) -> (Vec<(ViewId, AttachmentInput)>, Node, Node) {
            let windows: Vec<NodeId> = chain.iter().map(|n| n.id).collect();
            let linked =
                linked_context(&self.app, self.pid, &windows, &steps(epoch_chain)).unwrap();
            let mut refs = Vec::new();
            for (view_id, a) in &linked {
                refs.push(
                    self.app
                        .store
                        .insert_attachment(self.pid, a, a.data.len() as u64, Some(*view_id))
                        .unwrap(),
                );
            }
            let parent = chain.last().map(|n| n.id);
            let u = self.node(
                parent,
                Role::User,
                NodeContent {
                    text: "msg".into(),
                    attachments: refs,
                    ..Default::default()
                },
            );
            let a = self.node(Some(u.id), Role::Assistant, NodeContent::default());
            (linked, u, a)
        }
    }

    fn link(to: NodeId) -> Patch {
        Patch {
            linked_id: Some(to),
            ..Patch::default()
        }
    }

    fn set_item(item: ViewItem) -> Patch {
        Patch {
            item: Some(item),
            ..Patch::default()
        }
    }

    fn note_item(title: &str, text: Option<&str>) -> ViewItem {
        ViewItem {
            kind: ViewKind::Note,
            title: title.into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: text.map(str::to_owned),
            media_type: None,
            data: None,
        }
    }

    #[test]
    fn self_made_tab_is_skipped_on_own_chain_sent_on_other_chat_and_after_clear() {
        let f = Fixture::new();
        let root1 = f.node(None, Role::User, NodeContent::default());
        let tool = ToolCall {
            id: "toolu_1".into(),
            name: "Bash".into(),
            input: json!({"command": "ls"}),
            result: Some("Cargo.toml\nsrc".into()),
            ..Default::default()
        };
        let a1 = f.node(
            Some(root1.id),
            Role::Assistant,
            NodeContent {
                tools: vec![tool],
                ..Default::default()
            },
        );
        let root2 = f.node(None, Role::User, NodeContent::default());
        let b1 = f.node(Some(root2.id), Role::Assistant, NodeContent::default());

        let tool_tab = ViewItem {
            kind: ViewKind::Output,
            title: "ls".into(),
            node_id: Some(a1.id),
            tool_use_id: Some("toolu_1".into()),
            path: None,
            text: None,
            media_type: None,
            data: None,
        };
        let views = [tool_tab, note_item("idea", Some("keep me"))].map(|item| {
            create(
                &f.app,
                f.pid,
                Some(a1.id),
                Some(root1.id),
                ViewState::Open,
                item,
            )
            .unwrap()
        });

        // Chat 1 itself made `a1`: its tool tab is skipped, while the user note tab is sent.
        let chain1 = vec![root1.clone(), a1.clone()];
        let out = linked_context(&f.app, f.pid, &[root1.id, a1.id], &steps(&chain1)).unwrap();
        let names: Vec<_> = out.iter().map(|(_, a)| a.name.as_str()).collect();
        assert_eq!(names, ["idea"]);

        // After `/clear`, `epoch_chain` is empty while `windows` still holds `root1`: the fresh
        // session does not have `a1`, so both tabs go.
        let after_clear = linked_context(&f.app, f.pid, &[root1.id, a1.id], &[]).unwrap();
        let names: Vec<_> = after_clear.iter().map(|(_, a)| a.name.as_str()).collect();
        assert_eq!(names, ["ls", "idea"]);

        // Re-link to Chat 2: Chat 2 did not make `a1`, so it receives both tabs.
        for v in &views {
            update(&f.app, v.id, link(root2.id)).unwrap();
        }
        let chain2 = vec![root2.clone(), b1.clone()];
        let out2 = linked_context(&f.app, f.pid, &[root2.id, b1.id], &steps(&chain2)).unwrap();
        let names: Vec<_> = out2.iter().map(|(_, a)| a.name.as_str()).collect();
        assert_eq!(names, ["ls", "idea"]);
        assert_eq!(out2[0].1.data, "Cargo.toml\nsrc");
    }

    #[test]
    fn progress_item_signature_includes_plan_items_and_user_items() {
        let f = Fixture::new();
        let root1 = f.node(None, Role::User, NodeContent::default());
        let a1 = f.node(Some(root1.id), Role::Assistant, NodeContent::default());
        let root2 = f.node(None, Role::User, NodeContent::default());
        let b1 = f.node(Some(root2.id), Role::Assistant, NodeContent::default());

        let progress_item = |text: Option<&str>| ViewItem {
            kind: ViewKind::Progress,
            title: "progress".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: text.map(str::to_owned),
            media_type: None,
            data: None,
        };
        let v = create(
            &f.app,
            f.pid,
            Some(a1.id),
            Some(root2.id),
            ViewState::Open,
            progress_item(Some("")),
        )
        .unwrap();

        // No plan items and blank text: empty Progress tab is skipped.
        let mut chain2 = vec![root2.clone(), b1.clone()];
        assert!(
            linked_context(&f.app, f.pid, &[root2.id, b1.id], &steps(&chain2))
                .unwrap()
                .is_empty()
        );

        // Chat 1 gets a plan: Chat 2 now receives the Progress tab once.
        f.app
            .store
            .update_plan(a1.id, |tasks, _| {
                tasks.push(PlanTask {
                    id: "1".into(),
                    subject: "Write tests".into(),
                    description: String::new(),
                    active_form: None,
                    status: TaskStatus::Pending,
                });
                true
            })
            .unwrap();
        let (sent1, u2, a2) = f.send_turn(&chain2, &chain2);
        assert_eq!(sent1.len(), 1);
        assert_eq!(sent1[0].1.kind, AttachmentKind::Note);
        assert!(
            sent1[0].1.data.contains("Write tests"),
            "{}",
            sent1[0].1.data
        );
        assert!(sent1[0].1.data.contains("[ ]"), "{}", sent1[0].1.data);
        chain2.extend([u2, a2]);

        // Unchanged plan: not resent.
        let (sent2, u3, a3) = f.send_turn(&chain2, &chain2);
        assert!(sent2.is_empty());
        chain2.extend([u3, a3]);

        // Plan item status changes Pending -> Completed: resent once.
        f.app
            .store
            .update_plan(a1.id, |tasks, _| {
                tasks[0].status = TaskStatus::Completed;
                true
            })
            .unwrap();
        let (sent3, u4, a4) = f.send_turn(&chain2, &chain2);
        assert_eq!(sent3.len(), 1);
        assert!(sent3[0].1.data.contains("[x]"), "{}", sent3[0].1.data);
        chain2.extend([u4, a4]);

        // Still unchanged after that send: not resent.
        let (sent4, u5, a5) = f.send_turn(&chain2, &chain2);
        assert!(sent4.is_empty());
        chain2.extend([u5, a5]);

        // User adds an own item in `t.text`: resent once, then suppressed.
        update(
            &f.app,
            v.id,
            set_item(progress_item(Some("- [ ] check edge case\n"))),
        )
        .unwrap();
        let (sent5, u6, a6) = f.send_turn(&chain2, &chain2);
        assert_eq!(sent5.len(), 1);
        assert!(
            sent5[0].1.data.contains("check edge case"),
            "{}",
            sent5[0].1.data
        );
        chain2.extend([u6, a6]);
        let (sent6, _, _) = f.send_turn(&chain2, &chain2);
        assert!(sent6.is_empty());
    }

    #[test]
    fn progress_item_is_skipped_on_its_own_chat_and_does_not_fall_back_to_linked_id() {
        let f = Fixture::new();
        let root1 = f.node(None, Role::User, NodeContent::default());
        let a1 = f.node(Some(root1.id), Role::Assistant, NodeContent::default());
        let root2 = f.node(None, Role::User, NodeContent::default());
        let b1 = f.node(Some(root2.id), Role::Assistant, NodeContent::default());

        f.app
            .store
            .update_plan(a1.id, |tasks, _| {
                tasks.push(PlanTask {
                    id: "1".into(),
                    subject: "Own plan item".into(),
                    description: String::new(),
                    active_form: None,
                    status: TaskStatus::InProgress,
                });
                true
            })
            .unwrap();

        let progress_item = ViewItem {
            kind: ViewKind::Progress,
            title: "progress".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
        };

        // Progress opened from chat 1 (`v.node_id = Some(root1.id)`, `t.node_id = None`),
        // linked to chat 1: chat 1 must NOT receive its own plan as a progress note.
        let v_own = create(
            &f.app,
            f.pid,
            Some(root1.id),
            Some(root1.id),
            ViewState::Open,
            progress_item.clone(),
        )
        .unwrap();

        let chain1 = vec![root1.clone(), a1.clone()];
        let out1 = linked_context(&f.app, f.pid, &[root1.id, a1.id], &steps(&chain1)).unwrap();
        assert!(
            out1.is_empty(),
            "chat 1 should not receive its own Progress tab: {out1:?}"
        );

        // Even after `/clear` (`epoch_chain` empty, `windows` still has `root1`), chat 1's own
        // Progress tab is still owned by chat 1's root and skipped.
        let out_after_clear = linked_context(&f.app, f.pid, &[root1.id, a1.id], &[]).unwrap();
        assert!(
            out_after_clear.is_empty(),
            "chat 1 should not receive its own Progress tab after clear: {out_after_clear:?}"
        );

        // Re-linking that same Progress View to chat 2 DOES send chat 1's plan to chat 2.
        update(&f.app, v_own.id, link(root2.id)).unwrap();
        let chain2 = vec![root2.clone(), b1.clone()];
        let out2 = linked_context(&f.app, f.pid, &[root2.id, b1.id], &steps(&chain2)).unwrap();
        assert_eq!(out2.len(), 1);
        assert!(out2[0].1.data.contains("Own plan item"));

        // A Progress View with neither `t.node_id` nor `v.node_id` linked to chat 1 must not
        // fall back to `v.linked_id` and pull chat 1's own plan.
        create(
            &f.app,
            f.pid,
            None,
            Some(root1.id),
            ViewState::Open,
            progress_item,
        )
        .unwrap();
        let out_unowned =
            linked_context(&f.app, f.pid, &[root1.id, a1.id], &steps(&chain1)).unwrap();
        assert!(
            out_unowned.is_empty(),
            "unowned Progress tab must not fall back to linked_id: {out_unowned:?}"
        );
    }

    #[test]
    fn empty_tabs_and_deleted_tool_tabs_are_skipped() {
        let f = Fixture::new();
        let root1 = f.node(None, Role::User, NodeContent::default());
        let tool = ToolCall {
            id: "toolu_del".into(),
            name: "Read".into(),
            input: json!({"file_path": "a.rs"}),
            result: Some("fn main() {}".into()),
            ..Default::default()
        };
        let a1 = f.node(
            Some(root1.id),
            Role::Assistant,
            NodeContent {
                tools: vec![tool],
                ..Default::default()
            },
        );
        let root2 = f.node(None, Role::User, NodeContent::default());
        let b1 = f.node(Some(root2.id), Role::Assistant, NodeContent::default());

        let items = [
            note_item("blank-note", Some("  \n")),
            note_item("none-note", None),
            ViewItem {
                kind: ViewKind::File,
                title: "empty-file-none".into(),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: None,
                media_type: None,
                data: None,
            },
            ViewItem {
                kind: ViewKind::File,
                title: "empty-file-str".into(),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: Some(String::new()),
                media_type: None,
                data: None,
            },
            ViewItem {
                kind: ViewKind::Image,
                title: "empty-image".into(),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: None,
                media_type: None,
                data: None,
            },
            ViewItem {
                kind: ViewKind::File,
                title: "deleted-tool".into(),
                node_id: Some(a1.id),
                tool_use_id: Some("toolu_del".into()),
                path: None,
                text: None,
                media_type: None,
                data: None,
            },
            ViewItem {
                kind: ViewKind::File,
                title: "real.rs".into(),
                node_id: None,
                tool_use_id: None,
                path: Some("real.rs".into()),
                text: Some("pub fn ok() {}".into()),
                media_type: None,
                data: None,
            },
        ];
        for item in items {
            create(
                &f.app,
                f.pid,
                Some(root2.id),
                Some(root2.id),
                ViewState::Open,
                item,
            )
            .unwrap();
        }

        // Soft-delete `a1` so the tool tab points at a deleted branch.
        f.app.store.soft_delete_node(a1.id).unwrap();

        let chain2 = vec![root2.clone(), b1.clone()];
        let out = linked_context(&f.app, f.pid, &[root2.id, b1.id], &steps(&chain2)).unwrap();
        let names: Vec<_> = out.iter().map(|(_, a)| a.name.as_str()).collect();
        assert_eq!(names, ["real.rs"]);
    }

    #[test]
    fn branch_only_link_is_not_sent_to_main_or_sibling_branch() {
        let f = Fixture::new();
        let root = f.node(None, Role::User, NodeContent::default());
        let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
        let main_u = f.node(Some(a1.id), Role::User, NodeContent::default());
        let main_a = f.node(Some(main_u.id), Role::Assistant, NodeContent::default());
        let br_b_u = f.node(Some(a1.id), Role::User, NodeContent::default());
        let br_b_a = f.node(Some(br_b_u.id), Role::Assistant, NodeContent::default());
        let br_c_u = f.node(Some(a1.id), Role::User, NodeContent::default());
        let br_c_a = f.node(Some(br_c_u.id), Role::Assistant, NodeContent::default());

        // Linked only to branch B (`br_b_u`).
        create(
            &f.app,
            f.pid,
            Some(br_b_a.id),
            Some(br_b_u.id),
            ViewState::Open,
            note_item("branch-note", Some("only for B")),
        )
        .unwrap();
        // Owned by branch B but unlinked (`linked_id: None`).
        create(
            &f.app,
            f.pid,
            Some(br_b_a.id),
            None,
            ViewState::Open,
            note_item("unlinked-branch-note", Some("for nobody")),
        )
        .unwrap();

        let main_chain = vec![root.clone(), a1.clone(), main_u, main_a];
        let main_wins: Vec<_> = main_chain.iter().map(|n| n.id).collect();
        assert!(
            linked_context(&f.app, f.pid, &main_wins, &steps(&main_chain))
                .unwrap()
                .is_empty()
        );

        let br_c_chain = vec![root.clone(), a1.clone(), br_c_u, br_c_a];
        let br_c_wins: Vec<_> = br_c_chain.iter().map(|n| n.id).collect();
        assert!(
            linked_context(&f.app, f.pid, &br_c_wins, &steps(&br_c_chain))
                .unwrap()
                .is_empty()
        );

        let br_b_chain = vec![root, a1, br_b_u, br_b_a];
        let br_b_wins: Vec<_> = br_b_chain.iter().map(|n| n.id).collect();
        let out_b = linked_context(&f.app, f.pid, &br_b_wins, &steps(&br_b_chain)).unwrap();
        let names: Vec<_> = out_b.iter().map(|(_, a)| a.name.as_str()).collect();
        assert_eq!(names, ["branch-note"]);
    }

    #[test]
    fn changed_tab_is_resent_once_and_seen_state_survives_unlink_relink() {
        let f = Fixture::new();
        let root = f.node(None, Role::User, NodeContent::default());
        let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
        let v = create(
            &f.app,
            f.pid,
            Some(a1.id),
            Some(root.id),
            ViewState::Open,
            note_item("idea", Some("v1")),
        )
        .unwrap();

        let mut chain = vec![root.clone(), a1];
        let (sent1, u2, a2) = f.send_turn(&chain, &chain);
        assert_eq!(sent1.len(), 1);
        assert_eq!(sent1[0].1.data, "v1");
        chain.extend([u2, a2]);

        // Unlink and re-link without changing: still seen, not resent.
        update(
            &f.app,
            v.id,
            Patch {
                unlink: true,
                ..Patch::default()
            },
        )
        .unwrap();
        update(&f.app, v.id, link(root.id)).unwrap();
        let (sent2, u3, a3) = f.send_turn(&chain, &chain);
        assert!(sent2.is_empty());
        chain.extend([u3, a3]);

        // Edit text -> resent once, then not resent on the following turn.
        update(&f.app, v.id, set_item(note_item("idea", Some("v2")))).unwrap();
        let (sent3, u4, a4) = f.send_turn(&chain, &chain);
        assert_eq!(sent3.len(), 1);
        assert_eq!(sent3[0].1.data, "v2");
        chain.extend([u4, a4]);

        let (sent4, u5, a5) = f.send_turn(&chain, &chain);
        assert!(sent4.is_empty());
        chain.extend([u5, a5]);

        // Revert back to "v1": differs from newest sent ("v2"), so resent once.
        update(&f.app, v.id, set_item(note_item("idea", Some("v1")))).unwrap();
        let (sent5, u6, a6) = f.send_turn(&chain, &chain);
        assert_eq!(sent5.len(), 1);
        assert_eq!(sent5[0].1.data, "v1");
        chain.extend([u6, a6]);

        let (sent6, _, _) = f.send_turn(&chain, &chain);
        assert!(sent6.is_empty());
    }

    #[test]
    fn branch_window_progress_item_linked_to_main_window_is_sent_to_main() {
        let f = Fixture::new();
        let root = f.node(None, Role::User, NodeContent::default());
        let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
        let main_u = f.node(Some(a1.id), Role::User, NodeContent::default());
        let main_a = f.node(Some(main_u.id), Role::Assistant, NodeContent::default());
        let br_b_u = f.node(Some(a1.id), Role::User, NodeContent::default());
        let br_b_a = f.node(Some(br_b_u.id), Role::Assistant, NodeContent::default());

        f.app
            .store
            .update_plan(br_b_a.id, |tasks, _| {
                tasks.push(PlanTask {
                    id: "1".into(),
                    subject: "Branch B plan item".into(),
                    description: String::new(),
                    active_form: None,
                    status: TaskStatus::InProgress,
                });
                true
            })
            .unwrap();

        let progress_item = ViewItem {
            kind: ViewKind::Progress,
            title: "branch-progress".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
        };

        // Branch B's Progress View linked to the main window (`root.id`).
        create(
            &f.app,
            f.pid,
            Some(br_b_a.id),
            Some(root.id),
            ViewState::Open,
            progress_item,
        )
        .unwrap();

        let main_chain = vec![root.clone(), a1.clone(), main_u, main_a];
        let main_wins: Vec<_> = main_chain.iter().map(|n| n.id).collect();
        let out_main = linked_context(&f.app, f.pid, &main_wins, &steps(&main_chain)).unwrap();
        assert_eq!(out_main.len(), 1);
        assert!(
            out_main[0].1.data.contains("Branch B plan item"),
            "main window must receive branch B's linked Progress tab: {:?}",
            out_main[0].1.data
        );

        // Branch B itself must still self-skip its own Progress card if linked to branch B.
        let br_b_u_id = br_b_u.id;
        let br_b_chain = vec![root, a1, br_b_u, br_b_a];
        let br_b_wins: Vec<_> = br_b_chain.iter().map(|n| n.id).collect();
        let card = f.app.store.list_views(f.pid).unwrap()[0].id;
        update(&f.app, card, link(br_b_u_id)).unwrap();
        let out_b = linked_context(&f.app, f.pid, &br_b_wins, &steps(&br_b_chain)).unwrap();
        assert!(
            out_b.is_empty(),
            "branch B must still skip its own Progress tab: {out_b:?}"
        );
    }

    #[test]
    fn a_draft_branchs_first_turn_receives_the_main_windows_progress_linked_to_it() {
        // R-B3: on a draft branch's first turn the chain ends at the parent reply (the draft is
        // not in it) while `windows` ends at the draft: the receiving window is the draft's.
        let f = Fixture::new();
        let root = f.node(None, Role::User, NodeContent::default());
        let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
        let main_u = f.node(Some(a1.id), Role::User, NodeContent::default());
        let main_a = f.node(Some(main_u.id), Role::Assistant, NodeContent::default());
        let draft = f.node(Some(a1.id), Role::User, NodeContent::default());
        crate::features::mode::mark_window_head(&f.app.store, draft.id, Default::default())
            .unwrap();
        f.app
            .store
            .update_plan(main_a.id, |tasks, _| {
                tasks.push(PlanTask {
                    id: "1".into(),
                    subject: "Main plan item".into(),
                    description: String::new(),
                    active_form: None,
                    status: TaskStatus::InProgress,
                });
                true
            })
            .unwrap();
        // Main's Progress View, linked to the new branch.
        create(
            &f.app,
            f.pid,
            Some(main_a.id),
            Some(draft.id),
            ViewState::Open,
            ViewItem {
                kind: ViewKind::Progress,
                title: "main-progress".into(),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: None,
                media_type: None,
                data: None,
            },
        )
        .unwrap();
        let chain = vec![root.clone(), a1.clone()];
        let windows = [root.id, a1.id, draft.id];
        let out = linked_context(&f.app, f.pid, &windows, &steps(&chain)).unwrap();
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].1.data.contains("Main plan item"), "{:?}", out[0].1);
    }

    /// C1fix: the Add menu makes an empty note; it must not be sent.
    mod blank_note {
        use super::*;

        fn tab(kind: ViewKind, text: Option<&str>) -> ViewItem {
            ViewItem {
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

        fn view(item: ViewItem) -> View {
            View {
                id: 1,
                project_id: 1,
                node_id: None,
                linked_id: None,
                state: ViewState::Open,
                item,
                place: None,
                call: None,
                created_at: 0,
                updated_at: 0,
            }
        }

        #[test]
        fn a_blank_note_is_not_rendered_but_a_written_one_is() {
            let f = Fixture::new();
            for blank in [None, Some(""), Some("  \n")] {
                let v = view(tab(ViewKind::Note, blank));
                assert!(render(&f.app, &v, &[], None).is_none(), "{blank:?}");
            }
            let v = view(tab(ViewKind::Note, Some("try x")));
            let out = render(&f.app, &v, &[], None).unwrap();
            assert_eq!(out.kind, AttachmentKind::Note);
            assert_eq!(out.data, "try x");
        }
    }

    fn file_edit(path: &str, call: &str, a1: NodeId) -> ViewItem {
        ViewItem {
            kind: ViewKind::Diff,
            title: path.rsplit('/').next().unwrap().into(),
            node_id: Some(a1),
            tool_use_id: Some(call.into()),
            path: Some(path.into()),
            text: None,
            media_type: None,
            data: None,
        }
    }

    /// A diff View shows its file's edits of one run, so a chat it is linked to gets them all:
    /// those that applied.
    #[test]
    fn a_linked_diff_sends_every_edit_it_shows() {
        let f = Fixture::new();
        let edit = |id: &str, new: &str, is_error| ToolCall {
            id: id.into(),
            name: "Edit".into(),
            kind: clerse_protocol::ToolKind::Edit,
            input: json!({"file_path": "/p/a.rs", "old_string": "x", "new_string": new}),
            result: Some("ok".into()),
            is_error,
            ..Default::default()
        };
        let root = f.node(None, Role::User, NodeContent::default());
        let tools = vec![
            edit("t1", "one", false),
            edit("t2", "two", true),
            edit("t3", "three", false),
        ];
        let content = NodeContent {
            tools,
            ..Default::default()
        };
        let a1 = f.node(Some(root.id), Role::Assistant, content);
        let text = tool_text(&f.app, &file_edit("/p/a.rs", "t3", a1.id)).unwrap();
        let has = ["one", "two", "three"].map(|s| text.contains(&format!("\"{s}\"")));
        assert_eq!(has, [true, false, true], "{text}");
    }

    #[test]
    fn two_edits_of_one_file_leave_one_view_with_the_newer_diff() {
        let f = Fixture::new();
        let root = f.node(None, Role::User, NodeContent::default());
        let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
        let open = |item: ViewItem| {
            create(&f.app, f.pid, Some(a1.id), None, ViewState::Open, item).unwrap()
        };
        let first = open(file_edit("/p/a.rs", "t1", a1.id));
        let second = open(file_edit("/p/a.rs", "t2", a1.id));
        assert_eq!(second.id, first.id);
        assert_eq!(second.item.tool_use_id.as_deref(), Some("t2"));
        // Another file with the same name is another View.
        let other = open(file_edit("/q/a.rs", "t3", a1.id));
        assert_ne!(other.id, first.id);
        // Asking for the same thing shows a minimised View again; a closed one stays closed.
        let state = |s| Patch {
            state: Some(s),
            ..Patch::default()
        };
        update(&f.app, first.id, state(ViewState::Minimised)).unwrap();
        let back = open(file_edit("/p/a.rs", "t2", a1.id));
        assert_eq!((back.id, back.state), (first.id, ViewState::Open));
        update(&f.app, first.id, state(ViewState::Closed)).unwrap();
        assert_ne!(open(file_edit("/p/a.rs", "t2", a1.id)).id, first.id);
        assert_eq!(f.app.store.list_views(f.pid).unwrap().len(), 3);
    }

    #[test]
    fn a_branch_has_its_own_view_of_a_file_and_notes_never_share_one() {
        let f = Fixture::new();
        let root = f.node(None, Role::User, NodeContent::default());
        let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
        let main_u = f.node(Some(a1.id), Role::User, NodeContent::default());
        let br_u = f.node(Some(a1.id), Role::User, NodeContent::default());
        let open = |at: NodeId, item: ViewItem| {
            create(&f.app, f.pid, Some(at), None, ViewState::Open, item)
                .unwrap()
                .id
        };
        let main = open(main_u.id, file_edit("/p/a.rs", "t1", a1.id));
        assert_ne!(open(br_u.id, file_edit("/p/a.rs", "t1", a1.id)), main);
        let note = || note_item("note", Some(""));
        assert_ne!(open(main_u.id, note()), open(main_u.id, note()));
    }

    #[test]
    fn an_empty_image_view_is_filled_later_and_a_loose_one_can_be_tiled_again() {
        let f = Fixture::new();
        let empty = ViewItem {
            kind: ViewKind::Image,
            ..note_item("image", None)
        };
        let new = || create(&f.app, f.pid, None, None, ViewState::Open, empty.clone()).unwrap();
        let v = new();
        assert_ne!(new().id, v.id, "each empty card is its own");
        let filled = ViewItem {
            media_type: Some("image/png".into()),
            data: Some("aGk=".into()),
            ..empty.clone()
        };
        let v = update(&f.app, v.id, set_item(filled.clone())).unwrap();
        assert_eq!(v.item, filled);
        let place = ViewPlace {
            x: -5.,
            y: 10.,
            w: 460.,
            h: 320.,
        };
        let loose = Patch {
            place: Some(place),
            ..Patch::default()
        };
        update(&f.app, v.id, loose).unwrap();
        assert_eq!(
            f.app.store.get_view(v.id).unwrap().unwrap().place,
            Some(place)
        );
        let flat = Patch {
            place: Some(ViewPlace { w: 0., ..place }),
            ..Patch::default()
        };
        assert!(update(&f.app, v.id, flat).is_err());
        let tile = Patch {
            tile: true,
            ..Patch::default()
        };
        assert_eq!(update(&f.app, v.id, tile).unwrap().place, None);
    }
}
