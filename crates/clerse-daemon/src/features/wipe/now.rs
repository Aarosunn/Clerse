use super::{
    Counted, OPEN_IN_A_TERMINAL, busy, empty_log, once_settled_is_open_in_a_terminal, put_away,
    refuse_work, sqlite_code, trash_sessions, window,
};
use crate::data::store::{DbResult, Leaves, SessionsOfTheChat, now_ms};
use crate::errors::internal;
use crate::features::{btw, chat, remote};
use crate::{App, Helper, STOP_WAIT};
use clerse_protocol::{AsideId, ErasedNow, NodeId, RpcError, Wiped};
use std::collections::BTreeSet;
use std::sync::Arc;
use tokio::sync::Notify;

const UNREAD: &str = "It cannot be told whether this chat is open in a terminal. Try again, or \
     wipe it without erasing it at once.";
const STILL_WORKS: &str = "A helper or a side question of this chat still works. Wait for it, \
     then wipe the chat.";

pub(crate) struct Quiet {
    unnamed_sessions: u32,
}

pub(crate) async fn quiet(app: Arc<App>, node: NodeId) -> Result<Quiet, RpcError> {
    let head = window(&app, node)?;
    match once_settled_is_open_in_a_terminal(&app, head).await? {
        Ok(false) => {}
        Ok(true) => return Err(busy(OPEN_IN_A_TERMINAL)),
        Err(e) => {
            eprintln!("clerse-daemon: which sessions are open in a terminal is unread: {e}");
            return Err(busy(UNREAD));
        }
    }
    refuse_work(&app, head)?;
    remote::off_in(&app, head).await;
    let mut stopped = Stopped::default();
    let stop = async {
        loop {
            let mut ended = std::pin::pin!(app.turn_ended.notified());
            ended.as_mut().enable();
            let beside = Beside::of(&app, head)?;
            if !beside.works() {
                return Ok(());
            }
            beside.helpers.iter().for_each(|h| app.stop_helper(h));
            beside.cancels.iter().for_each(|cancel| cancel.notify_one());
            let replies = beside.helpers.iter().filter_map(|h| h.reply);
            stopped.replies.extend(replies);
            stopped.asides.extend(beside.asides);
            ended.await;
        }
    };
    let in_time = tokio::time::timeout(STOP_WAIT, stop).await;
    in_time.unwrap_or_else(|_| Err(busy(STILL_WORKS)))?;
    let unnamed_sessions = stopped.unnamed_sessions(&app).map_err(internal)?;
    Ok(Quiet { unnamed_sessions })
}

#[derive(Default)]
struct Beside {
    helpers: Vec<Helper>,
    cancels: Vec<Arc<Notify>>,
    asides: BTreeSet<AsideId>,
}

#[derive(Default)]
struct Stopped {
    replies: BTreeSet<NodeId>,
    asides: BTreeSet<AsideId>,
}

impl Beside {
    fn of(app: &App, head: NodeId) -> Result<Self, RpcError> {
        let erased = app.store.erased_with(head).map_err(internal)?;
        let mut beside = Self::default();
        for helper in app.helpers() {
            if erased.contains(&helper.started_by) {
                beside.helpers.push(helper);
            }
        }
        for (id, cancel) in btw::running(app) {
            let aside = app.store.get_aside(id).map_err(internal)?;
            let asked_at = aside.and_then(|aside| aside.node_id);
            if asked_at.is_some_and(|node| erased.contains(&node)) {
                beside.asides.insert(id);
                beside.cancels.push(cancel);
            }
        }
        Ok(beside)
    }

    fn works(&self) -> bool {
        !self.helpers.is_empty() || !self.cancels.is_empty()
    }
}

impl Stopped {
    fn unnamed_sessions(&self, app: &App) -> DbResult<u32> {
        let mut unnamed = 0;
        for &reply in &self.replies {
            let reply = app.store.get_node(reply)?;
            unnamed += u32::from(reply.is_some_and(|reply| reply.claude_session_id.is_none()));
        }
        for &aside in &self.asides {
            unnamed += u32::from(app.store.aside_session(aside)?.is_none());
        }
        Ok(unnamed)
    }
}

pub(crate) struct Rest {
    wiped: Wiped,
    sessions: SessionsOfTheChat,
    unnamed_sessions: u32,
}

pub(crate) fn wipe_now(
    app: &App,
    node: NodeId,
    keep_window: bool,
    quiet: Quiet,
) -> Result<Rest, RpcError> {
    let leaves = match keep_window {
        true => Leaves::Heir,
        false => Leaves::Nothing,
    };
    let mut sessions = SessionsOfTheChat::default();
    let (wiped, told) = put_away(app, node, |head| {
        if Beside::of(app, head)?.works() {
            return Err(busy(STILL_WORKS));
        }
        let erased = app.store.wipe_now(leaves, head, now_ms());
        let erased = erased.map_err(internal)?;
        Ok(erased.map(|(moved, its)| {
            sessions = its;
            moved
        }))
    })?;
    if let Err(e) = told {
        let (id, why) = (wiped.wipe_id, e.code);
        eprintln!("clerse-daemon: the windows were not told all of wipe {id} ({why:?})");
    }
    Ok(Rest {
        wiped,
        sessions,
        unnamed_sessions: quiet.unnamed_sessions,
    })
}

pub(crate) async fn finish_now(app: Arc<App>, rest: Rest) -> Wiped {
    let app_c = app.clone();
    let tidy = move || (empty_log(&app_c), old_words_are_gone(&app_c));
    let tidied = tokio::task::spawn_blocking(tidy).await;
    let (log_emptied, old_words_gone) = tidied.unwrap_or((false, false));

    let (mut at_rest, mut still_written) = (vec![], 0);
    for session in rest.sessions.listed {
        let is_old = |tip| chat::is_put_away(&app, tip) == Some(true);
        match app.live.alone(&session.session_id, is_old).await {
            true => at_rest.push(session),
            false => still_written += 1,
        }
    }
    let none_moved = Counted {
        trashed: 0,
        left: at_rest.len() as u32,
    };
    let trash = move || trash_sessions(&app, Ok(at_rest), now_ms());
    let moved = tokio::task::spawn_blocking(trash).await;
    let Counted { trashed, left } = moved.ok().flatten().unwrap_or(none_moved);
    let erased = ErasedNow {
        log_emptied,
        old_words_gone,
        sessions_trashed: trashed,
        sessions_left: left + still_written + rest.sessions.not_listed + rest.unnamed_sessions,
    };
    Wiped {
        erased: Some(erased),
        ..rest.wiped
    }
}

fn old_words_are_gone(app: &App) -> bool {
    app.store.old_words_are_gone().unwrap_or_else(|e| {
        let why = sqlite_code(&e);
        eprintln!("clerse-daemon: the mark of the old words could not be read ({why})");
        false
    })
}
