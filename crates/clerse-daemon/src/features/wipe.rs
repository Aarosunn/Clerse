use super::open_sessions::others_with_session_open;
use super::trash::{Trashed, TrashedSession, WipedSession, look_at_session, trash_session};
use super::{accounts, canvas_chats, chat, inbox, mode, saved_prompts, transcripts, views};
use crate::App;
use crate::data::store::{DbResult, Leaves, ListedSession, Moved, now_ms};
use crate::drivers::process::guard;
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use crate::features::canvas::Middle;
use crate::features::clear::a_reply_runs;
use crate::in_time::InOrder;
use clerse_protocol::{
    AgentStatus, Driver, ErrorCode, Event, Node, NodeId, ProjectId, RpcError, ShellStatus, ViewId,
    WaitingWipe, WipeId, Wiped,
};
use jiff::{Timestamp, tz::TimeZone};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};

const WAITS_MS: i64 = 24 * 60 * 60 * 1000;

fn busy(why: &str) -> RpcError {
    RpcError::new(ErrorCode::Busy, why)
}

fn window(app: &App, id: NodeId) -> Result<NodeId, RpcError> {
    let node = app.store.get_node(id).map_err(internal)?;
    let node = node.ok_or_else(|| not_found(format!("no node {id}")))?;
    not_hidden(app, id)?;
    refuse_agents_chat(&node)?;
    mode::window_head(&app.store, id)
}

pub(crate) async fn look(app: Arc<App>, node: NodeId) -> Result<(), RpcError> {
    let head = window(&app, node)?;
    let nodes = app.store.window_nodes(head).map_err(internal)?;
    let nodes: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    app.live.have_settled(|tip| nodes.contains(&tip)).await;
    if is_open_in_a_terminal(&app, head).await? {
        return Err(busy(
            "This chat is open in a terminal. Close it there, then wipe it.",
        ));
    }
    Ok(())
}

async fn is_open_in_a_terminal(app: &App, head: NodeId) -> Result<bool, RpcError> {
    let mut sessions = HashSet::new();
    for node in app.store.window_nodes(head).map_err(internal)? {
        let Some(session) = node.claude_session_id else {
            continue;
        };
        let account = accounts::row(app, node.account_id)?;
        if account.driver == Driver::Claude {
            let login = account.config_dir.as_deref();
            let projects = transcripts::projects_dir(&app.transcripts_dir, login);
            sessions.insert((projects, session));
        }
    }
    let look = move || {
        let ours = guard::roots();
        sessions.iter().any(|(projects, session)| {
            let login = transcripts::login_folder(projects);
            others_with_session_open(login, session, &ours).is_ok_and(|others| !others.is_empty())
        })
    };
    tokio::task::spawn_blocking(look).await.map_err(internal)
}

pub(crate) fn wipe(app: &App, node: NodeId, keep_window: bool) -> Result<Wiped, RpcError> {
    let _modes = app.mode_changes();
    let mut revisions = app.canvases_stored();
    let order = app.clear_changes();
    let head = window(app, node)?;
    refuse_work(app, head)?;
    app.stop_helpers_in_window_of(head)?;
    let moved = match keep_window {
        true => app.store.wipe(head, now_ms()),
        false => app.store.wipe_with_window(head, now_ms()),
    };
    let moved = moved.map_err(internal)?;
    let moved = moved.ok_or_else(|| internal("the chat to wipe is gone"))?;
    chat::end_put_away(app);
    let canvases = canvases_around(app, moved.wipe.in_the_window())?;
    announce(app, &mut revisions, order, &moved, Way::Wiped, &canvases)?;
    Ok(Wiped {
        wipe_id: moved.wipe.id,
        heir_id: moved.wipe.heir,
    })
}

fn refuse_work(app: &App, head: NodeId) -> Result<(), RpcError> {
    if a_reply_runs(app, head)? {
        return Err(busy(
            "A reply is running in this chat. Stop it or wait for it, then wipe the chat.",
        ));
    }
    let started_here = |parent: NodeId| {
        let window = app.store.window_whose_cli_runs(parent);
        window.map(|window| window == Some(head)).map_err(internal)
    };
    let chat = app.store.agents_chat(head).map_err(internal)?;
    for agent in app.store.agents(chat).map_err(internal)? {
        let is_helper = agent.account_id.is_some();
        let runs = agent.status == AgentStatus::Running && !is_helper;
        if runs && started_here(agent.parent_node_id)? {
            return Err(busy(
                "An agent of this chat still works. Stop it or wait for it, then wipe the chat.",
            ));
        }
    }
    for shell in app.store.shells(chat).map_err(internal)? {
        if shell.status == ShellStatus::Running && started_here(shell.parent_node_id)? {
            return Err(busy(
                "A background command of this chat still runs. Stop it or wait for it, then wipe \
                 the chat.",
            ));
        }
    }
    Ok(())
}

