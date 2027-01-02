//! The names and descriptions a chat gets without its owner: from its first message, and from a
//! one-shot turn that sums it up (ADR 0014). What the owner wrote always stays.

use super::chat::{MAX_DESCRIPTION, MAX_TITLE, not_found};
use crate::App;
use crate::data::store::Step;
use crate::drivers::{Folders, Origin, PromptText, Purpose, Setup};
use crate::errors::{bad_request, internal};
use crate::execution::history::Replay;
use crate::features::agents::refuse_agents_chat;
use crate::features::{accounts, btw, folder};
use clerse_math::doc::{FORMULA, as_typed, without_formulas};
use clerse_protocol::{
    Author, ChatDescribed, EndReason, ErrorCode, Event, Node, NodeId, NodeStatus, Role, RpcError,
};
use std::sync::Arc;

pub(crate) const MAX_BRANCH_AUTO_TITLE: usize = 32;

pub(crate) const MAX_AUTO_CHAT_TITLE: usize = 46;

const MAX_DESCRIBING: usize = 2;

pub(crate) const DESCRIBE_PROMPT: &str = "Write one plain sentence (at most 200 characters) \
describing what this chat is about. Reply with only that sentence — no quotes, markdown, or preamble.";

struct DescribeSlot(Arc<App>, NodeId);

impl Drop for DescribeSlot {
    fn drop(&mut self) {
        self.0
            .describing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.1);
    }
}

pub(crate) async fn describe(app: &Arc<App>, node_id: NodeId) -> Result<ChatDescribed, RpcError> {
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

    let epoch = app.store.window_epoch(chat_id).map_err(internal)?;
    let chain = describe_chain(app, chat_id, epoch)?
        .ok_or_else(|| bad_request("nothing to describe yet"))?;
    let fork = btw::resolve_fork(app, &chain)?;

    {
        let mut active = app
            .describing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    let folders = Folders::beside(app, &project, node_id, &chain, fork.fork_idx)?;
    let (text, fallback) = {
        let history = Replay::load(app, folders.works_in.named(), &chain, fork.account)?;
        btw::compose_prompt(&history, fork.fork_idx, PromptText::own(DESCRIBE_PROMPT))?
    };
    let cli = accounts::cli(app, fork.account)?;
    btw::check_driver(cli.driver)?;
    let own_settings = folder::for_side_run(app, &folders, cli.driver)?;
    let setup = Setup {
        cli,
        folders,
        model: fork.model,
        effort: None,
        purpose: Purpose::Describe,
        chat_key: String::new(),
        agent_tools: None,
        figures: false,
        own_settings,
    };
    let origin = Origin::from(fork.resume, fork.resume_at);

    let out = btw::run_one_shot(app, &setup, origin, text, fallback, fork.cost_base).await;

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

    if out.content.end != Some(EndReason::Completed) {
        return Err(RpcError::new(
            ErrorCode::Internal,
            (out.content.error).unwrap_or_else(|| "claude failed to describe the chat".into()),
        ));
    }

    let Some(description) = clean_description(&out.text, MAX_DESCRIPTION) else {
        return Err(RpcError::new(
            ErrorCode::Internal,
            "claude returned an empty description",
        ));
    };

    let _order = app.clear_changes();
    if app.store.window_epoch(chat_id).map_err(internal)? != epoch {
        return Err(RpcError::new(
            ErrorCode::Busy,
            "the chat session changed while chat.describe was running",
        ));
    }
    store_agent_description(
        app,
        chat_id,
        &description,
        started_desc.as_deref(),
        started_by,
    )?;
    Ok(ChatDescribed { description })
}

fn describe_chain(app: &App, chat_id: NodeId, epoch: u32) -> Result<Option<Vec<Step>>, RpcError> {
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

pub(crate) fn shorten(s: &str, max: usize) -> String {
    clean_description(s, max).unwrap_or_default()
}

fn plain_words(prompt: &str) -> String {
    as_typed(&clerse_sprig::plain(prompt)).into_owned()
}

pub(crate) fn auto_chat_initial_title(prompt: &str) -> Option<String> {
    clean_description(&plain_words(prompt), MAX_TITLE)
}

pub(crate) fn auto_branch_title(prompt: &str) -> Option<String> {
    clean_description(&plain_words(prompt), MAX_BRANCH_AUTO_TITLE)
}

pub(crate) fn auto_branch_description(prompt: &str) -> Option<String> {
    clean_description(&plain_words(prompt), MAX_DESCRIPTION)
}

const PIECE: char = '\u{fff9}';

fn put_back(text: &str, sign: char, words: Vec<String>) -> String {
    let (mut out, mut words) = (String::with_capacity(text.len()), words.into_iter());
    for c in text.chars() {
        match (c == sign).then(|| words.next()).flatten() {
            Some(words) => out.push_str(&words),
            None => out.push(c),
        }
    }
    out
}

pub(crate) fn nice_title(prompt: &str) -> Option<String> {
    let (words, pieces) = clerse_sprig::set_aside(prompt, PIECE);
    let (words, formulas) = without_formulas(&words);
    let collapsed = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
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
    titled = put_back(&titled, FORMULA, formulas);
    titled = put_back(&titled, PIECE, pieces);
    clean_description(&titled, MAX_AUTO_CHAT_TITLE)
}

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

pub(crate) fn on_turn_completed(app: &Arc<App>, window_head: NodeId) {
    if let Err(e) = title_from_first_message(app, window_head) {
        eprintln!(
            "clerse-daemon: chat {window_head} got no title from its first message: {}",
            e.message
        );
    }
}

fn title_from_first_message(app: &App, window_head: NodeId) -> Result<(), RpcError> {
    let head = app.store.get_node(window_head).map_err(internal)?;
    let Some(head) = head.filter(|h| h.is_chat() && h.content.title_by != Some(Author::Owner))
    else {
        return Ok(());
    };
    let epoch = app.store.window_epoch(head.id).map_err(internal)?;
    let mut first_user = None;
    for id in app.store.window_line_ids(head.id).map_err(internal)? {
        let Some(n) = app.store.get_node(id).map_err(internal)? else {
            continue;
        };
        if n.role == Role::User && n.status != NodeStatus::Draft && n.content.session_epoch == epoch
        {
            first_user = Some(n);
            break;
        }
    }
    let Some(nt) = first_user.and_then(|n| nice_title(&n.content.text)) else {
        return Ok(());
    };
    let mut changed = false;
    let patched = app.store.patch_visible_node(head.id, |node| {
        if node.content.title_by != Some(Author::Owner)
            && node.content.title.as_deref() != Some(nt.as_str())
        {
            node.content.title = Some(nt.clone());
            node.content.title_by = Some(Author::Agent);
            changed = true;
        }
        Ok::<(), RpcError>(())
    });
    let Some(updated) = patched.map_err(internal)?.transpose()? else {
        return Ok(());
    };
    if changed {
        app.emit(updated.project_id, Event::NodeUpdated { node: updated });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
