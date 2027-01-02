use super::super::attempts::attempts_on;
use super::super::{
    DbResult, NODE_SELECT, Snapshot, Store, agent_of, is_hidden_db, node_from_row, overlaid, repos,
};
use clerse_protocol::{Node, NodeId, ProjectId, Role};
use rusqlite::{Connection, OptionalExtension};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Child {
    pub id: NodeId,
    pub deleted_seq: Option<NodeId>,
    pub candidate: bool,
    pub user: bool,
    pub draft: bool,
}

pub(crate) fn forked_off(siblings: &[Child], id: NodeId) -> bool {
    let draft = siblings.iter().any(|s| s.id == id && s.draft);
    (siblings.iter())
        .filter(|s| s.candidate)
        .any(|s| match s.deleted_seq {
            None => (s.draft, s.id) < (draft, id),
            Some(seq) => !s.draft && s.id < id && seq >= id,
        })
}

pub(crate) fn continuation(children: &[Child]) -> Option<NodeId> {
    let first = (children.iter())
        .filter(|c| c.candidate && c.deleted_seq.is_none())
        .min_by_key(|c| (c.draft, c.id))?;
    let forked = first.user && forked_off(children, first.id);
    (!forked).then_some(first.id)
}

#[inline]
pub(crate) fn is_window_boundary(
    parent_id: Option<NodeId>,
    is_marked_head: bool,
    forked: bool,
) -> bool {
    parent_id.is_none() || is_marked_head || forked
}

pub(crate) fn line_epoch(cleared: Option<u32>, head: u32, last: u32) -> u32 {
    cleared.unwrap_or(0).max(head).max(last)
}

macro_rules! marked {
    ($id:literal) => {
        concat!(
            "EXISTS(SELECT 1 FROM settings WHERE scope = 'window:' || ",
            $id,
            " AND key = 'permission_mode' AND json_valid(value_json))"
        )
    };
}

pub(in crate::data::store) const WINDOW_CHILDREN: &str = concat!(
    "SELECT id, deleted_seq, ",
    marked!("nodes.id"),
    ", role = 'user', status = 'draft'
    FROM nodes WHERE parent_id = ?1 AND resend_of IS NULL ORDER BY id"
);

pub(crate) struct WindowPath {
    pub head: NodeId,
    pub stands: bool,
}

pub(in crate::data::store) const WINDOW_UP: &str = concat!(
    "WITH RECURSIVE up(parent_id, first, replaced, user) AS (
         SELECT parent_id, COALESCE(resend_of, id), replaced, role = 'user'
         FROM nodes WHERE id = ?1
         UNION ALL SELECT n.parent_id, COALESCE(n.resend_of, n.id), n.replaced, n.role = 'user'
         FROM up JOIN nodes n ON n.id = up.parent_id)
     SELECT parent_id, first, replaced, ",
    marked!("up.first"),
    ", user AND EXISTS(SELECT 1 FROM nodes b WHERE b.parent_id = up.parent_id
                       AND b.resend_of IS NULL AND b.id <> up.first)
     FROM up"
);

pub(in crate::data::store) const WINDOW_DOWN: &str = concat!(
    "WITH RECURSIVE line(id) AS (
         SELECT COALESCE((SELECT id FROM nodes WHERE replaced = 0 AND COALESCE(resend_of, id) =
                             (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)), ?1)
         UNION ALL
         SELECT CASE WHEN c.replaced THEN COALESCE(
                    (SELECT s.id FROM nodes s
                     WHERE s.replaced = 0 AND COALESCE(s.resend_of, s.id) = +c.id), c.id)
                ELSE c.id END
         FROM line JOIN nodes c ON c.parent_id = line.id
         WHERE c.resend_of IS NULL AND c.deleted_seq IS NULL
           AND NOT EXISTS(SELECT 1 FROM nodes b WHERE b.parent_id = line.id
                          AND b.resend_of IS NULL AND b.id <> c.id)
           AND NOT ",
    marked!("c.id"),
    ")
     SELECT id FROM line"
);

