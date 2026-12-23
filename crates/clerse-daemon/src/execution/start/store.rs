use super::{DENY_NOTE, Place, Plan, not_hidden, one_time_notes, root_of};
use crate::data::store::{Along, NewBranch};
use crate::errors::{bad_request, internal, not_found};
use crate::features::attachments::base64_len;
use crate::features::plan::PlanNote;
use crate::features::{clear, mode, reports};
use crate::{App, TurnSlot};
use clerse_protocol::{
    AgentId, AttachmentId, AttachmentInput, AttachmentKind, AttachmentRef, Event, Node,
    NodeContent, NodeStatus, ProjectId, RpcError, ViewId,
};

pub(super) struct Stored {
    pub(super) user: Node,
    pub(super) assistant: Node,
    pub(super) attachments: Vec<AttachmentInput>,
    pub(super) plan_note: Option<(AttachmentId, PlanNote)>,
}

/// Takes `plan.linked`.
pub(super) fn store(
    app: &App,
    place: &mut Place,
    plan: &mut Plan,
    new: Vec<(AttachmentInput, u64)>,
    slot: &TurnSlot,
) -> Result<Stored, RpcError> {
    // `node.delete` does not find a turn that starts a window before its first message.
    let _clear_order = app.clear_changes();
    not_hidden(app, place.target.id)?;
    // A `/clear` since `find` can have cut the branch loose.
    let target = app.store.get_node(place.target.id).map_err(internal)?;
    place.target = target.ok_or_else(|| not_found("that message is gone"))?;
    place.root = root_of(app, place.target.id)?;
    let project = place.project.id;
    let mut with = Attached::default();
    if place.resend {
        with.again(app, &place.target)?;
    }
    for (a, size) in new {
        with.add(app, project, a, size, None)?;
    }
    // The reply whose owed deny note this turn carries. Notes are taken once the message is stored.
    let (plan_note, deny_from) = match plan.last {
        Some(p) => {
            let goes_on = !place.resend && !place.is_draft && place.head.is_some();
            let (note, deny) = one_time_notes(app, p, plan.account, goes_on)?;
            (note, deny.then_some(p))
        }
        None => (None, None),
    };
    let plan_note = match plan_note {
        Some(n) => Some((
            with.note(app, project, "Plan changes from a side question", n.text())?,
            n,
        )),
        None => None,
    };
    if deny_from.is_some() {
        with.note(app, project, "Side-question denials", DENY_NOTE.to_owned())?;
    }
    let resent = place.resend.then_some(place.target.id);
    let line = clear::epoch_suffix(&place.chain, plan.epoch);
    let reports = reports::owed(app, line, resent)?;
    for report in &reports {
        if let Some((name, text)) = &report.note {
            with.note(app, project, name, text.clone())?;
        }
    }
    for (view_id, a) in std::mem::take(&mut plan.linked) {
        let size = match a.kind {
            AttachmentKind::Image => base64_len(&a.data).unwrap_or(0),
            _ => a.data.len() as u64,
        };
        with.add(app, project, a, size, Some(view_id))?;
    }

    let reply = NodeContent {
        session_epoch: plan.epoch,
        replayed: plan.told.replayed.clone(),
        ..Default::default()
    };
    let told: Vec<AgentId> = reports.iter().map(|r| r.agent).collect();
    let stored = if place.is_draft {
        send_draft(app, place, plan, with.refs, reply, &told)
    } else {
        store_message(app, place, plan, with.refs, reply, &told)
    };
    let (user, assistant) = stored?;
    // The reply needs its turn from here on: nothing may fail any more.
    slot.writes(assistant.id);
    if let Some((_, n)) = &plan_note {
        crate::features::plan::take_note(app, n);
    }
    if let Some(reply) = deny_from
        && let Err(e) = app.store.take_deny_note(reply, user.id)
    {
        eprintln!("clerse-daemon: the denials of node {reply} will be told once more: {e}");
    }
    app.emit(
        project,
        Event::NodeCreated {
            node: assistant.clone(),
        },
    );
    Ok(Stored {
        user,
        assistant,
        attachments: with.inputs,
        plan_note,
    })
}

#[derive(Default)]
struct Attached {
    inputs: Vec<AttachmentInput>,
    refs: Vec<AttachmentRef>,
}

impl Attached {
    /// The same rows, on a new node.
    pub(super) fn again(&mut self, app: &App, original: &Node) -> Result<(), RpcError> {
        for r in &original.content.attachments {
            if let Some(a) = app.store.get_attachment(r.id).map_err(internal)? {
                self.inputs.push(AttachmentInput {
                    kind: a.attachment.kind,
                    name: a.attachment.name,
                    media_type: a.attachment.media_type,
                    data: a.data,
                });
                self.refs.push(r.clone());
            }
        }
        Ok(())
    }

    /// `view`: the View it is a copy of.
    fn add(
        &mut self,
        app: &App,
        project: ProjectId,
        a: AttachmentInput,
        size: u64,
        view: Option<ViewId>,
    ) -> Result<AttachmentId, RpcError> {
        let r = (app.store)
            .insert_attachment(project, &a, size, view)
            .map_err(internal)?;
        let id = r.id;
        self.refs.push(r);
        self.inputs.push(a);
        Ok(id)
    }

