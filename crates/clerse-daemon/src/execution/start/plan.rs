use super::{Place, Request, Words, check_effort, check_mode, check_model, check_prompt};
use crate::data::store::{Step, Taken};
use crate::drivers::{Folders, GoesOn, Origin, PromptText, Purpose, Setup};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::catch_up::Caught;
use crate::execution::history::{Replay, Retry, Told, other_agents_last, was_cut_short};
use crate::execution::turn::{Reuse, has_begun};
use crate::features::attachments::check_attachments;
use crate::features::plan::PlanNote;
use crate::features::saved_prompts::ReadPrompt;
use crate::features::{accounts, agent_tools, clear, figures, folder, mode, repos};
use crate::{App, drivers};
use clerse_protocol::{
    AccountId, AsideId, AttachmentInput, AttachmentKind, Driver, EndReason, ErrorCode, Node,
    NodeContent, NodeId, NodeStatus, PermissionMode, Role, RpcError, SessionNote, ShellId,
    TurnOptions, ViewId, Writer, WrittenBy,
};
use std::path::Path;

pub(super) const DENY_NOTE: &str =
    "Earlier tool denials came from side-question mode; tools now go through normal approval.";

/// One task list per chat, for its turns and its btws; a new one when another account goes on after
/// `node` (`other_agents_last`). It is named by the window the epoch began in, so a branch that
/// `/clear` cuts loose keeps it (ADR 0015).
pub(crate) fn task_list_id(
    app: &App,
    node: NodeId,
    epoch: u32,
    account: AccountId,
) -> Result<String, RpcError> {
    let context = app.store.context(node).map_err(internal)?;
    task_list_after(app, &context, node, epoch, account)
}

fn task_list_after(
    app: &App,
    context: &[Step],
    node: NodeId,
    epoch: u32,
    account: AccountId,
) -> Result<String, RpcError> {
    let context = clear::epoch_suffix(context, epoch);
    let start = context.first().map_or(node, |s| s.id);
    let mut root = mode::window_head(&app.store, start)?;
    while let Some(head) = app.store.get_node(root).map_err(internal)?
        && head.content.session_epoch == epoch
        && let Some(beside) = head.content.branch_of
        && let Some(beside) = app.store.get_node(beside).map_err(internal)?
        && beside.content.session_epoch == epoch
    {
        root = mode::window_head(&app.store, epoch_start(app, beside.id, epoch)?)?;
    }
    let created = app
        .store
        .get_node(root)
        .map_err(internal)?
        .map_or(0, |n| n.created_at);
    let list = task_list_of(root, created, epoch);
    Ok(match other_agents_last(context, account) {
        Some(reply) => format!("{list}-m{reply}"),
        None => list,
    })
}

fn epoch_start(app: &App, node: NodeId, epoch: u32) -> Result<NodeId, RpcError> {
    let context = app.store.context(node).map_err(internal)?;
    let first = clear::epoch_suffix(&context, epoch).first();
    Ok(first.map_or(node, |s| s.id))
}

pub(super) fn task_list_of(root: NodeId, created_at: i64, epoch: u32) -> String {
    if epoch == 0 {
        format!("clerse-{root}-{created_at}")
    } else {
        format!("clerse-{root}-{created_at}-e{epoch}")
    }
}

pub(crate) fn root_of(app: &App, id: NodeId) -> Result<NodeId, RpcError> {
    (app.store.chat_head(id).map_err(internal)?).ok_or_else(|| not_found(format!("no node {id}")))
}

pub(super) struct Plan {
    pub(super) epoch: u32,
    pub(super) mode: PermissionMode,
    pub(super) prompt: String,
    pub(super) options: TurnOptions,
    pub(super) shell: Option<ShellId>,
    pub(super) aside: Option<AsideId>,
    pub(super) send_id: Option<u64>,
    pub(super) saved: Option<ReadPrompt>,
    pub(super) by: Option<WrittenBy>,
    pub(super) taken: Option<Taken>,
    pub(super) account: AccountId,
    pub(super) last: Option<NodeId>,
    pub(super) takes_attachments: bool,
    pub(super) linked: Vec<(ViewId, AttachmentInput)>,
    pub(super) setup: Setup,
    pub(super) origin: Origin,
    pub(super) told: Told,
    pub(super) retry: Option<Retry>,
    pub(super) cost_base: Option<f64>,
    pub(super) note: Option<SessionNote>,
    pub(super) reuse: Option<Reuse>,
}

