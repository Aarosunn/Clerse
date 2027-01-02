use super::keeper::{Hears, Line, News};
use super::{Seen, close_card, close_shell, look, tell};
use crate::App;
use crate::errors::internal;
use crate::in_time::lock;
use clerse_protocol::RpcError;
use clerse_protocol::keeper::HeldShell;
use std::sync::Arc;
use tokio::sync::mpsc;

pub(crate) async fn watch(app: Arc<App>) {
    let (hears, mut news) = mpsc::unbounded_channel();
    let (line, serves) = Line::to(app.terminals.keeper.clone(), Hears::All(hears));
    app.spawn(serves);
    let mut done = settle(&app, &line).await;
    loop {
        if let Err(why) = done {
            let why = why.message;
            eprintln!("clerse-daemon: a change of a terminal was not taken in: {why}");
        }
        done = tokio::select! {
            said = news.recv() => match said {
                Some(News::Connected) => settle(&app, &line).await,
                Some(News::Changed(held)) => take_in(&app, &line, &held).await,
                Some(News::Ended) => tell_all(&app),
                None => return,
            },
            () = app.terminals.look_again.notified() => settle(&app, &line).await,
        };
    }
}

async fn settle(app: &App, line: &Line) -> Result<(), RpcError> {
    let Seen::Held { shells, .. } = look(line).await else {
        return Ok(());
    };
    for held in shells.values().filter(|held| held.ended.is_some()) {
        take_in(app, line, held).await?;
    }
    tell_all(app)
}

async fn take_in(app: &App, line: &Line, held: &HeldShell) -> Result<(), RpcError> {
    let (card, is_being_changed) = {
        let being_changed = lock(&app.terminals.being_changed);
        let card = app.store.terminal_of(&held.shell).map_err(internal)?;
        (card, being_changed.contains(&held.shell))
    };
    match (card, held.ended) {
        (Some(_), Some(ended)) if ended.typed => {
            close_card(app, line, &held.shell, true).await.map(drop)
        }
        (Some(card), _) => {
            tell(app, &card);
            Ok(())
        }
        (None, Some(_)) if !is_being_changed => {
            close_shell(line, &held.shell, true).await.map(drop)
        }
        (None, _) => Ok(()),
    }
}

fn tell_all(app: &App) -> Result<(), RpcError> {
    for card in app.store.all_terminals().map_err(internal)? {
        tell(app, &card);
    }
    Ok(())
}
