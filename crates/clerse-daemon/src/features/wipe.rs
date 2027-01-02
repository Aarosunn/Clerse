use super::open_sessions::others_with_session_open;
use super::trash::{Trashed, TrashedSession, WipedSession, look_at_session, trash_session};
use super::{
    accounts, canvas_chats, chat, inbox, mode, remote, saved_prompts, schedules, transcripts, views,
};
use crate::App;
use crate::data::store::{DbResult, Kind, Leaves, ListedSession, Moved, Thing, now_ms};
use crate::drivers::process::guard;
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use crate::features::canvas::Middle;
use crate::features::clear::a_reply_runs;
use crate::in_time::InOrder;
use clerse_protocol::{
    AgentStatus, Driver, ErrorCode, Event, Node, NodeId, ProjectId, RpcError, ShellStatus,
    WaitingWipe, WhyStays, WipeId, Wiped,
};
use jiff::{Timestamp, tz::TimeZone};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};

mod now;
pub(crate) use now::{finish_now, quiet, wipe_now};

const WAITS_MS: i64 = 24 * 60 * 60 * 1000;
const OPEN_IN_A_TERMINAL: &str = "This chat is open in a terminal. Close it there, then wipe it.";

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
    if let Ok(true) = once_settled_is_open_in_a_terminal(&app, head).await? {
        return Err(busy(OPEN_IN_A_TERMINAL));
    }
    refuse_work(&app, head)?;
    remote::off_in(&app, head).await;
    Ok(())
}

async fn once_settled_is_open_in_a_terminal(
    app: &App,
    head: NodeId,
) -> Result<io::Result<bool>, RpcError> {
    let nodes = app.store.window_nodes(head).map_err(internal)?;
    let nodes: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    app.live.have_settled(|tip| nodes.contains(&tip)).await;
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
        let mut unread = None;
        for (projects, session) in &sessions {
            let login = transcripts::login_folder(projects);
            match others_with_session_open(login, session, &ours) {
                Ok(others) if others.is_empty() => {}
                Ok(_) => return Ok(true),
                Err(e) => unread = Some(e),
            }
        }
        unread.map_or(Ok(false), Err)
    };
    tokio::task::spawn_blocking(look).await.map_err(internal)
}

pub(crate) fn wipe(app: &App, node: NodeId, keep_window: bool) -> Result<Wiped, RpcError> {
    let (wiped, told) = put_away(app, node, |head| {
        app.stop_helpers_in_window_of(head)?;
        let moved = match keep_window {
            true => app.store.wipe(head, now_ms()),
            false => app.store.wipe_with_window(head, now_ms()),
        };
        moved.map_err(internal)
    })?;
    told?;
    Ok(wiped)
}

fn put_away(
    app: &App,
    node: NodeId,
    store: impl FnOnce(NodeId) -> Result<Option<Moved>, RpcError>,
) -> Result<(Wiped, Result<(), RpcError>), RpcError> {
    let _modes = app.mode_changes();
    let mut revisions = app.canvases_stored();
    let order = app.clear_changes();
    let head = window(app, node)?;
    refuse_work(app, head)?;
    remote::refuse_on(app, head)?;
    let stood_on = canvases_around(app, head)?;
    let moved = store(head)?.ok_or_else(|| internal("the chat to wipe is gone"))?;
    raise(app, &mut revisions, &moved)?;
    chat::end_put_away(app);
    let canvases = match moved.wipe.leaves {
        Leaves::Heir => canvases_around(app, moved.wipe.heir),
        Leaves::Nothing => Ok(stood_on),
    };
    let told = canvases.and_then(|on| announce(app, order, &moved, Way::Wiped, &on));
    let wiped = Wiped {
        wipe_id: moved.wipe.id,
        heir_id: moved.wipe.heir,
        erased: None,
    };
    Ok((wiped, told.map(|_| ())))
}

fn raise(
    app: &App,
    revisions: &mut HashMap<ProjectId, u64>,
    moved: &Moved,
) -> Result<(), RpcError> {
    for project in &moved.layouts {
        *revisions.entry(*project).or_default() += 1;
        app.note(Thing::of(Kind::Layout, *project), *project);
    }
    views::note_rewritten(app, &moved.new_items)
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
    raise(app, &mut revisions, &moved)?;
    let back = announce(app, order, &moved, Way::Undone, &canvases)?;
    let _order = app.clear_changes();
    inbox::announce(app, back.id)?;
    saved_prompts::announce_restored(app, back.project_id, &HashSet::from([back.id]));
    app.inbox_changed.notify_waiters();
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
    windows: InOrder<MutexGuard<'_, ()>>,
    moved: &Moved,
    way: Way,
    canvases: &BTreeSet<ProjectId>,
) -> Result<Node, RpcError> {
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
    inbox::lost_notes(app, &moved.inboxes);
    schedules::windows_went_or_came(app, &HashSet::from([moved.wipe.chat]));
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
    if let Err(e) = erase_wiped_by(app, now - WAITS_MS) {
        let why = sqlite_code(&e);
        eprintln!("clerse-daemon: the wiped chats could not be read ({why})");
    }
    empty_log(app);
}

