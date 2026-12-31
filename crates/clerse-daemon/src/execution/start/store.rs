use super::message::{NOTE_OF_CLERSE, WHO_WROTE_IT};
use super::{DENY_NOTE, Place, Plan, not_hidden, one_time_notes, root_of, went_on};
use crate::data::store::{Along, NewAttachment, NewBranch, Step};
use crate::errors::{bad_request, internal, not_found};
use crate::features::attachments::{input_of, new_attachment};
use crate::features::plan::PlanNote;
use crate::features::{clear, inbox, mode, quiet, reports, same_folder, saved_prompts, shells};
use crate::{App, TurnSlot};
use clerse_protocol::{
    AgentId, AttachmentId, AttachmentInput, AttachmentKind, AttachmentRef, Event, Node,
    NodeContent, NodeId, NodeStatus, RpcError,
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
    new: Vec<NewAttachment>,
    slot: &TurnSlot,
) -> Result<Stored, RpcError> {
    not_hidden(app, place.target.id)?;
    let saved_left = match plan.saved {
        Some(read) => {
            let left = saved_prompts::left_without(app, read)?;
            let line = app.store.window_line_ids(read.window).map_err(internal)?;
            if line.last() != Some(&place.target.id) {
                return Err(went_on());
            }
            Some((read.window, left))
        }
        None => None,
    };
    if let Some(taken) = &plan.taken {
        let line = app.store.window_line_ids(taken.head).map_err(internal)?;
        if line.last() != Some(&place.target.id) || !inbox::may_go(app, taken)? {
            return Err(went_on());
        }
    }
    let bypass_end = match place.head {
        Some(head) => mode::bypass_end(app, head, plan.setup.cli.driver)?,
        None => None,
    };
    let target = app.store.get_node(place.target.id).map_err(internal)?;
    place.target = target.ok_or_else(|| not_found("that message is gone"))?;
    place.root = root_of(app, place.target.id)?;
    let project = place.project.id;
    let mut with = Attached::default();
    if place.resend {
        with.again(app, plan, &place.target)?;
    }
    for a in new {
        with.add(a);
    }
    let line = clear::epoch_suffix(&place.chain, plan.epoch);
    let (plan_note, deny_from) = match plan.last {
        Some(p) if plan.takes_attachments => {
            let goes_on = place.head.filter(|_| !place.is_draft);
            let first = goes_on.and_then(|head| first_reply(line, head));
            let (note, deny) = one_time_notes(app, p, plan.account, first)?;
            (note, first.filter(|_| deny))
        }
        _ => (None, None),
    };
    let plan_note = plan_note.map(|n| {
        let at = with.note("Plan changes from a side question", n.text());
        (at, n)
    });
    if deny_from.is_some() {
        with.note("Side-question denials", DENY_NOTE.to_owned());
    }
    let resent = place.resend.then_some(place.target.id);
    let reports = match plan.takes_attachments {
        true => reports::owed(app, line, resent)?,
        false => vec![],
    };
    for report in &reports {
        if let Some((name, text)) = &report.note {
            with.note(name, text.clone());
        }
    }
    let waiting = match place.head {
        Some(head) if plan.takes_attachments => {
            let mut waiting = quiet::of_commands_on(app, head, line)?;
            waiting.extend(same_folder::notes(app, head)?);
            waiting
        }
        _ => vec![],
    };
    let (notes, texts): (Vec<_>, Vec<_>) = waiting.into_iter().unzip();
    for text in texts {
        with.note(NOTE_OF_CLERSE, text);
    }
    for (view_id, a) in std::mem::take(&mut plan.linked) {
        with.add(new_attachment(a, Some(view_id)));
    }

    let reply = NodeContent {
        session_epoch: plan.epoch,
        replayed: plan.told.replayed.clone(),
        session_note: plan.note,
        ..Default::default()
    };
    let told: Vec<AgentId> = reports.iter().map(|r| r.agent).collect();
    let along = Along {
        starts: None,
        reports: &told,
        attach: &with.new,
        sent: plan.saved.map(|read| read.id),
        taken: plan.taken.as_ref(),
        notes: &notes,
        uses_up: plan.uses_up(),
        ends_bypass: bypass_end.as_ref().map(|end| end.head),
    };
    let stored = if place.is_draft {
        send_draft(app, place, plan, &with.refs, reply, along)
    } else {
        store_message(app, place, plan, &with.refs, reply, along)
    };
    let (user, assistant) = stored?;
    if let Some(end) = bypass_end {
        end.announce(app, project);
    }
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
    if let Some(taken) = &plan.taken {
        if let Some(shell) = plan.shell {
            shells::announce(app, shell, app.store.shell(shell));
        }
        inbox::announce(app, taken.head)?;
    } else {
        if plan.shell.is_none() && plan.by.is_none() {
            inbox::owner_spoke(app, mode::window_head(&app.store, user.id)?);
        }
        if let Some(head) = place.head.filter(|_| !notes.is_empty()) {
            inbox::notes_changed(app, head);
        }
    }
    if let Some((window, left)) = saved_left {
        saved_prompts::announce(app, project, window, left);
    }
    Ok(Stored {
        user,
        assistant,
        attachments: with.into_inputs(),
        plan_note,
    })
}