    fn note(
        &mut self,
        app: &App,
        project: ProjectId,
        name: &str,
        data: String,
    ) -> Result<AttachmentId, RpcError> {
        let a = AttachmentInput {
            kind: AttachmentKind::Note,
            name: name.into(),
            media_type: None,
            data,
        };
        let size = a.data.len() as u64;
        self.add(app, project, a, size, None)
    }
}

fn send_draft(
    app: &App,
    place: &Place,
    plan: &Plan,
    attachments: Vec<AttachmentRef>,
    reply: NodeContent,
    reports: &[AgentId],
) -> Result<(Node, Node), RpcError> {
    let target = &place.target;
    // Sent, it would rank by its id: a draft that does not continue its parent stays a window of
    // its own.
    if place.head == Some(target.id) && target.parent_id.is_some() {
        mode::ensure_window_head(&app.store, target.id, plan.mode)?;
    }
    // On the row as it is now: a `chat.update` since `target` was read keeps its fields.
    let sent = |n: &mut Node| {
        n.content.text = plan.prompt.clone();
        n.content.attachments = attachments;
        n.content.model = plan.options.model.clone();
        n.content.effort = plan.options.effort.clone();
        n.account_id = plan.account;
        n.content.permission_mode = Some(plan.mode);
        n.content.send_id = plan.send_id;
        n.status = NodeStatus::Done;
        crate::features::describe::apply_initial_auto_meta(n, &plan.prompt);
    };
    let (n, reply) = (app.store.send_draft(target.id, sent, reply, reports))
        .map_err(internal)?
        .ok_or_else(|| bad_request("that draft was sent already"))?;
    app.emit(place.project.id, Event::NodeUpdated { node: n.clone() });
    Ok((n, reply))
}

fn store_message(
    app: &App,
    place: &Place,
    plan: &Plan,
    attachments: Vec<AttachmentRef>,
    reply: NodeContent,
    reports: &[AgentId],
) -> Result<(Node, Node), RpcError> {
    let project = place.project.id;
    let (parent, starts_window) = (place.after(), place.head.is_none());
    let mut content = NodeContent {
        text: plan.prompt.clone(),
        resend_of: place.resend.then_some(place.target.id),
        attachments,
        model: plan.options.model.clone(),
        effort: plan.options.effort.clone(),
        permission_mode: Some(plan.mode),
        session_epoch: plan.epoch,
        shell_id: plan.shell,
        send_id: plan.send_id,
        ..Default::default()
    };
    if starts_window && let Some(p) = parent {
        content.branch_head = true;
        content.branch_of = crate::features::chat::next_message(app, p)?;
    }
    if !place.resend && starts_window && parent.is_some() {
        if let Some(t) = crate::features::describe::auto_branch_title(&plan.prompt) {
            content.title = Some(t);
            content.title_by = Some(clerse_protocol::Author::Agent);
        }
        if let Some(d) = crate::features::describe::auto_branch_description(&plan.prompt) {
            content.description = Some(d);
            content.described_by = Some(clerse_protocol::Author::Agent);
        }
    }
    let replaced = if place.resend {
        Some(app.store.standing(place.target.id).map_err(internal)?)
    } else {
        None
    };
    let along = Along {
        starts: (starts_window && parent.is_some()).then_some(NewBranch {
            mode: plan.mode,
            aside: plan.aside,
        }),
        reports,
    };
    let (n, reply) = (app.store)
        .insert_turn(plan.account, project, parent, content, reply, along)
        .map_err(internal)?;
    if !starts_window
        && !place.resend
        && let Some(head) = place.head
        && plan.last.is_none()
        && plan.shell.is_none()
    {
        // The first message after `/clear` names the chat, unless the owner did.
        let mut meta_changed = false;
        let titled = app.store.patch_visible_node(head, |h| {
            let before = (h.content.title.clone(), h.content.description.clone());
            crate::features::describe::apply_initial_auto_meta(h, &plan.prompt);
            meta_changed = (h.content.title.clone(), h.content.description.clone()) != before;
            Ok::<(), RpcError>(())
        });
        match titled {
            Ok(Some(Ok(node))) if meta_changed => app.emit(project, Event::NodeUpdated { node }),
            Ok(_) => {}
            Err(e) => eprintln!("clerse-daemon: could not name chat {head}: {e}"),
        }
    }
    // The attempt that left first, so a client never sees two in one place.
    if let Some(id) = replaced {
        match app.store.get_node(id) {
            Ok(Some(node)) => app.emit(project, Event::NodeUpdated { node }),
            Ok(None) => {}
            Err(e) => eprintln!("clerse-daemon: could not read node {id}: {e}"),
        }
    }
    app.emit(project, Event::NodeCreated { node: n.clone() });
    if starts_window {
        mode::announce(app, &n, plan.mode);
    }
    Ok((n, reply))
}
