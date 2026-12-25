use super::{DENY_NOTE, Place, Plan, not_hidden, one_time_notes, refuse_followed, root_of};
use crate::data::store::{Along, NewAttachment, NewBranch};
use crate::errors::{bad_request, internal, not_found};
use crate::features::attachments::{base64_len, input_of};
use crate::features::plan::PlanNote;
use crate::features::{clear, mode, reports, saved_prompts};
use crate::{App, TurnSlot};
use clerse_protocol::{
    AgentId, AttachmentId, AttachmentInput, AttachmentKind, AttachmentRef, Event, Node,
    NodeContent, NodeStatus, RpcError,
};

pub(super) struct Stored {
    pub(super) user: Node,
    pub(super) assistant: Node,
    pub(super) attachments: Vec<AttachmentInput>,
    pub(super) plan_note: Option<(AttachmentId, PlanNote)>,
}

pub(super) fn store(
    app: &App,
    place: &mut Place,
    plan: &mut Plan,
    new: Vec<(AttachmentInput, u64)>,
    slot: &TurnSlot,
) -> Result<Stored, RpcError> {
    let _clear_order = app.clear_changes();
    not_hidden(app, place.target.id)?;
    if let Some(saved) = &plan.saved {
        saved_prompts::check_unchanged(app, saved)?;
        refuse_followed(app, place.target.id)?;
    }
    let target = app.store.get_node(place.target.id).map_err(internal)?;
    place.target = target.ok_or_else(|| not_found("that message is gone"))?;
    place.root = root_of(app, place.target.id)?;
    let project = place.project.id;
    let mut with = Attached::default();
    if place.resend {
        with.again(app, &place.target)?;
    }
    for (input, size) in new {
        with.add(NewAttachment {
            input,
            size,
            view: None,
        });
    }
    let (plan_note, deny_from) = match plan.last {
        Some(p) => {
            let goes_on = !place.resend && !place.is_draft && place.head.is_some();
            let (note, deny) = one_time_notes(app, p, plan.account, goes_on)?;
            (note, deny.then_some(p))
        }
        None => (None, None),
    };
    let plan_note = plan_note.map(|n| {
        let at = with.note("Plan changes from a side question", n.text());
        (at, n)
    });
    if deny_from.is_some() {
        with.note("Side-question denials", DENY_NOTE.to_owned());
    }
    let resent = place.resend.then_some(place.target.id);
    let line = clear::epoch_suffix(&place.chain, plan.epoch);
    let reports = reports::owed(app, line, resent)?;
    for report in &reports {
        if let Some((name, text)) = &report.note {
            with.note(name, text.clone());
        }
    }
    for (view_id, a) in std::mem::take(&mut plan.linked) {
        let size = match a.kind {
            AttachmentKind::Image => base64_len(&a.data).unwrap_or(0),
            _ => a.data.len() as u64,
        };
        with.add(NewAttachment {
            input: a,
            size,
            view: Some(view_id),
        });
    }

    let reply = NodeContent {
        session_epoch: plan.epoch,
        replayed: plan.told.replayed.clone(),
        ..Default::default()
    };
    let told: Vec<AgentId> = reports.iter().map(|r| r.agent).collect();
    let stored = if place.is_draft {
        send_draft(app, place, plan, &with, reply, &told)
    } else {
        store_message(app, place, plan, &with, reply, &told)
    };
    let (user, assistant) = stored?;
    let plan_note = plan_note.map(|(at, n)| (user.content.attachments[at].id, n));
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
    if let Some(saved) = &plan.saved {
        saved_prompts::announce_window(app, project, saved.node_id);
    }
    Ok(Stored {
        user,
        assistant,
        attachments: with.into_inputs(),
        plan_note,
    })
}

#[derive(Default)]
struct Attached {
    again: Vec<AttachmentInput>,
    refs: Vec<AttachmentRef>,
    new: Vec<NewAttachment>,
}

impl Attached {
    pub(super) fn again(&mut self, app: &App, original: &Node) -> Result<(), RpcError> {
        for r in &original.content.attachments {
            if let Some(a) = app.store.get_attachment(r.id).map_err(internal)? {
                self.again.push(input_of(a));
                self.refs.push(r.clone());
            }
        }
        Ok(())
    }

    fn add(&mut self, new: NewAttachment) -> usize {
        self.new.push(new);
        self.refs.len() + self.new.len() - 1
    }

    fn note(&mut self, name: &str, data: String) -> usize {
        let size = data.len() as u64;
        let input = AttachmentInput {
            kind: AttachmentKind::Note,
            name: name.into(),
            media_type: None,
            data,
        };
        self.add(NewAttachment {
            input,
            size,
            view: None,
        })
    }

    fn into_inputs(self) -> Vec<AttachmentInput> {
        let new = self.new.into_iter().map(|n| n.input);
        self.again.into_iter().chain(new).collect()
    }
}

fn send_draft(
    app: &App,
    place: &Place,
    plan: &Plan,
    with: &Attached,
    reply: NodeContent,
    reports: &[AgentId],
) -> Result<(Node, Node), RpcError> {
    let target = &place.target;
    if place.head == Some(target.id) && target.parent_id.is_some() {
        mode::ensure_window_head(&app.store, target.id, plan.mode)?;
    }
    let sent = |n: &mut Node| {
        n.content.text = plan.prompt.clone();
        n.content.attachments = with.refs.clone();
        n.content.model = plan.options.model.clone();
        n.content.effort = plan.options.effort.clone();
        n.account_id = plan.account;
        n.content.permission_mode = Some(plan.mode);
        n.content.send_id = plan.send_id;
        n.status = NodeStatus::Done;
        crate::features::describe::apply_initial_auto_meta(n, &plan.prompt);
    };
    let saved = plan.saved.as_ref().map(|p| p.id);
    let (n, reply) = (app.store)
        .send_draft(target.id, sent, reply, reports, &with.new, saved)
        .map_err(internal)?
        .ok_or_else(|| bad_request("that draft was sent already"))?;
    app.emit(place.project.id, Event::NodeUpdated { node: n.clone() });
    Ok((n, reply))
}

fn store_message(
    app: &App,
    place: &Place,
    plan: &Plan,
    with: &Attached,
    reply: NodeContent,
    reports: &[AgentId],
) -> Result<(Node, Node), RpcError> {
    let project = place.project.id;
    let (parent, starts_window) = (place.after(), place.head.is_none());
    let mut content = NodeContent {
        text: plan.prompt.clone(),
        resend_of: place.resend.then_some(place.target.id),
        attachments: with.refs.clone(),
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
        attach: &with.new,
        sent: plan.saved.as_ref().map(|p| p.id),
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