fn first_reply(line: &[Step], head: NodeId) -> Option<NodeId> {
    let at = line.iter().position(|s| s.id == head)?;
    line.get(at + 1).map(|s| s.id)
}

#[derive(Default)]
struct Attached {
    again: Vec<AttachmentInput>,
    refs: Vec<AttachmentRef>,
    new: Vec<NewAttachment>,
}

impl Attached {
    pub(super) fn again(
        &mut self,
        app: &App,
        plan: &Plan,
        original: &Node,
    ) -> Result<(), RpcError> {
        let still_theirs = plan.by.is_some();
        for r in &original.content.attachments {
            if r.kind == AttachmentKind::Note && r.name == WHO_WROTE_IT && !still_theirs {
                continue;
            }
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
        let input = AttachmentInput {
            kind: AttachmentKind::Note,
            name: name.into(),
            media_type: None,
            data,
        };
        self.add(new_attachment(input, None))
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
    attached: &[AttachmentRef],
    reply: NodeContent,
    along: Along,
) -> Result<(Node, Node), RpcError> {
    let target = &place.target;
    if place.head == Some(target.id) && target.parent_id.is_some() {
        mode::ensure_window_head(&app.store, target.id, plan.mode)?;
    }
    let sent = |n: &mut Node| {
        n.content.text = plan.prompt.clone();
        n.content.attachments = attached.to_vec();
        n.content.model = plan.options.model.clone();
        n.content.effort = plan.options.effort.clone();
        n.content.repos = Some(plan.setup.folders.repos());
        n.account_id = plan.account;
        n.content.permission_mode = Some(plan.mode);
        n.content.send_id = plan.send_id;
        n.content.written_by = plan.by;
        n.status = NodeStatus::Done;
        crate::features::describe::apply_initial_auto_meta(n, &plan.prompt);
    };
    let (n, reply) = (app.store)
        .send_draft(target.id, sent, reply, along)
        .map_err(internal)?
        .ok_or_else(|| bad_request("that draft was sent already"))?;
    app.emit(place.project.id, Event::NodeUpdated { node: n.clone() });
    Ok((n, reply))
}

fn store_message(
    app: &App,
    place: &Place,
    plan: &Plan,
    attached: &[AttachmentRef],
    reply: NodeContent,
    along: Along,
) -> Result<(Node, Node), RpcError> {
    let project = place.project.id;
    let (parent, starts_window) = (place.after(), place.head.is_none());
    let mut content = NodeContent {
        text: plan.prompt.clone(),
        resend_of: place.resend.then_some(place.target.id),
        attachments: attached.to_vec(),
        model: plan.options.model.clone(),
        effort: plan.options.effort.clone(),
        permission_mode: Some(plan.mode),
        session_epoch: plan.epoch,
        shell_id: plan.shell,
        send_id: plan.send_id,
        written_by: plan.by,
        repos: Some(plan.setup.folders.repos()),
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
        ..along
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
