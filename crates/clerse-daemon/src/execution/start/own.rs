use super::{
    AGENT_MODE, AGENT_NOTE, agent_limits, check_effort, check_mode, check_model, check_prompt,
    in_task, new_turn, not_hidden, run, task_list_of,
};
use crate::data::store::{Along, NewBranch, now_ms};
use crate::drivers::event::Woke;
use crate::drivers::{Origin, Prompt, PromptText, Purpose, Setup};
use crate::errors::{internal, not_found};
use crate::execution::pool::{Live, Parked};
use crate::execution::reply;
use crate::execution::turn::Turn;
use crate::features::accounts::Cli;
use crate::features::attachments::checked;
use crate::features::repos::sent_with;
use crate::features::spawned::Spawned;
use crate::features::{agents, folder, inbox, mode, spawned};
use crate::{App, TurnSlot};
use clerse_protocol::{
    Agent, Driver, ErrorCode, Event, NodeContent, NodeId, PermissionMode, RpcError,
};
use std::sync::Arc;

pub(in crate::execution) struct OwnPlace {
    pub(in crate::execution) slot: TurnSlot,
    pub(super) head: Option<NodeId>,
    pub(super) epoch: u32,
}

pub(in crate::execution) enum NoPlace {
    Busy,
    Never,
    Failed(RpcError),
}

pub(in crate::execution) fn own_place(
    app: &Arc<App>,
    whose: &Parked,
    apart: bool,
) -> Result<OwnPlace, NoPlace> {
    let place = phone_place(app, whose, apart)?;
    place.slot.reports_after(whose.tip);
    Ok(place)
}

pub(in crate::execution) fn phone_place(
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
    let setup = &whose.setup;
    let _clear_order = app.clear_changes();
    if setup.cli.driver == Driver::Claude && setup.own_settings {
        let no = folder::is_no(app, &setup.folders);
        if no.inspect_err(not_known).unwrap_or(true) {
            return Err(NoPlace::Never);
        }
    }
    let bypass = whose.mode() == PermissionMode::Bypass;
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
    if in_line && followed && app.is_window_busy(window.head).map_err(never)? {
        return Err(NoPlace::Busy);
    }
    let goes_on = in_line && !followed;
    let head = goes_on.then_some(window.head);
    let slot = app.claim_turn(head, usize::MAX);
    let slot = slot.map_err(|_| match head.map(|h| app.is_window_busy(h)) {
        Some(Ok(true)) => NoPlace::Busy,
        Some(Err(e)) => never(e),
        _ => NoPlace::Never,
    })?;
    Ok(OwnPlace { slot, head, epoch })
}

fn not_known(e: &RpcError) {
    let why = &e.message;
    eprintln!("clerse-daemon: a turn of the CLI's own is ended, its rights cannot be read: {why}");
}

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
    in_task(app, turn.node.clone(), turn.go_on(live));
    Ok(())
}

fn own_turn(
    app: &Arc<App>,
    whose: &Parked,
    place: OwnPlace,
    woke: &Woke,
) -> Result<Turn, RpcError> {
    let OwnPlace { slot, head, epoch } = place;
    let (project, mode) = (whose.project_id, whose.mode());
    let from_phone = match woke {
        Woke::Phone(message) => Some(message),
        Woke::Task { .. } | Woke::Unknown => None,
    };
    let mut text = woke.words();
    let files = from_phone.map(|message| checked(message.files.clone()));
    let files = files.unwrap_or(Ok(vec![])).unwrap_or_else(|e| {
        text = format!("{text}\n\n[A picture could not be stored: {}]", e.message);
        vec![]
    });
    let tip = app.store.get_node(whose.tip).map_err(internal)?;
    let repos = match tip.as_ref().and_then(|tip| tip.parent_id) {
        Some(asked) if from_phone.is_some() => sent_with(app, asked)?,
        _ => None,
    };
    let mut content = NodeContent {
        text: text.clone(),
        woken: from_phone.is_none(),
        repos,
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
    let cost_base = match tip.and_then(|n| n.claude_session_id) {
        Some(sid) => app.store.session_cost_base(&sid).map_err(internal)?,
        None => None,
    };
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
            attach: &files,
            ..Default::default()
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
    if from_phone.is_some() {
        inbox::owner_spoke(app, head.unwrap_or(message.id));
    }
    if whose.setup.agent_tools.is_some() {
        slot.starts_agents();
    }
    Ok(Turn {
        cost_base,
        ..new_turn(app, slot, reply, whose.chat_root, whose.setup.clone(), mode)
    })
}

pub(crate) struct AgentTask {
    pub reply: NodeId,
    pub by: Setup,
    pub call: String,
    pub name: String,
    pub task: String,
    pub cli: Cli,
    pub model: Option<String>,
    pub effort: Option<String>,
}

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
    agents::refuse_agents_chat(&parent)?;
    let folders = asked.by.folders.again(app);
    let own_settings = folder::for_agent(app, &folders, cli.driver)?;
    let slot = app.claim_agent(parent.id, agent_limits(app)?)?;

    let agent = Agent {
        description: asked.name,
        model: asked.model.clone(),
        account_id: Some(cli.account),
        effort: asked.effort.clone(),
        stuck: own_settings.is_err().then(|| spawned::ASKS_FOLDER.into()),
        asks_folder: own_settings.is_err(),
        asks_about: own_settings.clone().err(),
        ..Agent::started(parent.project_id, parent.id, asked.call, now_ms())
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
        reply::tell(app, node, Event::NodeCreated { node: node.clone() });
    }
    let started = Event::AgentUpdated {
        agent: agent.clone(),
    };
    match agent.asks_folder {
        true => app.emit_to_all(started),
        false => app.emit(agent.project_id, started),
    }

    let other_cli = cli.driver != asked.by.cli.driver;
    let setup = Setup {
        cli,
        folders,
        model: asked.model,
        effort: asked.effort,
        purpose: Purpose::Chat { mode: AGENT_MODE },
        chat_key: task_list_of(task.id, task.created_at, 0),
        agent_tools: None,
        figures: false,
        own_settings: own_settings == Ok(true),
    };
    let turn = Turn {
        spawned: Some(Spawned::new(agent.clone(), other_cli)),
        ..new_turn(app, slot, reply, task.id, setup, AGENT_MODE)
    };
    let prompt = Prompt {
        text: PromptText::foreign(format!("{AGENT_NOTE}\n\n{}", asked.task)),
        attachments: vec![],
    };
    run(app, turn, Origin::New, prompt);
    Ok(agent)
}
