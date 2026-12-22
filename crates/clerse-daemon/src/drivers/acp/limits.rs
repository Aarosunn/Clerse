//! The usage limits of a login, from `agy usage --json`: a process of its own that runs no turn.

use super::command::Launch;
use crate::drivers::process::KillTree;
use clerse_protocol::UsageWindow;
use serde::Deserialize;
use serde_json::Value;
use tokio::io::AsyncReadExt;

const MAX_BYTES: u64 = 1024 * 1024;

/// `None`: it did not say. Dropped before that, the process is killed.
pub(super) async fn ask(launch: &Launch) -> Option<Vec<UsageWindow>> {
    let failed = |e| eprintln!("clerse-daemon: cannot run {}: {e}", launch.bin.display());
    let mut child = launch.usage().spawn().map_err(failed).ok()?;
    let _tree = KillTree::new(&child);
    let mut said = Vec::new();
    let out = child.stdout.take()?;
    (out.take(MAX_BYTES).read_to_end(&mut said).await).ok()?;
    windows(&serde_json::from_slice(&said).ok()?)
}

#[derive(Deserialize)]
struct Bucket {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    window: String,
    remaining_fraction: f64,
    reset_time: Option<String>,
}

/// A window that does not read is left out, never shown as 0 %. `None`: another shape.
pub(super) fn windows(said: &Value) -> Option<Vec<UsageWindow>> {
    let groups = said["command"]["data"]["groups"].as_array()?;
    let all = groups.iter().flat_map(|group| {
        let buckets = group["buckets"].as_array().into_iter().flatten();
        buckets.filter_map(|b| Some(window(&group["name"], Bucket::deserialize(b).ok()?)))
    });
    Some(all.collect())
}

fn window(group: &Value, b: Bucket) -> UsageWindow {
    let resets = b.reset_time.and_then(|t| t.parse::<jiff::Timestamp>().ok());
    UsageWindow {
        // In the words of Claude's two, as with Codex.
        label: match &b.window[..] {
            "5h" => "Current session".into(),
            "weekly" => "This week".into(),
            _ if b.name.is_empty() => "Limit".into(),
            _ => b.name,
        },
        id: b.id,
        group: group.as_str().map(Into::into),
        used: 1.0 - b.remaining_fraction,
        resets_at: resets.map(|t| t.as_millisecond()),
    }
}
