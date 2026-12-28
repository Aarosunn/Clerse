use super::command::{
    TASK_LIST_ENV, aside_command, command, describe_command, give_agent_tools, keep_own_settings,
    leave_out_own_settings, question_command, spawn_error, tell_of_figures,
};
use super::lines;
use super::process::{Live, Printed};
use super::talk::Talk;
use super::translate::NO_LONGER_ASKED;
use crate::control::permissions::Verdict;
use crate::data::store::now_ms;
use crate::drivers::event::{AgentLine, AskId, BackgroundLine, DriverEvent};
use crate::drivers::process::Life;
use crate::drivers::{Gone, NotSent, Origin, Prompt, Purpose, Question, Session, Setup, Stop};
use crate::features::agent_tools::Given;
use crate::features::spawned::Calls;
use clerse_protocol::{EndReason, ToolKind};
use std::collections::{HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::watch;
use tokio::time::Instant;

const LAST_WRITE: Duration = Duration::from_secs(1);
const LAST_WORDS: Duration = Duration::from_secs(1);

pub(crate) struct ClaudeSession {
    live: Live,
    opened_at: i64,
    talk: Talk,
    commands: Commands,
    last_line: Option<u64>,
    ends_by: Option<Instant>,
    used: bool,
    killed: bool,
    yeses: VecDeque<(AskId, u64)>,
    gone: Option<Gone>,
    held: Option<Held>,
    killed_for: Option<&'static str>,
    agent_tools: Option<Given>,
}

pub(crate) type Held = Box<dyn Fn() -> bool + Send>;

pub(crate) const CHANGED_AT_START: &str = "The folder's Claude settings changed while Claude was starting, so it \
                                was stopped. Send again: you are asked about them first.";

impl ClaudeSession {
    pub(crate) fn open(
        setup: &Setup,
        origin: &Origin,
        agent_tools: Option<Given>,
        held: Option<Held>,
    ) -> Result<Self, Gone> {
        let (cli, cwd) = (&setup.cli, setup.cwd.as_path());
        let (model, effort) = (setup.model.as_deref(), setup.effort.as_deref());
        let mut cmd = match setup.purpose {
            Purpose::Chat { mode } => command(cli, cwd, model, effort, mode, origin),
            Purpose::Aside => aside_command(cli, cwd, model, effort, origin),
            Purpose::Describe => describe_command(cli, cwd, model, origin),
            Purpose::Question => question_command(cli, cwd, model, effort, origin),
        };
        if !matches!(setup.purpose, Purpose::Describe | Purpose::Question) {
            cmd.env(TASK_LIST_ENV, &setup.chat_key);
        }
        match (setup.own_settings, &setup.purpose) {
            (false, _) => leave_out_own_settings(&mut cmd, cwd),
            (true, Purpose::Question) => {}
            (true, _) => keep_own_settings(&mut cmd),
        }
        if setup.figures {
            tell_of_figures(&mut cmd);
        }
        if let Some(given) = &agent_tools {
            give_agent_tools(&mut cmd, given);
        }
        let opened_at = now_ms();
        let live = Live::spawn(&mut cmd).map_err(|e| Gone {
            reason: EndReason::SpawnFailed,
            message: spawn_error(&setup.cli.bin, &e),
            log: None,
        })?;
        Ok(Self {
            live,
            opened_at,
            talk: Talk::new(
                matches!(setup.purpose, Purpose::Chat { .. }),
                Instant::now(),
            ),
            commands: Commands::default(),
            last_line: None,
            ends_by: None,
            used: false,
            killed: false,
            yeses: VecDeque::new(),
            gone: None,
            held,
            killed_for: None,
            agent_tools,
        })
    }

    pub(crate) fn opened_at(&self) -> i64 {
        self.opened_at
    }

    fn hear(&mut self, Printed(line, _room): Printed) {
        let has_id = line.contains(r#""uuid":"#) || line.contains(r#""request_id":"#);
        let hash = has_id.then(|| {
            let mut hasher = DefaultHasher::new();
            line.hash(&mut hasher);
            hasher.finish()
        });
        if hash.is_some() && hash == self.last_line {
            return;
        }
        self.talk.read(&line, Instant::now());
        self.last_line = hash;
    }

    fn catch_up(&mut self) -> bool {
        loop {
            match self.live.lines.try_recv() {
                Ok(line) => self.hear(line),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        self.write();
        !self.live.exited()
    }

    fn write(&mut self) {
        for line in self.talk.lines.drain(..) {
            self.live.write(line);
        }
    }
}

#[derive(Default)]
struct Commands(HashSet<String>);

impl Commands {
    fn change(&mut self, event: &DriverEvent) -> bool {
        match event {
            DriverEvent::ToolStart(t) if t.kind == ToolKind::Command => self.0.insert(t.id.clone()),
            DriverEvent::Agent(AgentLine::ToolUse(t)) if t.kind == ToolKind::Command => {
                self.0.insert(t.tool_use_id.clone())
            }
            DriverEvent::ToolEnd(t) => self.0.remove(&t.id),
            DriverEvent::Agent(AgentLine::ToolResult(t)) => self.0.remove(&t.tool_use_id),
            _ => false,
        }
    }
}

async fn not_taken(
    yeses: &mut VecDeque<(AskId, u64)>,
    taken: &mut watch::Receiver<u64>,
) -> Option<AskId> {
    while let Some(&(ask, line)) = yeses.front() {
        let took = taken.wait_for(|n| *n >= line).await.is_ok();
        yeses.pop_front();
        if !took {
            return Some(ask);
        }
    }
    None
}

fn yes_not_said(ask: AskId, why: &str) -> DriverEvent {
    DriverEvent::YesNotSaid {
        ask,
        told_no: false,
        why: why.into(),
    }
}

impl Session for ClaudeSession {
    async fn next(&mut self) -> Result<DriverEvent, Gone> {
        while !self.killed {
            if let Some(event) = self.talk.events.pop_front() {
                if matches!(event, DriverEvent::Opened { .. })
                    && self.held.take().is_some_and(|held| !held())
                {
                    self.killed_for = Some(CHANGED_AT_START);
                    self.kill();
                    break;
                }
                if matches!(
                    event,
                    DriverEvent::Background(BackgroundLine::Output { .. })
                ) {
                    self.live.note_tree();
                }
                if self.commands.change(&event) {
                    self.live.expect_command();
                }
                return Ok(event);
            }
            let (wake, look) = (self.talk.wake_at(), self.live.look_at());
            tokio::select! {
                biased;
                line = self.live.lines.recv() => match line {
                    Some(line) => self.hear(line),
                    None => break,
                },
                _ = self.live.child.wait(), if self.ends_by.is_none() => {
                    self.ends_by = Some(Instant::now() + LAST_WORDS);
                }
                _ = tokio::time::sleep_until(self.ends_by.unwrap_or_else(Instant::now)),
                    if self.ends_by.is_some() => break,
                _ = tokio::time::sleep_until(look.unwrap_or_else(Instant::now)), if look.is_some() => {
                    self.live.look();
                }
                Some(ask) = not_taken(&mut self.yeses, &mut self.live.taken) => {
                    return Ok(yes_not_said(ask, "the process takes no more answers"));
                }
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
        if let Some(event) = self.talk.events.pop_front() {
            return Ok(event);
        }
        let last =
            tokio::time::timeout(LAST_WRITE, not_taken(&mut self.yeses, &mut self.live.taken));
        if let Some(ask) = (last.await).unwrap_or_else(|_| Some(self.yeses.pop_front()?.0)) {
            return Ok(yes_not_said(ask, "the process ended before it heard this"));
        }
        if let Some(unsent) = self.talk.never_sent() {
            return Ok(unsent);
        }
        let status = self.live.reap().await;
        let log = match self.killed {
            true => format!("claude was stopped ({status})"),
            false => format!("claude ended ({status})"),
        };
        let message = if self.killed {
            log.clone()
        } else {
            let end = format!("claude exited without a result ({status})");
            match self.live.stderr_tail().await.as_str() {
                "" => end,
                tail => format!("{end}. stderr: {tail}"),
            }
        };
        let gone = match self.killed_for {
            Some(why) => Gone {
                reason: EndReason::CliError,
                message: why.into(),
                log: Some(log),
            },
            None => Gone {
                reason: EndReason::Crashed,
                message,
                log: Some(log),
            },
        };
        self.gone = Some(gone.clone());
        Err(gone)
    }

    fn send(&mut self, prompt: &Prompt, _setup: &Setup) -> Result<(), NotSent> {
        if std::mem::replace(&mut self.used, true) && !self.catch_up() {
            return Err(NotSent);
        }
        let content = lines::user_content(&prompt.text, &prompt.attachments);
        self.talk.send(lines::user_line(&content), Instant::now());
        self.write();
        Ok(())
    }

    fn answer(&mut self, verdict: Verdict) {
        let (id, yes) = (verdict.ask(), verdict.is_yes());
        let Some(ask) = self.talk.close_ask(id, yes) else {
            if yes {
                let event = yes_not_said(id, NO_LONGER_ASKED);
                self.talk.events.push_back(event);
            }
            return;
        };
        let line = lines::answer_line(&ask.request_id, ask.input, verdict);
        let line = self.live.write(line);
        if yes {
            self.live.expect_command();
            self.yeses.push_back((id, line));
        }
    }

    fn refuse(&mut self, ask: AskId, why: &str) {
        if let Some(ask) = self.talk.close_ask(ask, false) {
            self.live.write(lines::deny_line(&ask.request_id, why));
        }
    }

    fn interrupt(&mut self) -> Stop {
        let stop = self.talk.interrupt(Instant::now());
        self.write();
        stop
    }

    fn agents_open(&self) -> bool {
        self.talk.agents_open()
    }

    fn report_due(&self) -> bool {
        self.talk.report_due()
    }

    fn owes_turn(&self) -> bool {
        self.talk.owes_turn()
    }

    fn has_exited(&mut self) -> bool {
        self.live.exited()
    }

    fn untold(&self) -> Vec<String> {
        self.talk.untold()
    }

    fn stop_task(&mut self, task: &str) {
        self.live.write(lines::stop_task_line(task));
    }

    fn ask(&mut self, question: Question) {
        self.talk.ask(question);
        self.write();
    }

    fn kill(&mut self) {
        self.killed = true;
        (self.talk.events).retain(|e| matches!(e, DriverEvent::YesNotSaid { .. }));
        self.live.kill();
    }

    async fn close(self) {
        self.live.close().await;
    }

    /// Fixed on the command line (ADR 0006); of `figures` a conversation keeps what it began with.
    fn fits(was: &Setup, wanted: &Setup) -> bool {
        let figures = was.figures;
        *was == Setup {
            figures,
            ..wanted.clone()
        }
    }

    fn pid(&self) -> Option<u32> {
        self.live.pid()
    }

    fn life(&self) -> Option<&Arc<Life>> {
        Some(self.live.life())
    }

    fn agent_calls(&self) -> Option<&Arc<Calls>> {
        self.agent_tools.as_ref()?.calls.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::permissions::Say;
    use crate::features::accounts::Cli;
    use crate::memory::counted;
    use std::os::unix::fs::PermissionsExt;

    fn said_hi_to(script: &str) -> (tempfile::TempDir, ClaudeSession) {
        said_hi_to_with(script, None)
    }

    fn said_hi_to_with(script: &str, held: Option<Held>) -> (tempfile::TempDir, ClaudeSession) {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("claude.sh");
        std::fs::write(&bin, format!("#!/bin/sh\nread -r prompt\n{script}\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let setup = Setup {
            cli: Cli {
                account: 1,
                driver: Default::default(),
                bin,
                config_dir: None,
            },
            cwd: dir.path().into(),
            folder: Default::default(),
            model: None,
            effort: None,
            purpose: Purpose::Aside,
            chat_key: String::new(),
            agent_tools: None,
            figures: false,
            own_settings: true,
        };
        let mut session = ClaudeSession::open(&setup, &Origin::New, None, held).unwrap();
        let prompt = Prompt {
            text: "hi".into(),
            attachments: vec![],
        };
        session.send(&prompt, &setup).unwrap();
        (dir, session)
    }

    #[tokio::test]
    async fn the_end_of_the_process_is_the_end_though_a_child_holds_its_stdout() {
        let hi = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Hi"}]}}"#;
        let (_dir, mut session) = said_hi_to(&format!("sleep 60 &\necho '{hi}'\nexit 3"));
        let mut said = vec![];
        let ended = async {
            loop {
                match session.next().await {
                    Ok(event) => said.push(event),
                    Err(gone) => return gone,
                }
            }
        };
        let gone = tokio::time::timeout(Duration::from_secs(8), ended).await;
        let gone = gone.expect("it does not wait for the child");
        assert_eq!(
            gone.message,
            "claude exited without a result (exit status: 3)"
        );
        assert!(said.contains(&DriverEvent::Text("Hi".into())), "{said:?}");
    }

    #[tokio::test]
    async fn a_session_that_rests_keeps_nothing_of_what_was_said() {
        let long = "word ".repeat(20_000);
        let delta = format!(
            r#"{{"type":"stream_event","event":{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":"{long}"}}}},"uuid":"1"}}"#
        );
        let end = format!(
            r#"{{"type":"result","subtype":"success","is_error":false,"result":"{long}","uuid":"2"}}"#
        );
        let before = counted::now();
        let (_dir, mut session) = said_hi_to(&format!(
            "echo '{delta}'\necho '{end}'\necho '{end}'\nread -r more"
        ));
        loop {
            let said = tokio::time::timeout(Duration::from_secs(8), session.next()).await;
            if matches!(said, Ok(Ok(DriverEvent::TurnEnd(_)))) {
                break;
            }
            assert!(matches!(said, Ok(Ok(_))), "{said:?}");
        }
        let more = tokio::time::timeout(Duration::from_millis(300), session.next()).await;
        assert!(more.is_err(), "{more:?}");
        let (texts, kept) = (delta.capacity() + end.capacity(), counted::now() - before);
        let kept = kept - texts as isize;
        assert!(kept < 40_000, "{kept} bytes");
    }

    #[tokio::test]
    async fn settings_that_change_while_it_starts_end_it() {
        let lines = r#"echo '{"type":"system","subtype":"init","session_id":"s"}'
echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Hi"}]}}'
exec sleep 60"#;
        for held in [true, false] {
            let (_dir, mut session) = said_hi_to_with(lines, Some(Box::new(move || held)));
            let first = tokio::time::timeout(Duration::from_secs(8), session.next()).await;
            match first.expect("it says something") {
                Ok(event) => assert!(held && matches!(event, DriverEvent::Opened { .. })),
                Err(gone) => {
                    assert!(!held && gone.message.contains("changed while"), "{gone:?}");
                    assert_eq!(session.next().await, Err(gone), "and nothing of it later");
                }
            }
        }
    }

    #[tokio::test]
    async fn a_yes_to_a_process_that_has_ended_is_told_before_its_end() {
        let ask = r#"{"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}"#;
        let (_dir, mut session) = said_hi_to(&format!("echo '{ask}'"));
        let DriverEvent::Ask(ask) = session.next().await.unwrap() else {
            panic!("an ask");
        };
        session.live.reap().await;
        let yes = || Verdict::for_test(ask.id, Say::Allow { input: None });
        for why in ["ended before it heard", "no longer asked"] {
            session.answer(yes());
            let said = session.next().await;
            let Ok(DriverEvent::YesNotSaid {
                ask: of,
                told_no,
                why: because,
            }) = said
            else {
                panic!("{said:?}");
            };
            assert_eq!((of, told_no), (ask.id, false));
            assert!(because.contains(why), "{because}");
        }
        assert!(session.next().await.is_err());
    }
}
