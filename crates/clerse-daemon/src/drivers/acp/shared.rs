use super::command::{Launch, shown_version, version_doubt};
use super::connection::{Connection, Error, Limits};
use super::wire::{self, ASK_MODE, Settings};
use clerse_protocol::Model;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use tokio::sync::watch;

pub(super) const NAME: &str = "Antigravity";

type Login = (PathBuf, Option<PathBuf>);
type Place = Arc<tokio::sync::Mutex<Weak<Connection>>>;

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Known {
    version: Option<String>,
    pub models: Vec<Model>,
    pub auto_asks: bool,
}

impl Known {
    pub fn version(&self) -> Option<String> {
        self.version.as_deref().map(shown_version)
    }
}

#[derive(Default)]
pub(crate) struct Connections {
    places: Mutex<HashMap<Login, Place>>,
    known: watch::Sender<HashMap<Login, Known>>,
    limits: Limits,
    asked: Mutex<HashSet<Login>>,
}

pub(super) struct Asking<'a>(&'a Connections, Login);
impl Drop for Asking<'_> {
    fn drop(&mut self) {
        self.0.asked().remove(&self.1);
    }
}

fn login(launch: &Launch) -> Login {
    (launch.bin.clone(), launch.home.clone())
}

impl Connections {
    #[cfg(test)]
    pub fn with(limits: Limits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    fn asked(&self) -> MutexGuard<'_, HashSet<Login>> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn asks(&self, launch: &Launch) -> Option<Asking<'_>> {
        let new = self.asked().insert(login(launch));
        new.then(|| Asking(self, login(launch)))
    }

    pub(super) async fn get(&self, launch: &Launch) -> Result<Arc<Connection>, Error> {
        let place = {
            let mut places = self.places.lock().unwrap_or_else(|e| e.into_inner());
            places.entry(login(launch)).or_default().clone()
        };
        let mut running = place.lock().await;
        if let Some(connection) = running.upgrade().filter(|c| c.answers()) {
            return Ok(connection);
        }
        let connection = Arc::new(Connection::open(launch, self.limits.clone()).await?);
        let version = connection.agent().version.clone();
        if let Some(doubt) = version_doubt(&version) {
            eprintln!("clerse-daemon: {doubt}");
        }
        self.learn(launch, |known| known.version = Some(version));
        *running = Arc::downgrade(&connection);
        Ok(connection)
    }

    pub(super) fn heard(&self, launch: &Launch, settings: &Settings) {
        if let Some(mode) = &settings.mode {
            self.learn(launch, |known| known.auto_asks = mode == ASK_MODE);
        }
        if !settings.models.is_empty() {
            let models = settings.models.iter().map(named).collect();
            self.learn(launch, |known| known.models = models);
        }
    }

    fn learn(&self, launch: &Launch, change: impl FnOnce(&mut Known)) {
        self.known.send_if_modified(|all| {
            let known = all.entry(login(launch)).or_default();
            let before = known.clone();
            change(known);
            *known != before
        });
    }

    pub(crate) fn known(&self, bin: &Path, home: Option<&Path>) -> Known {
        let login = (bin.to_owned(), home.map(Path::to_owned));
        self.known.borrow().get(&login).cloned().unwrap_or_default()
    }

    pub(crate) fn news(&self) -> watch::Receiver<impl Sized + use<>> {
        self.known.subscribe()
    }

    pub(super) fn explain(&self, launch: &Launch, error: &Error) -> String {
        if let Error::Closed(exit) = error
            && exit.asked
        {
            return format!("stopped, because {NAME} did not react to Stop in another chat");
        }
        let text = error.text(NAME);
        let version = self.known(&launch.bin, launch.home.as_deref()).version;
        match version.as_deref().and_then(version_doubt) {
            Some(doubt) => format!("{text}. {doubt}"),
            None => text,
        }
    }
}

const LEVELS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

fn named(model: &wire::Model) -> Model {
    let mut efforts = model.efforts.clone();
    efforts.sort_by_key(|e| LEVELS.iter().position(|l| l == e).unwrap_or(LEVELS.len()));
    Model {
        id: model.id.clone(),
        name: match model.name.as_str() {
            "" => model.id.clone(),
            name => name.to_owned(),
        },
        efforts,
    }
}
