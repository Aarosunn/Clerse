//! Usage limits per account: a CLI is asked when a client wants to know (ADR 0033), never by the
//! daemon on its own.

use crate::App;
use crate::data::store::now_ms;
use crate::drivers::{self, Folders, Origin, Purpose, Question, Setup, acp, codex};
use crate::errors::{internal, not_found};
use crate::features::accounts::{self, Cli};
use crate::features::models;
use clerse_protocol::{AccountId, AccountUsage, Driver, Event, RpcError, UsageWindow};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout};

const FRESH: Duration = Duration::from_secs(30);
pub(crate) const IDLE_LIMIT: Duration = Duration::from_secs(3);
pub(crate) const START_LIMIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct Asked(Mutex<HashMap<(AccountId, Option<PathBuf>), Login>>);

#[derive(Default)]
struct Login {
    asking: bool,
    asked: Option<Instant>,
    reported: Option<Instant>,
}

impl Asked {
    fn login<T>(&self, cli: &Cli, f: impl FnOnce(&mut Login) -> T) -> T {
        let mut all = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(all
            .entry((cli.account, cli.config_dir.clone()))
            .or_default())
    }

    fn begin(&self, cli: &Cli, now: Instant) -> bool {
        self.login(cli, |l| {
            let last = l.asked.max(l.reported);
            let due = !l.asking && last.is_none_or(|at| now.duration_since(at) >= FRESH);
            l.asking |= due;
            due
        })
    }

    fn end(&self, cli: &Cli, now: Instant) {
        self.login(cli, |l| (l.asking, l.asked) = (false, Some(now)));
    }

    fn reported_since(&self, cli: &Cli, at: Instant) -> bool {
        self.login(cli, |l| l.reported.is_some_and(|r| r > at))
    }
}

fn merge(
    account_id: AccountId,
    prev: Option<AccountUsage>,
    windows: Vec<UsageWindow>,
    at_ms: i64,
    older: bool,
) -> Option<AccountUsage> {
    if windows.is_empty() {
        return None;
    }
    let mut next = prev.clone().unwrap_or(AccountUsage {
        account_id,
        windows: vec![],
        received_at: at_ms,
        refresh_failed: false,
    });
    for w in windows {
        match next.windows.iter_mut().find(|o| o.id == w.id) {
            Some(_) if older => {}
            Some(old) => *old = w,
            None => next.windows.push(w),
        }
    }
    if !older {
        next.received_at = at_ms.max(next.received_at);
    }
    next.refresh_failed = false;
    (prev.as_ref() != Some(&next)).then_some(next)
}

fn change(app: &App, cli: &Cli, change: impl FnOnce(Option<AccountUsage>) -> Option<AccountUsage>) {
    let account = cli.account;
    let _guard = app.account_changes();
    let known = (app.store.account(account)).and_then(|now| Ok((now, app.store.usage_limits()?)));
    let prev = match known {
        Ok((now, all)) => {
            if now.is_none_or(|a| a.config_dir.map(Into::into) != cli.config_dir) {
                return;
            }
            all.into_iter().find(|u| u.account_id == account)
        }
        Err(e) => {
            eprintln!("clerse-daemon: could not read the usage limits: {e}");
            return;
        }
    };
    let Some(usage) = change(prev) else {
        return;
    };
    if let Err(e) = app.store.save_usage_limits(&usage) {
        eprintln!("clerse-daemon: could not store the usage limits: {e}");
        return;
    }
    app.emit_to_all(Event::UsageUpdated { usage });
}

