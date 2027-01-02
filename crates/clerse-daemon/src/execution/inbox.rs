mod queue;
use crate::App;
use crate::data::store::{About, Taken};
use crate::errors::internal;
use crate::execution::start::{folder_question, start_message_turn};
use crate::features::inbox::AskedFor;
use crate::features::shells::USER_FIRST;
use crate::features::{canvas_chats, chat, inbox};
use crate::in_time::in_place;
use clerse_protocol::{
    EndReason, ErrorCode, MessageId, Node, NodeId, NodeStatus, Pause, RpcError, Writer,
};
use queue::{LastReply, Next, Waits, next};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::time::Instant;

#[derive(Default)]
pub(crate) struct UserFirst(Mutex<HashMap<NodeId, Instant>>);

impl UserFirst {
    fn until(&self) -> MutexGuard<'_, HashMap<NodeId, Instant>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn turn_ended_in(&self, head: NodeId) {
        let (mut until, now) = (self.until(), Instant::now());
        until.retain(|_, until| now < *until);
        until.insert(head, now + USER_FIRST);
    }

    fn until_in(&self, head: NodeId) -> Option<Instant> {
        let until = self.until().get(&head).copied();
        until.filter(|until| Instant::now() < *until)
    }
}

pub(crate) async fn run(app: Arc<App>) {
    let mut was_answered = false;
    loop {
        let mut answered = std::pin::pin!(app.folder_answered.notified());
        let mut ended = std::pin::pin!(app.turn_ended.notified());
        let mut changed = std::pin::pin!(app.inbox_changed.notified());
        answered.as_mut().enable();
        ended.as_mut().enable();
        changed.as_mut().enable();
        let heads = app.store.windows_with_messages().unwrap_or_else(|e| {
            eprintln!("clerse-daemon: waiting messages cannot be read: {e}");
            vec![]
        });
        inbox::only_these_ask(&app, &heads);
        let of_the_user = heads.iter().filter_map(|&h| app.user_first.until_in(h));
        let of_the_user = of_the_user.min();
        in_place(|| {
            heads
                .into_iter()
                .for_each(|head| try_next(&app, head, was_answered));
        });
        was_answered = tokio::select! {
            biased;
            () = answered => true,
            () = ended => false,
            () = changed => false,
            () = tokio::time::sleep_until(of_the_user.unwrap_or_else(Instant::now)),
                if of_the_user.is_some() => false,
        };
    }
}

fn try_next(app: &Arc<App>, head: NodeId, was_answered: bool) {
    let done = look(app, head).and_then(|next| match next {
        Next::Take { id, along, counts } if canvas_chats::may_come(app, head)? => {
            let taken = Taken {
                head,
                id,
                along,
                counts,
            };
            match ask_or_start(app, taken, was_answered) {
                Err(e) if !goes_later(e.code) => failed(app, head, &e),
                _ => Ok(()),
            }
        }
        Next::Nothing | Next::Pause(..) | Next::Take { .. } => {
            inbox::asks_folder(app, head, None, false)
        }
    });
    if let Err(e) = done {
        eprintln!("clerse-daemon: the inbox of chat {head}: {}", e.message);
    }
}

fn ask_or_start(app: &Arc<App>, taken: Taken, was_answered: bool) -> Result<(), RpcError> {
    let (head, message) = (taken.head, taken.id);
    let asked = match app.is_window_busy(head)? {
        true => None,
        false => folder_question(app, head, message)?,
    };
    let asked = asked.map(|folder| AskedFor { message, folder });
    let goes = asked.is_none();
    inbox::asks_folder(app, head, asked, was_answered)?;
    if goes {
        start_message_turn(app, taken)?;
    }
    Ok(())
}

fn failed(app: &App, head: NodeId, why: &RpcError) -> Result<(), RpcError> {
    let _order = app.clear_changes();
    if app.store.is_hidden(head).map_err(internal)? {
        return Ok(());
    }
    inbox::pause(app, head, Pause::Failed, Some(&why.message))
}

fn goes_later(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::Busy | ErrorCode::WentOn | ErrorCode::CanvasFull | ErrorCode::FolderQuestion
    )
}

fn look(app: &App, head: NodeId) -> Result<Next, RpcError> {
    let _order = app.clear_changes();
    if app.store.is_hidden(head).map_err(internal)? {
        return Ok(Next::Nothing);
    }
    inbox::remove_notes_not_owed(app, head)?;
    let inbox = app.store.chat_inbox(head).map_err(internal)?;
    let passed = app.store.inbox_opened_after(head).map_err(internal)?;
    let last = inbox::last_reply(app, head)?.filter(|n| Some(n.id) != passed);
    let put_away = chat::is_put_away(app, head) != Some(false);
    let user_first = app.user_first.until_in(head).is_some();
    let notes = app.store.waiting_notes(head).map_err(internal)?;
    let those = |which: fn(&About) -> bool| -> Vec<MessageId> {
        let found = notes.iter().filter(|(_, about)| which(about));
        found.map(|(id, _)| *id).collect()
    };
    let commands = those(|about| matches!(about, About::CommandDone(_)));
    let go_with_any_turn = those(About::goes_along);
    let cli_may_tell = !commands.is_empty() && cli_may_tell(app, head)?;
    let waiting: Vec<_> = (inbox.waiting.iter())
        .filter(|m| !go_with_any_turn.contains(&m.id))
        .filter(|m| !put_away || m.by.writer == Writer::Owner && m.schedule_id.is_none())
        .filter(|m| !user_first || m.by.writer != Writer::Clerse || m.goes_along)
        .map(|m| Waits {
            id: m.id,
            writer: m.by.writer,
            goes_along: m.goes_along,
            is_of_command: commands.contains(&m.id),
            is_scheduled: m.schedule_id.is_some(),
        })
        .filter(|m| !(cli_may_tell && m.is_of_command))
        .collect();
    let last = last.map_or(LastReply::Fine, |n| how_it_ended(&n));
    let most = inbox::most_in_row(app)?;
    let next = next(inbox.paused, inbox.in_row, &waiting, last, most);
    if let Next::Pause(pause, why) = &next {
        inbox::pause(app, head, *pause, why.as_deref())?;
    }
    Ok(next)
}

fn cli_may_tell(app: &App, head: NodeId) -> Result<bool, RpcError> {
    for tip in app.live.may_tell_by_themselves() {
        if app.store.window_head(tip).map_err(internal)? == Some(head) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn how_it_ended(reply: &Node) -> LastReply {
    if reply.status != NodeStatus::Error || reply.content.from_session_file {
        return LastReply::Fine;
    }
    match reply.content.end {
        Some(EndReason::Cancelled) => LastReply::Stopped,
        _ => LastReply::Failed(reply.content.error.clone().unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests;
