use super::event::{AskId, BackgroundLine};
use super::process::Life;
use super::remote::Remote;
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
    asks: usize,
    pub users: Option<Users>,
    pub deaf_while_it_asks: bool,
    pub agents_open: bool,
    pub untold: Vec<String>,
    pub report_due: Arc<AtomicBool>,
    pub owes_turn: Arc<AtomicBool>,
    pub dies: Option<oneshot::Receiver<()>>,
    pub ends_after: Option<oneshot::Receiver<()>>,
    last: VecDeque<DriverEvent>,
    left: (Vec<BackgroundLine>, bool),
    alive: Option<Arc<()>>,
    life: Arc<Life>,
    pub remote: Option<Remote>,
}

impl Drop for ScriptSession {
    fn drop(&mut self) {
        self.life.tell_to_end();
        let (alive, life) = (self.alive.take(), self.life.clone());
        if let Some(ends) = self.ends_after.take() {
            tokio::spawn(async move {
                match ends.await {
                    Ok(()) => life.end(),
                    Err(_) => life.lose_sight(),
                }
                drop(alive);
            });
        } else {
            life.end();
        }
    }
}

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
        untold: vec![],
        report_due: Default::default(),
        owes_turn: Default::default(),
        dies: None,
        ends_after: None,
        last: VecDeque::new(),
        left: (Vec::new(), true),
        alive: Some(alive),
        life: Arc::default(),
        remote: None,
    };
    (session, test)
}

impl ScriptSession {
    pub(crate) fn leaving(mut self, line: BackgroundLine, over: bool) -> Self {
        self.left = (vec![line], over);
        self
    }
}

impl Script {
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
                log: None,
            });
        };
        self.asks += usize::from(matches!(said, DriverEvent::Ask(_)));
        Ok(said)
    }

    fn send(&mut self, prompt: &Prompt, _setup: &Setup) -> Result<(), NotSent> {
        self.stdin.send(prompt.text.whole()).map_err(|_| NotSent)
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

    fn owes_turn(&self) -> bool {
        self.owes_turn.load(Ordering::SeqCst)
    }

    fn untold(&self) -> Vec<String> {
        self.untold.clone()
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

    fn life(&self) -> Option<&Arc<Life>> {
        Some(&self.life)
    }

    fn remote(&self) -> Option<&Remote> {
        self.remote.as_ref()
    }
}
