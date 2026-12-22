//! Usage limits per account (`usage.limits`, `usage_updated`): each report of an account's CLI is
//! merged into that account's record, window by window.

use crate::App;
use crate::data::store::now_ms;
use crate::features::accounts::Cli;
use clerse_protocol::{AccountId, AccountUsage, Event, UsageWindow};

/// Merge `windows`, reported at `at_ms`, into `prev`: a window it names replaces the one with the
/// same id, the others stay. `None` when nothing changed.
fn merge(
    account_id: AccountId,
    prev: Option<AccountUsage>,
    windows: Vec<UsageWindow>,
    at_ms: i64,
) -> Option<AccountUsage> {
    if windows.is_empty() {
        return None;
    }
    let mut next = prev.clone().unwrap_or(AccountUsage {
        account_id,
        windows: vec![],
        received_at: at_ms,
    });
    for w in windows {
        match next.windows.iter_mut().find(|o| o.id == w.id) {
            Some(old) => *old = w,
            None => next.windows.push(w),
        }
    }
    next.received_at = at_ms.max(next.received_at);
    (prev.as_ref() != Some(&next)).then_some(next)
}

/// Record the windows of one report of `cli` and tell every client. A process started before its
/// account got another folder still speaks of the old login: that is not kept.
pub(crate) fn record(app: &App, cli: &Cli, windows: Vec<UsageWindow>) {
    if windows.is_empty() {
        return;
    }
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
    let Some(usage) = merge(account, prev, windows, now_ms()) else {
        return;
    };
    if let Err(e) = app.store.save_usage_limits(&usage) {
        eprintln!("clerse-daemon: could not store the usage limits: {e}");
        return;
    }
    app.emit_to_all(Event::UsageUpdated { usage });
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
        assert_eq!(merge(1, None, vec![], 100), None);
        let first = merge(
            1,
            None,
            vec![win("five_hour", 0.3), win("seven_day", 0.2)],
            1_000,
        )
        .unwrap();
        assert_eq!((first.received_at, first.windows.len()), (1_000, 2));

        // Identical windows at the same timestamp produce no change.
        assert_eq!(
            merge(1, Some(first.clone()), vec![win("five_hour", 0.3)], 1_000),
            None
        );

        // Updating one window keeps the others and never moves received_at backwards.
        let second = merge(1, Some(first), vec![win("five_hour", 0.95)], 500).unwrap();
        assert_eq!(second.received_at, 1_000);
        assert_eq!(second.window("five_hour").unwrap().used, 0.95);
        assert_eq!(second.window("seven_day").unwrap().used, 0.2);
    }
}
