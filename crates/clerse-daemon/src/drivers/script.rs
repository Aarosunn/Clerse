//! A session that says what a test tells it to, for the turn runner and the pool.

use super::event::{AskId, BackgroundLine};
use super::{DriverEvent, Gone, NotSent, Prompt, Question, Session, Setup, Stop, Users};
use crate::control::permissions::Verdict;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

pub(crate) struct ScriptSession {
    says: UnboundedReceiver<DriverEvent>,
    pid: Option<u32>,
    stdin: UnboundedSender<String>,
    questions: UnboundedSender<Question>,
    /// Asks that wait for an answer.
    asks: usize,
    /// For a process with several sessions.
    pub users: Option<Users>,
    /// A Stop while it asks has to kill it.
    pub deaf_while_it_asks: bool,
    /// Only the driver knows of an agent in it.
    pub agents_open: bool,
    /// The CLI is about to tell what an agent found.
    pub report_due: Arc<AtomicBool>,
    /// Killed, it is over only once the other end is dropped.
    pub dies: Option<oneshot::Receiver<()>>,
    /// What it still says once it is killed.
    last: VecDeque<DriverEvent>,
    /// What became of what it left running, and whether that is over ([`ScriptSession::leaving`]).
    left: (Vec<BackgroundLine>, bool),
    /// Alive as long as the session: see [`Script::open`].
    _alive: Arc<()>,
}

/// The test's end of a [`ScriptSession`]. Dropping `says` ends the CLI.
pub(crate) struct Script {
    pub says: UnboundedSender<DriverEvent>,
    pub stdin: UnboundedReceiver<String>,
    pub questions: UnboundedReceiver<Question>,
    alive: std::sync::Weak<()>,
}

pub(crate) fn session(pid: u32) -> (ScriptSession, Script) {
    let (say, says) = unbounded_channel();
    let (tx, stdin) = unbounded_channel();
    let (ask, questions) = unbounded_channel();
    let alive = Arc::new(());
    let test = Script {
        says: say,
        stdin,
        questions,
        alive: Arc::downgrade(&alive),
    };
    let session = ScriptSession {
        says,
        pid: Some(pid),
        stdin: tx,
        questions: ask,
        asks: 0,
        users: None,
        deaf_while_it_asks: true,
        agents_open: false,
        report_due: Default::default(),
        dies: None,
        last: VecDeque::new(),
        left: (Vec::new(), true),
        _alive: alive,
    };
    (session, test)
}

impl ScriptSession {
    /// Asked to end what it left running, it says `line`, and with `over` none of it goes on.
    pub(crate) fn leaving(mut self, line: BackgroundLine, over: bool) -> Self {
        self.left = (vec![line], over);
        self
    }
}

impl Script {
    /// Somebody still has the session (dropping it is what kills a real one).
    pub(crate) fn open(&self) -> bool {
        self.alive.strong_count() > 0
    }
}

impl Session for ScriptSession {
    async fn next(&mut self) -> Result<DriverEvent, Gone> {
        if let Some(said) = self.last.pop_front() {
            return Ok(said);
        }
        let Some(said) = self.says.recv().await else {
            if let Some(dies) = self.dies.take() {
                let _ = dies.await;
            }
            return Err(Gone {
                reason: clerse_protocol::EndReason::Crashed,
                message: "the script is over".into(),
            });
        };
        self.asks += usize::from(matches!(said, DriverEvent::Ask(_)));
        Ok(said)
    }

    fn send(&mut self, prompt: &Prompt, _setup: &Setup) -> Result<(), NotSent> {
        self.stdin.send(prompt.text.clone()).map_err(|_| NotSent)
    }

    fn answer(&mut self, verdict: Verdict) {
        self.asks -= 1;
        let _ = self.stdin.send(format!("{:?}", verdict.into_say()));
    }

    fn refuse(&mut self, _ask: AskId, why: &str) {
        self.asks -= 1;
        let _ = self.stdin.send(format!("refused: {why}"));
    }

    fn interrupt(&mut self) -> Stop {
        if self.asks > 0 && self.deaf_while_it_asks {
            return Stop::MustKill;
        }
        let _ = self.stdin.send("interrupt".into());
        Stop::Asked(Duration::from_millis(50))
    }

    fn agents_open(&self) -> bool {
        self.agents_open
    }

    fn report_due(&self) -> bool {
        self.report_due.load(Ordering::SeqCst)
    }

    fn has_exited(&mut self) -> bool {
        self.says.is_closed()
    }

    fn stop_task(&mut self, task: &str) {
        let _ = self.stdin.send(format!("stop {task}"));
    }

    fn ask(&mut self, question: Question) {
        let _ = self.questions.send(question);
    }

    async fn end_left(&mut self) -> Vec<BackgroundLine> {
        std::mem::take(&mut self.left.0)
    }

    fn leaves(&self) -> bool {
        !self.left.1
    }

    fn kill(&mut self) {
        self.says.close();
        while let Ok(said) = self.says.try_recv() {
            if matches!(said, DriverEvent::YesNotSaid { .. }) {
                self.last.push_back(said);
            }
        }
    }

    fn fits(was: &Setup, wanted: &Setup) -> bool {
        was == wanted
    }

    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn users(&self) -> Option<Users> {
        self.users.clone()
    }
}
