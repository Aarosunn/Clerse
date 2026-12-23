use super::{DbResult, NODE_SELECT, Store, Unsaved, enum_from_row, node_from_row};
use clerse_protocol::{AccountId, Node, NodeId, NodeStatus, Role};
use rusqlite::{Connection, OptionalExtension, Row};

/// One message on the way up a chat, without its content.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub id: NodeId,
    /// The first attempt at the message; `id` unless this is a retry or an edit (ADR 0024).
    pub first: NodeId,
    pub role: Role,
    pub status: NodeStatus,
    pub account_id: AccountId,
    pub session_epoch: u32,
    pub has_session: bool,
}

impl Store {
    pub fn chat_head(&self, id: NodeId) -> DbResult<Option<NodeId>> {
        Ok(chat_head(&self.db(), id).optional()?.map(|n| n.id))
    }

    /// From the root of the tree down to `id`, itself included.
    pub fn path(&self, id: NodeId) -> DbResult<Vec<Step>> {
        self.path_on(&self.db(), id)
    }

    /// [`Self::path`], and above a chat that `/clear` made of a branch what that branch was made
    /// from (ADR 0015): only for what the CLI is told.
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
        let mut stmt = db.prepare_cached(PATH_UP)?;
        let live = self.live();
        let mut path: Vec<Step> = stmt
            .query_map([id], |r| {
                let mut step = step_from_row(r)?;
                if let Some(Unsaved { node, .. }) =
                    live.get(&step.id).and_then(|l| l.unsaved.as_ref())
                {
                    step.status = node.status;
                    step.account_id = node.account_id;
                    step.has_session = node.claude_session_id.is_some();
                }
                Ok(step)
            })?
            .collect::<DbResult<_>>()?;
        path.reverse();
        Ok(path)
    }
}

/// In an agent's own chat: the chat that agent was started in, through any number of agents.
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

fn chat_head(db: &Connection, node: NodeId) -> DbResult<Node> {
    let mut top = db.prepare_cached(CHAT_TOP)?;
    let mut whole = db.prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?;
    let mut at = node;
    loop {
        let highest: NodeId = top.query_row([at], |r| r.get(0))?;
        let n = whole.query_row([highest], node_from_row)?;
        match n.toward_chat() {
            Some(next) => at = next,
            None => return Ok(n),
        }
    }
}

const CHAT_TOP: &str = "WITH RECURSIVE up(id, next) AS (
         SELECT id, COALESCE(parent_id, resend_of) FROM nodes WHERE id = ?1
         UNION ALL SELECT n.id, COALESCE(n.parent_id, n.resend_of)
         FROM up JOIN nodes n ON n.id = up.next)
     SELECT id FROM up WHERE next IS NULL";

const PATH_UP: &str =
    "WITH RECURSIVE up(id, parent_id, first, role, status, account, epoch, session) AS (
         SELECT id, parent_id, COALESCE(resend_of, id), role, status, account_id, session_epoch,
                claude_session_id IS NOT NULL FROM nodes WHERE id = ?1
         UNION ALL
         SELECT n.id, n.parent_id, COALESCE(n.resend_of, n.id), n.role, n.status, n.account_id,
                n.session_epoch, n.claude_session_id IS NOT NULL
         FROM up JOIN nodes n ON n.id = up.parent_id)
     SELECT id, first, role, status, account, epoch, session FROM up";

fn step_from_row(r: &Row) -> DbResult<Step> {
    Ok(Step {
        id: r.get(0)?,
        first: r.get(1)?,
        role: enum_from_row(r, 2)?,
        status: enum_from_row(r, 3)?,
        account_id: r.get(4)?,
        session_epoch: r.get(5)?,
        has_session: r.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::NodeContent;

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
