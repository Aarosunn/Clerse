use super::lines::Line;
use crate::drivers::json::is_whole;
use crate::drivers::process::{
    AbortOnDrop, KillTree, MAX_LINE_BYTES, Read, STDERR_TAIL_BYTES, read_line,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};

/// Lines that may wait to be read here, and their bytes in all. A process that says more waits.
const WAITING_LINES: usize = 1024;
const WAITING_BYTES: usize = 2 * MAX_LINE_BYTES;
/// Of a line that is too long: enough to know what it was.
const LINE_START_BYTES: usize = 4096;

/// Each process that rests keeps so much.
const READ_BYTES: usize = 8 * 1024;

/// With the room it takes until it is read.
pub(crate) struct Printed(pub String, pub OwnedSemaphorePermit);

const CLOSE_LIMIT: Duration = Duration::from_secs(2);

pub(crate) struct Live {
    /// Before the child, which alone is killed when it is dropped: then nobody knows its children.
    tree: KillTree,
    pub child: Child,
    /// A task writes them, so a stalled process cannot block us.
    tx: mpsc::UnboundedSender<Line>,
    sent: u64,
    /// How many of them the process took. Closed once it takes no more.
    pub taken: watch::Receiver<u64>,
    pub lines: mpsc::Receiver<Printed>,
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
        // By a task: an idle process's output, and its exit, must not be lost between turns.
        let (line_tx, lines) = mpsc::channel(WAITING_LINES);
        let pump = AbortOnDrop(tokio::spawn(read_lines(stdout, line_tx)));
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

    /// Its number: [`Self::taken`] gets there once the process has it.
    pub(crate) fn write(&mut self, line: Line) -> u64 {
        let _ = self.tx.send(line);
        self.sent += 1;
        self.sent
    }

    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    pub(crate) fn kill(&self) {
        self.tree.kill();
    }

    /// For a command that is left running: it ends with the process even if that one crashes.
    pub(crate) fn note_tree(&mut self) {
        self.tree.note();
    }

    pub(crate) fn expect_command(&mut self) {
        self.tree.expect_change();
    }

    pub(crate) fn look_at(&self) -> Option<tokio::time::Instant> {
        self.tree.look_at()
    }

    pub(crate) fn look(&mut self) {
        self.tree.look();
    }

    /// By closing its stdin, so that it can end its commands itself; what is left after a moment is
    /// killed.
    pub(crate) async fn close(mut self) {
        self.tree.note();
        self.writer.0.abort();
        let _ = tokio::time::timeout(CLOSE_LIMIT, self.child.wait()).await;
    }

    /// Whether or not its stdout has said so yet.
    pub(crate) fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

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

    /// Once the process has ended.
    pub(crate) async fn stderr_tail(&mut self) -> String {
        let _ = tokio::time::timeout(Duration::from_secs(1), &mut self.stderr_task.0).await;
        let t = self.tail.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&t).trim().to_owned()
    }
}

/// Of a line that is too long the start; bytes that are no UTF-8 are replaced.
async fn read_lines(stdout: impl AsyncRead + Unpin, to: mpsc::Sender<Printed>) {
    let room = Arc::new(Semaphore::new(WAITING_BYTES));
    let mut stdout = BufReader::with_capacity(READ_BYTES, stdout);
    loop {
        let mut line = Vec::new();
        match read_line(&mut stdout, &mut line, MAX_LINE_BYTES).await {
            Ok(Read::Whole) => {}
            // How the process ended says more than half a line does.
            Ok(Read::Last) if !is_whole(&line) => return,
            Ok(Read::Last) => {}
            Ok(Read::TooLong { .. }) => {
                line.truncate(LINE_START_BYTES);
                line.shrink_to_fit();
            }
            Ok(Read::End) | Err(_) => return,
        }
        let line = String::from_utf8(line)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        let bytes = line.len().min(WAITING_BYTES) as u32;
        let Ok(room) = room.clone().acquire_many_owned(bytes).await else {
            return;
        };
        if to.send(Printed(line, room)).await.is_err() {
            return;
        }
    }
}
