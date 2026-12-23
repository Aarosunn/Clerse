//! The models of each account, as its CLI lists them (ADR 0025), asked for as the usage limits are
//! (ADR 0033).

use crate::App;
use crate::data::store::{ModelList, ModelsSaid, now_ms};
use crate::drivers::{self, Origin, Question, claude};
use crate::features::accounts::{self, Cli};
use crate::features::usage::{START_LIMIT, question_setup};
use clerse_protocol::{Account, AccountId, Driver, Model};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::timeout;

const DAY: i64 = 24 * 60 * 60 * 1000;
const HOUR: i64 = 60 * 60 * 1000;
/// How long another question to the same process waits for this answer.
pub(crate) const LIMIT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct Asked(Mutex<HashSet<(AccountId, Option<PathBuf>)>>);

fn said(app: &App, id: AccountId) -> Option<ModelsSaid> {
    let said = app.store.models_said(id);
    said.unwrap_or_else(|e| {
        eprintln!("clerse-daemon: could not read the models of account {id}: {e}");
        None
    })
}

pub(crate) fn of(app: &App, id: AccountId) -> ModelList {
    let known = said(app, id).map(|s| s.list);
    known
        .filter(|l| !l.offered.is_empty())
        .map_or_else(claude::aliases, claude::in_order)
}

pub(crate) fn kept(app: &App, id: AccountId) -> Vec<Model> {
    said(app, id).map(|s| s.list.offered).unwrap_or_default()
}

pub(crate) fn keep(app: &App, a: &Account) {
    if a.driver == Driver::Claude || a.models.is_empty() || kept(app, a.id) == a.models {
        return;
    }
    let new = ModelsSaid {
        build: None,
        ask_again_at: 0,
        list: ModelList {
            offered: a.models.clone(),
            older: vec![],
        },
    };
    if let Err(e) = app.store.save_models_said(a.id, &new) {
        eprintln!(
            "clerse-daemon: could not store the models of account {}: {e}",
            a.id
        );
    }
}

/// A time further away than a day was set by a wrong clock.
fn due(said: Option<&ModelsSaid>, build: Option<&str>, now: i64) -> bool {
    said.is_none_or(|s| {
        s.build.as_deref() != build || !(now + 1..=now + DAY).contains(&s.ask_again_at)
    })
}

pub(crate) struct Asking {
    app: Arc<App>,
    cli: Cli,
    build: Option<String>,
}

/// `None`: they are known, or it is being asked.
pub(crate) fn begin(app: &Arc<App>, cli: &Cli) -> Option<Asking> {
    if cli.driver != Driver::Claude {
        return None;
    }
    let build = claude::build_of(&cli.bin);
    if !due(said(app, cli.account).as_ref(), build.as_deref(), now_ms()) {
        return None;
    }
    let mut asked = app.models_asked.0.lock().unwrap_or_else(|e| e.into_inner());
    asked
        .insert((cli.account, cli.config_dir.clone()))
        .then(|| Asking {
            app: app.clone(),
            cli: cli.clone(),
            build,
        })
}

impl Drop for Asking {
    fn drop(&mut self) {
        let mut asked = (self.app.models_asked.0.lock()).unwrap_or_else(|e| e.into_inner());
        asked.remove(&(self.cli.account, self.cli.config_dir.take()));
    }
}

impl Asking {
    /// `None`: it did not say; the last list of the same build still holds then.
    pub(crate) fn heard(self, list: Option<ModelList>) {
        let (app, id) = (&self.app, self.cli.account);
        let _order = app.account_changes();
        let now = match app.store.account(id) {
            Ok(now) => now,
            Err(e) => return eprintln!("clerse-daemon: could not read account {id}: {e}"),
        };
        if now.is_none_or(|a| a.config_dir.map(Into::into) != self.cli.config_dir) {
            return;
        }
        if list.is_none() {
            eprintln!("clerse-daemon: account {id} did not say its models");
        }
        let before = of(app, id);
        let wait = if list.is_some() { DAY } else { HOUR };
        let same = || said(app, id).filter(|s| s.build == self.build);
        let new = ModelsSaid {
            build: self.build.clone(),
            ask_again_at: now_ms() + wait,
            list: list.or_else(|| Some(same()?.list)).unwrap_or_default(),
        };
        if let Err(e) = app.store.save_models_said(id, &new) {
            return eprintln!("clerse-daemon: could not store the models of account {id}: {e}");
        }
        if of(app, id) != before
            && let Err(e) = accounts::changed(app)
        {
            eprintln!("clerse-daemon: could not send the accounts: {}", e.message);
        }
    }
}

pub(crate) fn ask(app: &Arc<App>, cli: &Cli) {
    let Some(asking) = begin(app, cli) else {
        return;
    };
    let app_c = app.clone();
    app.spawn(async move {
        let setup = question_setup(&app_c, &asking.cli);
        let list = drivers::ask_once(&app_c, &setup, &Origin::New, Question::Models);
        let list = timeout(START_LIMIT, list).await.ok().flatten();
        asking.heard(list);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_known_models_come_first_in_one_order_then_the_others_in_the_clis() {
        let model = |id: &str| Model {
            id: id.into(),
            name: id.into(),
            efforts: vec![],
        };
        let said = ["opus", "new-b", "sonnet", "new-a", "fable", "haiku"];
        let list = claude::in_order(ModelList {
            offered: said.map(model).into(),
            older: vec![],
        });
        let ids: Vec<_> = list.offered.iter().map(|m| m.id.as_str()).collect();
        let want = ["fable", "opus", "sonnet", "haiku", "new-b", "new-a"];
        assert_eq!(ids, want);
    }

    #[test]
    fn a_list_holds_for_a_day_and_for_one_build() {
        let said = ModelsSaid {
            build: Some("2.1.355".into()),
            ask_again_at: 5 * DAY,
            list: ModelList::default(),
        };
        let due = |build, now| due(Some(&said), Some(build), now);
        assert!(super::due(None, Some("2.1.355"), 0));
        assert!(!due("2.1.355", 4 * DAY));
        assert!(!due("2.1.355", 5 * DAY - 1));
        assert!(due("2.1.355", 5 * DAY));
        assert!(due("2.1.356", 4 * DAY));
        assert!(due("2.1.355", DAY), "the clock was wrong then");
    }
}
