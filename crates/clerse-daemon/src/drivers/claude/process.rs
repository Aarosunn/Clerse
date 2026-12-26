use super::lines::Line;
use crate::drivers::json::is_whole;
use crate::drivers::process::{
    AbortOnDrop, KillTree, Life, MAX_LINE_BYTES, Read, StderrTail, read_line,
};
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::runtime::Handle;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};

const WAITING_LINES: usize = 1024;
const WAITING_BYTES: usize = 2 * MAX_LINE_BYTES;
const LINE_START_BYTES: usize = 4096;

const READ_BYTES: usize = 8 * 1024;

pub(crate) struct Printed(pub String, pub OwnedSemaphorePermit);

const CLOSE_LIMIT: Duration = Duration::from_secs(2);

pub(crate) struct Waited {
    child: Option<Child>,
    life: Arc<Life>,
}

impl Waited {
    fn child(&mut self) -> &mut Child {
        self.child.as_mut().expect("only the drop takes it")
    }

    pub(crate) async fn wait(&mut self) -> std::io::Result<ExitStatus> {
        let status = self.child().wait().await?;
        self.life.end();
        Ok(status)
    }

    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        let status = self.child().try_wait()?;
        if status.is_some() {
            self.life.end();
        }
        Ok(status)
    }

    fn id(&self) -> Option<u32> {
        self.child.as_ref()?.id()
    }
}

impl Drop for Waited {
    fn drop(&mut self) {
        self.life.tell_to_end();
        let (Some(mut child), Ok(runtime)) = (self.child.take(), Handle::try_current()) else {
            return self.life.lose_sight();
        };
        let life = self.life.clone();
        runtime.spawn(async move {
            match child.wait().await {
                Ok(_) => life.end(),
                Err(e) => {
                    eprintln!("clerse-daemon: the end of a claude is not known: {e}");
                    life.lose_sight();
                }
            }
        });
    }
}

pub(crate) struct Live {
    tree: KillTree,
    pub child: Waited,
    tx: mpsc::UnboundedSender<Line>,
    sent: u64,
    pub taken: watch::Receiver<u64>,
    pub lines: mpsc::Receiver<Printed>,
    tail: StderrTail,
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
        let stderr = child.stderr.take().expect("piped");
        let tail = StderrTail::default();
        let stderr_task = AbortOnDrop(tail.keep(stderr));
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
        let (line_tx, lines) = mpsc::channel(WAITING_LINES);
        let pump = AbortOnDrop(tokio::spawn(read_lines(stdout, line_tx)));
        Ok(Live {
            tree,
            child: Waited {
                child: Some(child),
                life: Arc::default(),
            },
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

    pub(crate) fn write(&mut self, line: Line) -> u64 {
        let _ = self.tx.send(line);
        self.sent += 1;
        self.sent
    }

    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    pub(crate) fn life(&self) -> &Arc<Life> {
        &self.child.life
    }

    pub(crate) fn kill(&self) {
        self.life().tell_to_end();
        self.tree.kill();
    }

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

    pub(crate) async fn close(mut self) {
        self.life().tell_to_end();
        self.tree.note();
        self.writer.0.abort();
        let _ = tokio::time::timeout(CLOSE_LIMIT, self.child.wait()).await;
    }

    pub(crate) fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    pub(crate) async fn reap(&mut self) -> String {
        match tokio::time::timeout(Duration::from_secs(10), self.child.wait()).await {
            Ok(s) => s.map_or_else(|e| e.to_string(), |s| s.to_string()),
            Err(_) => {
                self.kill();
                let _ = self.child.wait().await;
                "killed after not exiting within 10s".into()
            }
        }
    }

    pub(crate) async fn stderr_tail(&mut self) -> String {
        let _ = tokio::time::timeout(Duration::from_secs(1), &mut self.stderr_task.0).await;
        self.tail.text().trim().to_owned()
    }
}

async fn read_lines(stdout: impl AsyncRead + Unpin, to: mpsc::Sender<Printed>) {
    let room = Arc::new(Semaphore::new(WAITING_BYTES));
    let mut stdout = BufReader::with_capacity(READ_BYTES, stdout);
    loop {
        let mut line = Vec::new();
        match read_line(&mut stdout, &mut line, MAX_LINE_BYTES).await {
            Ok(Read::Whole) => {}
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
