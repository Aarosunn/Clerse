mod queue;
use crate::App;
use crate::data::store::Taken;
use crate::errors::internal;
use crate::execution::start::start_message_turn;
use crate::features::{canvas_chats, chat, inbox};
use crate::in_time::in_place;
use clerse_protocol::{EndReason, ErrorCode, Node, NodeId, NodeStatus, Pause, RpcError, Writer};
use queue::{LastReply, Next, Waits, next};
use std::sync::Arc;

pub(crate) async fn run(app: Arc<App>) {
    loop {
        let mut ended = std::pin::pin!(app.turn_ended.notified());
        let mut changed = std::pin::pin!(app.inbox_changed.notified());
        ended.as_mut().enable();
        changed.as_mut().enable();
        match app.store.windows_with_messages() {
            Ok(heads) => in_place(|| heads.into_iter().for_each(|head| try_next(&app, head))),
            Err(e) => eprintln!("clerse-daemon: waiting messages cannot be read: {e}"),
        }
        tokio::select! {
            () = ended => {}
            () = changed => {}
        }
    }
}

fn try_next(app: &Arc<App>, head: NodeId) {
    let done = look(app, head).and_then(|next| match next {
        Next::Nothing | Next::Pause(..) => Ok(()),
        Next::Take { .. } if !canvas_chats::may_come(app, head)? => Ok(()),
        Next::Take { id, along, counts } => {
            let taken = Taken {
                head,
                id,
                along,
                counts,
            };
            match start_message_turn(app, taken) {
                Ok(_) => Ok(()),
                Err(e) if goes_later(e.code) => Ok(()),
                Err(e) => failed(app, head, &e),
            }
        }
    });
    if let Err(e) = done {
        eprintln!("clerse-daemon: the inbox of chat {head}: {}", e.message);
    }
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
        ErrorCode::Busy | ErrorCode::WentOn | ErrorCode::CanvasFull
    )
}

fn look(app: &App, head: NodeId) -> Result<Next, RpcError> {
    let _order = app.clear_changes();
    if app.store.is_hidden(head).map_err(internal)? {
        return Ok(Next::Nothing);
    }
    let inbox = app.store.chat_inbox(head).map_err(internal)?;
    let passed = app.store.inbox_opened_after(head).map_err(internal)?;
    let last = inbox::last_reply(app, head)?.filter(|n| Some(n.id) != passed);
    let put_away = chat::is_put_away(app, head) != Some(false);
    let waiting: Vec<_> = (inbox.waiting.iter())
        .filter(|m| !put_away || m.by.writer == Writer::Owner)
        .map(|m| Waits {
            id: m.id,
            writer: m.by.writer,
            goes_along: m.goes_along,
        })
        .collect();
    let last = last.map_or(Ok(LastReply::Fine), |n| how_it_ended(app, &n))?;
    let most = inbox::most_in_row(app)?;
    let next = next(inbox.paused, inbox.in_row, &waiting, last, most);
    if let Next::Pause(pause, why) = &next {
        inbox::pause(app, head, *pause, why.as_deref())?;
    }
    Ok(next)
}

fn how_it_ended(app: &App, reply: &Node) -> Result<LastReply, RpcError> {
    if reply.status != NodeStatus::Error {
        return Ok(LastReply::Fine);
    }
    let is_from_the_terminal = (app.store.resume_point(reply.id).map_err(internal)?).is_some();
    Ok(match reply.content.end {
        _ if is_from_the_terminal => LastReply::Fine,
        Some(EndReason::Cancelled) => LastReply::Stopped,
        _ => LastReply::Failed(reply.content.error.clone().unwrap_or_default()),
    })
}

#[cfg(test)]
mod tests;
