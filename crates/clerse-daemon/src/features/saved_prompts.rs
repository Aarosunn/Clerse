//! Prompts saved for later (ADR 0039).

use crate::App;
use crate::data::store::{NewAttachment, now_ms};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start::{check_prompt, not_hidden};
use crate::features::agents::refuse_agents_chat;
use crate::features::attachments::{check_attachments, input_of};
use crate::features::mode;
use clerse_protocol::{
    AttachmentInput, AttachmentRef, ErrorCode, Event, Node, NodeId, ProjectId, RpcError,
    SavedPrompt, SavedPromptId,
};
use std::collections::HashSet;

pub(crate) fn list(app: &App, project_id: ProjectId) -> Result<Vec<SavedPrompt>, RpcError> {
    let _order = app.clear_changes();
    let windows = app.store.windows_with_saved_prompts(project_id);
    let mut all = vec![];
    for head in windows.map_err(internal)? {
        all.extend(app.store.saved_prompts(head).map_err(internal)?);
    }
    Ok(all)
}

pub(crate) fn save(
    app: &App,
    node_id: NodeId,
    text: &str,
    attachments: Vec<AttachmentInput>,
) -> Result<SavedPrompt, RpcError> {
    check_prompt(text)?;
    let attachments = sized(attachments)?;
    let _order = app.clear_changes();
    let node = visible(app, node_id)?;
    refuse_agents_chat(&node)?;
    let head = mode::window_head(&app.store, node_id)?;
    let saved = app.store.add_saved_prompt(head, text, &attachments);
    let (id, prompts) = saved.map_err(internal)?;
    announce_change(app, node.project_id, head, prompts, id)
}

pub(crate) fn update(
    app: &App,
    id: SavedPromptId,
    version: u32,
    text: Option<String>,
    attachments: Option<Vec<AttachmentInput>>,
) -> Result<SavedPrompt, RpcError> {
    if let Some(text) = &text {
        check_prompt(text)?;
    }
    let attachments = attachments.map(sized).transpose()?;
    let _order = app.clear_changes();
    let window = window_of(app, id)?;
    let now = at_version(prompts(app, window.id)?, id, version)?;
    let text = text.filter(|text| *text != now.text);
    let attachments = match attachments {
        Some(given) if !are_attached(app, &given, &now.attachments)? => Some(given),
        _ => None,
    };
    if text.is_none() && attachments.is_none() {
        return Ok(now);
    }
    let (text, attachments) = (text.as_deref(), attachments.as_deref());
    let edited = (app.store).edit_saved_prompt(window.id, id, text, attachments);
    let prompts = edited.map_err(internal)?;
    announce_change(app, window.project_id, window.id, prompts, id)
}

pub(crate) fn move_to(app: &App, id: SavedPromptId, to: u32) -> Result<SavedPrompt, RpcError> {
    let _order = app.clear_changes();
    let window = window_of(app, id)?;
    let prompts = prompts(app, window.id)?;
    let there = prompts.get(to as usize).map(|p| p.id);
    let now = one(prompts, id)?;
    let there = there.ok_or_else(|| bad_request(format!("no place {to} in this window")))?;
    if there == id {
        return Ok(now);
    }
    let moved = app.store.move_saved_prompt(window.id, id, there);
    let prompts = moved.map_err(internal)?;
    announce_change(app, window.project_id, window.id, prompts, id)
}

pub(crate) fn delete(app: &App, id: SavedPromptId) -> Result<(), RpcError> {
    let _order = app.clear_changes();
    let window = window_of(app, id)?;
    one(prompts(app, window.id)?, id)?;
    let removed = (app.store).set_saved_prompt_removed(window.id, id, Some(now_ms()));
    announce(
        app,
        window.project_id,
        window.id,
        removed.map_err(internal)?,
    );
    Ok(())
}

pub(crate) fn restore(app: &App, id: SavedPromptId) -> Result<SavedPrompt, RpcError> {
    let _order = app.clear_changes();
    let window = window_of(app, id)?;
    if let Some(there) = (prompts(app, window.id)?.into_iter()).find(|p| p.id == id) {
        return Ok(there);
    }
    let restored = (app.store).set_saved_prompt_removed(window.id, id, None);
    let prompts = restored.map_err(internal)?;
    announce_change(app, window.project_id, window.id, prompts, id)
}

#[derive(Clone, Copy)]
pub(crate) struct ReadPrompt {
    pub(crate) id: SavedPromptId,
    pub(crate) window: NodeId,
    version: u32,
}

pub(crate) struct ToSend {
    pub(crate) text: String,
    pub(crate) read: ReadPrompt,
    pub(crate) attachments: Vec<(AttachmentInput, u64)>,
    pub(crate) after: NodeId,
}

