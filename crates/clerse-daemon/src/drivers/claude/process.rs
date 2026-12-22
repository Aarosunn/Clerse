//! One persistent `claude` process: its pipes and its end.

use super::lines::Line;
use crate::drivers::process::{AbortOnDrop, KillTree, STDERR_TAIL_BYTES};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, watch};

/// How long a process that is asked to end may take.
const CLOSE_LIMIT: Duration = Duration::from_secs(2);

pub(crate) struct Live {
    tree: KillTree, // before the child, see there
    child: Child,
    /// Lines for the process's stdin (a task writes them, so a stalled process cannot block us).
    tx: mpsc::UnboundedSender<Line>,
    sent: u64,
    /// How many of them the process took. Closed once it takes no more.
    pub taken: watch::Receiver<u64>,
    /// Stdout lines; closed (`None`) once the process's stdout ends.
    pub lines: mpsc::UnboundedReceiver<String>,
    tail: Arc<Mutex<Vec<u8>>>,
    stderr_task: AbortOnDrop,
    writer: AbortOnDrop,
    _pump: AbortOnDrop,
}

impl Live {
    pub(crate) fn spawn(cmd: &mut Command) -> std::io::Result<Live> {
        let mut child = cmd.spawn()?;
        let tree = KillTree::new(&child);
        let mut stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");

        // Keep the last few KB of stderr for the error message if the process dies.
        let tail = Arc::new(Mutex::new(Vec::<u8>::new()));
        let tail_w = tail.clone();
        let stderr_task = AbortOnDrop(tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            while let Ok(n) = stderr.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                let mut t = tail_w.lock().unwrap_or_else(|e| e.into_inner());
                t.extend_from_slice(&buf[..n]);
                let excess = t.len().saturating_sub(STDERR_TAIL_BYTES);
                t.drain(..excess);
            }
        }));
        let (tx, mut rx) = mpsc::unbounded_channel::<Line>();
        let (took, taken) = watch::channel(0);
        let writer = AbortOnDrop(tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_str().as_bytes()).await.is_err() {
                    break;
                }
                took.send_modify(|n| *n += 1);
            }
        }));
        // Stdout is read by a task, not by whoever holds the process now: an idle process's
        // output (and its exit) must not be lost between turns.
        let (line_tx, lines) = mpsc::unbounded_channel::<String>();
        let pump = AbortOnDrop(tokio::spawn(async move {
            let mut out = BufReader::new(stdout).lines();
            while let Ok(Some(l)) = out.next_line().await {
                if line_tx.send(l).is_err() {
                    break;
                }
            }
        }));
        Ok(Live {
            tree,
            child,
            tx,
            sent: 0,
            taken,
            lines,
            tail,
            stderr_task,
            writer,
            _pump: pump,
        })
    }

    /// Writes `line` after those before it. Returns its number: [`Self::taken`] gets there once the
    /// process has it.
    pub(crate) fn write(&mut self, line: Line) -> u64 {
        let _ = self.tx.send(line); // Err: it takes no more, which `taken` says
        self.sent += 1;
        self.sent
    }

    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    pub(crate) fn kill(&self) {
        self.tree.kill();
    }

    /// A command was left running: it ends with the process even if that one crashes.
    pub(crate) fn note_tree(&mut self) {
        self.tree.note();
    }

    /// Asks the process to end by closing its stdin, so that it can end its commands itself; what is
    /// left after a moment is killed.
    pub(crate) async fn close(mut self) {
        self.tree.note();
        self.writer.0.abort();
        let _ = tokio::time::timeout(CLOSE_LIMIT, self.child.wait()).await;
    }

    /// It has exited, whether or not its stdout has said so yet.
    pub(crate) fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// The process is done (or being killed): its exit status, killing it if it will not exit
    /// within 10 s.
    pub(crate) async fn reap(&mut self) -> String {
        match tokio::time::timeout(Duration::from_secs(10), self.child.wait()).await {
            Ok(s) => s.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string()),
            Err(_) => {
                self.tree.kill();
                let _ = self.child.wait().await;
                "killed after not exiting within 10s".into()
            }
        }
    }

    /// The last bytes of stderr, once the process has ended (waits a moment for the reader).
    pub(crate) async fn stderr_tail(&mut self) -> String {
        let _ = tokio::time::timeout(Duration::from_secs(1), &mut self.stderr_task.0).await;
        let t = self.tail.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&t).trim().to_owned()
    }
}
