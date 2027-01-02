use super::super::{Answer, Late, Started, Sub, its_window, say_repos, to_value};
use super::in_words;
use crate::App;
use crate::errors::{internal, not_found};
use crate::execution::start::not_hidden;
use crate::features::folder::{self, Folder};
use crate::features::{
    accounts, btw, canvas_chats, chat, collections, inbox, mode, remote, repos, saved_prompts,
    schedules, shells, terminals, views,
};
use clerse_protocol::{
    Call, ChatCleared, ChatDescribed, ErrorCode, Node, NodeId, Outcome, Project, ProjectId,
    Request, Response, RpcError, SessionOpened, TurnStarted, Wiped,
};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::mpsc;

pub(super) fn made_in(result: &Value) -> Vec<i64> {
    let id = ["id", "chat_id"]
        .iter()
        .find_map(|name| result[*name].as_i64());
    id.into_iter().collect()
}

pub(super) fn respond(
    app: &Arc<App>,
    request: Request,
    made: &[i64],
    sub: &mut Sub,
    late: &mpsc::UnboundedSender<Late>,
) -> Option<Response> {
    let id = request.id;
    let now = match request.call {
        Call::RepoAdd { node_id, .. } | Call::RepoRemove { node_id, .. } => {
            match repos::look_at(app, node_id) {
                Ok(look) => {
                    let answer = Answer::to(id, late).again(true);
                    say_repos(app, answer, look, |mut chats| to_value(chats.pop()));
                    return None;
                }
                Err(e) => Err(e),
            }
        }
        Call::TerminalOpen { .. } | Call::TerminalRename { .. } | Call::TerminalStart { .. } => {
            let (app_c, window) = (app.clone(), its_window(app, sub));
            let mut answer = Answer::to(id, late).again(true);
            let terminal = match request.call {
                Call::TerminalRename { terminal_id, .. }
                | Call::TerminalStart { terminal_id, .. } => Some(terminal_id),
                _ => made.first().copied(),
            };
            app.spawn(async move {
                let now = match terminal {
                    Some(terminal) => terminals::get(&app_c, &window, terminal).await,
                    None => Ok(None),
                };
                answer.send(move || now.and_then(to_value));
            });
            return None;
        }
        call => as_it_is_now(app, call, made, sub),
    };
    let (again, outcome) = match now {
        Ok(now) => (true, Outcome::Result(now)),
        Err(e) if matches!(e.code, ErrorCode::NotFound | ErrorCode::BadRequest) => {
            (true, Outcome::Result(Value::Null))
        }
        Err(e) => {
            let why = e.message;
            eprintln!("clerse-daemon: what came of request {id} cannot be read now: {why}");
            (false, Outcome::Error(in_words(ErrorCode::Unsure)))
        }
    };
    Some(Response { id, again, outcome })
}

