//! What every driver's child process shares: which inherited variables it never sees, how its lines
//! are read, and that nothing of it outlives its owner.

use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio::process::Command;
use tokio::task::JoinHandle;

/// What is kept of a process's stderr, for the message when it dies.
pub(crate) const STDERR_TAIL_BYTES: usize = 2048;
/// A longer line is skipped, not kept in memory. Command output comes whole at a command's end.
pub(crate) const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
/// What is kept of a skipped line's end, where its id can be.
pub(crate) const LINE_END_BYTES: usize = 256;

/// What carries or picks a login: `claude` must find its own (keychain / its config), never
/// inherit one from us. The names below the first three are in the 2.1.354 binary; what each does
/// was not tested. The settings folder is not here: the driver sets or removes it per account.
pub(crate) const SCRUBBED_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_IDENTITY_TOKEN_FILE",
    "ANTHROPIC_PROFILE",
    "CLAUDE_CODE_HOST_CREDS_FILE",
    "CLAUDE_CODE_SESSION_ACCESS_TOKEN",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
];
/// Also dropped by prefix. `CLERSE_*` keeps the agent (and its Bash) from finding our socket.
const SCRUBBED_ENV_PREFIXES: &[&str] = &[
    "CLAUDE_CODE_API_KEY_",
    "CLAUDE_CODE_GATEWAY_TOKEN_",
    "CLAUDE_CODE_OAUTH_",
    "CLAUDE_CODE_USE_",
    "CLERSE_",
];

/// Removes from `cmd` what `claude` must never inherit from this process: [`SCRUBBED_ENV`] and
/// every variable starting with one of [`SCRUBBED_ENV_PREFIXES`].
pub(crate) fn scrub_inherited_env(cmd: &mut Command) {
    scrub_env(cmd, std::env::vars_os().map(|(k, _)| k));
}

fn scrub_env(cmd: &mut Command, inherited: impl Iterator<Item = std::ffi::OsString>) {
    for k in SCRUBBED_ENV {
        cmd.env_remove(k);
    }
    for k in inherited {
        let name = k.to_string_lossy();
        if SCRUBBED_ENV_PREFIXES.iter().any(|p| name.starts_with(p)) {
            cmd.env_remove(&k);
        }
    }
}

/// SIGKILLs the child's whole process group when dropped (turn end, cancel, panic, shutdown), so
/// grandchildren (tool subprocesses) never outlive their turn. The child is its own group leader
/// (`process_group(0)`), so pgid == pid.
// ponytail: after the child is reaped its pid could in theory be reused by an unrelated group
// before this drop; the window is microseconds. Upgrade path: pidfd, or kill before reaping.
pub(crate) struct KillGroup(pub(crate) Option<u32>);
impl KillGroup {
    pub(crate) fn kill(&self) {
        #[cfg(unix)]
        if let Some(pid) = self.0 {
            // SAFETY: plain syscall; a stale/missing group just returns ESRCH.
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    }
}
impl Drop for KillGroup {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Aborts the task when dropped, so nothing we spawn outlives the owner that created it.
pub(crate) struct AbortOnDrop<T = ()>(pub(crate) JoinHandle<T>);
impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Whole,
    /// The output ended without a line end: what a dying process was saying.
    Last,
    /// With its last [`LINE_END_BYTES`].
    TooLong {
        end: Vec<u8>,
    },
    End,
}

/// Reads one line into `line`, without its end. Of a line over `max` bytes only the start is kept.
pub(crate) async fn read_line(
    from: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<Read> {
    line.clear();
    let mut tail: Option<Vec<u8>> = None;
    loop {
        let bytes = from.fill_buf().await?;
        let end = bytes.iter().position(|b| *b == b'\n');
        let part = &bytes[..end.unwrap_or(bytes.len())];
        let (used, last) = (part.len() + usize::from(end.is_some()), bytes.is_empty());
        if tail.is_none() && line.len() + part.len() > max {
            tail = Some(line[line.len().saturating_sub(LINE_END_BYTES)..].to_vec());
        }
        match &mut tail {
            None => line.extend_from_slice(part),
            Some(tail) => {
                tail.extend_from_slice(part);
                let excess = tail.len().saturating_sub(LINE_END_BYTES);
                tail.drain(..excess);
            }
        }
        from.consume(used);
        if last && line.is_empty() && tail.is_none() {
            return Ok(Read::End);
        }
        if last || end.is_some() {
            let read = if last { Read::Last } else { Read::Whole };
            return Ok(tail.map_or(read, |end| Read::TooLong { end }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    #[tokio::test]
    async fn lines_are_split_and_a_huge_one_is_skipped() {
        let mut from = BufReader::with_capacity(3, &b"abcd\n\n0123456789\nef"[..]);
        let mut line = Vec::new();
        let mut seen = Vec::new();
        loop {
            let read = read_line(&mut from, &mut line, 5).await.unwrap();
            let text = String::from_utf8(line.clone()).unwrap();
            match read {
                Read::Whole => seen.push(text),
                Read::Last => seen.push(format!("last {text}")),
                Read::TooLong { .. } => seen.push("skipped".into()),
                Read::End => break,
            }
        }
        assert_eq!(seen, ["abcd", "", "skipped", "last ef"]);
    }

    /// On made-up environments (changing our own would race other tests).
    #[test]
    fn inherited_login_variables_are_removed() {
        let gone = [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_FEDERATION_RULE_ID",
            "ANTHROPIC_IDENTITY_TOKEN_FILE",
            "ANTHROPIC_PROFILE",
            "CLAUDE_CODE_API_KEY_X",
            "CLAUDE_CODE_GATEWAY_TOKEN_X",
            "CLAUDE_CODE_HOST_CREDS_FILE",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_OAUTH_X",
            "CLAUDE_CODE_SESSION_ACCESS_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_SECURESTORAGE_CONFIG_DIR",
            "CLERSE_DATA_DIR",
            "CLERSE_SOCKET",
            "CLERSE_TRANSCRIPTS_DIR",
        ];
        // The user's network and tools, and the folder the driver decides on.
        let kept = [
            "ANTHROPIC_BASE_URL",
            "HTTPS_PROXY",
            "NODE_EXTRA_CA_CERTS",
            "PATH",
            "CLAUDE_CONFIG_DIR",
        ];
        let mut cmd = Command::new("claude");
        scrub_env(&mut cmd, gone.iter().chain(&kept).map(Into::into));
        let mut removed: Vec<_> = (cmd.as_std().get_envs())
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        removed.sort();
        assert_eq!(removed, gone);
    }
}
