//! The names and descriptions a chat gets without its owner: from its first message, and from a
//! one-shot turn that sums it up (ADR 0014). What the owner wrote always stays.

use super::chat::{MAX_DESCRIPTION, MAX_TITLE, not_found};
use crate::App;
use crate::data::store::Step;
use crate::drivers::{Origin, Purpose, Setup};
use crate::errors::{bad_request, internal};
use crate::execution::history::Replay;
use crate::features::agents::refuse_agents_chat;
use crate::features::{accounts, btw, folder};
use clerse_protocol::{
    Author, ChatDescribed, EndReason, ErrorCode, Event, Node, NodeId, NodeStatus, Role, RpcError,
};
use std::path::Path;
use std::sync::Arc;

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

    let (text, fallback) = {
        let history = Replay::load(app, Path::new(&project.path), &chain, fork.account)?;
        btw::compose_prompt(&history, fork.fork_idx, DESCRIBE_PROMPT)?
    };
    let cli = accounts::cli(app, fork.account)?;
    btw::check_driver(cli.driver)?;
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

    let out = btw::run_one_shot(app, &setup, origin, text, fallback, fork.cost_base).await;

    // Record spend like an aside's (even if the answer was empty or errored after billing),
    // invisible to btw history (`status = 'internal'`).
    if (out.content.cost_usd.is_some() || out.content.usage.is_some())
        && let Err(e) = app.store.record_internal_aside_cost(
            project.id,
            chat_id,
            fork.account,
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
fn describe_chain(app: &Arc<App>, chat_id: NodeId) -> Result<Option<Vec<Step>>, RpcError> {
    let epoch = app.store.window_epoch(chat_id).map_err(internal)?;
    if let Some(tip) = app.store.line_tip(chat_id).map_err(internal)? {
        let chain = app.store.context(tip).map_err(internal)?;
        let epoch_chain = crate::features::clear::epoch_suffix(&chain, epoch);
        if btw::fork_point(epoch_chain).is_some() {
            return Ok(Some(epoch_chain.to_vec()));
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
            let chain = app.store.context(n.id).map_err(internal)?;
            let chain = crate::features::clear::epoch_suffix(&chain, epoch);
            return Ok(Some(chain.to_vec()));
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
mod tests;
