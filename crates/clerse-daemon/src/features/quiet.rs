use crate::App;
use crate::data::store::{About, NewMessage, Runs, Silence, Step, now_ms};
use crate::errors::internal;
use crate::features::{inbox, mode, shells, spawned};
use crate::in_time::{InOrder, LockOrder, in_order, in_place, lock};
use clerse_protocol::{AgentId, MessageId, NodeId, RpcError, ShellId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

const USER_IS_TOLD: Duration = Duration::from_secs(20 * 60);
const LOOK_AT_OUTPUT: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(crate) struct Quiet {
    all: Mutex<HashMap<Runs, Watched>>,
    look_again: Notify,
}

struct Watched {
    signs: Signs,
    last: Instant,
    last_ms: i64,
    noted: Option<Silence>,
    is_user_told: bool,
}

enum Signs {
    Events { reply: NodeId },
    Output { file: PathBuf, size: Option<u64> },
}

impl Watched {
    fn due(&self) -> Option<Silence> {
        let silent = self.last.elapsed();
        let reached = Silence::ALL.into_iter().rfind(|s| silent >= s.time());
        reached.filter(|_| silent < USER_IS_TOLD && self.noted < reached)
    }

    fn is_owed(&self, note: Silence) -> bool {
        self.noted == Some(note) && self.last.elapsed() >= note.time()
    }

    fn next_look(&self) -> Option<Instant> {
        let now = Instant::now();
        let times = Silence::ALL.map(Silence::time).into_iter();
        let next = times.chain([USER_IS_TOLD]).map(|time| self.last + time);
        let output = match self.signs {
            Signs::Events { .. } => None,
            Signs::Output { .. } => Some(now + LOOK_AT_OUTPUT),
        };
        next.filter(|at| *at > now).chain(output).min()
    }

    fn quiet_since(&self) -> Option<i64> {
        self.is_user_told.then_some(self.last_ms)
    }

    fn gave_a_sign(&mut self, app: &App, runs: Runs) {
        let was_silent = self.last.elapsed() >= Silence::FiveMinutes.time();
        (self.last, self.last_ms) = (Instant::now(), now_ms());
        if std::mem::take(&mut self.is_user_told) {
            tell_user(app, runs, None);
        }
        if was_silent {
            app.quiet.look_again.notify_one();
            app.inbox_changed.notify_waiters();
        }
    }
}

impl Quiet {
    fn all(&self) -> InOrder<MutexGuard<'_, HashMap<Runs, Watched>>> {
        in_order(LockOrder::Quiet, || lock(&self.all))
    }

    pub(crate) fn since(&self, runs: Runs) -> Option<i64> {
        self.tell_with(runs, |quiet_since| quiet_since)
    }

    pub(crate) fn tell_with<T>(&self, runs: Runs, tell: impl FnOnce(Option<i64>) -> T) -> T {
        let all = self.all();
        tell(all.get(&runs).and_then(Watched::quiet_since))
    }

    fn sizes(&self) -> HashMap<Runs, Option<u64>> {
        let output = |(runs, it): (&Runs, &Watched)| match &it.signs {
            Signs::Events { .. } => None,
            Signs::Output { file, .. } => Some((*runs, file.clone())),
        };
        let files: Vec<_> = self.all().iter().filter_map(output).collect();
        (files.into_iter())
            .map(|(runs, file)| (runs, size(&file)))
            .collect()
    }
}

pub(crate) struct Watch {
    app: Arc<App>,
    runs: Runs,
}

impl Watch {
    pub(crate) fn helper(app: &Arc<App>, id: AgentId, reply: NodeId) -> Self {
        Self::begin(app, Runs::Helper(id), Signs::Events { reply })
    }

    pub(crate) fn command(app: &Arc<App>, id: ShellId, file: PathBuf) -> Self {
        let size = size(&file);
        Self::begin(app, Runs::Command(id), Signs::Output { file, size })
    }

    fn begin(app: &Arc<App>, runs: Runs, signs: Signs) -> Self {
        let watched = Watched {
            signs,
            last: Instant::now(),
            last_ms: now_ms(),
            noted: None,
            is_user_told: false,
        };
        app.quiet.all().insert(runs, watched);
        app.quiet.look_again.notify_one();
        Self {
            app: app.clone(),
            runs,
        }
    }

