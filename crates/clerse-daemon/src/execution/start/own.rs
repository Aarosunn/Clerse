//! Turns that start without a message of the user's: the CLI's own, and an agent's.

use super::{
    AGENT_MODE, AGENT_NOTE, check_effort, check_mode, check_model, check_prompt, in_task,
    max_agents, new_turn, not_hidden, run, task_list_of,
};
use crate::data::store::{Along, NewBranch, now_ms};
use crate::drivers::event::Woke;
use crate::drivers::{Origin, Prompt, Purpose, Setup};
use crate::errors::{internal, not_found};
use crate::execution::pool::{Live, Parked};
use crate::execution::turn::Turn;
use crate::features::accounts::Cli;
use crate::features::spawned::Spawned;
use crate::features::{agents, folder, mode, spawned};
use crate::{App, TurnSlot};
use clerse_protocol::{
    Agent, AgentStatus, Driver, ErrorCode, Event, NodeContent, NodeId, PermissionMode, RpcError,
};
use std::sync::Arc;

/// Where the reply goes that a CLI writes in a turn it started by itself.
pub(in crate::execution) struct OwnPlace {
    pub(in crate::execution) slot: TurnSlot,
    /// The window it goes on in; `None`: it starts a branch.
    pub(super) head: Option<NodeId>,
    pub(super) epoch: u32,
}

/// Why it has no place.
pub(in crate::execution) enum NoPlace {
    /// Its window runs a turn, which may be about to take this very session.
    Busy,
    /// It may not go on: its chat was deleted, or is no longer in Bypass while the process is, or the user
    /// has said "no" to the folder's settings, which the process has. Also when it cannot be read whether
    /// the user has taken such a right back. Or the daemon stops.
    Never,
    /// The database could not be read, and the turn has no right that the user can have taken back.
    Failed(RpcError),
}

/// The place after the last reply of the session `whose`. The turn runs already, so no limit holds it
/// back; it counts for those that start later. `apart`: not in the window, whatever goes on there.
pub(in crate::execution) fn own_place(
    app: &Arc<App>,
    whose: &Parked,
    apart: bool,
) -> Result<OwnPlace, NoPlace> {
    let never = |e: RpcError| {
        eprintln!(
            "clerse-daemon: a turn of the CLI's own has no place: {}",
            e.message
        );
        match e.code {
            ErrorCode::Internal => NoPlace::Failed(e),
            _ => NoPlace::Never,
        }
    };
    let store = &app.store;
    let _clear_order = app.clear_changes();
    let setup = &whose.setup;
    if setup.cli.driver == Driver::Claude && setup.own_settings {
        let no = folder::is_no(app, whose.project_id);
        if no.inspect_err(not_known).unwrap_or(true) {
            return Err(NoPlace::Never);
        }
    }
    let bypass = whose.mode() == PermissionMode::Bypass;
    // The CLI goes on while nobody reads what it says: a right that cannot be looked up is none.
    let unread = |e: RpcError| match bypass {
        true => {
            not_known(&e);
            NoPlace::Never
        }
        false => never(e),
    };
    not_hidden(app, whose.tip).map_err(unread)?;
    let window = store.window_path(whose.tip).map_err(internal);
    let window = window.map_err(unread)?.ok_or(NoPlace::Never)?;
    if bypass {
        let now = mode::for_cli(store, window.head, setup.cli.driver).map_err(unread)?;
        if now != PermissionMode::Bypass {
            return Err(NoPlace::Never);
        }
    }
    let tip = store.get_node(whose.tip).map_err(internal).map_err(never)?;
    let epoch = tip.ok_or(NoPlace::Never)?.content.session_epoch;
    let window_epoch = store.window_epoch(window.head).map_err(internal);
    let in_line = !apart && window.stands && window_epoch.map_err(never)? == epoch;
    let followed = mode::has_continuation(store, whose.tip).map_err(never)?;
    // What follows can be the message of the turn that runs, which has yet to ask for this session.
    if in_line && followed && app.is_window_busy(window.head) {
        return Err(NoPlace::Busy);
    }
    let goes_on = in_line && !followed;
    let head = goes_on.then_some(window.head);
    let slot = app.claim_turn(head, usize::MAX);
    let slot = slot.map_err(|_| match head.is_some_and(|h| app.is_window_busy(h)) {
        true => NoPlace::Busy,
        false => NoPlace::Never,
    })?;
    Ok(OwnPlace { slot, head, epoch })
}

