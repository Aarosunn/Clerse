use super::erased_plans::ROOT_BRANCHES;
use super::{DbResult, NODE_SELECT, Store, Unsaved, enum_from_row, is_hidden_db, node_from_row};
use clerse_protocol::{AccountId, Node, NodeId, NodeStatus, Role};
use rusqlite::{Connection, OptionalExtension, Row};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Step {
    pub id: NodeId,
    pub first: NodeId,
    pub role: Role,
    pub status: NodeStatus,
    pub account_id: AccountId,
    pub session_epoch: u32,
    pub has_session: bool,
}

impl Store {
    pub(crate) fn chat_head(&self, id: NodeId) -> DbResult<Option<NodeId>> {
        Ok(chat_head(&self.db(), id).optional()?.map(|n| n.id))
    }

    pub(crate) fn newest_reply_in_chat(&self, node: NodeId) -> DbResult<NodeId> {
        newest_reply_in_chat(&self.db(), node)
    }

    pub(crate) fn path(&self, id: NodeId) -> DbResult<Vec<Step>> {
        self.path_on(&self.db(), id)
    }

    /// [`Self::path`], and above a chat that `/clear` made of a branch what that branch was made
    /// from (ADR 0015): only for what the CLI is told.
    pub(crate) fn context(&self, id: NodeId) -> DbResult<Vec<Step>> {
        self.context_on(&self.db(), id)
    }

    pub(super) fn context_on(&self, db: &Connection, id: NodeId) -> DbResult<Vec<Step>> {
        let mut chain = self.path_on(db, id)?;
        while let Some(root) = chain.first() {
            let above: Option<NodeId> = db
                .prepare_cached("SELECT made_from FROM nodes WHERE id = ?1")?
                .query_row([root.first], |r| r.get(0))?;
            let Some(above) = above else {
                break;
            };
            chain.splice(0..0, self.path_on(db, above)?);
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
    chat_head_while(db, node, |_| Ok(true))
}

fn chat_head_while(
    db: &Connection,
    node: NodeId,
    goes_on_at: impl Fn(NodeId) -> DbResult<bool>,
) -> DbResult<Node> {
    let mut top = db.prepare_cached(CHAT_TOP)?;
    let mut whole = db.prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?;
    let mut at = node;
    loop {
        let highest: NodeId = top.query_row([at], |r| r.get(0))?;
        let n = whole.query_row([highest], node_from_row)?;
        match n.toward_chat() {
            Some(next) if goes_on_at(next)? => at = next,
            _ => return Ok(n),
        }
    }
}

pub(super) fn newest_reply_in_chat(db: &Connection, node: NodeId) -> DbResult<NodeId> {
    let head = chat_head_while(db, node, |above| Ok(!is_hidden_db(db, above)?))?.id;
    db.prepare_cached(&newest_reply_sql())?
        .query_row([head], |r| r.get(0))
}

pub(super) fn newest_reply_sql() -> String {
    in_chat_sql(
        "SELECT id FROM nodes WHERE id IN chat ORDER BY role = 'assistant' DESC, id DESC LIMIT 1",
    )
}

pub(super) fn in_chat_sql(select: &str) -> String {
    format!(
        "WITH RECURSIVE {ROOT_BRANCHES},
         chat(id) AS (
             SELECT ?1
             UNION SELECT n.id FROM chat JOIN nodes n ON n.parent_id = chat.id
                                        AND n.deleted_at IS NULL
             UNION SELECT n.id FROM chat JOIN nodes n ON COALESCE(n.resend_of, n.id) = chat.id
                                        AND +n.parent_id IS NULL AND n.deleted_at IS NULL
             UNION SELECT b.id FROM chat JOIN root_branches b ON b.made_at = chat.id
                                        AND b.deleted_at IS NULL)
         {select}"
    )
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