const WINDOWS_BY_USE: &str = concat!(
    "WITH RECURSIVE inside(above, stood, id, first, heads, stands, sent) AS (
         SELECT NULL, 0, id, coalesce(resend_of, id), 1, NOT replaced, status <> 'draft'
         FROM nodes WHERE parent_id IS NULL AND agent_id IS NULL AND deleted_at IS NULL
         UNION ALL
         SELECT iif(i.heads, i.first, i.above), i.stands AND (i.heads OR i.stood), n.id,
                coalesce(n.resend_of, n.id), ",
    marked!("coalesce(n.resend_of, n.id)"),
    ", NOT n.replaced, n.status <> 'draft'
         FROM inside i JOIN nodes n ON n.parent_id = i.id WHERE n.deleted_at IS NULL),
     used(head, last, windows) AS (
         SELECT iif(heads, first, above) AS head, max(id), count(*) OVER ()
         FROM inside WHERE sent AND stands AND (heads OR stood)
         GROUP BY head ORDER BY max(id) DESC LIMIT ?1)
     SELECT h.id, h.project_id, h.content_json ->> '$.title', l.created_at,
            message.content_json -> '$.repos', used.windows
     FROM used JOIN nodes h ON h.id = used.head JOIN nodes l ON l.id = used.last
         LEFT JOIN nodes message ON message.id = iif(l.role = 'user', l.id, l.parent_id)
     ORDER BY used.last DESC"
);

pub(crate) struct UsedWindow {
    pub head: NodeId,
    pub project: ProjectId,
    pub title: Option<String>,
    pub used_at: i64,
    pub repos: Option<Vec<String>>,
}

pub(crate) struct PageOf {
    pub head: NodeId,
    pub branched_off: Option<NodeId>,
}

const SHOWN_AT: &str = "SELECT COALESCE(
         (SELECT parent_node_id FROM agents WHERE id = nodes.agent_id), id) AS shown_at
     FROM nodes WHERE claude_session_id = ?1
     UNION SELECT node_id FROM asides
     WHERE claude_session_id = ?1 AND deleted_at IS NULL AND node_id IS NOT NULL
     ORDER BY shown_at DESC";

fn children(db: &Connection, parent_id: NodeId) -> DbResult<Vec<Child>> {
    db.prepare_cached(WINDOW_CHILDREN)?
        .query_map([parent_id], |r| {
            Ok(Child {
                id: r.get(0)?,
                deleted_seq: r.get(1)?,
                candidate: !r.get::<_, bool>(2)?,
                user: r.get(3)?,
                draft: r.get(4)?,
            })
        })?
        .collect()
}

fn window_path(db: &Connection, node_id: NodeId) -> DbResult<Option<WindowPath>> {
    let mut stmt = db.prepare_cached(WINDOW_UP)?;
    let mut up = stmt.query([node_id])?;
    let mut path: Option<WindowPath> = None;
    while let Some(r) = up.next()? {
        let (parent, id): (Option<NodeId>, NodeId) = (r.get(0)?, r.get(1)?);
        let (replaced, marked, has_siblings): (bool, bool, bool) =
            (r.get(2)?, r.get(3)?, r.get(4)?);
        let forked = match parent {
            Some(p) if !marked && has_siblings => forked_off(&children(db, p)?, id),
            _ => false,
        };
        path = Some(WindowPath {
            head: id,
            stands: !replaced && path.is_none_or(|p| p.stands),
        });
        if is_window_boundary(parent, marked, forked) {
            break;
        }
    }
    Ok(path)
}

pub(in crate::data::store) fn window_ids(db: &Connection, head: NodeId) -> DbResult<Vec<NodeId>> {
    let mut ids = Vec::new();
    let mut messages = vec![head];
    while let Some(first) = messages.pop() {
        for id in attempts_on(db, first)? {
            messages.extend(continuation(&children(db, id)?));
            ids.push(id);
        }
    }
    Ok(ids)
}

