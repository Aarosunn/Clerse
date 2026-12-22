//! One persistent `claude` process: its pipes, what it says, its end, and whether an idle one is
//! still usable.

use super::lines;
use super::parser::parse_line;
use super::translate::{Out, Translator};
use crate::drivers::event::DriverEvent;
use crate::drivers::process::{AbortOnDrop, KillGroup, STDERR_TAIL_BYTES};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{self, error::TryRecvError};

pub(crate) struct Live {
    child: Child,
    group: KillGroup,
    /// Lines for the process's stdin (a task writes them, so a stalled process cannot block us).
    pub tx: mpsc::UnboundedSender<String>,
    /// Stdout lines; closed (`None`) once the process's stdout ends.
    lines: mpsc::UnboundedReceiver<String>,
    translator: Translator,
    /// What the lines read so far said and nobody has taken yet.
    out: Out,
    /// Set while parked: the reader task kills the process if it starts a turn on its own.
    pub parked: Arc<AtomicBool>,
    tail: Arc<Mutex<Vec<u8>>>,
    stderr_task: AbortOnDrop,
    _writer: AbortOnDrop,
    _pump: AbortOnDrop,
}

impl Live {
    /// `ask_context`: ask it after each completed turn what fills its context window.
    pub(crate) fn spawn(cmd: &mut Command, ask_context: bool) -> std::io::Result<Live> {
        let mut child = cmd.spawn()?;
        let group = KillGroup(child.id());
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
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let writer = AbortOnDrop(tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
            }
        }));
        // Stdout is read by a task, not by whoever holds the process now: an idle process's
        // output (and its exit) must not be lost between turns.
        let (line_tx, lines) = mpsc::unbounded_channel::<String>();
        let parked = Arc::new(AtomicBool::new(false));
        let (parked_p, pid) = (parked.clone(), child.id());
        let pump = AbortOnDrop(tokio::spawn(async move {
            let mut out = BufReader::new(stdout).lines();
            while let Ok(Some(l)) = out.next_line().await {
                if parked_p.load(Ordering::Acquire) && starts_a_turn(&l) {
                    // Paid output nobody asked for (a finished background shell wakes the CLI,
                    // recorded: `bg.ndjson`). Kill now so it cannot go on; the next send forks.
                    eprintln!(
                        "clerse-daemon: parked process {pid:?} started a turn on its own; killed"
                    );
                    KillGroup(pid).kill();
                    break;
                }
                if line_tx.send(l).is_err() {
                    break;
                }
            }
        }));
        Ok(Live {
            child,
            group,
            tx,
            lines,
            translator: Translator::new(ask_context),
            out: Out::default(),
            parked,
            tail,
            stderr_task,
            _writer: writer,
            _pump: pump,
        })
    }

    /// Sends the user's message (`content`: what `user_content` made): its turn begins.
    pub(crate) fn send(&mut self, content: &serde_json::Value) {
        self.out = Out::default();
        self.translator.begin();
        let _ = self.tx.send(lines::user_line(content)); // Err: it has exited, which `next` says
    }

    /// The next thing the CLI said; `None` once its stdout has ended. Cancel safe.
    pub(crate) async fn next(&mut self) -> Option<DriverEvent> {
        loop {
            if let Some(event) = self.out.events.pop_front() {
                return Some(event);
            }
            let line = self.lines.recv().await?;
            for ev in parse_line(&line) {
                self.translator.push(ev, &mut self.out);
            }
            for line in self.out.lines.drain(..) {
                let _ = self.tx.send(line);
            }
        }
    }

    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    pub(crate) fn kill(&self) {
        self.group.kill(); // the whole tree, so a hung tool can't linger
    }

    /// Still usable for a new message? Throws away whatever it printed while idle (a late context
    /// answer, rate-limit notices); false when its stdout closed or it exited, or when it printed
    /// output of a turn nobody sent (review-7 #2: then it is killed, the caller forks).
    pub(crate) fn alive(&mut self) -> bool {
        loop {
            match self.lines.try_recv() {
                Ok(l) if starts_a_turn(&l) => {
                    self.kill();
                    return false;
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    /// The process is done (or being killed): its exit status, killing it if it will not exit
    /// within 10 s.
    pub(crate) async fn reap(&mut self) -> String {
        match tokio::time::timeout(Duration::from_secs(10), self.child.wait()).await {
            Ok(s) => s.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string()),
            Err(_) => {
                self.group.kill();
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

/// A line only a turn prints. Late context answers, rate-limit and task bookkeeping lines are
/// not; a `task_notification` / new `init` / `assistant` / `result` / `control_request` while
/// parked means the CLI woke up by itself.
fn starts_a_turn(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return false;
    };
    match v["type"].as_str() {
        Some("assistant" | "result" | "control_request") => true,
        Some("system") => matches!(v["subtype"].as_str(), Some("init" | "task_notification")),
        _ => false,
    }
}
