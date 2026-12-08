//! Claude Code plan usage: merges every `rate_limit_event` window the CLI reports into the
//! stored `global/usage.claude` setting, stamps `received_at`, and fans out `usage_updated`.

use crate::App;
use clerse_protocol::{ClaudeUsage, Event, USAGE_CLAUDE_KEY, UsageWindow};
use std::time::{SystemTime, UNIX_EPOCH};

const SETTING_SCOPE: &str = "global";

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Merge `windows` into `prev` at `at_ms`. Returns `None` when nothing changed (empty `windows` or
/// identical state and timestamp).
pub(crate) fn merge(
    prev: Option<ClaudeUsage>,
    windows: Vec<(String, UsageWindow)>,
    at_ms: i64,
) -> Option<ClaudeUsage> {
    if windows.is_empty() {
        return None;
    }
    let mut next = prev.clone().unwrap_or_default();
    for (k, w) in windows {
        next.windows.insert(k, w);
    }
    next.received_at = at_ms.max(next.received_at);
    if prev.as_ref() == Some(&next) {
        return None;
    }
    Some(next)
}

/// Record the windows from one CLI `rate_limit_event`: merge with what is stored, persist under
/// `global/usage.claude`, and notify every connected client with `Event::UsageUpdated`.
pub(crate) fn record(app: &App, windows: Vec<(String, UsageWindow)>) {
    if windows.is_empty() {
        return;
    }
    let _guard = app.usage_changes();
    let prev = match app.store.get_setting(SETTING_SCOPE, USAGE_CLAUDE_KEY) {
        Ok(Some(v)) => serde_json::from_value::<ClaudeUsage>(v).ok(),
        Ok(None) => None,
        Err(e) => {
            eprintln!("clerse-daemon: could not read {USAGE_CLAUDE_KEY}: {e}");
            return;
        }
    };
    let Some(next) = merge(prev, windows, now_ms()) else {
        return;
    };
    let val = serde_json::to_value(&next).expect("ClaudeUsage serializes");
    if let Err(e) = app.store.set_setting(SETTING_SCOPE, USAGE_CLAUDE_KEY, &val) {
        eprintln!("clerse-daemon: could not store {USAGE_CLAUDE_KEY}: {e}");
        return;
    }
    app.emit_to_all(Event::UsageUpdated { usage: next });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(utilization: f64, resets_at: i64, status: &str) -> UsageWindow {
        UsageWindow {
            utilization,
            resets_at,
            status: status.into(),
        }
    }

    #[test]
    fn merge_keeps_latest_per_window_and_preserves_older_windows() {
        assert_eq!(merge(None, vec![], 100), None);
        let first = merge(
            None,
            vec![
                ("five_hour".into(), win(0.3, 1_800_000_000_000, "allowed")),
                ("seven_day".into(), win(0.2, 1_800_604_800_000, "allowed")),
            ],
            1_000,
        )
        .unwrap();
        assert_eq!(first.received_at, 1_000);
        assert_eq!(first.windows.len(), 2);

        // Identical windows at the same timestamp produce no change.
        assert_eq!(
            merge(
                Some(first.clone()),
                vec![("five_hour".into(), win(0.3, 1_800_000_000_000, "allowed"))],
                1_000
            ),
            None
        );

        // Updating one window keeps the others and never moves received_at backwards.
        let second = merge(
            Some(first),
            vec![(
                "five_hour".into(),
                win(0.95, 1_800_000_000_000, "allowed_warning"),
            )],
            500,
        )
        .unwrap();
        assert_eq!(second.received_at, 1_000);
        assert_eq!(second.windows["five_hour"].utilization, 0.95);
        assert_eq!(second.windows["seven_day"].utilization, 0.2);
    }
}
