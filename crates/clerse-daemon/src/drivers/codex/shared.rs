use super::command::{Launch, Version};
use super::connection::{Connection, Error, Limits};
use super::wire;
use crate::drivers::rpc::processes::{Login, Processes};
use clerse_protocol::Model;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::watch;

const VERSION_LIMIT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct Connections {
    processes: Processes<Connection>,
    versions: watch::Sender<HashMap<PathBuf, Version>>,
    models: watch::Sender<HashMap<Login, Vec<Model>>>,
    rules_known: Mutex<HashMap<TurnOf, Arc<str>>>,
}

type TurnOf = (String, String);

impl Connections {
    pub(crate) async fn get(
        &self,
        launch: &Launch,
        limits: Limits,
    ) -> Result<Arc<Connection>, Error> {
        let login = (launch.bin.clone(), launch.home.clone());
        let start = || async {
            let (version, opened) = tokio::join!(
                launch.version(VERSION_LIMIT),
                Connection::open(launch, limits)
            );
            match version {
                Ok(version) => self.found(&launch.bin, version),
                Err(e) => eprintln!("clerse-daemon: the version of Codex is not known: {e}"),
            }
            opened
        };
        let alive = |c: &Connection| c.ended().is_none();
        self.processes.get(login, alive, start).await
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

    pub(crate) fn version(&self, bin: &Path) -> Option<Version> {
        self.versions.borrow().get(bin).cloned()
    }

    pub(crate) fn versions(&self) -> watch::Receiver<HashMap<PathBuf, Version>> {
        self.versions.subscribe()
    }

    pub(crate) fn models(&self, bin: &Path, home: Option<&Path>) -> Vec<Model> {
        let login = (bin.to_owned(), home.map(Path::to_owned));
        self.models
            .borrow()
            .get(&login)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn all_models(&self) -> watch::Receiver<HashMap<Login, Vec<Model>>> {
        self.models.subscribe()
    }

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
                e.for_log("Codex")
            ),
        }
    }

    pub(super) fn rules_known(&self, thread: &str, turn: &str) -> Option<Arc<str>> {
        let known = self
            .rules_known
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        known.get(&(thread.to_owned(), turn.to_owned())).cloned()
    }

    pub(super) fn keep_rules_known(&self, thread: &str, turn: &str, rules: Arc<str>) {
        let mut known = self
            .rules_known
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        known.insert((thread.to_owned(), turn.to_owned()), rules);
    }

    pub(crate) fn explain(&self, bin: &Path, error: &Error) -> String {
        if let Error::Closed(exit) = error
            && exit.asked
        {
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
