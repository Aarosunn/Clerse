use super::clear::{line_tip, window_epoch, window_head};
use super::nodes::{ends_session_on, resume_point_on};
use super::outputs::keep_output_on;
use super::{
    DbResult, Store, attachments, insert_node_on, is_hidden_db, now_ms, repos, save_node_on,
};
use crate::drivers::claude::ENTRYPOINT;
use crate::drivers::event::Woke;
use crate::features::attachments::new_attachment;
use crate::{SessionMessage, SessionMessages, SessionReply, SessionSaid};
use clerse_protocol::{
    AccountId, Author, EndReason, Node, NodeContent, NodeId, NodeStatus, ProjectId, Role,
    ToolOutput,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;

const SHOWN_AT: &str = "SELECT COALESCE(
         (SELECT parent_node_id FROM agents WHERE id = nodes.agent_id), id) AS shown_at
     FROM nodes WHERE claude_session_id = ?1
     UNION SELECT node_id FROM asides
     WHERE claude_session_id = ?1 AND deleted_at IS NULL AND node_id IS NOT NULL
     ORDER BY shown_at DESC";

const IS_KNOWN: &str = "SELECT
    EXISTS (SELECT 1 FROM nodes WHERE claude_session_id = ?1)
    OR EXISTS (SELECT 1 FROM asides WHERE claude_session_id = ?1)
    OR EXISTS (SELECT 1 FROM replaced_sessions WHERE session_id = ?1)";

