//! A conversation with `claude`: one process, whose lines are read as [`DriverEvent`]s.

use super::command::{TASK_LIST_ENV, aside_command, command, describe_command, spawn_error};
use super::lines;
use super::process::Live;
use super::talk::Talk;
use crate::control::permissions::Verdict;
use crate::drivers::event::{AskId, DriverEvent};
use crate::drivers::{Gone, NotSent, Origin, Prompt, Purpose, Session, Setup, Stop};
use clerse_protocol::EndReason;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::time::Instant;

pub(crate) struct ClaudeSession {
    live: Live,
    talk: Talk,
    /// It has had a message.
    used: bool,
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
            talk: Talk::new(
                matches!(setup.purpose, Purpose::Chat { .. }),
                Instant::now(),
            ),
            used: false,
            killed: false,
            gone: None,
        })
    }

    /// Reads what is there already: lines printed since anybody last looked. False: the process has
    /// ended.
    fn catch_up(&mut self) -> bool {
        loop {
            match self.live.lines.try_recv() {
                Ok(line) => self.talk.read(&line, Instant::now()),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        self.write();
        !self.live.exited()
    }

    fn write(&mut self) {
        for line in self.talk.lines.drain(..) {
            let _ = self.live.tx.send(line); // Err: it has exited just now, which `next` says
        }
    }
}

impl Session for ClaudeSession {
    async fn next(&mut self) -> Result<DriverEvent, Gone> {
        // Not its last lines once it is killed: something it started may still hold its stdout.
        while !self.killed {
            if let Some(event) = self.talk.events.pop_front() {
                return Ok(event);
            }
            let wake = self.talk.wake_at();
            tokio::select! {
                biased;
                line = self.live.lines.recv() => match line {
                    Some(line) => self.talk.read(&line, Instant::now()),
                    None => break,
                },
                _ = tokio::time::sleep_until(wake.unwrap_or_else(Instant::now)),
                    if wake.is_some() =>
                {
                    if !self.talk.wake(Instant::now()) {
                        eprintln!(
                            "clerse-daemon: process {:?} does not end its own turn; killed",
                            self.pid()
                        );
                        self.kill();
                    }
                }
            }
            self.write();
        }
        if let Some(gone) = &self.gone {
            return Err(gone.clone());
        }
        if let Some(unsent) = self.talk.never_sent() {
            return Ok(unsent);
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
        if std::mem::replace(&mut self.used, true) && !self.catch_up() {
            return Err(NotSent);
        }
        let content = lines::user_content(&prompt.text, &prompt.attachments);
        self.talk.send(lines::user_line(&content), Instant::now());
        self.write();
        Ok(())
    }

    fn answer(&mut self, verdict: Verdict) {
        if let Some(ask) = self.talk.close_ask(verdict.ask()) {
            let _ = (self.live.tx).send(lines::answer_line(&ask.request_id, ask.input, verdict));
        }
    }

    fn refuse(&mut self, ask: AskId, why: &str) {
        if let Some(ask) = self.talk.close_ask(ask) {
            let _ = self.live.tx.send(lines::deny_line(&ask.request_id, why));
        }
    }

    fn interrupt(&mut self) -> Stop {
        let stop = self.talk.interrupt();
        self.write();
        stop
    }

    fn stop_task(&mut self, task: &str) {
        let _ = self.live.tx.send(lines::stop_task_line(task));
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