fn not_known(e: &RpcError) {
    let why = &e.message;
    eprintln!("clerse-daemon: a turn of the CLI's own is ended, its rights cannot be read: {why}");
}

/// The turn that the CLI of `live` has started by itself gets its reply: a message nobody wrote says
/// what `woke` it. An error gives `whose` and `live` back as they were: the CLI's words are still unread.
pub(in crate::execution) fn start_own_turn(
    app: &Arc<App>,
    whose: Parked,
    place: OwnPlace,
    woke: &Woke,
    live: Live,
) -> Result<(), Box<(RpcError, Parked, Live)>> {
    let turn = match own_turn(app, &whose, place, woke) {
        Ok(turn) => turn,
        Err(e) => return Err(Box::new((e, whose, live))),
    };
    in_task(app, turn.project_id, turn.node.id, turn.go_on(live));
    Ok(())
}

/// Stores that turn's message and its reply, which nothing may follow that can fail: it would stay
/// `streaming`.
fn own_turn(
    app: &Arc<App>,
    whose: &Parked,
    place: OwnPlace,
    woke: &Woke,
) -> Result<Turn, RpcError> {
    let OwnPlace { slot, head, epoch } = place;
    let (project, mode) = (whose.project_id, whose.mode());
    let text = woke_words(woke);
    let mut content = NodeContent {
        text: text.clone(),
        woken: true,
        model: whose.setup.model.clone(),
        effort: whose.setup.effort.clone(),
        permission_mode: Some(mode),
        session_epoch: epoch,
        ..Default::default()
    };
    if head.is_none() {
        content.branch_head = true;
        content.branch_of = crate::features::chat::next_message(app, whose.tip)?;
        content.title = crate::features::describe::auto_branch_title(&text);
        content.title_by = Some(clerse_protocol::Author::Agent);
    }
    let tip = app.store.get_node(whose.tip).map_err(internal)?;
    let cost_base = match tip.and_then(|n| n.claude_session_id) {
        Some(sid) => app.store.session_cost_base(&sid).map_err(internal)?,
        None => None,
    };
    // As in `store`: `node.delete` does not find a turn that starts a window before its first message.
    let _clear_order = app.clear_changes();
    not_hidden(app, whose.tip)?;
    let reply = NodeContent {
        session_epoch: epoch,
        ..Default::default()
    };
    let (account, along) = (
        whose.setup.cli.account,
        Along {
            starts: head.is_none().then_some(NewBranch { mode, aside: None }),
            reports: &[],
        },
    );
    let (message, reply) = (app.store)
        .insert_turn(account, project, Some(whose.tip), content, reply, along)
        .map_err(internal)?;
    slot.writes(reply.id);
    for node in [&message, &reply] {
        app.emit(project, Event::NodeCreated { node: node.clone() });
    }
    if head.is_none() {
        mode::announce(app, &message, mode);
    }
    if whose.setup.agent_tools {
        slot.starts_agents(reply.id);
    }
    Ok(Turn {
        cost_base,
        ..new_turn(app, slot, reply, whose.chat_root, whose.setup.clone(), mode)
    })
}

fn woke_words(woke: &Woke) -> String {
    match woke {
        Woke::Task {
            shell,
            title,
            failed,
        } => {
            let what = if *shell { "Command" } else { "Agent" };
            let end = if *failed { "failed" } else { "finished" };
            format!("{what} \u{201c}{title}\u{201d} {end}")
        }
        Woke::Unknown => "Claude went on by itself".into(),
    }
}

