use crate::data::store::{Change, DbResult, Kind, Runs, Thing};
use crate::errors::{bad_request, internal, not_found};
use crate::features::repos::{Look, Of};
use crate::features::{
    accounts, canvas_chats, collections, commands, context, folder, mode, remote, schedules,
};
use crate::{App, NO_PROJECT};
use clerse_protocol::{
    CatchUp, Event, EventMsg, NodeId, Place, ProjectCatchUp, ProjectId, ReadUpTo, Resumed, RpcError,
};

const MOST_PROJECTS: usize = 1000;
const MOST_IN_ONE: usize = 2000;
const KEPT_WHEN_GONE_MS: i64 = 30 * 24 * 60 * 60 * 1000;

pub(crate) fn change_by(app: &App, sent_to: ProjectId, event: &Event) -> Change {
    let one = |kind, id, project| Change::Stored(vec![(Thing::of(kind, id), project)]);
    let list = |kind| Change::Stored(vec![(Thing::list(kind), NO_PROJECT)]);
    let node = |id: NodeId| one(Kind::Node, id, sent_to);
    match event {
        Event::NodeCreated { node: n } | Event::NodeUpdated { node: n } => node(n.id),
        Event::NodeDeleted { node_id }
        | Event::ToolUse { node_id, .. }
        | Event::ToolResult { node_id, .. }
        | Event::Result { node_id, .. }
        | Event::Error {
            node_id: Some(node_id),
            ..
        }
        | Event::PermissionResolved {
            node_id: Some(node_id),
            ..
        } => node(*node_id),
        Event::AssistantDelta { node_id, .. }
        | Event::ThinkingDelta { node_id, .. }
        | Event::Compaction { node_id, .. }
        | Event::ContextFill { node_id, .. }
        | Event::ToolComing { node_id, .. }
        | Event::ToolOutput { node_id, .. } => {
            Change::Running(Thing::of(Kind::Node, *node_id), sent_to)
        }
        Event::AsideDelta { aside_id, .. } => {
            Change::Running(Thing::of(Kind::Aside, *aside_id), sent_to)
        }
        Event::AsideUpdated { aside } => one(Kind::Aside, aside.id, aside.project_id),
        Event::AsideDeleted { aside_id } => one(Kind::Aside, *aside_id, sent_to),
        Event::ViewUpdated { view } => one(Kind::View, view.id, view.project_id),
        Event::ViewDeleted { view_id } => one(Kind::View, *view_id, sent_to),
        Event::AgentUpdated { agent } => one(Kind::Agent, agent.id, agent.project_id),
        Event::ShellUpdated { shell } => one(Kind::Shell, shell.id, shell.project_id),
        Event::ProjectUpdated { project } => one(Kind::Project, project.id, NO_PROJECT),
        Event::ProjectActivity { project_id, .. } => {
            one(Kind::ProjectActivity, *project_id, NO_PROJECT)
        }
        Event::UsageUpdated { usage } => one(Kind::Usage, usage.account_id, NO_PROJECT),
        Event::ContextUsage { node_id, .. } => one(Kind::ContextUsage, *node_id, sent_to),
        Event::PlanUpdated { node_id, .. } => one(Kind::Plan, *node_id, sent_to),
        Event::CanvasChatsUpdated { canvas } => {
            one(Kind::CanvasChats, canvas.project_id, canvas.project_id)
        }
        Event::ChatReposUpdated { chat } => one(Kind::ChatRepos, chat.chat_id, sent_to),
        Event::ChatInboxUpdated { inbox } => one(Kind::ChatInbox, inbox.node_id, inbox.project_id),
        Event::SavedPromptsUpdated {
            project_id,
            node_id,
            ..
        } => one(Kind::SavedPrompts, *node_id, *project_id),
        Event::ChatCommandsUpdated {
            node_id,
            account_id,
            ..
        } => {
            let commands = Thing {
                account: *account_id,
                ..Thing::of(Kind::ChatCommands, *node_id)
            };
            Change::Stored(vec![(commands, sent_to)])
        }
        Event::ChatModeUpdated { node_id, .. } => one(Kind::ChatMode, *node_id, sent_to),
        Event::ChatCleared { node_id, .. } => one(Kind::ChatCleared, *node_id, sent_to),
        Event::ChatRemoteControlUpdated { chat } => {
            one(Kind::ChatRemoteControl, chat.node_id, sent_to)
        }
        Event::ChatWiped {
            wipe_id,
            project_id,
            node_id,
            heir_id,
            chats,
            ..
        } => {
            let nodes = [*node_id, *heir_id]
                .into_iter()
                .chain(chats.iter().copied());
            let nodes = nodes.map(|id| {
                let project = app.store.project_of(id).ok().flatten();
                (Thing::of(Kind::Node, id), project.unwrap_or(*project_id))
            });
            let wiped = (Thing::of(Kind::ChatWiped, *wipe_id), NO_PROJECT);
            Change::Stored(nodes.chain([wiped]).collect())
        }
        Event::CollectionsUpdated { .. } => list(Kind::Collections),
        Event::AllowRulesUpdated { .. } => list(Kind::AllowRules),
        Event::AccountsUpdated { .. } => list(Kind::Accounts),
        Event::SchedulesUpdated { .. } => list(Kind::Schedules),
        Event::FolderAnswered(_) => list(Kind::FolderAnswered),
        Event::ControlRequest(_)
        | Event::PermissionDeadline { .. }
        | Event::PermissionResolved { node_id: None, .. }
        | Event::CopiesUpdated(_)
        | Event::TerminalUpdated { .. }
        | Event::TerminalClosed { .. }
        | Event::Error { node_id: None, .. } => Change::Nothing,
    }
}