pub(crate) fn unwipe(app: &App, id: WipeId) -> Result<(), RpcError> {
    let _modes = app.mode_changes();
    let mut revisions = app.canvases_stored();
    let order = app.clear_changes();
    let unknown = || not_found(format!("no wiped chat {id}"));
    let waits = app.store.wipe_of(id).map_err(internal)?;
    let waits = waits.ok_or_else(unknown)?;
    if app.is_window_busy(waits.heir)? {
        return Err(busy(
            "The wiped chat cannot come back: a reply is starting in the new chat in its window.",
        ));
    }
    let canvases = canvases_around(app, waits.in_the_window())?;
    let moved = app.store.unwipe(id).map_err(internal)?;
    let moved = moved.ok_or_else(unknown)?;
    let moved = moved.map_err(|used| bad_request(used.to_string()))?;
    let back = announce(app, &mut revisions, order, &moved, Way::Undone, &canvases)?;
    let _order = app.clear_changes();
    inbox::announce(app, back.id)?;
    saved_prompts::announce_restored(app, back.project_id, &HashSet::from([back.id]));
    Ok(())
}

fn canvases_around(app: &App, head: NodeId) -> Result<BTreeSet<ProjectId>, RpcError> {
    let chats = app.store.chats_around(head).map_err(internal)?;
    let canvases = chats.into_iter().map(|chat| app.store.canvas_of(chat));
    canvases.collect::<Result<_, _>>().map_err(internal)
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Wiped,
    Undone,
}

fn announce(
    app: &App,
    revisions: &mut HashMap<ProjectId, u64>,
    windows: InOrder<MutexGuard<'_, ()>>,
    moved: &Moved,
    way: Way,
    canvases: &BTreeSet<ProjectId>,
) -> Result<Node, RpcError> {
    for project in &moved.layouts {
        *revisions.entry(*project).or_default() += 1;
    }
    let undone = way == Way::Undone;
    let head = match way {
        Way::Wiped => moved.wipe.in_the_window(),
        Way::Undone => moved.wipe.chat,
    };
    let node = app.store.get_node(head).map_err(internal)?;
    let node = node.ok_or_else(|| internal("the chat in the window is gone"))?;
    let mut stand = vec![];
    for chat in app.store.chats_around(head).map_err(internal)? {
        if !app.store.is_hidden(chat).map_err(internal)? {
            stand.push(chat);
        }
    }
    app.emit_to_all(Event::ChatWiped {
        wipe_id: moved.wipe.id,
        project_id: node.project_id,
        node_id: moved.wipe.chat,
        heir_id: moved.wipe.heir,
        undone,
        chats: stand,
        canvases: moved.layouts.clone(),
    });
    views::announce(app, moved.cards.iter().copied());
    drop(windows);
    let leaves = moved.wipe.leaves;
    for canvas in canvases {
        match (way, leaves) {
            (Way::Undone, Leaves::Nothing) => {
                canvas_chats::settle_with_one_back(app, *canvas, head)?
            }
            _ => canvas_chats::settle(app, *canvas, Middle::Stays)?,
        };
    }
    if undone || leaves == Leaves::Heir {
        mode::announce(app, &node, mode::get_for_head(&app.store, head)?);
    }
    Ok(node)
}

pub(crate) fn list(app: &App) -> Result<Vec<WaitingWipe>, RpcError> {
    let mut waiting = vec![];
    for wipe in app.store.wipes().map_err(internal)? {
        let chat = app.store.get_node(wipe.chat).map_err(internal)?;
        let chat = chat.ok_or_else(|| internal("a wiped chat is gone"))?;
        waiting.push(WaitingWipe {
            wipe_id: wipe.id,
            node_id: wipe.chat,
            heir_id: wipe.heir,
            project_id: chat.project_id,
            title: chat.content.title,
            wiped_at: wipe.wiped_at,
            erase_at: wipe.wiped_at + WAITS_MS,
        });
    }
    Ok(waiting)
}

pub(crate) fn erase_due(app: &App, now: i64) {
    match erase_wiped_by(app, now - WAITS_MS) {
        Ok(cards) => views::announce(app, cards),
        Err(e) => {
            let why = sqlite_code(&e);
            eprintln!("clerse-daemon: the wiped chats could not be read ({why})");
        }
    }
    if let Err(e) = app.store.tidy_erased() {
        let why = sqlite_code(&e);
        eprintln!("clerse-daemon: what was erased may still be in the database's log file ({why})");
    }
}

fn erase_wiped_by(app: &App, wiped_by: i64) -> DbResult<Vec<ViewId>> {
    let mut cards = vec![];
    for wipe in app.store.wipes()?.iter().filter(|w| w.wiped_at <= wiped_by) {
        match app.store.erase_wipe(wipe.id, wiped_by) {
            Ok(erased) => cards.extend(erased.into_iter().flat_map(|e| e.rewritten_cards)),
            Err(e) => {
                let (id, why) = (wipe.id, sqlite_code(&e));
                eprintln!("clerse-daemon: wipe {id} is not erased ({why}): tried again in an hour");
            }
        }
    }
    Ok(cards)
}