impl Plan {
    pub(super) fn goes_on_once_from(&self) -> Option<NodeId> {
        let once = drivers::goes_on(self.setup.cli.driver) == GoesOn::Once;
        self.last.filter(|_| once && self.origin != Origin::New)
    }

    pub(super) fn uses_up(&self) -> Option<NodeId> {
        let continues = matches!(self.origin, Origin::Continue { .. });
        self.goes_on_once_from().filter(|_| continues)
    }
}

fn origin(
    app: &App,
    place: &Place,
    driver: Driver,
    last: &Node,
    point: Option<String>,
    session_id: String,
    works_in: &Path,
) -> Result<Origin, RpcError> {
    let cut_short = was_cut_short(last);
    let rewound = place.caught == Some(Caught::Rewound);
    let total_anew = point.is_none() && !place.caught.is_some_and(Caught::hides_the_total);
    let moves = works_in != Path::new(&repos::ran_in(app, &place.project, last)?);
    let at = point.filter(|_| !cut_short);
    let goes_on = drivers::goes_on(driver);
    let itself = match goes_on {
        GoesOn::AtItsEnd => {
            (at.is_some() || cut_short)
                && !rewound
                && ends_its_line(app, place, last.id, &session_id)?
        }
        GoesOn::InACopy => false,
        GoesOn::Once => at.is_some() && !place.resend,
    };
    Ok(match at {
        at if itself && !moves => Origin::Continue {
            session_id,
            at,
            after: last.id,
            total_anew,
        },
        None if rewound => Origin::New,
        _ if cut_short || (goes_on == GoesOn::Once && !itself) => Origin::New,
        at => Origin::Fork {
            session_id,
            at,
            moves,
        },
    })
}

fn ends_its_line(app: &App, place: &Place, last: NodeId, session: &str) -> Result<bool, RpcError> {
    let Some(head) = place.head.filter(|_| !place.resend) else {
        return Ok(false);
    };
    Ok(head == mode::window_head(&app.store, last)?
        && (app.store.ends_session(last, session, None)).map_err(internal)?)
}