const BEGUN_AT: &str = "SELECT id FROM nodes
    WHERE claude_session_id = ?1 AND created_at = ?2 AND last_message_uuid IS NOT NULL";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Opened {
    New(NodeId),
    Known(NodeId),
    Hidden,
    Empty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionEnd {
    pub reply: NodeId,
    pub session: String,
    pub read_after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Added {
    Written(Vec<NodeId>),
    WentOn,
}

impl Store {
    pub(crate) fn open_session(
        &self,
        project: ProjectId,
        account: AccountId,
        session: &str,
        title: Option<String>,
        messages: Vec<SessionMessage>,
    ) -> DbResult<Opened> {
        let mut db = self.db();
        let tx = db.transaction()?;
        if let Some(known) = known_on(&tx, session)? {
            return Ok(known);
        }
        let messages = up_to_the_last_uuid(messages);
        let line = Line {
            db: &tx,
            project,
            account,
            session,
            epoch: 0,
            tip: None,
            at: messages.iter().find_map(|m| m.at).unwrap_or_else(now_ms),
            written: vec![],
        };
        let Some(&head) = line.write(messages)?.first() else {
            return Ok(Opened::Empty);
        };
        repos::projects_folder_on(&tx, project, head)?;
        if title.is_some() {
            let mut node = self.node_on(&tx, head)?;
            node.content.title = title;
            node.content.title_by = Some(Author::Owner);
            save_node_on(&tx, &node)?;
        }
        tx.commit()?;
        Ok(Opened::New(head))
    }

    pub(crate) fn session_end(&self, reply: NodeId) -> DbResult<Option<SessionEnd>> {
        self.session_end_on(&self.db(), reply)
    }

    pub(crate) fn add_to_session(
        &self,
        end: &SessionEnd,
        read: SessionMessages,
    ) -> DbResult<Added> {
        let mut db = self.db();
        let tx = db.transaction()?;
        if self.session_end_on(&tx, end.reply)?.as_ref() != Some(end) {
            return Ok(Added::WentOn);
        }
        let mut written = vec![];
        for grown in read.grown.into_iter().filter(is_foreign) {
            written.extend(self.grow_on(&tx, &end.session, grown)?);
        }
        let is_first_foreign = read.new.first().is_some_and(is_foreign);
        let new = up_to_the_last_uuid(read.new.into_iter().filter(is_foreign).collect());
        let mut new = new.into_iter().peekable();
        let last = self.node_on(&tx, end.reply)?;
        if is_first_foreign
            && is_stand_in(&tx, &last)?
            && let Some(answer) = new.next_if(|m| matches!(m.said, SessionSaid::Reply(_)))
            && let SessionSaid::Reply(reply) = answer.said
        {
            let at = answer.at.unwrap_or(last.created_at);
            rewrite_on(&tx, last, answer.uuid, at, *reply)?;
            written.push(end.reply);
        }
        let last = self.node_on(&tx, end.reply)?;
        let line = Line {
            db: &tx,
            project: last.project_id,
            account: last.account_id,
            session: &end.session,
            epoch: last.content.session_epoch,
            tip: Some(last.id),
            at: last.created_at,
            written,
        };
        let written = line.write(new)?;
        tx.commit()?;
        Ok(Added::Written(written))
    }

    fn session_end_on(&self, db: &Connection, reply: NodeId) -> DbResult<Option<SessionEnd>> {
        let Some(node) = self.node_on(db, reply).optional()? else {
            return Ok(None);
        };
        let Some(session) = node.claude_session_id else {
            return Ok(None);
        };
        let is_end = node.status != NodeStatus::Streaming
            && shown_in(db, reply)?.is_some()
            && line_tip(db, reply)? == Some(reply)
            && ends_session_on(db, reply, &session, None)?;
        if !is_end {
            return Ok(None);
        }
        Ok(Some(SessionEnd {
            reply,
            session,
            read_after: self.last_resume_point(db, reply)?,
        }))
    }

    fn last_resume_point(&self, db: &Connection, reply: NodeId) -> DbResult<Option<String>> {
        let line = self.context_on(db, reply)?;
        let epoch = line.last().map(|step| step.session_epoch);
        let in_epoch = (line.iter().rev()).take_while(|step| Some(step.session_epoch) == epoch);
        for step in in_epoch.filter(|step| step.role == Role::Assistant) {
            let point = resume_point_on(db, step.id)?;
            if point.is_some() || self.node_on(db, step.id)?.content.replayed.is_some() {
                return Ok(point);
            }
        }
        Ok(None)
    }

    fn grow_on(
        &self,
        db: &Connection,
        session: &str,
        grown: SessionMessage,
    ) -> DbResult<Option<NodeId>> {
        let (Some(uuid), Some(at), SessionSaid::Reply(reply)) = (grown.uuid, grown.at, grown.said)
        else {
            return Ok(None);
        };
        let mut begun = vec![];
        let mut ids = db.prepare_cached(BEGUN_AT)?;
        for id in ids.query_map(params![session, at], |r| r.get(0))? {
            let node = self.node_on(db, id?)?;
            if begins(&node.content, &reply.content) {
                begun.push(node);
            }
        }
        let Some(node) = begun.pop().filter(|_| begun.is_empty()) else {
            return Ok(None);
        };
        let id = node.id;
        if resume_point_on(db, id)?.as_ref() == Some(&uuid) {
            return Ok(None);
        }
        rewrite_on(db, node, Some(uuid), at, *reply)?;
        Ok(Some(id))
    }
}

fn known_on(db: &Connection, session: &str) -> DbResult<Option<Opened>> {
    let mut shown_at = db.prepare_cached(SHOWN_AT)?;
    for node in shown_at.query_map([session], |r| r.get(0))? {
        if let Some(head) = shown_in(db, node?)? {
            return Ok(Some(Opened::Known(head)));
        }
    }
    let is_known: bool = db.query_row(IS_KNOWN, [session], |r| r.get(0))?;
    Ok(is_known.then_some(Opened::Hidden))
}

fn shown_in(db: &Connection, node: NodeId) -> DbResult<Option<NodeId>> {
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

fn is_foreign(message: &SessionMessage) -> bool {
    message.entrypoint.as_deref() != Some(ENTRYPOINT)
}

fn up_to_the_last_uuid(mut messages: Vec<SessionMessage>) -> Vec<SessionMessage> {
    let known = messages.iter().rposition(|m| m.uuid.is_some());
    messages.truncate(known.map_or(0, |last| last + 1));
    messages
}

fn stand_in() -> NodeContent {
    NodeContent {
        end: Some(EndReason::Cancelled),
        error: Some("cancelled".into()),
        ..Default::default()
    }
}

fn is_stand_in(db: &Connection, reply: &Node) -> DbResult<bool> {
    let empty = NodeContent {
        session_epoch: reply.content.session_epoch,
        ..stand_in()
    };
    Ok(reply.content == empty && resume_point_on(db, reply.id)?.is_some())
}

fn begins(content: &NodeContent, grown: &NodeContent) -> bool {
    let mut calls = grown.tools.iter().map(|call| &call.id);
    grown.text.starts_with(&content.text)
        && (content.tools.iter()).all(|call| calls.next() == Some(&call.id))
}

fn status_of(reply: &NodeContent) -> NodeStatus {
    match reply.error {
        Some(_) => NodeStatus::Error,
        None => NodeStatus::Done,
    }
}

fn rewrite_on(
    db: &Connection,
    mut node: Node,
    uuid: Option<String>,
    at: i64,
    reply: SessionReply,
) -> DbResult<()> {
    node.status = status_of(&reply.content);
    node.content = NodeContent {
        hidden: node.content.hidden,
        display_text: node.content.display_text,
        ..reply.content
    };
    save_node_on(db, &node)?;
    let session = node.claude_session_id.as_deref();
    stamp_on(db, node.id, at, session, uuid.as_deref())?;
    keep_outputs_on(db, node.id, &reply.whole_outputs)
}

fn stamp_on(
    db: &Connection,
    id: NodeId,
    at: i64,
    session: Option<&str>,
    uuid: Option<&str>,
) -> DbResult<()> {
    db.execute(
        "UPDATE nodes SET created_at = ?2, claude_session_id = ?3, last_message_uuid = ?4
         WHERE id = ?1",
        params![id, at, session, uuid],
    )?;
    Ok(())
}

fn keep_outputs_on(
    db: &Connection,
    reply: NodeId,
    outputs: &BTreeMap<String, ToolOutput>,
) -> DbResult<()> {
    for (call, output) in outputs {
        keep_output_on(db, reply, call, output)?;
    }
    Ok(())
}

struct Line<'a> {
    db: &'a Connection,
    project: ProjectId,
    account: AccountId,
    session: &'a str,
    epoch: u32,
    tip: Option<NodeId>,
    at: i64,
    written: Vec<NodeId>,
}

impl Line<'_> {
    fn write(
        mut self,
        messages: impl IntoIterator<Item = SessionMessage>,
    ) -> DbResult<Vec<NodeId>> {
        let mut unanswered = None;
        for SessionMessage { uuid, at, said, .. } in messages {
            let at = at.unwrap_or(self.at);
            match (said, unanswered.take()) {
                (SessionSaid::Person { text, attachments }, before) => {
                    if let Some(uuid) = before {
                        self.stop_without_an_answer(uuid)?;
                    }
                    let new: Vec<_> = (attachments.into_iter())
                        .map(|input| new_attachment(input, None))
                        .collect();
                    let content = NodeContent {
                        text,
                        attachments: attachments::insert_on(self.db, self.project, &new)?,
                        ..Default::default()
                    };
                    self.message(at, content)?;
                    unanswered = Some(uuid);
                }
                (SessionSaid::Reply(reply), before) => {
                    if before.is_none() {
                        let woken = NodeContent {
                            text: Woke::Unknown.words(),
                            woken: true,
                            ..Default::default()
                        };
                        self.message(at, woken)?;
                    }
                    self.reply(at, uuid, *reply)?;
                }
            }
        }
        if let Some(uuid) = unanswered {
            self.stop_without_an_answer(uuid)?;
        }
        Ok(self.written)
    }

    fn stop_without_an_answer(&mut self, message: Option<String>) -> DbResult<()> {
        let reply = SessionReply {
            content: stand_in(),
            ..Default::default()
        };
        self.reply(self.at, message, reply)
    }

    fn message(&mut self, at: i64, content: NodeContent) -> DbResult<()> {
        let id = self.insert(Role::User, NodeStatus::Done, content)?;
        self.at = at;
        stamp_on(self.db, id, at, None, None)
    }

    fn reply(&mut self, at: i64, uuid: Option<String>, reply: SessionReply) -> DbResult<()> {
        let id = self.insert(Role::Assistant, status_of(&reply.content), reply.content)?;
        self.at = at;
        stamp_on(self.db, id, at, Some(self.session), uuid.as_deref())?;
        keep_outputs_on(self.db, id, &reply.whole_outputs)
    }

    fn insert(&mut self, role: Role, status: NodeStatus, content: NodeContent) -> DbResult<NodeId> {
        let content = NodeContent {
            session_epoch: self.epoch,
            ..content
        };
        let account = Some(self.account);
        let node = insert_node_on(
            self.db,
            account,
            self.project,
            self.tip,
            role,
            status,
            content,
        )?;
        self.tip = Some(node.id);
        self.written.push(node.id);
        Ok(node.id)
    }
}

#[cfg(test)]
mod tests;
