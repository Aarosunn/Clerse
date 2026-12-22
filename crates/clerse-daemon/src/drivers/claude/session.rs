//! A conversation with `claude`: one process, whose lines are read as [`DriverEvent`]s.

use super::command::{TASK_LIST_ENV, command, spawn_error};
use super::lines;
use super::parser::parse_line;
use super::process::Live;
use super::translate::{Out, Translator};
use crate::drivers::event::DriverEvent;
use crate::drivers::{Gone, Origin, Prompt, Purpose, Session, Setup};
use clerse_protocol::EndReason;
use tokio::sync::mpsc::UnboundedSender;

pub(crate) struct ClaudeSession {
    live: Live,
    translator: Translator,
    /// What the lines read so far said and nobody has taken yet.
    out: Out,
    killed: bool,
    /// Set once the process is reaped.
    gone: Option<Gone>,
}

impl ClaudeSession {
    pub(crate) fn open(setup: &Setup, origin: &Origin) -> Result<Self, Gone> {
        let (resume, resume_at) = match origin {
            Origin::New => (None, None),
            Origin::Fork { session_id, at } => (Some(session_id.as_str()), at.as_deref()),
        };
        let Purpose::Chat { mode } = setup.purpose;
        let mut cmd = command(
            &setup.cli,
            &setup.cwd,
            setup.model.as_deref(),
            setup.effort.as_deref(),
            mode,
            resume,
            resume_at,
        );
        cmd.env(TASK_LIST_ENV, &setup.chat_key);
        let live = Live::spawn(&mut cmd).map_err(|e| Gone {
            reason: EndReason::SpawnFailed,
            message: spawn_error(&setup.cli.bin, &e),
        })?;
        Ok(Self {
            live,
            translator: Translator::new(true),
            out: Out::default(),
            killed: false,
            gone: None,
        })
    }

    /// Where the permission bridge writes its answers.
    pub(crate) fn stdin(&self) -> UnboundedSender<String> {
        self.live.tx.clone()
    }

    /// While parked, the process is killed as soon as it starts a turn on its own.
    pub(crate) fn park(&self, parked: bool) {
        self.live.park(parked);
    }

    /// Still usable for a new message, after it was parked?
    pub(crate) fn alive(&mut self) -> bool {
        self.live.alive()
    }
}

impl Session for ClaudeSession {
    async fn next(&mut self) -> Result<DriverEvent, Gone> {
        // Not its last lines once it is killed: something it started may still hold its stdout.
        while !self.killed {
            if let Some(event) = self.out.events.pop_front() {
                return Ok(event);
            }
            let Some(line) = self.live.lines.recv().await else {
                break;
            };
            for ev in parse_line(&line) {
                self.translator.push(ev, &mut self.out);
            }
            for line in self.out.lines.drain(..) {
                let _ = self.live.tx.send(line);
            }
        }
        if let Some(gone) = &self.gone {
            return Err(gone.clone());
        }
        let status = self.live.reap().await;
        let message = if self.killed {
            format!("claude was stopped ({status})")
        } else {
            let tail = self.live.stderr_tail().await;
            format!("claude exited without a result ({status}). stderr: {tail}")
        };
        let gone = Gone {
            reason: EndReason::Crashed,
            message,
        };
        self.gone = Some(gone.clone());
        Err(gone)
    }

    fn send(&mut self, prompt: &Prompt, _setup: &Setup) {
        self.out = Out::default();
        self.translator.begin();
        let content = lines::user_content(&prompt.text, &prompt.attachments);
        // Err: the process has exited, which `next` says.
        let _ = self.live.tx.send(lines::user_line(&content));
    }

    fn kill(&mut self) {
        self.killed = true;
        self.live.kill();
    }

    /// All of it is fixed on the command line; no recorded control request changes it (ADR 0006).
    fn fits(was: &Setup, wanted: &Setup) -> bool {
        was == wanted
    }

    fn pid(&self) -> Option<u32> {
        self.live.pid()
    }
}