fn stands(app: &App, node: NodeId) -> DbResult<bool> {
    let mut at = Some(node);
    while let Some(id) = at {
        let Some(node) = app.store.get_node(id)? else {
            return Ok(false);
        };
        if app.store.is_hidden(id)? {
            return Ok(false);
        }
        at = match node.content.agent_id {
            Some(agent) => app.store.agent_parent(agent)?,
            None => None,
        };
    }
    Ok(true)
}

pub(crate) fn as_it_is(app: &App, thing: Thing) -> Result<Vec<EventMsg>, RpcError> {
    let Thing { kind, id, account } = thing;
    let hangs_on_a_chat = matches!(
        kind,
        Kind::ChatCleared
            | Kind::Plan
            | Kind::ContextUsage
            | Kind::ChatMode
            | Kind::ChatCommands
            | Kind::ChatRemoteControl
            | Kind::ChatRepos
            | Kind::ChatInbox
            | Kind::SavedPrompts
    );
    if hangs_on_a_chat && !stands(app, id).map_err(internal)? {
        return Ok(vec![]);
    }
    let event = match kind {
        Kind::Node => Some(node(app, id).map_err(internal)?),
        Kind::Aside => aside(app, id).map_err(internal)?,
        Kind::View => Some(match app.store.get_view(id).map_err(internal)? {
            Some(view) => Event::ViewUpdated { view },
            None => Event::ViewDeleted { view_id: id },
        }),
        Kind::Agent => agent(app, id).map_err(internal)?,
        Kind::Shell => return shell(app, id).map_err(internal),
        Kind::Project => (app.store.get_project(id).map_err(internal)?)
            .map(|project| Event::ProjectUpdated { project }),
        Kind::ProjectActivity => Some(Event::ProjectActivity {
            project_id: id,
            running_since: app.store.running_since(id).map_err(internal)?,
        }),
        Kind::Usage => (app.store.usage_limits().map_err(internal)?.into_iter())
            .find(|usage| usage.account_id == id)
            .map(|usage| Event::UsageUpdated { usage }),
        Kind::Collections => Some(Event::CollectionsUpdated {
            collections: collections::list(app)?,
        }),
        Kind::Accounts => Some(Event::AccountsUpdated {
            accounts: accounts::list(app)?,
        }),
        Kind::AllowRules => Some(Event::AllowRulesUpdated {
            rules: app.store.allow_rules().map_err(internal)?,
        }),
        Kind::Schedules => Some(Event::SchedulesUpdated {
            schedules: schedules::list(app)?,
        }),
        Kind::FolderAnswered => {
            let answers = folder::list(app)?.into_iter();
            return Ok(answers.map(|a| Event::FolderAnswered(a).into()).collect());
        }
        Kind::ChatWiped => {
            let event = app.store.last_wiped_event(id).map_err(internal)?;
            let event = event.map(|event| serde_json::from_str(&event));
            event.transpose().map_err(internal)?
        }
        Kind::ChatCleared => Some(Event::ChatCleared {
            node_id: id,
            session_epoch: app.store.window_epoch(id).map_err(internal)?,
        }),
        Kind::Plan => {
            let plan = app.store.plan_at(id).map_err(internal)?;
            let tasks = plan.map_or_default(|(tasks, _)| tasks);
            Some(Event::PlanUpdated { node_id: id, tasks })
        }
        Kind::ContextUsage => context::stored(app, id)?.map(|now| Event::ContextUsage {
            node_id: id,
            total_tokens: now.total_tokens,
            max_tokens: now.max_tokens,
        }),
        Kind::ChatMode => Some(mode::event(
            &app.store,
            id,
            mode::get_for_head(&app.store, id)?,
        )),
        Kind::ChatCommands => Some(commands::event(app, id, account).map_err(internal)?),
        Kind::ChatRemoteControl => Some(Event::ChatRemoteControlUpdated {
            chat: remote::get(app, id)?,
        }),
        Kind::ChatRepos => repos(app, id)?,
        Kind::ChatInbox => Some(Event::ChatInboxUpdated {
            inbox: app.store.chat_inbox(id).map_err(internal)?,
        }),
        Kind::SavedPrompts => (app.store.project_of(id).map_err(internal)?)
            .map(|project_id| {
                Ok::<_, RpcError>(Event::SavedPromptsUpdated {
                    project_id,
                    node_id: id,
                    prompts: app.store.saved_prompts(id).map_err(internal)?,
                })
            })
            .transpose()?,
        Kind::CanvasChats => Some(Event::CanvasChatsUpdated {
            canvas: canvas_chats::list(app, id)?,
        }),
        Kind::Layout | Kind::Item => None,
    };
    Ok(event.into_iter().map(of_agent).collect())
}