fn as_it_is_now(
    app: &Arc<App>,
    call: Call,
    made: &[i64],
    sub: &mut Sub,
) -> Result<Value, RpcError> {
    let first = || (made.first().copied()).ok_or_else(|| not_found("nothing was made"));
    match call {
        Call::ProjectAdd { .. } | Call::ProjectCreate { .. } => to_value(project(app, first()?)?),
        Call::ProjectUpdate { project_id, .. } => to_value(project(app, project_id)?),
        Call::ProjectUpdateMany { updates } => {
            let all = updates.iter().map(|p| project(app, p.project_id));
            to_value(all.collect::<Result<Vec<_>, _>>()?)
        }
        Call::CollectionAdd { .. } => collection(app, first()?),
        Call::CollectionMove { collection_id, .. }
        | Call::CollectionRestore { collection_id, .. } => collection(app, collection_id),
        Call::CollectionDelete { .. } => to_value(made),
        Call::ChatUpdate { node_id, .. } | Call::ChatCanvas { node_id, .. } => {
            let chat = app.store.first_attempt(node_id).map_err(internal)?;
            to_value(node(app, chat)?)
        }
        Call::BranchDock { node_id, .. } => {
            to_value(node(app, mode::window_head(&app.store, node_id)?)?)
        }
        Call::ReplyUpdate { node_id, .. } | Call::TurnRestore { node_id } => {
            to_value(node(app, node_id)?)
        }
        Call::BranchCreate { .. } => to_value(node(app, first()?)?),
        Call::NodeRestore { node_id } => to_value(chat::standing_under(app, node_id)?),
        Call::CanvasPin { node_id, .. } => {
            let chat = app.store.first_attempt(node_id).map_err(internal)?;
            let canvas = app.store.canvas_of(chat).map_err(internal)?;
            to_value(canvas_chats::list(app, canvas)?)
        }
        Call::TurnSend { .. } | Call::TurnResend { .. } | Call::InboxSend { .. } => {
            let [user, reply] = made else {
                return Err(not_found("no turn was made"));
            };
            let turn = TurnStarted {
                user_node: node(app, *user)?,
                assistant_node: node(app, *reply)?,
            };
            sub.started.push(Started::Reply(*reply));
            to_value(turn)
        }
        Call::MessagePost { .. } | Call::ScheduleSend { .. } => {
            let message = inbox::message(app, first()?)?;
            sub.started.push(Started::Inbox(message.node_id));
            to_value(message)
        }
        Call::MessageGoOn { node_id } => {
            let open = inbox::get(app, node_id)?;
            sub.started.push(Started::Inbox(open.node_id));
            to_value(open)
        }
        Call::MessageReceive { node_id, .. } => to_value(inbox::get(app, node_id)?),
        Call::ScheduleAdd { .. } => to_value(schedules::one(app, first()?)?),
        Call::ScheduleChange { schedule_id, .. } => to_value(schedules::one(app, schedule_id)?),
        Call::InboxSave { .. } => to_value(saved_prompts::get(app, first()?)?),
        Call::InboxUpdate {
            saved_prompt_id, ..
        }
        | Call::InboxMove {
            saved_prompt_id, ..
        }
        | Call::InboxRestore { saved_prompt_id } => {
            to_value(saved_prompts::get(app, saved_prompt_id)?)
        }
        Call::AsideAsk { .. } => to_value(btw::get(app, first()?)?),
        Call::AsideRestore { aside_id } => to_value(btw::get(app, aside_id)?),
        Call::AsideBranch { aside_id } => {
            let aside = btw::get(app, aside_id)?;
            let reply = aside.branch_node_id.and_then(|head| app.reply_in(head));
            sub.started.extend(reply.map(Started::Reply));
            to_value(aside)
        }
        Call::ViewCreate { .. } => {
            let view = views::get(app, first()?, &mut sub.views_seen)?;
            to_value(sub.shown(view))
        }
        Call::ViewUpdate { view_id, .. } | Call::ViewRestore { view_id } => {
            let view = views::get(app, view_id, &mut sub.views_seen)?;
            to_value(sub.shown(view))
        }
        Call::FolderAnswer {
            project_id,
            path,
            driver,
            ..
        } => {
            let folder = Folder::asked(app, project_id, path)?;
            to_value(folder::get(app, project_id, &folder, driver)?)
        }
        Call::AccountAdd { .. } => account(app, first()?),
        Call::AccountUpdate { account_id, .. } => account(app, account_id),
        Call::ChatDescribe { node_id } => {
            let chat = crate::execution::start::root_of(app, node_id)?;
            let description = node(app, chat)?.content.description;
            let description = description.ok_or_else(|| not_found("no description"))?;
            to_value(ChatDescribed { description })
        }
        Call::ChatSetMode { node_id, .. } => to_value(mode::get_mode(app, node_id)?),
        Call::ChatRemoteControl { node_id, .. } => to_value(remote::get(app, node_id)?),
        Call::ChatClear { node_id } => {
            let node_id = inbox::window(app, node_id)?.id;
            let session_epoch = app.store.window_epoch(node_id).map_err(internal)?;
            to_value(ChatCleared {
                node_id,
                session_epoch,
            })
        }
        Call::ChatWipe { .. } => {
            let [wipe_id, heir_id] = *made else {
                return Err(not_found("no chat was wiped"));
            };
            let wipe = app.store.wipe_of(wipe_id).map_err(internal)?;
            to_value(wipe.map(|_| Wiped {
                wipe_id,
                heir_id,
                erased: None,
            }))
        }
        Call::SessionOpen { .. } => {
            let chat_id = app.store.agents_chat(node(app, first()?)?.id);
            let chat_id = chat_id.map_err(internal)?;
            to_value(SessionOpened { chat_id })
        }
        Call::ShellStop { shell_id } => to_value(shells::get(app, shell_id)?),
        Call::ShellTell { shell_id } => {
            sub.started.push(Started::Telling(shell_id));
            to_value(shells::get(app, shell_id)?)
        }
        _ => Ok(Value::Null),
    }
}

fn node(app: &App, id: NodeId) -> Result<Node, RpcError> {
    not_hidden(app, id)?;
    let node = app.store.get_node(id).map_err(internal)?;
    node.ok_or_else(|| not_found(format!("no node {id}")))
}

fn project(app: &App, id: ProjectId) -> Result<Project, RpcError> {
    let project = app.store.get_project(id).map_err(internal)?;
    project.ok_or_else(|| not_found(format!("no project {id}")))
}

fn collection(app: &App, id: i64) -> Result<Value, RpcError> {
    to_value(collections::list(app)?.into_iter().find(|c| c.id == id))
}

fn account(app: &App, id: i64) -> Result<Value, RpcError> {
    to_value(accounts::list(app)?.into_iter().find(|a| a.id == id))
}
