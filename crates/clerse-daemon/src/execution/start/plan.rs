use super::{Place, Request, check_effort, check_mode, check_model, check_prompt};
use crate::data::store::Step;
use crate::drivers::{Origin, Purpose, Setup};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::history::{Replay, Retry, Told, other_agents_last};
use crate::execution::turn::{Reuse, has_begun};
use crate::features::attachments::check_attachments;
use crate::features::plan::PlanNote;
use crate::features::{accounts, agent_tools, clear, folder, mode};
use crate::{App, drivers};
use clerse_protocol::{
    AccountId, AsideId, AttachmentInput, AttachmentKind, EndReason, ErrorCode, NodeId, NodeStatus,
    PermissionMode, RpcError, ShellId, TurnOptions, ViewId,
};
use std::path::{Path, PathBuf};

/// For the first turn on a branch of a btw whose tool calls were denied (ADR 0007).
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

/// `context`: [`crate::data::store::Store::context`] of `node`, with it or without.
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
    // A branch made at the epoch's first message has nothing before it: it goes by that message.
    while let Some(head) = app.store.get_node(root).map_err(internal)?
        && head.content.session_epoch == epoch
        && let Some(beside) = head.content.branch_of
        && app.store.get_node(beside).map_err(internal)?.is_some()
    {
        root = mode::window_head(&app.store, epoch_start(app, beside, epoch)?)?;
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

/// `node` when there is none yet.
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

/// The head of its chat ([`Node::toward_chat`]).
pub(crate) fn root_of(app: &App, id: NodeId) -> Result<NodeId, RpcError> {
    (app.store.chat_head(id).map_err(internal)?).ok_or_else(|| not_found(format!("no node {id}")))
}

pub(super) struct Plan {
    pub(super) epoch: u32,
    /// For the CLI that runs it; a branch keeps the mode of the window it leaves.
    pub(super) mode: PermissionMode,
    pub(super) prompt: String,
    pub(super) options: TurnOptions,
    /// See [`Request`]; a resend has the original's.
    pub(super) shell: Option<ShellId>,
    /// The btw whose question it asks again in a branch.
    pub(super) aside: Option<AsideId>,
    pub(super) send_id: Option<u64>,
    /// This turn's choice, else the account the chat last used.
    pub(super) account: AccountId,
    /// The message before this one since the last `/clear`.
    pub(super) last: Option<NodeId>,
    /// Linked Views the CLI does not know as they are now.
    pub(super) linked: Vec<(ViewId, AttachmentInput)>,
    pub(super) setup: Setup,
    pub(super) origin: Origin,
    /// `prompt`, with the history as text when there is no session to go on from.
    pub(super) told: Told,
    pub(super) retry: Option<Retry>,
    pub(super) cost_base: Option<f64>,
    pub(super) reuse: Option<Reuse>,
}

pub(super) fn plan(
    app: &App,
    place: &Place,
    epoch: u32,
    asked: &Request,
) -> Result<Plan, RpcError> {
    let Place {
        target, project, ..
    } = place;
    let (prompt, options) = if place.resend {
        let prompt = (asked.prompt.clone()).unwrap_or_else(|| target.content.text.clone());
        check_prompt(&prompt)?;
        // A model means nothing to another account.
        let options = match asked.options == TurnOptions::default() {
            true => TurnOptions {
                account_id: Some(target.account_id),
                model: target.content.model.clone(),
                effort: target.content.effort.clone(),
            },
            false => asked.options.clone(),
        };
        (prompt, options)
    } else {
        if target.status == NodeStatus::Streaming {
            return Err(RpcError::new(
                ErrorCode::Busy,
                "that reply is still being written",
            ));
        }
        let prompt = asked.prompt.clone().expect("send always has a prompt");
        (prompt, asked.options.clone())
    };
    if let Some(e) = &options.effort {
        check_effort(e)?;
    }
    let account = options.account_id.unwrap_or(target.account_id);
    let mode = match asked.new_window {
        Some(branch) => branch.mode,
        None => match place.head {
            Some(head) => mode::for_window(&app.store, head, account)?,
            None => mode::for_account(&app.store, target.id, account)?,
        },
    };
    let task_list = task_list_after(app, &place.chain, target.id, epoch, account)?;
    let cli = accounts::cli(app, account)?;
    check_mode(cli.driver, mode)?;
    if let Some(why) = drivers::no_command(cli.driver, &prompt) {
        return Err(bad_request(why));
    }
    // Before anything is stored: a turn that must wait for the answer leaves no trace.
    let own_settings = folder::for_turn(app, project, cli.driver)?;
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
    let history = Replay::load(app, Path::new(&project.path), epoch_chain, account)?;
    let tip = (last.map(|id| app.store.get_node(id)).transpose())
        .map_err(internal)?
        .flatten();
    let resume = match (history.session(tip.as_ref()), last) {
        (Some(sid), Some(last)) if !drivers::copies_sessions(cli.driver) => {
            // agy continues a session itself: the first message that goes on from there uses it up
            // (ADR 0035).
            let point = app.store.resume_point(last).map_err(internal)?;
            (!place.resend && point.is_some()).then_some(sid)
        }
        (resume, _) => resume,
    };
    let retry = resume.is_some().then(|| history.again(&prompt)).flatten();
    let resume_at = match (&resume, last) {
        (Some(_), Some(id)) => app.store.resume_point(id).map_err(internal)?,
        _ => None,
    };
    let cost_base = match resume.as_deref() {
        Some(sid) => app.store.session_cost_base(sid).map_err(internal)?,
        None => Some(0.0),
    };
    // An idle process that wrote the parent is written to (ADR 0009). After a stopped reply only
    // that process knows the chat; without it the history goes as text.
    let stopped = tip.as_ref().filter(|n| {
        n.account_id == account && n.content.end == Some(EndReason::Cancelled) && has_begun(n)
    });
    let reuse = match (last, stopped) {
        _ if place.resend => None,
        (Some(tip), None) => resume_at.is_some().then_some(Reuse { tip, stopped: None }),
        (Some(tip), Some(n)) => {
            let base = match n.claude_session_id.as_deref() {
                Some(sid) => app.store.session_cost_base(sid).map_err(internal)?,
                None => None,
            };
            let stopped = Some((prompt.clone(), base));
            Some(Reuse { tip, stopped })
        }
        (None, _) => None,
    };

    // A View linked to anything up to the chat's root stays linked after `/clear`.
    let linked = if place.resend {
        vec![]
    } else {
        // What is linked to a message stays linked to its retry.
        let path = app.store.path(target.id).map_err(internal)?;
        let windows: Vec<NodeId> = path.iter().map(|s| s.first).collect();
        // A session that is not resumed has none of them.
        let known = if resume.is_some() { epoch_chain } else { &[] };
        crate::features::views::linked_context(app, project.id, &windows, known)?
    };
    if !linked.is_empty() {
        let own = asked.attachments.iter().map(|(a, _)| a);
        check_attachments(own.chain(linked.iter().map(|(_, a)| a))).map_err(|e| {
            bad_request(format!(
                "with the linked Views added: {} (unlink or trim a linked View)",
                e.message
            ))
        })?;
    }

    let can = drivers::capabilities(cli.driver);
    let kinds = (asked.attachments.iter().map(|(a, _)| a.kind))
        .chain(linked.iter().map(|(_, a)| a.kind))
        .chain((target.content.attachments.iter().filter(|_| place.resend)).map(|a| a.kind));
    if !can.images && kinds.into_iter().any(|k| k == AttachmentKind::Image) {
        return Err(bad_request(
            "this account's CLI takes no images: remove them, or pick another account",
        ));
    }

    let told = if resume.is_some() {
        Told::just(&prompt)
    } else {
        // A message asked again brings what it brought.
        let own = target.content.attachments.iter().filter(|_| place.resend);
        let own = own.filter_map(|a| a.view_id);
        let along = linked.iter().map(|(v, _)| *v).chain(own).collect();
        history.along(along).afresh(&prompt)?
    };

    let setup = Setup {
        cli,
        cwd: PathBuf::from(&project.path),
        model,
        effort: options.effort.clone(),
        purpose: Purpose::Chat { mode },
        chat_key: task_list,
        agent_tools: can.agents && agent_tools::offered(app)?,
        own_settings,
    };
    Ok(Plan {
        epoch,
        mode,
        prompt,
        options,
        account,
        send_id: asked.send_id,
        aside: asked.new_window.and_then(|branch| branch.aside),
        shell: if place.resend {
            target.content.shell_id
        } else {
            asked.shell
        },
        last,
        linked,
        setup,
        origin: Origin::from(resume, resume_at),
        told,
        retry,
        cost_base,
        reuse,
    })
}

/// `global/<key>`; an empty text is none.
pub(crate) fn setting_str(app: &App, key: &str) -> Result<Option<String>, RpcError> {
    let set: Option<String> = app.store.global(key).map_err(internal)?;
    Ok(set.filter(|s| !s.is_empty()))
}

/// What a turn after `parent` tells once: the plan note, and whether the deny note is owed (only a
/// turn that `continues_window` carries that). The caller takes them with the message that has
/// them.
pub(super) fn one_time_notes(
    app: &App,
    parent: NodeId,
    account: AccountId,
    continues_window: bool,
) -> Result<(Option<PlanNote>, bool), RpcError> {
    let plan = crate::features::plan::note_owed(app, parent, account);
    let deny = continues_window && app.store.deny_note_owed(parent).map_err(internal)?;
    Ok((plan, deny))
}