pub(crate) fn of_agent(event: Event) -> EventMsg {
    let mut msg = EventMsg::from(event);
    if let Event::NodeCreated { node } | Event::NodeUpdated { node } = &msg.event {
        msg.from_agent = node.content.agent_id;
    }
    msg
}

fn node(app: &App, node_id: NodeId) -> DbResult<Event> {
    Ok(match app.store.get_node(node_id)? {
        Some(node) if stands(app, node_id)? => Event::NodeUpdated { node },
        _ => Event::NodeDeleted { node_id },
    })
}

fn aside(app: &App, aside_id: i64) -> DbResult<Option<Event>> {
    let is_deleted = app.store.aside_deleted(aside_id)?;
    Ok(match app.store.get_aside(aside_id)? {
        Some(aside) if !is_deleted => match aside.node_id {
            Some(node) if app.store.is_wiped(node)? => None,
            _ => Some(Event::AsideUpdated { aside }),
        },
        _ => Some(Event::AsideDeleted { aside_id }),
    })
}

fn agent(app: &App, id: i64) -> DbResult<Option<Event>> {
    let Some(mut agent) = app.store.agent(id)? else {
        return Ok(None);
    };
    agent.quiet_since = app.quiet.since(Runs::Helper(id));
    Ok(stands(app, agent.parent_node_id)?.then_some(Event::AgentUpdated { agent }))
}

fn shell(app: &App, id: i64) -> DbResult<Vec<EventMsg>> {
    let Some(mut shell) = app.store.shell(id)? else {
        return Ok(vec![]);
    };
    if !stands(app, shell.parent_node_id)? {
        return Ok(vec![]);
    }
    shell.quiet_since = app.quiet.since(Runs::Command(id));
    Ok(vec![EventMsg {
        from_agent: app.store.agent_of_shell(&shell)?,
        n: None,
        event: Event::ShellUpdated { shell },
    }])
}

fn repos(app: &App, chat: NodeId) -> Result<Option<Event>, RpcError> {
    let Some(project) = app.store.project_of(chat).map_err(internal)? else {
        return Ok(None);
    };
    let chats = Look::new(Of::Chat(project, chat)).now(app)?;
    let chat = chats.into_iter().next();
    Ok(chat.map(|chat| Event::ChatReposUpdated { chat }))
}

pub(crate) struct Asked {
    pub project_id: Option<ProjectId>,
    pub common: Option<Place>,
    pub projects: Vec<ReadUpTo>,
}

