//! Making the [`Turn`] of stored nodes and running it in a task that is watched.

use super::{Place, Plan, Stored};
use crate::control::permissions::Asks;
use crate::data::store::{cancel_pending, end_thinking, now_ms};
use crate::drivers::process::AbortOnDrop;
use crate::drivers::{Origin, Prompt, Setup};
use crate::execution::reply;
use crate::execution::turn::Turn;
use crate::features::agents::TurnAgents;
use crate::features::shells::Running;
use crate::features::{agents, spawned};
use crate::{App, TurnSlot};
use clerse_protocol::{
    AgentStatus, EndReason, Event, Node, NodeId, NodeStatus, PermissionMode, ProjectId, TurnStarted,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// How long until a reply that could not be read is read again.
const READ_AGAIN: Duration = Duration::from_secs(5);

/// Starts the turn's task, which has the slot from here on.
pub(super) fn launch(
    app: &Arc<App>,
    place: Place,
    plan: Plan,
    stored: Stored,
    slot: TurnSlot,
) -> TurnStarted {
    let Stored {
        user, assistant, ..
    } = stored;
    if plan.setup.agent_tools {
        slot.starts_agents(assistant.id);
    }
    let turn = Turn {
        cost_base: plan.cost_base,
        plan_note: stored.plan_note,
        reuse: plan.reuse,
        retry: plan.retry,
        ..new_turn(
            app,
            slot,
            assistant.clone(),
            place.root,
            plan.setup,
            plan.mode,
        )
    };
    let prompt = Prompt {
        text: plan.told.text,
        attachments: stored.attachments,
    };
    run(app, turn, plan.origin, prompt);
    TurnStarted {
        user_node: user,
        assistant_node: assistant,
    }
}

/// A turn that writes `reply`, in a session of its own from its first message on.
pub(super) fn new_turn(
    app: &Arc<App>,
    slot: TurnSlot,
    reply: Node,
    chat_root: NodeId,
    setup: Setup,
    mode: PermissionMode,
) -> Turn {
    let project = reply.project_id;
    Turn {
        cost_base: Some(0.0),
        plan_note: None,
        setup,
        mode,
        reuse: None,
        own_cost: 0.0,
        settling: None,
        resume_at: None,
        asks: Asks::new(app),
        running: Running::new(app, project),
        ctx_deadline: None,
        retry: None,
        resume_miss: false,
        early: HashMap::new(),
        agents: TurnAgents::new(project, reply.id),
        calls: None,
        spawned: None,
        app: app.clone(),
        project_id: project,
        chat_root,
        node: reply,
        cancel: slot.cancel.clone(),
        slot: Some(slot),
    }
}

/// Runs `turn` in a task of its own.
pub(super) fn run(app: &Arc<App>, turn: Turn, origin: Origin, prompt: Prompt) {
    let (project, reply) = (turn.project_id, turn.node.id);
    in_task(app, project, reply, turn.run(origin, prompt));
}

/// `turn`: a turn that writes `reply`.
pub(super) fn in_task(
    app: &Arc<App>,
    project: ProjectId,
    reply: NodeId,
    turn: impl Future<Output = ()> + Send + 'static,
) {
    let run = AbortOnDrop(tokio::spawn(turn));
    app.spawn(supervise(app.clone(), project, reply, run));
}

/// Waits for the turn task. If it panicked, the node must not stay `streaming` forever
/// (`Turn`'s drop already freed its slot, killed the process group, and ended what earlier turns had
/// left in it, while unwinding).
async fn supervise(app: Arc<App>, project_id: ProjectId, node_id: NodeId, mut run: AbortOnDrop) {
    let Err(e) = (&mut run.0).await else { return };
    eprintln!("clerse-daemon: turn task for node {node_id} died: {e}");
    app.stop_agents(node_id);
    let msg = format!("turn task failed: {e}");
    let failed = Event::Error {
        node_id: Some(node_id),
        message: msg.clone(),
        reason: Some(EndReason::Internal),
    };
    let mut told = false;
    let mut n = loop {
        match app.store.get_node(node_id) {
            Ok(Some(n)) => break n,
            Ok(None) => return,
            Err(e) => {
                eprintln!("clerse-daemon: could not read node {node_id}: {e}");
                if !std::mem::replace(&mut told, true) {
                    app.emit(project_id, failed.clone());
                }
                tokio::time::sleep(READ_AGAIN).await;
            }
        }
    };
    agents::settle(&app, node_id, AgentStatus::Failed);
    if n.status != NodeStatus::Streaming {
        spawned::settle(&app, &n);
        if told {
            reply::tell_late(&app, n);
        }
        return;
    }
    n.status = NodeStatus::Error;
    n.content.error = Some(msg);
    n.content.end = Some(EndReason::Internal);
    cancel_pending(&mut n.content);
    end_thinking(&mut n.content, now_ms());
    n.content.finished_at = Some(now_ms().max(n.created_at));
    if let Err(e) = app.store.save_node(&n) {
        eprintln!("clerse-daemon: could not save node {node_id}: {e}");
    }
    spawned::settle(&app, &n);
    if !told {
        app.emit(project_id, failed);
    }
    reply::tell_late(&app, n);
}
