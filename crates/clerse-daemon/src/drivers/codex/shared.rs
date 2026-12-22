//! One Codex process per login, shared by its chats.

use super::command::{Launch, Version};
use super::connection::{Connection, Error, Limits};
use super::wire;
use clerse_protocol::Model;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::watch;

/// For `codex --version`. No answer in time is not an error: the version stays unknown.
const VERSION_LIMIT: Duration = Duration::from_secs(5);

/// The binary and the account's config folder.
type Login = (PathBuf, Option<PathBuf>);
/// Locked while a process starts, so that two chats never start two.
type Place = Arc<tokio::sync::Mutex<Weak<Connection>>>;

/// The running processes. Holds none of them: the chats do, and the last chat to go ends its
/// process. Anything else that kept an `Arc<Connection>` would keep an idle process alive.
#[derive(Default)]
pub struct Connections {
    places: Mutex<HashMap<Login, Place>>,
    versions: watch::Sender<HashMap<PathBuf, Version>>,
    models: watch::Sender<HashMap<Login, Vec<Model>>>,
}

impl Connections {
    /// The process of this login; starts it if none runs.
    pub async fn get(&self, launch: &Launch, limits: Limits) -> Result<Arc<Connection>, Error> {
        let login = (launch.bin.clone(), launch.home.clone());
        let place = {
            let mut places = self.places.lock().unwrap_or_else(|e| e.into_inner());
            places.entry(login).or_default().clone()
        };
        let mut running = place.lock().await;
        if let Some(connection) = running.upgrade().filter(|c| c.ended().is_none()) {
            return Ok(connection);
        }
        // With each start, because Codex may have been updated since the last one.
        let (version, opened) = tokio::join!(
            launch.version(VERSION_LIMIT),
            Connection::open(launch, limits)
        );
        match version {
            Ok(version) => self.found(&launch.bin, version),
            Err(e) => eprintln!("clerse-daemon: the version of Codex is not known: {e}"),
        }
        let connection = Arc::new(opened?);
        *running = Arc::downgrade(&connection);
        Ok(connection)
    }

    fn found(&self, bin: &Path, version: Version) {
        self.versions.send_if_modified(|all| {
            if all.get(bin) == Some(&version) {
                return false;
            }
            if let Some(doubt) = version.doubt() {
                eprintln!("clerse-daemon: {doubt}");
            }
            all.insert(bin.to_owned(), version);
            true
        });
    }

    /// The version of `bin` when it was last started; `None`: not started yet, or it did not say.
    pub fn version(&self, bin: &Path) -> Option<Version> {
        self.versions.borrow().get(bin).cloned()
    }

    /// Changes when a start finds another version than was known.
    pub fn versions(&self) -> watch::Receiver<HashMap<PathBuf, Version>> {
        self.versions.subscribe()
    }

    /// The models of an account, lowest level of effort first. Empty until one of its chats has asked.
    pub(crate) fn models(&self, bin: &Path, home: Option<&Path>) -> Vec<Model> {
        let login = (bin.to_owned(), home.map(Path::to_owned));
        self.models
            .borrow()
            .get(&login)
            .cloned()
            .unwrap_or_default()
    }

    /// Changes when a list of models gets known.
    pub(crate) fn all_models(&self) -> watch::Receiver<HashMap<Login, Vec<Model>>> {
        self.models.subscribe()
    }

    /// Asks `connection`, which `launch` started, for the account's models, unless they are known.
    pub(super) async fn learn_models(&self, launch: &Launch, connection: &Connection) {
        let login = (launch.bin.clone(), launch.home.clone());
        if self.models.borrow().contains_key(&login) {
            return;
        }
        match connection.models().await {
            Ok(models) => {
                let models = models.into_iter().map(named).collect();
                self.models
                    .send_modify(|all| drop(all.insert(login, models)));
            }
            Err(e) => eprintln!(
                "clerse-daemon: the models of Codex are not known: {}",
                e.text("Codex")
            ),
        }
    }

    /// `error` in words, for the chat. With a version we have not tested it says so: that is then
    /// the likely reason.
    pub fn explain(&self, bin: &Path, error: &Error) -> String {
        if let Error::Closed(exit) = error
            && exit.asked
        {
            // While a chat holds the process, nothing else ends it.
            return "stopped, because Codex did not react to Stop in another chat".into();
        }
        let text = error.text("Codex");
        match self.version(bin).and_then(|v| v.doubt()) {
            Some(doubt) => format!("{text}. {doubt}"),
            None => text,
        }
    }
}

fn named(model: wire::Model) -> Model {
    let name = match model.display_name.as_str() {
        "" => model.model.clone(),
        name => name.to_owned(),
    };
    let efforts = model.supported_reasoning_efforts.into_iter();
    Model {
        id: model.model,
        name,
        efforts: efforts.map(|e| e.name).collect(),
    }
}