pub(crate) fn since(app: &App, asked: Asked) -> Result<(Resumed, Vec<EventMsg>), RpcError> {
    if asked.projects.len() > MOST_PROJECTS {
        return Err(bad_request(format!("at most {MOST_PROJECTS} projects")));
    }
    let is_there = |id| app.store.get_project(id).map(|p| p.is_some());
    if let Some(id) = asked.project_id
        && !is_there(id).map_err(internal)?
    {
        return Err(not_found(format!("no project {id}")));
    }
    let gone: Vec<bool> = (asked.projects.iter())
        .map(|p| Ok(!is_there(p.project_id)?))
        .collect::<DbResult<_>>()
        .map_err(internal)?;
    let (at, common, projects, mut changed) = {
        let numbers = app.numbers();
        let mut changed: Vec<(Thing, u64)> = vec![];
        let mut judge = |project, after: &Place| -> DbResult<CatchUp> {
            let is = numbers.is_good(&app.store, after)?;
            if is != CatchUp::Missed {
                return Ok(is);
            }
            let most = MOST_IN_ONE + 1;
            let its = numbers.changed_since(&app.store, project, after.n, most)?;
            if its.len() > MOST_IN_ONE {
                return Ok(CatchUp::Old);
            }
            changed.extend(its);
            Ok(CatchUp::Missed)
        };
        let common = asked.common.as_ref().map(|after| judge(NO_PROJECT, after));
        let common = common.transpose().map_err(internal)?;
        let mut projects = vec![];
        for (asked, is_gone) in asked.projects.iter().zip(gone) {
            let is = match is_gone {
                true => numbers
                    .is_good(&app.store, &asked.after)
                    .map(|is| match is {
                        CatchUp::Other => CatchUp::Other,
                        _ => CatchUp::Gone,
                    }),
                false => judge(asked.project_id, &asked.after),
            };
            let is = is.map_err(internal)?;
            projects.push(ProjectCatchUp {
                project_id: asked.project_id,
                is,
            });
        }
        (numbers.at(), common, projects, changed)
    };
    changed.sort_unstable();
    changed.dedup_by_key(|(thing, _)| *thing);
    let permissions = app.perms.pending();
    let mut events = vec![];
    for (thing, n) in changed {
        let n = Some(n);
        let now = as_it_is(app, thing)?.into_iter();
        events.extend(now.map(|event| EventMsg { n, ..event }));
    }
    let events = in_order(events);
    let resumed = Resumed {
        at,
        common,
        projects,
        missed: u32::try_from(events.len()).map_err(internal)?,
        permissions,
    };
    Ok((resumed, events))
}

fn in_order(events: Vec<EventMsg>) -> Vec<EventMsg> {
    let is_gone = |e: &EventMsg| {
        matches!(
            e.event,
            Event::NodeDeleted { .. } | Event::AsideDeleted { .. } | Event::ViewDeleted { .. }
        )
    };
    let (gone, mut stand): (Vec<_>, Vec<_>) = events.into_iter().partition(is_gone);
    let family = |e: &EventMsg| match &e.event {
        Event::NodeUpdated { node } => Some((node.id, node.parent_id)),
        _ => None,
    };
    if let Some(first) = stand.iter().position(|e| family(e).is_some()) {
        let families: Vec<_> = stand[first..].iter().map_while(family).collect();
        let nodes = stand.splice(first..first + families.len(), []);
        let mut nodes: Vec<_> = nodes.map(Some).collect();
        let nodes: Vec<_> = (clerse_protocol::preorder_of(&families).iter())
            .filter_map(|(at, _)| nodes[*at].take())
            .collect();
        stand.splice(first..first, nodes);
    }
    stand.extend(gone);
    stand
}

pub(crate) fn has_not_changed(app: &App, thing: Thing, seen: &Place) -> Result<bool, RpcError> {
    let numbers = app.numbers();
    let is = numbers.is_good(&app.store, seen).map_err(internal)?;
    let changed_at = app.store.changed_at(thing).map_err(internal)?;
    Ok(is == CatchUp::Missed && changed_at.is_none_or(|n| n <= seen.n))
}

pub(crate) fn drop_long_gone(app: &App, now: i64) {
    let before = now - KEPT_WHEN_GONE_MS;
    if let Err(e) = app.numbers().drop_long_gone(&app.store, before) {
        eprintln!("clerse-daemon: rows of things long gone stay an hour longer: {e}");
    }
}
