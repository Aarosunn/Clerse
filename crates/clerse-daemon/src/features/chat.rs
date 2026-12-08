//! Chat and workspace metadata: title, description, collection, archive.
//!
//! A chat is the tree under a root node, so its metadata lives in the root node's `content_json`
//! (no migration); its `collection` is still free text. A workspace's lives in `projects`
//! columns (migrations 0006, 0017, 0018: its collection is a row of `collections`). Archive is
//! soft: nothing here deletes a row.

use crate::App;
use crate::drivers::claude::{bad_request, internal};
use crate::features::collections;
use clerse_protocol::{
    Author, CollectionId, Event, ItemState, Node, NodeStatus, Project, ProjectId, ProjectPatch,
    RpcError,
};
use std::sync::Arc;

const MAX_TITLE: usize = 120;
const MAX_DESCRIPTION: usize = 400;
const MAX_COLLECTION: usize = 60;

pub struct ChatPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub by: Author,
    pub collection: Option<String>,
    pub state: Option<ItemState>,
    pub off_canvas: Option<bool>,
}

fn not_found(what: &str, id: i64) -> RpcError {
    crate::drivers::claude::not_found(format!("no {what} {id}"))
}

/// `chat.update`.
pub fn update_chat(
    app: &Arc<App>,
    node_id: clerse_protocol::NodeId,
    p: ChatPatch,
) -> Result<Node, RpcError> {
    let node = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found("node", node_id))?;
    if node.parent_id.is_some() {
        return Err(bad_request("chat.update takes the chat's root node"));
    }
    if p.by == Author::Agent
        && (p.collection.is_some() || p.state.is_some() || p.off_canvas.is_some())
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
        app.emit(p.id, Event::ProjectUpdated { project: p.clone() });
    }
    Ok(p)
}

/// A message sent in an archived workspace brings it back to the top of Recent (hub-spec 7):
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
        app.emit(p.id, Event::ProjectUpdated { project: p.clone() });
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
            app.emit(p.id, Event::ProjectUpdated { project: p.clone() });
        }
    }
    Ok(done.into_iter().map(|(p, _)| p).collect())
}

/// The free agent description (plan option b): after a chat's first successful reply, when the
/// chat has neither title nor description, both come from the reply's first sentence. Written as
/// `agent`, so any later owner text wins. Never fails the turn.
pub fn agent_describe(app: &Arc<App>, reply: &Node) {
    if reply.status != NodeStatus::Done || reply.content.text.trim().is_empty() {
        return;
    }
    let Some(user) = reply
        .parent_id
        .and_then(|id| app.store.get_node(id).ok().flatten())
    else {
        return;
    };
    if user.parent_id.is_some()
        || user.content.title.is_some()
        || user.content.description.is_some()
    {
        return; // not the first reply of a chat, or already described
    }
    let Some(sentence) = first_sentence(&reply.content.text) else {
        return;
    };
    let patch = ChatPatch {
        title: Some(shorten(sentence.trim_end_matches(['.', ':']), 60)),
        description: Some(shorten(&sentence, 200)),
        by: Author::Agent,
        collection: None,
        state: None,
        off_canvas: None,
    };
    if let Err(e) = update_chat(app, user.id, patch) {
        eprintln!(
            "clerse-daemon: could not describe chat {}: {}",
            user.id, e.message
        );
    }
}

/// Openers that say nothing about the chat ("Sure!", "Of course."): skipped for the next sentence.
const FILLER: &[&str] = &[
    "sure",
    "okay",
    "ok",
    "certainly",
    "of course",
    "absolutely",
    "alright",
    "great",
    "got it",
    "yes",
    "right",
    "understood",
    "happy to help",
    "no problem",
];

/// The first real sentence of the reply: code fences (and what is inside them) are skipped, so
/// are lines that are only markdown markers, and a sentence that is only filler ("Sure.") gives
/// way to the next one. Markdown markers are stripped.
pub(crate) fn first_sentence(text: &str) -> Option<String> {
    let mut in_fence = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let mut rest = line.trim_start_matches(['#', '>', '-', '*', ' ']);
        while !rest.is_empty() {
            let mut end = rest.len();
            let mut chars = rest.char_indices().peekable();
            while let Some((i, ch)) = chars.next() {
                if matches!(ch, '.' | '!' | '?')
                    && chars.peek().is_none_or(|(_, n)| n.is_whitespace())
                {
                    end = i + ch.len_utf8();
                    break;
                }
            }
            let s = rest[..end].trim();
            let bare = s
                .trim_end_matches(['.', '!', '?', ',', ':', ' '])
                .to_lowercase();
            if !s.is_empty() && !FILLER.contains(&bare.as_str()) {
                return Some(s.to_owned());
            }
            rest = rest[end..].trim_start();
        }
    }
    None
}

/// At most `max` characters, cut at a word and ended with "…".
pub(crate) fn shorten(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= max {
        return s;
    }
    let cut: String = s.chars().take(max - 1).collect();
    let cut = match cut.rfind(' ') {
        Some(i) if i > max * 6 / 10 => &cut[..i],
        _ => &cut,
    };
    format!("{}…", cut.trim_end_matches([',', ';', ':', '.', ' ']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_sentence_skips_markers_and_stops_at_a_sentence_end() {
        assert_eq!(
            first_sentence("\n## I'll add the flag. Then run tests.").as_deref(),
            Some("I'll add the flag.")
        );
        assert_eq!(
            first_sentence("v1.2 is out! More.").as_deref(),
            Some("v1.2 is out!")
        );
        assert_eq!(
            first_sentence("no end here").as_deref(),
            Some("no end here")
        );
        assert_eq!(first_sentence("  \n \n"), None);
    }

    #[test]
    fn the_first_sentence_skips_code_fences_and_filler() {
        assert_eq!(
            first_sentence("```rust\nfn main() {}\n```\nThat prints nothing.").as_deref(),
            Some("That prints nothing.")
        );
        assert_eq!(
            first_sentence("Sure! I'll rename the flag. Then test.").as_deref(),
            Some("I'll rename the flag.")
        );
        assert_eq!(
            first_sentence("Sure.\n\nOf course, the parser lives in src.").as_deref(),
            Some("Of course, the parser lives in src.")
        );
        assert_eq!(first_sentence("```\nonly code\n```"), None);
    }

    #[test]
    fn shorten_cuts_at_a_word() {
        assert_eq!(shorten("short", 10), "short");
        let s = shorten("alpha beta gamma delta epsilon", 20);
        assert!(s.ends_with('…') && s.chars().count() <= 20, "{s}");
        assert_eq!(s, "alpha beta gamma…");
    }
}
