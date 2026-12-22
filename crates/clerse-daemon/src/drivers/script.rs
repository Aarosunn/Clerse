//! A session that says what a test tells it to, for the turn runner and the pool.

use super::event::AskId;
use super::{DriverEvent, Gone, NotSent, Prompt, Session, Setup};
use crate::control::permissions::Verdict;
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

pub(crate) struct ScriptSession {
    says: UnboundedReceiver<DriverEvent>,
    pid: Option<u32>,
    stdin: UnboundedSender<String>,
    /// Alive as long as the session: see [`Script::open`].
    _alive: Arc<()>,
}

/// The test's end of a [`ScriptSession`]. Dropping `says` ends the CLI.
pub(crate) struct Script {
    pub says: UnboundedSender<DriverEvent>,
    pub stdin: UnboundedReceiver<String>,
    alive: std::sync::Weak<()>,
}

pub(crate) fn session(pid: u32) -> (ScriptSession, Script) {
    let (say, says) = unbounded_channel();
    let (tx, stdin) = unbounded_channel();
    let alive = Arc::new(());
    let test = Script {
        says: say,
        stdin,
        alive: Arc::downgrade(&alive),
    };
    let session = ScriptSession {
        says,
        pid: Some(pid),
        stdin: tx,
        _alive: alive,
    };
    (session, test)
}

impl Script {
    /// Somebody still has the session (dropping it is what kills a real one).
    pub(crate) fn open(&self) -> bool {
        self.alive.strong_count() > 0
    }
}

impl Session for ScriptSession {
    async fn next(&mut self) -> Result<DriverEvent, Gone> {
        self.says.recv().await.ok_or_else(|| Gone {
            reason: clerse_protocol::EndReason::Crashed,
            message: "the script is over".into(),
        })
    }

    fn send(&mut self, prompt: &Prompt, _setup: &Setup) -> Result<(), NotSent> {
        self.stdin.send(prompt.text.clone()).map_err(|_| NotSent)
    }

    fn answer(&mut self, verdict: Verdict) {
        let _ = self.stdin.send(format!("{:?}", verdict.into_say()));
    }

    fn refuse(&mut self, _ask: AskId, why: &str) {
        let _ = self.stdin.send(format!("refused: {why}"));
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