/// What a reply asks an agent to do.
pub(crate) struct AgentTask {
    pub reply: NodeId,
    /// What the turn of that reply runs with.
    pub by: Setup,
    /// Its tool call.
    pub call: String,
    pub name: String,
    pub task: String,
    /// The account it runs on.
    pub cli: Cli,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// Starts an agent for a reply (`spawn_agent`, ADR 0031): a chat of its own, in the same folder, with
/// one message and one turn. As in [`begin_turn`], nothing is stored before all that can be refused has
/// been.
pub(crate) fn start_agent_turn(app: &Arc<App>, asked: AgentTask) -> Result<Agent, RpcError> {
    check_prompt(&asked.task)?;
    if let Some(m) = &asked.model {
        check_model(m)?;
    }
    if let Some(e) = &asked.effort {
        check_effort(e)?;
    }
    let cli = asked.cli;
    check_mode(cli.driver, AGENT_MODE)?;
    let parent = (app.store.get_node(asked.reply).map_err(internal)?)
        .ok_or_else(|| not_found("the reply that asked for it is gone"))?;
    agents::refuse_agents_chat(&parent)?; // an agent starts none
    let project = (app.store.get_project(parent.project_id).map_err(internal)?)
        .ok_or_else(|| not_found("the workspace is gone"))?;
    // `None`: the question is asked at the reply that starts it, and only its CLI waits for that.
    let own_settings = folder::for_agent(app, &project, cli.driver)?;
    let slot = app.claim_agent(parent.id, max_agents(app)?)?; // any early return frees it

    let agent = Agent {
        id: 0, // the store gives it, and the chat
        project_id: parent.project_id,
        chat_id: 0,
        parent_node_id: parent.id,
        parent_agent_id: None,
        tool_call_id: asked.call,
        child_node_id: None,
        description: asked.name,
        agent_type: None,
        model: asked.model.clone(),
        account_id: Some(cli.account),
        effort: asked.effort.clone(),
        status: AgentStatus::Running,
        stuck: own_settings.is_none().then(|| spawned::ASKS_FOLDER.into()),
        asks_folder: own_settings.is_none(),
        tool_call_count: 0,
        recent_tools: vec![],
        steps: vec![],
        answer: None,
        started_at: now_ms(),
        ended_at: None,
    };
    let task = NodeContent {
        text: asked.task.clone(),
        model: asked.model.clone(),
        effort: asked.effort.clone(),
        permission_mode: Some(AGENT_MODE),
        ..Default::default()
    };
    let (agent, task, reply) =
        (app.store.insert_agent(&agent, task, NodeContent::default())).map_err(internal)?;
    slot.writes(reply.id);
    for node in [&task, &reply] {
        app.emit(node.project_id, Event::NodeCreated { node: node.clone() });
    }
    app.emit(
        agent.project_id,
        Event::AgentUpdated {
            agent: agent.clone(),
        },
    );

    let other_cli = cli.driver != asked.by.cli.driver;
    let setup = Setup {
        cli,
        cwd: asked.by.cwd,
        model: asked.model,
        effort: asked.effort,
        purpose: Purpose::Chat { mode: AGENT_MODE },
        chat_key: task_list_of(task.id, task.created_at, 0),
        agent_tools: false,
        own_settings: own_settings == Some(true),
    };
    let turn = Turn {
        spawned: Some(Spawned::new(agent.clone(), other_cli)),
        ..new_turn(app, slot, reply, task.id, setup, AGENT_MODE)
    };
    let prompt = Prompt {
        text: format!("{AGENT_NOTE}\n\n{}", asked.task),
        attachments: vec![],
    };
    run(app, turn, Origin::New, prompt);
    Ok(agent)
}