pub(crate) fn to_send(app: &App, id: SavedPromptId) -> Result<ToSend, RpcError> {
    let _order = app.clear_changes();
    let window = window_of(app, id)?;
    let prompt = one(prompts(app, window.id)?, id)?;
    let mut attachments = vec![];
    for a in &prompt.attachments {
        let stored = app.store.get_attachment(a.id).map_err(internal)?;
        let stored = stored.ok_or_else(|| internal(format!("attachment {} is gone", a.id)))?;
        attachments.push((input_of(stored), a.size));
    }
    let line = app.store.window_line_ids(window.id).map_err(internal)?;
    let after = *(line.last()).ok_or_else(|| internal("a window without a message"))?;
    Ok(ToSend {
        text: prompt.text,
        read: ReadPrompt {
            id,
            window: window.id,
            version: prompt.version,
        },
        attachments,
        after,
    })
}

pub(crate) fn left_without(app: &App, read: ReadPrompt) -> Result<Vec<SavedPrompt>, RpcError> {
    let all = prompts(app, read.window)?.into_iter();
    let (sent, mut left): (Vec<_>, Vec<_>) = all.partition(|p| p.id == read.id);
    at_version(sent, read.id, read.version)?;
    for (position, prompt) in (0..).zip(&mut left) {
        prompt.position = position;
    }
    Ok(left)
}

pub(crate) fn announce_restored(app: &App, project_id: ProjectId, nodes: &HashSet<NodeId>) {
    for head in windows_among(app, project_id, nodes) {
        match app.store.saved_prompts(head) {
            Ok(prompts) => announce(app, project_id, head, prompts),
            Err(e) => log_unreadable(project_id, &e),
        }
    }
}

pub(crate) fn windows_among(
    app: &App,
    project_id: ProjectId,
    nodes: &HashSet<NodeId>,
) -> Vec<NodeId> {
    match app.store.windows_with_saved_prompts(project_id) {
        Ok(mut heads) => {
            heads.retain(|head| nodes.contains(head));
            heads
        }
        Err(e) => {
            log_unreadable(project_id, &e);
            vec![]
        }
    }
}

fn log_unreadable(project_id: ProjectId, e: &rusqlite::Error) {
    eprintln!("clerse-daemon: could not read the saved prompts of workspace {project_id}: {e}");
}

fn sized(attachments: Vec<AttachmentInput>) -> Result<Vec<NewAttachment>, RpcError> {
    let sizes = check_attachments(&attachments)?;
    let new = attachments.into_iter().zip(sizes);
    Ok(new
        .map(|(input, size)| NewAttachment {
            input,
            size,
            view: None,
        })
        .collect())
}

fn are_attached(
    app: &App,
    given: &[NewAttachment],
    now: &[AttachmentRef],
) -> Result<bool, RpcError> {
    if given.len() != now.len() {
        return Ok(false);
    }
    for (NewAttachment { input, size, .. }, now) in given.iter().zip(now) {
        if (input.kind, &input.name, &input.media_type, *size)
            != (now.kind, &now.name, &now.media_type, now.size)
        {
            return Ok(false);
        }
        let stored = app.store.get_attachment(now.id).map_err(internal)?;
        if stored.is_none_or(|stored| stored.data != input.data) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn visible(app: &App, id: NodeId) -> Result<Node, RpcError> {
    let node = app.store.get_node(id).map_err(internal)?;
    let node = node.ok_or_else(|| not_found(format!("no node {id}")))?;
    not_hidden(app, id)?;
    Ok(node)
}

fn window_of(app: &App, id: SavedPromptId) -> Result<Node, RpcError> {
    let head = app.store.window_of_saved_prompt(id).map_err(internal)?;
    visible(app, head.ok_or_else(|| no_prompt(id))?)
}

fn prompts(app: &App, head: NodeId) -> Result<Vec<SavedPrompt>, RpcError> {
    app.store.saved_prompts(head).map_err(internal)
}

fn one(prompts: Vec<SavedPrompt>, id: SavedPromptId) -> Result<SavedPrompt, RpcError> {
    let found = prompts.into_iter().find(|p| p.id == id);
    found.ok_or_else(|| no_prompt(id))
}

fn at_version(
    prompts: Vec<SavedPrompt>,
    id: SavedPromptId,
    version: u32,
) -> Result<SavedPrompt, RpcError> {
    let now = one(prompts, id)?;
    if now.version != version {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "this saved prompt was changed since: read it again",
        ));
    }
    Ok(now)
}

fn no_prompt(id: SavedPromptId) -> RpcError {
    not_found(format!("no saved prompt {id}"))
}

fn announce_change(
    app: &App,
    project_id: ProjectId,
    head: NodeId,
    prompts: Vec<SavedPrompt>,
    id: SavedPromptId,
) -> Result<SavedPrompt, RpcError> {
    let changed = prompts.iter().find(|p| p.id == id).cloned();
    announce(app, project_id, head, prompts);
    changed.ok_or_else(|| no_prompt(id))
}

pub(crate) fn announce(app: &App, project_id: ProjectId, head: NodeId, prompts: Vec<SavedPrompt>) {
    app.emit_to_all(Event::SavedPromptsUpdated {
        project_id,
        node_id: head,
        prompts,
    });
}
