use super::keeper::{Hears, Line};
use super::{Seen, Told, close_card, close_shell};
use crate::App;
use crate::errors::internal;
use crate::in_time::lock;
use clerse_protocol::keeper::HeldShell;
use clerse_protocol::{Event, ProjectId, RpcError, ShellName, TerminalState};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;

const WHILE_AWAY: Duration = Duration::from_secs(5);

pub(crate) async fn watch(app: Arc<App>) {
    let terminals = app.terminals.clone();
    let hears = Hears::All(terminals.look_again.clone());
    let (line, serves) = Line::to(terminals.keeper.clone(), hears);
    app.spawn(serves);
    loop {
        if let Err(why) = settle(&app, &line).await {
            let why = why.message;
            eprintln!("clerse-daemon: a change of a terminal was not taken in: {why}");
        }
        let news = terminals.look_again.notified();
        if one_is_away(&app) {
            let _news_or_time_to_look = timeout(WHILE_AWAY, news).await;
        } else {
            news.await;
        }
    }
}

fn one_is_away(app: &App) -> bool {
    let told = lock(&app.terminals.told);
    let is_away = |told: &Told| {
        matches!(&told.last, Some(Event::TerminalUpdated { terminal })
            if terminal.state == TerminalState::Away)
    };
    told.values().any(is_away)
}

async fn settle(app: &App, line: &Line) -> Result<(), RpcError> {
    let before = app.store.all_terminals().map_err(internal)?;
    let open = before.into_iter().filter(|card| card.closed_at.is_none());
    let mut looked_at: HashSet<ShellName> = open.map(|card| card.shell).collect();
    let (seen, being_changed) = app.terminals.look(line).await;
    looked_at.retain(|shell| !being_changed.contains(shell));
    let taken_in = take_in_all(app, line, &seen).await;
    let news = take_news(app, &seen, &looked_at)?;
    if !news.is_empty() {
        app.worked.notify_one();
    }
    for (project, event) in news {
        app.emit(project, event);
    }
    taken_in
}

async fn take_in_all(app: &App, line: &Line, seen: &Seen) -> Result<(), RpcError> {
    let Seen::Held { shells, .. } = seen else {
        return Ok(());
    };
    let mut all = Ok(());
    for held in shells.values() {
        all = all.and(take_in(app, line, held).await);
    }
    all
}

async fn take_in(app: &App, line: &Line, held: &HeldShell) -> Result<(), RpcError> {
    let Some(ended) = held.ended else {
        return Ok(());
    };
    let (card, is_being_changed) = {
        let being_changed = lock(&app.terminals.being_changed);
        let card = app.store.terminal_of(&held.shell).map_err(internal)?;
        (card, being_changed.contains(&held.shell))
    };
    match card {
        Some(_) if ended.typed => close_card(app, line, &held.shell, true).await.map(drop),
        None if !is_being_changed => close_shell(line, &held.shell, true).await.map(drop),
        Some(_) | None => Ok(()),
    }
}

fn take_news(
    app: &App,
    seen: &Seen,
    looked_at: &HashSet<ShellName>,
) -> Result<Vec<(ProjectId, Event)>, RpcError> {
    let closed = |project_id, terminal_id| Event::TerminalClosed {
        project_id,
        terminal_id,
    };
    let mut told = lock(&app.terminals.told);
    let cards = app.store.all_terminals().map_err(internal)?;
    let there: HashSet<_> = cards.iter().map(|card| card.id).collect();
    let gone = told.iter().filter(|(id, _)| !there.contains(id));
    let gone = gone.map(|(&id, told)| (id, told.project, closed(told.project, id)));
    let mut now: Vec<_> = gone.collect();
    for card in cards {
        let (id, project) = (card.id, card.project_id);
        if card.closed_at.is_some() {
            now.push((id, project, closed(project, id)));
        } else if looked_at.contains(&card.shell) {
            let terminal = seen.terminal(card, &[]);
            now.push((id, project, Event::TerminalUpdated { terminal }));
        }
    }
    let mut news = vec![];
    for (id, project, event) in now {
        let last = Some(event.clone());
        let before = told.insert(id, Told { project, last });
        if before.and_then(|told| told.last).as_ref() != Some(&event) {
            news.push((project, event));
        }
    }
    Ok(news)
}
