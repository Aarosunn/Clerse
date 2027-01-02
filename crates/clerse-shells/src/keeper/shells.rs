use super::held::{Held, internal};
use super::{Frees, locked};
use clerse_protocol::keeper::{HeldShell, Open};
use clerse_protocol::{ErrorCode, RpcError, ShellName};
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, watch};
use tokio::time::{Duration, Instant, sleep_until};

const MOST: usize = 32;
const FULL: &str = "32 terminals are open, the most Clerse can hold. Close one first.";

type Opened = Result<Arc<Held>, RpcError>;

#[derive(Clone, Copy)]
pub(super) struct Times {
    pub(super) empty: Duration,
    pub(super) alone: Duration,
}

pub(super) struct Shells {
    all: Mutex<All>,
    changed: watch::Sender<()>,
    settled: Notify,
    freed: Arc<Notify>,
    times: Times,
}

struct All {
    places: Vec<Place>,
    visits: usize,
    empty_since: Option<Instant>,
    alone_since: Option<Instant>,
}

#[derive(Clone)]
struct Place {
    name: ShellName,
    shell: watch::Receiver<Option<Opened>>,
}

pub(super) struct Visit(Arc<Shells>);

impl Drop for Visit {
    fn drop(&mut self) {
        self.0.change(|all| all.visits -= 1);
    }
}

impl Place {
    fn opened(&self) -> Option<Arc<Held>> {
        self.shell.borrow().as_ref()?.clone().ok()
    }

    async fn once_opened(mut self) -> Opened {
        match self.shell.wait_for(Option::is_some).await {
            Ok(opened) => opened.clone().unwrap_or_else(|| Err(never_opened())),
            Err(_) => Err(never_opened()),
        }
    }
}

fn never_opened() -> RpcError {
    internal("This shell could not be opened.")
}

pub(super) fn not_held() -> RpcError {
    RpcError::new(ErrorCode::NotFound, "No such shell is held here.")
}

impl Shells {
    pub(super) fn new(times: Times) -> Arc<Self> {
        let now = Some(Instant::now());
        Arc::new(Self {
            all: Mutex::new(All {
                places: vec![],
                visits: 0,
                empty_since: now,
                alone_since: now,
            }),
            changed: watch::Sender::new(()),
            settled: Notify::new(),
            freed: Arc::default(),
            times,
        })
    }

    fn change<T>(&self, change: impl FnOnce(&mut All) -> T) -> T {
        let mut all = locked(&self.all);
        let result = change(&mut all);
        let may_live = |place: &Place| place.opened().is_none_or(|held| !held.has_ended());
        let is_empty = all.places.is_empty();
        let is_alone = all.visits == 0 && !all.places.iter().any(may_live);
        let since = |is_so: bool, before: Option<Instant>| {
            is_so.then(|| before.unwrap_or_else(Instant::now))
        };
        all.empty_since = since(is_empty, all.empty_since);
        all.alone_since = since(is_alone, all.alone_since);
        self.settled.notify_one();
        result
    }

    fn ends_at(&self) -> Option<Instant> {
        let all = locked(&self.all);
        let empty = all.empty_since.map(|since| since + self.times.empty);
        let alone = all.alone_since.map(|since| since + self.times.alone);
        empty.into_iter().chain(alone).min()
    }

    pub(super) async fn until_nobody_needs_them(&self) {
        loop {
            let end = self.ends_at();
            if end.is_some_and(|end| end <= Instant::now()) {
                return;
            }
            let end = async {
                match end {
                    Some(end) => sleep_until(end).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = end => {}
                () = self.settled.notified() => {}
            }
        }
    }

    pub(super) fn visit(self: &Arc<Self>) -> Visit {
        self.change(|all| all.visits += 1);
        Visit(self.clone())
    }

    pub(super) fn freed(&self) -> Arc<Notify> {
        self.freed.clone()
    }

    pub(super) fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    pub(super) fn held(&self) -> Vec<Arc<Held>> {
        let all = locked(&self.all);
        all.places.iter().filter_map(Place::opened).collect()
    }

    pub(super) fn list(&self) -> Vec<HeldShell> {
        let held = self.held();
        let news = held.iter().filter(|held| held.look()).count();
        if news > 0 {
            self.changed.send_replace(());
        }
        held.iter().map(|held| held.as_it_is()).collect()
    }

    fn place(&self, name: &ShellName) -> Option<Place> {
        let all = locked(&self.all);
        all.places.iter().find(|place| place.name == *name).cloned()
    }

    pub(super) async fn find(&self, name: &ShellName) -> Opened {
        match self.place(name) {
            Some(place) => place.once_opened().await,
            None => Err(not_held()),
        }
    }

    pub(super) async fn open(self: Arc<Self>, open: Open) -> Opened {
        if let Some(place) = self.place(&open.shell) {
            return place.once_opened().await;
        }
        let (tells, shell) = watch::channel(None);
        let name = open.shell.clone();
        let place = Place {
            name: name.clone(),
            shell,
        };
        self.change(|all| {
            if all.places.len() >= MOST {
                return Err(RpcError::new(ErrorCode::Busy, FULL));
            }
            all.places.push(place);
            Ok(())
        })?;
        let _what_the_start_had_open = Frees(self.freed());
        let opened = match Held::open(open, Frees(self.freed())).await {
            Ok((held, output)) => {
                let (shells, kept) = (self.clone(), held.clone());
                tokio::spawn(async move {
                    kept.keep_until_the_end(output, &shells.changed).await;
                    shells.change(|_| ());
                });
                Ok(held)
            }
            Err(e) => {
                self.change(|all| all.places.retain(|place| place.name != name));
                Err(e)
            }
        };
        tells.send_replace(Some(opened.clone()));
        opened
    }

    pub(super) async fn close(&self, name: &ShellName, anyway: bool) -> Result<(), RpcError> {
        let held = self.find(name).await.map_err(|_never_opened| not_held())?;
        let _what_the_end_had_open = Frees(self.freed());
        held.close(anyway).await?;
        let is_it = |place: &Place| place.opened().is_some_and(|it| Arc::ptr_eq(&it, &held));
        self.change(|all| all.places.retain(|place| !is_it(place)));
        Ok(())
    }

    pub(super) async fn resize(
        &self,
        name: &ShellName,
        cols: u16,
        rows: u16,
    ) -> Result<(), RpcError> {
        self.find(name).await?.resize(cols, rows)?;
        self.changed.send_replace(());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keeper::connection::carry_out;
    use clerse_protocol::keeper::Call;
    use tokio::time::timeout;

    const LONG: Duration = Duration::from_secs(3600);

    async fn a_waiting_read_while_the_shell_is_opened_takes() -> Duration {
        let times = Times {
            empty: LONG,
            alone: LONG,
        };
        let shells = Shells::new(times);
        let name = ShellName("a".repeat(32));
        let (_never_tells, shell) = watch::channel(None);
        let place = Place {
            name: name.clone(),
            shell,
        };
        shells.change(|all| all.places.push(place));
        let read = Call::Read {
            shell: name,
            from: 0,
            wait: true,
            most: None,
            skip: false,
        };
        let asked = Instant::now();
        let done = timeout(LONG, carry_out(shells, read)).await;
        assert!(done.is_ok_and(|done| done.is_ok()), "no answer");
        asked.elapsed()
    }

    #[tokio::test(start_paused = true)]
    async fn the_time_of_a_waiting_read_begins_with_its_call() {
        let took = a_waiting_read_while_the_shell_is_opened_takes().await;
        assert_eq!(took, Duration::from_secs(30));
    }
}