pub(crate) fn record(app: &App, cli: &Cli, windows: Vec<UsageWindow>) {
    if windows.is_empty() {
        return;
    }
    change(app, cli, |prev| {
        (app.limits_asked).login(cli, |l| l.reported = Some(Instant::now()));
        merge(cli.account, prev, windows, now_ms(), false)
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Limit {
    Free,
    Until(i64),
    NoTime,
}

pub(crate) fn limit(app: &App, account: AccountId, now: i64) -> Result<Limit, RpcError> {
    let all = app.store.usage_limits().map_err(internal)?;
    let its_own = all.iter().filter(|usage| usage.account_id == account);
    let used_up = its_own
        .flat_map(|usage| &usage.windows)
        .filter(|w| w.used >= 1.0);
    let limits = used_up.map(|w| match w.resets_at {
        None => Limit::NoTime,
        Some(at) if at <= now => Limit::Free,
        Some(at) => Limit::Until(at),
    });
    Ok(limits.max().unwrap_or(Limit::Free))
}

pub(crate) fn refresh(
    app: &Arc<App>,
    account: Option<AccountId>,
) -> Result<Vec<AccountUsage>, RpcError> {
    let accounts = app.store.accounts().map_err(internal)?;
    if let Some(id) = account
        && !accounts.iter().any(|a| a.id == id)
    {
        return Err(not_found(format!("no account {id}")));
    }
    let wanted = (accounts.iter()).filter(|a| account.is_none_or(|id| id == a.id));
    for a in wanted {
        if app.not_stopping().is_ok()
            && let Ok(cli) = accounts::cli(app, a.id)
            && (a.driver != Driver::Antigravity || acp::has_opened(app, &cli))
            && app.limits_asked.begin(&cli, Instant::now())
        {
            app.spawn(ask(Asking(app.clone(), cli)));
        }
    }
    app.store.usage_limits().map_err(internal)
}

struct Asking(Arc<App>, Cli);
impl Drop for Asking {
    fn drop(&mut self) {
        self.0.limits_asked.end(&self.1, Instant::now());
    }
}

async fn ask(asking: Asking) {
    let Asking(app, cli) = &asking;
    let mut since = Instant::now();
    let answer = match cli.driver {
        Driver::Codex => timeout(START_LIMIT, codex::usage(app, cli)).await,
        Driver::Antigravity => timeout(START_LIMIT, acp::usage(app, cli)).await,
        _ => match ask_idle(app, cli).await {
            Some(windows) => Ok(Some(windows)),
            None => {
                since = Instant::now();
                timeout(START_LIMIT, ask_new(app, cli)).await
            }
        },
    };
    let answer = answer.ok().flatten().filter(|w| !w.is_empty());
    if answer.is_none() {
        eprintln!(
            "clerse-daemon: account {} did not say its usage limits",
            cli.account
        );
    }
    change(app, cli, |prev| {
        let older = app.limits_asked.reported_since(cli, since);
        match answer {
            Some(windows) => merge(cli.account, prev, windows, now_ms(), older),
            None => prev
                .filter(|p| !older && !p.refresh_failed)
                .map(|p| AccountUsage {
                    refresh_failed: true,
                    ..p
                }),
        }
    });
}

async fn ask_idle(app: &App, cli: &Cli) -> Option<Vec<UsageWindow>> {
    let _ = timeout(IDLE_LIMIT, app.live.settled()).await;
    let (tell, answer) = oneshot::channel();
    if !app.live.ask(cli, None, Question::Usage(tell)) {
        return None;
    }
    timeout(IDLE_LIMIT, answer).await.ok()?.ok()
}

async fn ask_new(app: &Arc<App>, cli: &Cli) -> Option<Vec<UsageWindow>> {
    let setup = question_setup(app, cli);
    let Some(asking) = models::begin(app, cli) else {
        return drivers::ask_once(app, &setup, &Origin::New, Question::Usage).await;
    };
    let ((tell_models, models), (tell, usage)) = (oneshot::channel(), oneshot::channel());
    let answers = async {
        asking.heard(
            timeout(models::LIMIT, models)
                .await
                .ok()
                .and_then(Result::ok),
        );
        usage.await.ok()
    };
    let questions = [Question::Models(tell_models), Question::Usage(tell)];
    drivers::ask_all(app, &setup, &Origin::New, questions, answers).await?
}

/// In our folder and without the settings of any, so there is nothing to ask the user (ADR 0032).
pub(crate) fn question_setup(app: &App, cli: &Cli) -> Setup {
    Setup {
        cli: cli.clone(),
        folders: Folders::unread(&app.data_dir),
        model: None,
        effort: None,
        purpose: Purpose::Question,
        chat_key: String::new(),
        agent_tools: None,
        figures: false,
        own_settings: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: &str, used: f64) -> UsageWindow {
        UsageWindow {
            id: id.into(),
            label: id.into(),
            group: None,
            used,
            resets_at: Some(1_800_000_000_000),
        }
    }

    #[test]
    fn merge_keeps_latest_per_window_and_preserves_older_windows() {
        assert_eq!(merge(1, None, vec![], 100, false), None);
        let first = merge(
            1,
            None,
            vec![win("five_hour", 0.3), win("seven_day", 0.2)],
            1_000,
            false,
        )
        .unwrap();
        assert_eq!((first.received_at, first.windows.len()), (1_000, 2));

        assert_eq!(
            merge(
                1,
                Some(first.clone()),
                vec![win("five_hour", 0.3)],
                1_000,
                false
            ),
            None
        );

        let second = merge(1, Some(first), vec![win("five_hour", 0.95)], 500, false).unwrap();
        assert_eq!(second.received_at, 1_000);
        assert_eq!(second.window("five_hour").unwrap().used, 0.95);
        assert_eq!(second.window("seven_day").unwrap().used, 0.2);
    }

    #[test]
    fn an_answer_older_than_a_report_only_adds_what_is_not_known() {
        let known = merge(1, None, vec![win("five_hour", 0.9)], 1_000, false).unwrap();
        let answer = vec![win("five_hour", 0.2), win("seven_day", 0.1)];
        let next = merge(1, Some(known), answer, 2_000, true).unwrap();
        assert_eq!(next.window("five_hour").unwrap().used, 0.9);
        assert_eq!(next.window("seven_day").unwrap().used, 0.1);
        assert_eq!(next.received_at, 1_000);
    }

    #[test]
    fn a_login_is_asked_once_at_a_time_and_not_within_thirty_seconds() {
        let cli = |folder: Option<&str>| Cli {
            account: 1,
            driver: Driver::Claude,
            bin: "claude".into(),
            config_dir: folder.map(Into::into),
        };
        let (asked, start) = (Asked::default(), Instant::now());
        let after = |secs| start + Duration::from_secs(secs);
        assert!(asked.begin(&cli(None), start));
        assert!(!asked.begin(&cli(None), after(60)), "it is being asked");
        assert!(asked.begin(&cli(Some("/other")), start), "another login");
        asked.end(&cli(None), after(2));
        assert!(!asked.begin(&cli(None), after(31)));
        assert!(asked.begin(&cli(None), after(32)));
        asked.end(&cli(None), after(33));
        asked.login(&cli(None), |l| l.reported = Some(after(60)));
        assert!(!asked.begin(&cli(None), after(89)));
        assert!(asked.reported_since(&cli(None), after(59)));
        assert!(!asked.reported_since(&cli(None), after(60)));
        assert!(asked.begin(&cli(None), after(90)));
    }
}