pub(in crate::data::store) fn window_line_ids(
    db: &Connection,
    head: NodeId,
) -> DbResult<Vec<NodeId>> {
    let mut down = db.prepare_cached(WINDOW_DOWN)?;
    let mut line: Vec<NodeId> = Vec::new();
    let mut next = Some(head);
    while let Some(first) = next {
        for id in down.query_map([first], |r| r.get(0))? {
            line.push(id?);
        }
        let last = line.last().expect("the head at least");
        next = continuation(&children(db, *last)?);
    }
    Ok(line)
}

pub(in crate::data::store) fn line_tip(db: &Connection, id: NodeId) -> DbResult<Option<NodeId>> {
    let Some(WindowPath { head, .. }) = window_path(db, id)? else {
        return Ok(None);
    };
    let mut is_reply = db.prepare_cached("SELECT role = 'assistant' FROM nodes WHERE id = ?1")?;
    for id in window_line_ids(db, head)?.into_iter().rev() {
        if is_reply.query_row([id], |r| r.get(0))? {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

pub(in crate::data::store) fn window_head(
    db: &Connection,
    node_id: NodeId,
) -> DbResult<Option<NodeId>> {
    Ok(window_path(db, node_id)?.map(|p| p.head))
}

pub(in crate::data::store) fn window_epoch(db: &Connection, head: NodeId) -> DbResult<u32> {
    epoch_of_line(db, head, &window_line_ids(db, head)?)
}

fn epoch_of_line(db: &Connection, head: NodeId, line: &[NodeId]) -> DbResult<u32> {
    let epoch_of = |id: Option<&NodeId>| -> DbResult<u32> {
        let epoch = "SELECT session_epoch FROM nodes WHERE id = ?1";
        Ok(db
            .query_row(epoch, [id], |r| r.get(0))
            .optional()?
            .unwrap_or(0))
    };
    let cleared = "SELECT session_epoch FROM window_epochs WHERE window_head = ?1";
    let cleared = db.query_row(cleared, [head], |r| r.get(0)).optional()?;
    Ok(line_epoch(
        cleared,
        epoch_of(line.first())?,
        epoch_of(line.last())?,
    ))
}

pub(in crate::data::store) fn shown_in(db: &Connection, node: NodeId) -> DbResult<Option<NodeId>> {
    if is_hidden_db(db, node)? {
        return Ok(None);
    }
    let Some(head) = window_head(db, node)? else {
        return Ok(None);
    };
    let epoch = "SELECT session_epoch FROM nodes WHERE id = ?1";
    let epoch: u32 = db.query_row(epoch, [node], |r| r.get(0))?;
    Ok((epoch == window_epoch(db, head)?).then_some(head))
}

pub(in crate::data::store) fn window_of_session(
    db: &Connection,
    session: &str,
) -> DbResult<Option<NodeId>> {
    let mut shown_at = db.prepare_cached(SHOWN_AT)?;
    for node in shown_at.query_map([session], |r| r.get(0))? {
        if let Some(head) = shown_in(db, node?)? {
            return Ok(Some(head));
        }
    }
    Ok(None)
}

fn branched_off(db: &Connection, first: NodeId, epoch: u32) -> DbResult<Option<NodeId>> {
    let above = "SELECT above.id FROM nodes first JOIN nodes above ON above.id = first.parent_id
        WHERE first.id = ?1 AND first.session_epoch = ?2 AND above.session_epoch = ?2";
    let above = db
        .query_row(above, (first, epoch), |r| r.get(0))
        .optional()?;
    match above {
        Some(above) => shown_in(db, above),
        None => Ok(None),
    }
}

impl Store {
    pub(crate) fn is_marked_window_head(&self, id: NodeId) -> DbResult<bool> {
        Ok(self
            .get_setting(&format!("window:{id}"), "permission_mode")?
            .is_some())
    }

    pub(super) fn window_children(&self, parent_id: NodeId) -> DbResult<Vec<Child>> {
        children(&self.db(), parent_id)
    }

    pub(crate) fn window_continuation(&self, parent_id: NodeId) -> DbResult<Option<NodeId>> {
        Ok(continuation(&self.window_children(parent_id)?))
    }

    pub(crate) fn child_left(&self, parent_id: NodeId) -> DbResult<bool> {
        Ok((self.window_children(parent_id)?.iter())
            .any(|c| c.candidate && !c.draft && c.deleted_seq.is_none()))
    }

    pub(crate) fn window_path(&self, node_id: NodeId) -> DbResult<Option<WindowPath>> {
        window_path(&self.db(), node_id)
    }

    pub(crate) fn window_head(&self, node_id: NodeId) -> DbResult<Option<NodeId>> {
        window_head(&self.db(), node_id)
    }

    pub(crate) fn window_line(&self, head: NodeId) -> DbResult<Vec<Node>> {
        (self.window_line_ids(head)?.into_iter())
            .filter_map(|id| self.get_node(id).transpose())
            .collect()
    }

    pub(crate) fn window_line_ids(&self, head: NodeId) -> DbResult<Vec<NodeId>> {
        window_line_ids(&self.db(), head)
    }

    pub(crate) fn line_tip(&self, id: NodeId) -> DbResult<Option<NodeId>> {
        line_tip(&self.db(), id)
    }

    pub(crate) fn window_nodes(&self, head: NodeId) -> DbResult<Vec<Node>> {
        let ids = window_ids(&self.db(), head)?;
        (ids.into_iter())
            .filter_map(|id| self.get_node(id).transpose())
            .collect()
    }

    pub(crate) fn windows_by_use(&self, most: u32) -> DbResult<(u32, Vec<UsedWindow>)> {
        let Snapshot { db, .. } = self.snapshot()?;
        let (mut all, mut windows) = (0, vec![]);
        let mut stmt = db.prepare(WINDOWS_BY_USE)?;
        let mut rows = stmt.query([most])?;
        while let Some(r) = rows.next()? {
            let repos: Option<String> = r.get(4)?;
            let repos = repos.map(|repos| serde_json::from_str(&repos)).transpose();
            let unreadable = |e| {
                let text = rusqlite::types::Type::Text;
                rusqlite::Error::FromSqlConversionFailure(4, text, Box::new(e))
            };
            all = r.get(5)?;
            windows.push(UsedWindow {
                head: r.get(0)?,
                project: r.get(1)?,
                title: r.get(2)?,
                used_at: r.get(3)?,
                repos: repos.map_err(unreadable)?,
            });
        }
        Ok((all, windows))
    }

    pub(crate) fn window_page(
        &self,
        node: NodeId,
        before: Option<NodeId>,
        mut goes_on: impl FnMut(Node, Option<Vec<String>>) -> bool,
    ) -> DbResult<Option<PageOf>> {
        let Snapshot { db, live, coming } = &self.snapshot()?;
        if agent_of(db, node)?.is_some() || is_hidden_db(db, node)? {
            return Ok(None);
        }
        let Some(head) = window_head(db, node)? else {
            return Ok(None);
        };
        let mut read = db.prepare(&format!("{NODE_SELECT} WHERE id = ?1"))?;
        let line = window_line_ids(db, head)?;
        let epoch = epoch_of_line(db, head, &line)?;
        let mut page = PageOf {
            head,
            branched_off: None,
        };
        let newest_first = line.iter().copied().rev();
        for id in newest_first.filter(|id| before.is_none_or(|before| *id < before)) {
            let node = overlaid(live, coming, read.query_row([id], node_from_row)?);
            if node.content.session_epoch < epoch {
                return Ok(Some(page));
            }
            let repos = match node.role {
                Role::User => node.content.repos.clone(),
                Role::Assistant | Role::Unknown => repos::asked_with(db, id)?,
            };
            if !goes_on(node, repos) {
                return Ok(Some(page));
            }
        }
        page.branched_off = branched_off(db, line[0], epoch)?;
        Ok(Some(page))
    }

    pub(crate) fn window_epoch(&self, head: NodeId) -> DbResult<u32> {
        window_epoch(&self.db(), head)
    }
}