enum Outcome {
    InTheTrash,
    WasGone,
    StaysTheUsers,
    Waits(String),
    GivenUp(String),
}

impl From<TrashedSession> for Outcome {
    fn from(TrashedSession { file, folder }: TrashedSession) -> Self {
        use Trashed::{
            Moved, ProjectFolderNotFound, ProjectsNotFound, Refused, Stays, StaysForGood, WasGone,
        };
        match (file, folder) {
            (Refused(why), _) | (_, Refused(why)) => Self::GivenUp(why),
            (StaysForGood, _) | (_, StaysForGood) => Self::StaysTheUsers,
            (Stays(why), _) | (_, Stays(why)) => Self::Waits(why),
            (ProjectsNotFound(missing) | ProjectFolderNotFound(missing), _)
            | (_, ProjectsNotFound(missing) | ProjectFolderNotFound(missing)) => {
                Self::Waits(format!("{} is not there", missing.display()))
            }
            (WasGone, WasGone) => Self::WasGone,
            (Moved | WasGone, Moved | WasGone) => Self::InTheTrash,
        }
    }
}

pub(crate) fn trash_erased(app: &App, now: i64) {
    let trashed = match trash_listed(app, now) {
        Ok(trashed) => trashed,
        Err(e) => {
            let why = sqlite_code(&e);
            eprintln!("clerse-daemon: the sessions of erased chats could not be read ({why})");
            return;
        }
    };
    let written_down = |written: DbResult<()>| {
        if let Err(e) = written {
            let why = sqlite_code(&e);
            eprintln!("clerse-daemon: a session of an erased chat stays on the list ({why})");
        }
    };
    let (mut moved, mut gone, mut the_users, mut waits) = (0, 0, 0, vec![]);
    for (session, outcome) in trashed {
        let counted = match outcome {
            Outcome::InTheTrash => &mut moved,
            Outcome::WasGone => &mut gone,
            Outcome::StaysTheUsers => &mut the_users,
            Outcome::Waits(why) => {
                waits.push(why);
                continue;
            }
            Outcome::GivenUp(why) => {
                let projects = projects_of(app, &session);
                let projects = projects.display();
                eprintln!(
                    "clerse-daemon: a session of an erased chat stays in {projects} and is not \
                     tried again: {why}"
                );
                written_down(app.store.give_up_session(&session));
                continue;
            }
        };
        *counted += 1;
        written_down(app.store.unlist_session(&session));
    }
    if moved + gone + the_users > 0 {
        eprintln!(
            "clerse-daemon: sessions of erased chats: {moved} went to the trash, {gone} were gone, \
             {the_users} stay because another program went on with them"
        );
    }
    if let Some(why) = waits.first() {
        let waiting = waits.len();
        eprintln!(
            "clerse-daemon: sessions of erased chats: {waiting} wait, the first because {why}"
        );
    }
}

fn trash_listed(app: &App, now: i64) -> DbResult<Vec<(ListedSession, Outcome)>> {
    let listed = app.store.sessions_to_trash()?;
    if listed.is_empty() {
        return Ok(vec![]);
    }
    let places: Vec<_> = (listed.iter())
        .map(|session| {
            (
                projects_of(app, session),
                transcripts::cwd_key(&session.cwd),
            )
        })
        .collect();
    let needed = app.store.current_window_sessions()?;
    let wiped = (listed.iter().zip(&places)).map(|(session, (projects, key))| WipedSession {
        transcripts_dir: projects,
        cwd_key: key,
        session_id: &session.session_id,
        wiped_at: session.wiped_at,
    });
    let seen: Vec<_> = wiped.map(|wiped| look_at_session(wiped, &needed)).collect();
    let now = Timestamp::from_millisecond(now).expect("a time of this clock");
    let now = now.to_zoned(TimeZone::system());
    let outcomes: Vec<Outcome> = app.store.while_current_sessions_stay(|needed| {
        let trash = |seen| trash_session(seen, app.trash.as_ref(), needed, &now).into();
        seen.into_iter().map(trash).collect()
    })?;
    Ok(listed.into_iter().zip(outcomes).collect())
}

fn projects_of(app: &App, session: &ListedSession) -> PathBuf {
    transcripts::projects_dir(&app.transcripts_dir, session.config_dir.as_deref())
}

fn sqlite_code(e: &rusqlite::Error) -> String {
    let code = e.sqlite_error().map(|e| e.extended_code);
    code.map_or("no SQLite code".into(), |code| {
        format!("SQLite code {code}")
    })
}

#[cfg(test)]
mod tests;