    pub(crate) fn gave_a_sign(&self) {
        if let Some(it) = self.app.quiet.all().get_mut(&self.runs) {
            it.gave_a_sign(&self.app, self.runs);
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let gone = self.app.quiet.all().remove(&self.runs);
        if gone.is_some_and(|it| it.noted.is_some()) {
            self.app.inbox_changed.notify_waiters();
        }
    }
}

fn size(file: &Path) -> Option<u64> {
    match std::fs::symlink_metadata(file) {
        Ok(found) if found.is_file() => Some(found.len()),
        _ => None,
    }
}

pub(crate) async fn run(app: Arc<App>) {
    loop {
        let mut ended = std::pin::pin!(app.turn_ended.notified());
        ended.as_mut().enable();
        let next = in_place(|| look(&app));
        tokio::select! {
            () = app.quiet.look_again.notified() => {}
            () = ended, if next.is_some() => {}
            () = tokio::time::sleep_until(next.unwrap_or_else(Instant::now)),
                if next.is_some() => {}
        }
    }
}

fn look(app: &App) -> Option<Instant> {
    let sizes = app.quiet.sizes();
    let (mut due, mut next) = (vec![], None);
    let mut all = app.quiet.all();
    for (&runs, it) in all.iter_mut() {
        let is_sign = match &mut it.signs {
            Signs::Events { reply } => app.perms.asks_user_in(*reply),
            Signs::Output { size, .. } => sizes.get(&runs).is_some_and(|now| {
                let was = std::mem::replace(size, *now);
                now.is_none() || was != *now
            }),
        };
        if is_sign {
            it.gave_a_sign(app, runs);
        }
        if !it.is_user_told && it.last.elapsed() >= USER_IS_TOLD {
            it.is_user_told = true;
            tell_user(app, runs, it.quiet_since());
        }
        due.extend(it.due().map(|silence| (runs, silence)));
        next = next.into_iter().chain(it.next_look()).min();
    }
    drop(all);
    for (runs, silence) in due {
        if let Err(e) = post(app, runs, silence) {
            let why = e.message;
            eprintln!("clerse-daemon: no chat is told of the silence of {runs:?}: {why}");
        }
    }
    next
}

fn tell_user(app: &App, runs: Runs, quiet_since: Option<i64>) {
    match runs {
        Runs::Helper(id) => spawned::tell_quiet(app, id, quiet_since),
        Runs::Command(id) => shells::tell_quiet(app, id, quiet_since),
    }
}

fn post(app: &App, runs: Runs, silence: Silence) -> Result<(), RpcError> {
    let _order = app.clear_changes();
    let about = match runs {
        Runs::Helper(id) => spawned::silence_in_words(app, id, silence)?,
        Runs::Command(id) => shells::silence_in_words(app, id, silence)?,
    };
    let Some((started_by, text)) = about else {
        return Ok(());
    };
    let head = mode::window_head(&app.store, started_by)?;
    let is_watching = matches!(runs, Runs::Helper(_)) && app.is_window_busy(head)?;
    if is_watching || !inbox::is_current(app, head, started_by)? {
        return Ok(());
    }
    {
        let mut all = app.quiet.all();
        let still_due = |it: &&mut Watched| it.due() == Some(silence);
        let Some(it) = all.get_mut(&runs).filter(still_due) else {
            return Ok(());
        };
        let note = NewMessage::note(head, About::Quiet(runs, silence), &text);
        app.store.add_message(&note).map_err(internal)?;
        it.noted = Some(silence);
    }
    inbox::has_note(app, head);
    Ok(())
}

fn started_by(app: &App, runs: Runs) -> Result<Option<NodeId>, RpcError> {
    let by = match runs {
        Runs::Helper(id) => app.store.agent_parent(id),
        Runs::Command(id) => (app.store.shell(id)).map(|shell| Some(shell?.parent_node_id)),
    };
    by.map_err(internal)
}

fn is_silent(app: &App, runs: Runs, silence: Silence) -> bool {
    (app.quiet.all().get(&runs)).is_some_and(|it| it.is_owed(silence))
}

pub(crate) fn is_owed(
    app: &App,
    head: NodeId,
    runs: Runs,
    silence: Silence,
) -> Result<bool, RpcError> {
    let Some(by) = started_by(app, runs)?.filter(|_| is_silent(app, runs, silence)) else {
        return Ok(false);
    };
    inbox::is_current(app, head, by)
}

pub(crate) fn of_commands_on(
    app: &App,
    head: NodeId,
    line: &[Step],
) -> Result<Vec<(MessageId, String)>, RpcError> {
    let mut owed = vec![];
    for (id, about) in app.store.waiting_notes(head).map_err(internal)? {
        let About::Quiet(runs @ Runs::Command(_), silence) = about else {
            continue;
        };
        let by = started_by(app, runs)?;
        if line.iter().any(|step| Some(step.id) == by)
            && is_silent(app, runs, silence)
            && let Some((note, _)) = app.store.message(id).map_err(internal)?
        {
            owed.push((id, note.text));
        }
    }
    Ok(owed)
}

#[cfg(test)]
pub(crate) mod tests;