pub(super) fn plan(
    app: &App,
    place: &Place,
    epoch: u32,
    asked: &Request,
    folders: Folders,
) -> Result<Plan, RpcError> {
    let Place {
        target, project, ..
    } = place;
    let (prompt, options) = match &asked.words {
        Words::Resend(edited) => {
            let stored = &target.content;
            let prompt = (edited.clone()).unwrap_or_else(|| stored.text.clone());
            let only_files = stored.text.trim().is_empty() && !stored.attachments.is_empty();
            if edited.is_some() || !only_files {
                check_prompt(&prompt)?;
            }
            let options = match asked.options == TurnOptions::default() {
                true => TurnOptions {
                    account_id: Some(target.account_id),
                    model: target.content.model.clone(),
                    effort: target.content.effort.clone(),
                },
                false => asked.options.clone(),
            };
            (prompt, options)
        }
        Words::Send(_) | Words::Saved(..) | Words::Message(..)
            if target.status == NodeStatus::Streaming =>
        {
            return Err(RpcError::new(
                ErrorCode::Busy,
                "that reply is still being written",
            ));
        }
        Words::Send(prompt) => (prompt.clone(), asked.options.clone()),
        Words::Saved(text, _) | Words::Message(text, _) => (text.clone(), asked.options.clone()),
    };
    if let Some(e) = &options.effort {
        check_effort(e)?;
    }
    let account = options.account_id.unwrap_or(target.account_id);
    let mode = mode_now(app, place, asked, account)?;
    let by = written_by(place, asked);
    let text = text_for_the_cli(place, asked, &prompt);
    let shell = told_shell(place, asked);
    let task_list = task_list_after(app, &place.chain, target.id, epoch, account)?;
    let cli = accounts::cli(app, account)?;
    check_mode(cli.driver, mode)?;
    let attached = match place.resend {
        true => !target.content.attachments.is_empty(),
        false => !asked.attachments.is_empty(),
    };
    if let Some(why) = drivers::no_command(cli.driver, &text.whole(), attached) {
        return Err(bad_request(why));
    }
    let works_in = folders.works_in.named().to_owned();
    let own_settings = folder::for_turn(app, &folders, cli.driver)?;
    let model = match &options.model {
        Some(m) => Some(m.clone()),
        None => accounts::default_model(app, account)?,
    };
    if let Some(m) = &model {
        let from = if options.model.is_some() {
            ""
        } else {
            "the global/model setting: "
        };
        check_model(m).map_err(|e| bad_request(format!("{from}{}", e.message)))?;
    }

    let epoch_chain = clear::epoch_suffix(&place.chain, epoch);
    let last = epoch_chain.last().map(|n| n.id);
    let history = Replay::load(app, &works_in, epoch_chain, account)?;
    let tip = (last.map(|id| app.store.get_node(id)).transpose())
        .map_err(internal)?
        .flatten();
    let point = tip.as_ref().map(|tip| app.store.resume_point(tip.id));
    let point = point.transpose().map_err(internal)?.flatten();
    let session = history.session(tip.as_ref(), point.is_some());
    let cost_base = match &session {
        Some(_) if place.caught.is_some_and(Caught::hides_the_total) => None,
        Some(sid) => app.store.session_cost_base(sid).map_err(internal)?,
        None => Some(0.0),
    };
    let note = place.caught.and_then(Caught::note);
    let note = note.filter(|note| session.is_some() || *note != SessionNote::Rewound);
    let origin = match (session, &tip) {
        (Some(session), Some(last)) => {
            origin(app, place, cli.driver, last, point, session, &works_in)?
        }
        _ => Origin::New,
    };
    let resumes = origin.session().is_some();
    let retry = resumes.then(|| history.again(text.clone())).flatten();
    // An idle process that wrote the parent is written to (ADR 0009).
    let stopped = tip.as_ref().filter(|n| {
        n.account_id == account && n.content.end == Some(EndReason::Cancelled) && has_begun(n)
    });
    let reuse = match (last, stopped) {
        _ if place.resend || !place.caught.is_none_or(Caught::fits_its_process) => None,
        (Some(tip), None) => origin
            .at()
            .is_some()
            .then_some(Reuse { tip, stopped: None }),
        (Some(tip), Some(_)) => Some(Reuse {
            tip,
            stopped: Some(text.clone()),
        }),
        (None, _) => None,
    };

    let own_views = || asked.attachments.iter().filter_map(|a| a.view);
    let takes_attachments = drivers::takes_attachments(cli.driver, &text.whole());
    let mut linked = if place.resend || !takes_attachments {
        vec![]
    } else {
        let path = app.store.path(target.id).map_err(internal)?;
        let windows: Vec<NodeId> = path.iter().map(|s| s.first).collect();
        let known = if resumes { epoch_chain } else { &[] };
        crate::features::views::linked_context(app, project.id, &windows, known)?
    };
    linked.retain(|(v, _)| own_views().all(|own| own != *v));
    if !linked.is_empty() {
        let own = asked.attachments.iter().map(|a| &a.input);
        check_attachments(own.chain(linked.iter().map(|(_, a)| a))).map_err(|e| {
            bad_request(format!(
                "with the linked Views added: {} (unlink or trim a linked View)",
                e.message
            ))
        })?;
    }

    let can = drivers::capabilities(cli.driver);
    let kinds = (asked.attachments.iter().map(|a| a.input.kind))
        .chain(linked.iter().map(|(_, a)| a.kind))
        .chain((target.content.attachments.iter().filter(|_| place.resend)).map(|a| a.kind));
    if !can.images && kinds.into_iter().any(|k| k == AttachmentKind::Image) {
        return Err(bad_request(
            "this account's CLI takes no images: remove them, or pick another account",
        ));
    }

    let unfinished = tip.filter(|n| {
        was_cut_short(n) && n.content.session_cost_usd.is_none() && !n.content.from_session_file
    });
    let told = if let (true, Some(reply)) = (resumes, unfinished) {
        Told::just(history.cut_off(reply.id, text)?)
    } else if resumes {
        Told::just(text)
    } else {
        let own = target.content.attachments.iter().filter(|_| place.resend);
        let own = own.filter_map(|a| a.view_id);
        let along = linked.iter().map(|(v, _)| *v).chain(own).chain(own_views());
        let along = along.collect();
        history.along(along).afresh(text)?
    };

    let setup = Setup {
        cli,
        folders,
        model,
        effort: options.effort.clone(),
        purpose: Purpose::Chat { mode },
        chat_key: task_list,
        agent_tools: match can.agents {
            true => agent_tools::offered(app)?,
            false => None,
        },
        figures: figures::wanted(app)?,
        own_settings,
    };
    Ok(Plan {
        epoch,
        mode,
        prompt,
        options,
        account,
        send_id: asked.send_id,
        saved: match &asked.words {
            Words::Saved(_, read) => Some(*read),
            Words::Send(_) | Words::Resend(_) | Words::Message(..) => None,
        },
        by,
        taken: match &asked.words {
            Words::Message(_, written) => Some(written.taken.clone()),
            _ => None,
        },
        aside: asked.new_window.and_then(|branch| branch.aside),
        shell,
        last,
        takes_attachments,
        linked,
        setup,
        origin,
        told,
        retry,
        cost_base,
        note,
        reuse,
    })
}