fn empty_log(app: &App) -> bool {
    let tidied = app.store.tidy_erased();
    if let Err(e) = &tidied {
        let why = sqlite_code(e);
        eprintln!("clerse-daemon: what was erased may still be in the database's log file ({why})");
    }
    tidied.is_ok()
}

fn erase_wiped_by(app: &App, wiped_by: i64) -> DbResult<()> {
    for wipe in app.store.wipes()?.iter().filter(|w| w.wiped_at <= wiped_by) {
        let _order = app.clear_changes();
        match app.store.erase_wipe(wipe.id, wiped_by) {
            Ok(None) => {}
            Ok(Some(erased)) => {
                if let Err(e) = views::note_rewritten(app, &erased.rewritten_cards) {
                    eprintln!(
                        "clerse-daemon: a rewritten card is not noted: {}",
                        e.message
                    );
                }
                views::announce(app, erased.rewritten_cards);
                inbox::lost_notes(app, &erased.inboxes);
            }
            Err(e) => {
                let (id, why) = (wipe.id, sqlite_code(&e));
                eprintln!("clerse-daemon: wipe {id} is not erased ({why}): tried again in an hour");
            }
        }
    }
    Ok(())
}

enum Outcome {
    InTheTrash,
    WasGone,
    StaysTheUsers,
    Waits(WhyStays, String),
    GivenUp(WhyStays, String),
}

impl From<TrashedSession> for Outcome {
    fn from(TrashedSession { file, folder }: TrashedSession) -> Self {
        use Trashed::{
            InUse, Moved, OnAnotherDisk, ProjectFolderNotFound, ProjectsNotFound, Refused, Stays,
            StaysForGood, StillNeeded, WasGone,
        };
        let why_file_stays = match &file {
            StillNeeded => WhyStays::Needed,
            InUse => WhyStays::InUse,
            OnAnotherDisk(_) => WhyStays::TrashOnOtherDisk,
            _ => WhyStays::Other,
        };
        let waits = |why: String| Self::Waits(why_file_stays, why);
        match (file, folder) {
            (Refused(why) | OnAnotherDisk(why), _) | (_, Refused(why) | OnAnotherDisk(why)) => {
                Self::GivenUp(why_file_stays, why)
            }
            (StaysForGood, _) | (_, StaysForGood) => Self::StaysTheUsers,
            (StillNeeded, _) | (_, StillNeeded) => {
                waits("a chat or a branch still needs it".into())
            }
            (InUse, _) | (_, InUse) => waits("another program has it open".into()),
            (Stays(why), _) | (_, Stays(why)) => waits(why),
            (ProjectsNotFound(missing) | ProjectFolderNotFound(missing), _)
            | (_, ProjectsNotFound(missing) | ProjectFolderNotFound(missing)) => {
                waits(format!("{} is not there", missing.display()))
            }
            (WasGone, WasGone) => Self::WasGone,
            (Moved | WasGone, Moved | WasGone) => Self::InTheTrash,
        }
    }
}

pub(crate) fn trash_erased(app: &App, now: i64) {
    trash_sessions(app, app.store.sessions_to_trash(), now);
}

struct Counted {
    trashed: u32,
    left: Vec<(ListedSession, WhyStays)>,
}

fn trash_sessions(app: &App, listed: DbResult<Vec<ListedSession>>, now: i64) -> Option<Counted> {
    let trashed = match listed.and_then(|listed| trash_listed(app, listed, now)) {
        Ok(trashed) => trashed,
        Err(e) => {
            let why = sqlite_code(&e);
            eprintln!("clerse-daemon: the sessions of erased chats could not be read ({why})");
            return None;
        }
    };
    let written_down = |written: DbResult<()>| {
        if let Err(e) = written {
            let why = sqlite_code(&e);
            eprintln!("clerse-daemon: a session of an erased chat stays on the list ({why})");
        }
    };
    let (mut moved, mut gone, mut the_users) = (0, 0, 0);
    let (mut waits, mut left) = (vec![], vec![]);
    for (session, outcome) in trashed {
        match outcome {
            Outcome::InTheTrash => moved += 1,
            Outcome::WasGone => gone += 1,
            Outcome::StaysTheUsers => {
                the_users += 1;
                left.push((session.clone(), WhyStays::Other));
            }
            Outcome::Waits(stays, why) => {
                waits.push(why);
                left.push((session, stays));
                continue;
            }
            Outcome::GivenUp(stays, why) => {
                let projects = projects_of(app, &session);
                let projects = projects.display();
                eprintln!(
                    "clerse-daemon: a session of an erased chat stays in {projects} and is not \
                     tried again: {why}"
                );
                written_down(app.store.give_up_session(&session));
                left.push((session, stays));
                continue;
            }
        }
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
    Some(Counted {
        trashed: moved,
        left,
    })
}

fn trash_listed(
    app: &App,
    listed: Vec<ListedSession>,
    now: i64,
) -> DbResult<Vec<(ListedSession, Outcome)>> {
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
