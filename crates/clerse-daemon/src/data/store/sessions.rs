use super::clear::{line_tip, shown_in};
use super::nodes::{ends_session_on, resume_point_on};
use super::outputs::keep_output_on;
use super::{DbResult, Store, attachments, insert_node_on, save_node_on};
use crate::drivers::claude::is_only_ours;
use crate::drivers::event::Woke;
use crate::features::attachments::new_attachment;
use crate::features::session_messages::{
    SessionMessage, SessionMessages, SessionReply, SessionSaid,
};
use clerse_protocol::{
    AccountId, EndReason, Node, NodeContent, NodeId, NodeStatus, ProjectId, Role, ToolOutput,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;

const IS_LAST_OF_A_REPLY: &str = "SELECT EXISTS (
    SELECT 1 FROM nodes WHERE claude_session_id = ?1 AND last_message_uuid = ?2)";

const LABEL_SCOPE: &str = "claude_label";
const OUR_LABELS: &str = "SELECT key FROM settings WHERE scope = ?1";

const BEGUN_AT: &str = "SELECT id FROM nodes
    WHERE claude_session_id = ?1 AND created_at = ?2 AND last_message_uuid IS NOT NULL";

mod open;
pub(crate) use open::Opened;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionEnd {
    pub reply: NodeId,
    pub session: String,
    pub read_after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Added {
    Written {
        grown: Vec<NodeId>,
        new: Vec<NodeId>,
    },
    WentOn,
}

pub(crate) struct OurLabels(Vec<String>);

impl OurLabels {
    pub(crate) fn has(&self, entrypoint: Option<&str>) -> bool {
        entrypoint.is_some_and(|by| is_only_ours(by) || self.0.iter().any(|label| label == by))
    }
}

impl Store {
    pub(crate) fn remember_label(&self, label: &str) -> DbResult<()> {
        if is_only_ours(label) {
            return Ok(());
        }
        self.set_setting(LABEL_SCOPE, label, &true.into())
    }

    pub(crate) fn our_labels(&self) -> DbResult<OurLabels> {
        our_labels_on(&self.db())
    }

    pub(crate) fn session_end(&self, reply: NodeId) -> DbResult<Option<SessionEnd>> {
        self.session_end_on(&self.db(), reply)
    }

    pub(crate) fn read_from(&self, reply: NodeId) -> DbResult<Option<SessionEnd>> {
        let db = self.db();
        let node = self.node_on(&db, reply).optional()?;
        let session = node.and_then(|node| node.claude_session_id);
        session
            .map(|session| self.read_from_on(&db, reply, session))
            .transpose()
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
        let ours = our_labels_on(&tx)?;
        let is_foreign = |message: &SessionMessage| message.is_foreign(&ours);
        let mut rewritten = vec![];
        for grown in read.grown.into_iter().filter(is_foreign) {
            rewritten.extend(self.grow_on(&tx, &end.session, grown)?);
        }
        let is_first_foreign = read.new.first().is_some_and(is_foreign);
        let new = up_to_the_last_uuid(read.new.into_iter().filter(is_foreign).collect());
        let mut new = new.into_iter().peekable();
        let last = self.node_on(&tx, end.reply)?;
        if is_first_foreign
            && is_stand_in(&last)
            && let Some(answer) = new.next_if(|m| matches!(m.said, SessionSaid::Reply(_)))
            && let SessionSaid::Reply(reply) = answer.said
        {
            let at = answer.at.unwrap_or(last.created_at);
            rewrite_on(&tx, last, answer.uuid, at, *reply)?;
            rewritten.push(end.reply);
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
            repos: self.repos_of_reply_on(&tx, &last)?,
            written: vec![],
        };
        let new = line.write(new)?;
        tx.commit()?;
        Ok(Added::Written {
            grown: rewritten,
            new,
        })
    }

    pub(crate) fn is_last_of_a_reply(&self, session: &str, uuid: &str) -> DbResult<bool> {
        (self.db()).query_row(IS_LAST_OF_A_REPLY, [session, uuid], |r| r.get(0))
    }

    fn repos_of_reply_on(&self, db: &Connection, reply: &Node) -> DbResult<Option<Vec<String>>> {
        let message = reply.parent_id.map(|id| self.node_on(db, id)).transpose()?;
        Ok(message.and_then(|message| message.content.repos))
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
        Ok(Some(self.read_from_on(db, reply, session)?))
    }

    fn read_from_on(
        &self,
        db: &Connection,
        reply: NodeId,
        session: String,
    ) -> DbResult<SessionEnd> {
        Ok(SessionEnd {
            reply,
            session,
            read_after: self.last_resume_point(db, reply)?,
        })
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

fn our_labels_on(db: &Connection) -> DbResult<OurLabels> {
    let mut labels = db.prepare_cached(OUR_LABELS)?;
    let labels = labels.query_map([LABEL_SCOPE], |r| r.get(0))?;
    Ok(OurLabels(labels.collect::<DbResult<_>>()?))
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
        from_session_file: true,
        ..Default::default()
    }
}

fn is_stand_in(reply: &Node) -> bool {
    let empty = NodeContent {
        session_epoch: reply.content.session_epoch,
        session_note: reply.content.session_note,
        ..stand_in()
    };
    reply.content == empty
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
        session_note: node.content.session_note,
        from_session_file: true,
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
    repos: Option<Vec<String>>,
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
        let content = NodeContent {
            repos: self.repos.clone(),
            ..content
        };
        let id = self.insert(Role::User, NodeStatus::Done, content)?;
        self.at = at;
        stamp_on(self.db, id, at, None, None)
    }

    fn reply(&mut self, at: i64, uuid: Option<String>, reply: SessionReply) -> DbResult<()> {
        let content = NodeContent {
            from_session_file: true,
            ..reply.content
        };
        let id = self.insert(Role::Assistant, status_of(&content), content)?;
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
