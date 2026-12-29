use crate::data::store::{DbResult, Store};
use clerse_protocol::{Node, NodeId};

pub(crate) fn of_reply(store: &Store, reply: &Node) -> DbResult<Option<String>> {
    if reply.content.agent_id.is_some() {
        return Ok(None);
    }
    let Some(head) = window(store, reply.id)? else {
        return Ok(None);
    };
    let epoch = reply.content.session_epoch;
    let path = store.path(reply.id)?;
    let own = path.iter().skip_while(|step| step.first != head.id);
    let is_edited = (own.filter(|step| step.session_epoch == epoch)).any(|s| s.id != s.first);
    let began_as_branch = head.content.branch_head && head.content.session_epoch == epoch;
    let kind = if is_edited {
        "edit-"
    } else if began_as_branch || !head.is_chat() {
        "br-"
    } else {
        ""
    };
    named(store, kind, head)
}

pub(crate) fn of_side_question(store: &Store, asked_at: NodeId) -> DbResult<Option<String>> {
    match window(store, asked_at)? {
        Some(head) => named(store, "side-", head),
        None => Ok(None),
    }
}

fn window(store: &Store, node: NodeId) -> DbResult<Option<Node>> {
    match store.window_head(node)? {
        Some(head) => store.get_node(head),
        None => Ok(None),
    }
}

fn named(store: &Store, kind: &str, head: Node) -> DbResult<Option<String>> {
    let title = match head.content.title {
        Some(title) => Some(title),
        None => title_of_chat(store, head.id)?,
    };
    let title = title.map(|title| title.replace(breaks_the_line, " "));
    let title = title.as_deref().map(str::trim);
    let title = title.filter(|title| !title.is_empty());
    Ok(title.map(|title| format!("{kind}{title}")))
}

fn title_of_chat(store: &Store, window: NodeId) -> DbResult<Option<String>> {
    let chat = match store.chat_head(window)? {
        Some(chat) => store.get_node(chat)?,
        None => None,
    };
    Ok(chat.and_then(|chat| chat.content.title))
}

fn breaks_the_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}
