//! A session that says what a test tells it to, for the turn runner and the pool.

use super::event::{AskId, BackgroundLine};
use super::{DriverEvent, Gone, NotSent, Prompt, Question, Session, Setup, Stop};
use crate::control::permissions::Verdict;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

pub(crate) struct ScriptSession {
    says: UnboundedReceiver<DriverEvent>,
    pid: Option<u32>,
    stdin: UnboundedSender<String>,
    questions: UnboundedSender<Question>,
    /// Asks that wait for an answer.
    asks: usize,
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
        let said = self.says.recv().await.ok_or_else(|| Gone {
            reason: clerse_protocol::EndReason::Crashed,
            message: "the script is over".into(),
        })?;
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
        if self.asks > 0 {
            return Stop::MustKill;
        }
        let _ = self.stdin.send("interrupt".into());
        Stop::Asked(Duration::from_millis(50))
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
        while self.says.try_recv().is_ok() {}
    }

    fn fits(was: &Setup, wanted: &Setup) -> bool {
        was == wanted
    }

    fn pid(&self) -> Option<u32> {
        self.pid
    }
}