pub(super) fn mode_now(
    app: &App,
    place: &Place,
    asked: &Request,
    account: AccountId,
) -> Result<PermissionMode, RpcError> {
    let mode = match asked.new_window {
        Some(branch) => branch.mode,
        None => match place.head {
            Some(head) => mode::for_window(&app.store, head, account)?,
            None => mode::for_account(&app.store, place.target.id, account)?,
        },
    };
    let writer = written_by(place, asked).map(|by| by.writer);
    let writer = if told_shell(place, asked).is_some() || writer == Some(Writer::Clerse) {
        last_writer(app, &place.chain)?
    } else {
        writer
    };
    Ok(match writer {
        Some(Writer::Chat | Writer::Unknown) => PermissionMode::Auto,
        Some(Writer::Owner | Writer::Clerse) | None => mode,
    })
}

fn written_by(place: &Place, asked: &Request) -> Option<WrittenBy> {
    match &asked.words {
        Words::Message(_, written) => Some(written.by).filter(|by| by.writer != Writer::Owner),
        Words::Resend(None) => place.target.content.written_by,
        Words::Send(_) | Words::Saved(..) | Words::Resend(Some(_)) => None,
    }
}

fn told_shell(place: &Place, asked: &Request) -> Option<ShellId> {
    match place.resend {
        true => place.target.content.shell_id,
        false => asked.shell,
    }
}

fn text_for_the_cli(place: &Place, asked: &Request, prompt: &str) -> PromptText {
    let edited = matches!(asked.words, Words::Resend(Some(_)));
    let report = told_shell(place, asked).is_some() && !edited;
    match written_by(place, asked) {
        Some(_) => PromptText::foreign(format!("This message is not from the user:\n\n{prompt}")),
        None if report => PromptText::foreign(prompt),
        None => PromptText::own(prompt),
    }
}

fn last_writer(app: &App, chain: &[Step]) -> Result<Option<Writer>, RpcError> {
    for step in chain.iter().rev().filter(|s| s.role == Role::User) {
        let message = app.store.get_node(step.id).map_err(internal)?;
        let Some(NodeContent {
            woken: false,
            shell_id: None,
            permission_mode: Some(_),
            written_by,
            ..
        }) = message.map(|m| m.content)
        else {
            continue;
        };
        let writer = written_by.map(|by| by.writer);
        if writer != Some(Writer::Clerse) {
            return Ok(writer);
        }
    }
    Ok(None)
}

pub(crate) fn setting_str(app: &App, key: &str) -> Result<Option<String>, RpcError> {
    let set: Option<String> = app.store.global(key).map_err(internal)?;
    Ok(set.filter(|s| !s.is_empty()))
}

pub(super) fn one_time_notes(
    app: &App,
    parent: NodeId,
    account: AccountId,
    first_reply: Option<NodeId>,
) -> Result<(Option<PlanNote>, bool), RpcError> {
    let plan = crate::features::plan::note_owed(app, parent, account);
    let deny = first_reply.map(|reply| app.store.deny_note_owed(reply));
    let deny = deny.transpose().map_err(internal)?.unwrap_or(false);
    Ok((plan, deny))
}
