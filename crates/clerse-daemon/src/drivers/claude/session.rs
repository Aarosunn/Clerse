//! A conversation with `claude`: one process, whose lines are read as [`DriverEvent`]s.

use super::command::{TASK_LIST_ENV, aside_command, command, describe_command, spawn_error};
use super::lines;
use super::parser::parse_line;
use super::process::Live;
use super::translate::{Out, Translator};
use crate::control::permissions::Verdict;
use crate::drivers::event::{AskId, DriverEvent};
use crate::drivers::{Gone, NotSent, Origin, Prompt, Purpose, Session, Setup, Stop};
use clerse_protocol::EndReason;
use std::time::Duration;
use tokio::sync::mpsc::error::TryRecvError;

/// How long an interrupted turn may take to end: recorded 0.01 to 0.03 s, on a machine at rest.
const STOP_LIMIT: Duration = Duration::from_secs(3);

pub(crate) struct ClaudeSession {
    live: Live,
    translator: Translator,
    /// What the lines read so far said and nobody has taken yet.
    out: Out,
    /// It has had a message.
    used: bool,
    /// How many turns were interrupted.
    interrupts: u64,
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
        let (cli, cwd) = (&setup.cli, setup.cwd.as_path());
        let (model, effort) = (setup.model.as_deref(), setup.effort.as_deref());
        let mut cmd = match setup.purpose {
            Purpose::Chat { mode } => command(cli, cwd, model, effort, mode, resume, resume_at),
            Purpose::Aside => aside_command(cli, cwd, model, effort, resume, resume_at),
            Purpose::Describe => describe_command(cli, cwd, model, resume, resume_at),
        };
        if setup.purpose != Purpose::Describe {
            cmd.env(TASK_LIST_ENV, &setup.chat_key);
        }
        let live = Live::spawn(&mut cmd).map_err(|e| Gone {
            reason: EndReason::SpawnFailed,
            message: spawn_error(&setup.cli.bin, &e),
        })?;
        Ok(Self {
            live,
            // Only a chat shows how full its context is.
            translator: Translator::new(matches!(setup.purpose, Purpose::Chat { .. })),
            out: Out::default(),
            used: false,
            interrupts: 0,
            killed: false,
            gone: None,
        })
    }

    /// Reads what is there already: lines printed since anybody last looked. False: the process has
    /// ended, or works on something of its own.
    fn free(&mut self) -> bool {
        loop {
            match self.live.lines.try_recv() {
                Ok(line) => self.read(&line),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        !self.out.events.contains(&DriverEvent::SelfTurn) && !self.live.exited()
    }

    fn read(&mut self, line: &str) {
        for ev in parse_line(line) {
            self.translator.push(ev, &mut self.out);
        }
        for line in self.out.lines.drain(..) {
            let _ = self.live.tx.send(line);
        }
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
            self.read(&line);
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

    fn send(&mut self, prompt: &Prompt, _setup: &Setup) -> Result<(), NotSent> {
        // What a new process prints before it reads is about its first message ("no such session").
        if std::mem::replace(&mut self.used, true) && !self.free() {
            return Err(NotSent);
        }
        // Not a late answer about the turn before.
        (self.out.events)
            .retain(|e| matches!(e, DriverEvent::Limits(_) | DriverEvent::Commands(_)));
        self.translator.begin();
        let content = lines::user_content(&prompt.text, &prompt.attachments);
        // Err: it has exited just now, which `next` says.
        let _ = self.live.tx.send(lines::user_line(&content));
        Ok(())
    }

    fn answer(&mut self, verdict: Verdict) {
        if let Some(ask) = self.translator.close_ask(verdict.ask()) {
            let _ = (self.live.tx).send(lines::answer_line(&ask.request_id, ask.input, verdict));
        }
    }

    fn refuse(&mut self, ask: AskId, why: &str) {
        if let Some(ask) = self.translator.close_ask(ask) {
            let _ = self.live.tx.send(lines::deny_line(&ask.request_id, why));
        }
    }

    fn interrupt(&mut self) -> Stop {
        if !self.translator.can_interrupt() {
            return Stop::MustKill;
        }
        self.interrupts += 1;
        let _ = self.live.tx.send(lines::interrupt_line(self.interrupts));
        Stop::Asked(STOP_LIMIT)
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
