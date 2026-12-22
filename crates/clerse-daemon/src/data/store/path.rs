//! The way up the DAG: the messages from a root to one, and the chat one is in.

use super::{DbResult, NODE_SELECT, Store, Unsaved, enum_from_row, node_from_row};
use clerse_protocol::{AccountId, Node, NodeId, NodeStatus, Role};
use rusqlite::{Connection, OptionalExtension, Row};

/// One message on the way to another ([`Store::path`]), without what it says: a long chat has
/// thousands, and a turn asks of most of them only this.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub id: NodeId,
    /// The first attempt at the message; `id`, unless this is a retry or an edit.
    pub first: NodeId,
    pub role: Role,
    pub status: NodeStatus,
    pub account_id: AccountId,
    pub session_epoch: u32,
    /// The CLI's session of the turn is known.
    pub has_session: bool,
}

impl Store {
    /// The head of the chat `id` is in ([`Node::toward_chat`]); `None` when there is no such node.
    pub fn chat_head(&self, id: NodeId) -> DbResult<Option<NodeId>> {
        Ok(chat_head(&self.db(), id).optional()?.map(|n| n.id))
    }

    /// The messages from the root of the tree down to `id`, itself included; none when there is no
    /// such node. No message is read.
    pub fn path(&self, id: NodeId) -> DbResult<Vec<Step>> {
        self.path_on(&self.db(), id)
    }

    /// What was said before `id` and with it: [`Self::path`], and for a chat that `/clear` made of
    /// a branch what that branch was made from. Only for what the CLI is told: the chat itself
    /// begins at its root.
    pub fn context(&self, id: NodeId) -> DbResult<Vec<Step>> {
        let db = self.db();
        let mut chain = self.path_on(&db, id)?;
        while let Some(root) = chain.first() {
            let above: Option<NodeId> = db
                .prepare_cached("SELECT made_from FROM nodes WHERE id = ?1")?
                .query_row([root.first], |r| r.get(0))?;
            let Some(above) = above else {
                break;
            };
            chain.splice(0..0, self.path_on(&db, above)?);
        }
        Ok(chain)
    }

    fn path_on(&self, db: &Connection, id: NodeId) -> DbResult<Vec<Step>> {
        let mut stmt = db.prepare_cached(PATH_STEP)?;
        let mut path = Vec::new();
        let mut next = Some(id);
        while let Some(at) = next {
            let step = stmt
                .query_row([at], |r| Ok((r.get(0)?, step_from_row(r)?)))
                .optional()?;
            let Some((parent, mut step)) = step else {
                break; // only `id` can be missing: a parent is a foreign key
            };
            if let Some(Unsaved { node, .. }) =
                (self.live().get(&at)).and_then(|l| l.unsaved.as_ref())
            {
                step.status = node.status;
                step.account_id = node.account_id;
                step.has_session = node.claude_session_id.is_some();
            }
            path.push(step);
            next = parent;
        }
        path.reverse();
        Ok(path)
    }
}

/// The chat of the project `node` is in, by its head ([`Node::toward_chat`]). In an agent's own chat:
/// the one that agent was started in, however many agents that goes through.
pub(super) fn chat_of(db: &Connection, node: NodeId) -> DbResult<NodeId> {
    let mut at = node;
    loop {
        let head = chat_head(db, at)?;
        at = match head.content.agent_id {
            Some(agent) => db.query_row(
                "SELECT parent_node_id FROM agents WHERE id = ?1",
                [agent],
                |r| r.get(0),
            )?,
            None => return Ok(head.id),
        };
    }
}

/// The head of the chat `node` is in, by [`Node::toward_chat`]. Only a node with neither a parent
/// nor a first attempt is read whole: just that one's content can say where to go on.
fn chat_head(db: &Connection, node: NodeId) -> DbResult<Node> {
    let mut up =
        db.prepare_cached("SELECT COALESCE(parent_id, resend_of) FROM nodes WHERE id = ?1")?;
    let mut whole = db.prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?;
    let mut at = node;
    loop {
        if let Some(next) = up.query_row([at], |r| r.get(0))? {
            at = next;
            continue;
        }
        let n = whole.query_row([at], node_from_row)?;
        match n.toward_chat() {
            Some(next) => at = next,
            None => return Ok(n),
        }
    }
}

/// [`Store::path`]'s query, run once per message.
const PATH_STEP: &str = "SELECT parent_id, id, COALESCE(resend_of, id), role, status, account_id,
    session_epoch, claude_session_id IS NOT NULL FROM nodes WHERE id = ?1";

fn step_from_row(r: &Row) -> DbResult<Step> {
    Ok(Step {
        id: r.get(1)?,
        first: r.get(2)?,
        role: enum_from_row(r, 3)?,
        status: enum_from_row(r, 4)?,
        account_id: r.get(5)?,
        session_epoch: r.get(6)?,
        has_session: r.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::NodeContent;

    /// A turn asks these of its chat several times. They go by columns: reading every message whole
    /// each time made each send slower than the one before.
    #[test]
    fn a_turns_walks_do_not_read_the_messages_on_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        let mut ids: Vec<NodeId> = vec![];
        for role in [Role::User, Role::Assistant].repeat(3) {
            let content = NodeContent::default();
            let n = s.insert_node(p.id, ids.last().copied(), role, NodeStatus::Done, content);
            ids.push(n.unwrap().id);
        }
        let (head, middle, tip) = (ids[0], ids[2], ids[5]);
        (s.db())
            .execute(
                "UPDATE nodes SET content_json = '1' WHERE id = ?1",
                [middle],
            )
            .unwrap();
        assert!(s.get_node(middle).is_err(), "cannot be read");

        assert_eq!(s.chat_head(tip).unwrap(), Some(head));
        assert_eq!(s.agents_chat(tip).unwrap(), head);
        assert_eq!(s.window_head(tip).unwrap(), Some(head));
        assert!(s.window_path(tip).unwrap().unwrap().stands);
        assert_eq!(s.window_line_ids(head).unwrap(), ids);
        assert_eq!(s.window_epoch(head).unwrap(), 0);
        assert_eq!(s.line_tip(head).unwrap(), Some(tip));
        let path = s.path(tip).unwrap();
        assert_eq!(path.iter().map(|s| s.id).collect::<Vec<_>>(), ids);
        assert_eq!(s.chat_head(99).unwrap(), None);
        assert_eq!(s.window_head(99).unwrap(), None);
    }
}
