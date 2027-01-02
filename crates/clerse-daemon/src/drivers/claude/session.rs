use super::command::{
    TASK_LIST_ENV, aside_command, command, describe_command, give_agent_tools, give_folders,
    give_name, give_settings, question_command, spawn_error, tell,
};
use super::lines;
use super::process::{Live, Printed};
use super::talk::Talk;
use super::translate::NO_LONGER_ASKED;
use crate::control::permissions::Verdict;
use crate::data::store::now_ms;
use crate::drivers::event::{AgentLine, AskId, BackgroundLine, DriverEvent};
use crate::drivers::process::Life;
use crate::drivers::remote::{Remote, Switches};
use crate::drivers::{Gone, NotSent, Origin, Prompt, Purpose, Question, Session, Setup, Stop};
use crate::features::agent_tools::Given;
use crate::features::from_phone::{self, Read, Sessions};
use crate::features::spawned::Calls;
use clerse_protocol::{EndReason, ToolKind};
use std::collections::{HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

const LAST_WRITE: Duration = Duration::from_secs(1);
const LAST_WORDS: Duration = Duration::from_secs(1);
const READ_WITHIN: Duration = Duration::from_secs(1);

pub(crate) struct ClaudeSession {
    live: Live,
    opened_at: i64,
    talk: Talk,
    switches: Switches,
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
    sessions: Sessions,
    phone_read_by: Option<Instant>,
}

pub(crate) type Held = Box<dyn Fn() -> bool + Send>;

pub(crate) const CHANGED_AT_START: &str = "The folder's Claude settings changed while Claude was starting, so it \
                                was stopped. Send again: you are asked about them first.";

impl ClaudeSession {
    pub(crate) fn open(
        setup: &Setup,
        origin: &Origin,
        name: Option<&str>,
        agent_tools: Option<Given>,
        held: Option<Held>,
        projects: PathBuf,
    ) -> Result<Self, Gone> {
        let (cli, cwd) = (&setup.cli, setup.cwd());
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
        give_settings(&mut cmd, setup);
        give_folders(&mut cmd, &setup.folders, setup.own_settings);
        tell(&mut cmd, setup);
        if let Some(name) = name {
            give_name(&mut cmd, name);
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
        let (remote, switches) = Remote::new();
        Ok(Self {
            live,
            opened_at,
            talk: Talk::new(
                matches!(setup.purpose, Purpose::Chat { .. }),
                remote,
                Instant::now(),
            ),
            switches,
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
            sessions: Sessions {
                projects,
                cwd: cwd.to_owned(),
            },
            phone_read_by: None,
        })
    }

    async fn read_phone(&mut self) -> bool {
        let Some(message) = self.talk.phones() else {
            return true;
        };
        let by = *(self.phone_read_by).get_or_insert_with(|| Instant::now() + READ_WITHIN);
        *message = match from_phone::read(&self.sessions, message).await {
            Read::NotFromPhone => {
                self.talk.not_from_phone(Instant::now());
                self.write();
                self.phone_read_by = None;
                return false;
            }
            Read::Part(_) if Instant::now() < by => {
                match timeout_at(by, self.live.lines.recv()).await {
                    Ok(Some(line)) => {
                        self.hear(line);
                        self.catch_up();
                    }
                    Ok(None) | Err(_) => self.phone_read_by = Some(Instant::now()),
                }
                return false;
            }
            Read::Part(message) | Read::Whole(message) => message,
        };
        self.phone_read_by = None;
        true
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
            DriverEvent::PhoneAnswered(_) => true,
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

fn new_uuid() -> Option<String> {
    let hex = clerse_protocol::new_key().inspect_err(|e| {
        eprintln!("clerse-daemon: a message goes to Claude without an id: {e}");
    });
    let hex = hex.ok()?;
    let part = |from: usize, to: usize| hex.get(from..to);
    Some(format!(
        "{}-{}-4{}-8{}-{}",
        part(0, 8)?,
        part(8, 12)?,
        part(12, 15)?,
        part(15, 18)?,
        part(18, 30)?
    ))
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
            if !self.read_phone().await {
                continue;
            }
            if let Some(event) = self.talk.events.pop_front() {
                self.talk.note_phone();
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
                Some(to) = self.switches.recv() => self.talk.switch_remote(to, Instant::now()),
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
                tail => format!("{end}. stderr: {}", self.talk.remote.without_link(tail)),
            }
        };
        let gone = match self.killed_for {
            Some(why) => Gone {
                reason: EndReason::CliError,
                message: why.into(),
                log: Some(format!("{log}: {why}")),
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
        let id = self.talk.is_reached().then(new_uuid).flatten();
        let line = match &id {
            Some(id) => lines::user_line_known_as(id, &content),
            None => lines::user_line(&content),
        };
        self.talk.we_send(id);
        self.talk.send(line, Instant::now());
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
        (self.talk.events).retain(DriverEvent::outlives_the_process);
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

    fn remote(&self) -> Option<&Remote> {
        Some(self.talk.remote.shown())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use crate::control::permissions::Say;
    use crate::data::store::Store;
    use crate::drivers::event::Woke;
    use crate::drivers::process::has_ended;
    use crate::drivers::remote::Switch;
    use crate::drivers::{Folders, PromptText};
    use crate::features::accounts::Cli;
    use crate::features::figures::HOW_TO_DRAW;
    use crate::features::folder::Folder;
    use crate::features::transcripts;
    use crate::memory::counted;
    use clerse_protocol::{PermissionMode, Project, RulesGo};
    use serde_json::{Value, json};
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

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
            folders: Folders::unread(dir.path()),
            model: None,
            effort: None,
            purpose: Purpose::Aside,
            chat_key: String::new(),
            agent_tools: None,
            figures: false,
            own_settings: true,
        };
        let mut session = ClaudeSession::open(
            &setup,
            &Origin::New,
            None,
            None,
            held,
            dir.path().join("projects"),
        )
        .unwrap();
        let prompt = Prompt {
            text: PromptText::own("hi"),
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

    fn connect(session: &mut ClaudeSession) {
        session.talk.switch_remote(Switch::On, Instant::now());
        for (id, says) in [
            (1, json!({"remote_control_available": true})),
            (
                2,
                json!({"session_url": "https://claude.ai/code/session_6"}),
            ),
        ] {
            let said = json!({"type": "control_response", "response": {"subtype": "success",
                "request_id": format!("clerse-remote-{id}"), "response": says}});
            session.talk.read(&said.to_string(), Instant::now());
        }
    }

    #[tokio::test]
    async fn the_words_from_the_phone_are_looked_for_again_when_the_cli_says_more() {
        const ID: &str = "00000000-0000-4000-8000-000000000009";
        let (state, row) = (
            |state: &str| {
                json!({"type": "command_lifecycle", "command_uuid": ID, "state": state,
                "session_id": ID})
            },
            json!({"type": "user", "uuid": ID, "message": {"role": "user", "content": "Hi"}}),
        );
        let init = json!({"type": "system", "subtype": "init", "session_id": ID});
        let answer = json!({"type": "assistant",
            "message": {"content": [{"type": "text", "text": "Hello"}]}});
        let (_dir, mut session) = said_hi_to(&format!(
            "cd \"$(dirname \"$0\")\"\nmkfifo go\necho '{}'\necho '{}'\necho '{init}'\nread -r file < go\n\
             mkdir -p \"$(dirname \"$file\")\"\necho '{row}' > \"$file\"\necho '{answer}'\nread -r more",
            state("queued"),
            state("started"),
        ));
        connect(&mut session);
        let key = transcripts::cwd_key(session.sessions.cwd.to_str().unwrap());
        let folder = session.sessions.projects.join(key);
        let go = session.sessions.projects.with_file_name("go");
        let is_looked_for = |line: &String| line.contains("not readable yet");
        let mut told = vec![];
        crate::log::take_said();
        let mut has_gone = false;
        while !told.contains(&DriverEvent::Text("Hello".into())) {
            let mut next = std::pin::pin!(session.next());
            let said = std::future::poll_fn(|cx| {
                let next = next.as_mut().poll(cx);
                if !has_gone && crate::log::take_said().iter().any(is_looked_for) {
                    has_gone = true;
                    let file = folder.join(format!("{ID}.jsonl"));
                    std::fs::write(&go, format!("{}\n", file.display())).unwrap();
                }
                next
            });
            let said = tokio::time::timeout(Duration::from_secs(8), said).await;
            told.push(said.expect("it says something").unwrap());
        }
        assert!(has_gone, "the first look finds nothing");
        let Some(DriverEvent::Woken(Woke::Phone(message))) = told.first() else {
            panic!("the message stands before its answer: {told:?}");
        };
        assert_eq!(message.text.as_deref(), Some("Hi"));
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
    async fn a_claude_stopped_for_changed_settings_says_so_in_the_log() {
        let lines = r#"echo '{"type":"system","subtype":"init","session_id":"s"}'
exec sleep 60"#;
        let (_dir, mut session) = said_hi_to_with(lines, Some(Box::new(|| false)));
        let gone = tokio::time::timeout(Duration::from_secs(8), session.next()).await;
        let log = gone.expect("its end").unwrap_err().for_log();
        assert!(log.starts_with("CliError: claude was stopped ("), "{log}");
        assert!(log.contains("settings changed while"), "{log}");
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

    #[tokio::test]
    async fn an_answer_on_the_phone_is_told_by_a_killed_process_too() {
        let (_dir, mut session) = said_hi_to("exec sleep 60");
        let ask = AskId::next();
        session.talk.events.extend([
            DriverEvent::Text("gone with it".into()),
            DriverEvent::PhoneAnswered(ask),
        ]);
        session.kill();
        assert_eq!(session.next().await, Ok(DriverEvent::PhoneAnswered(ask)));
        assert!(session.next().await.is_err());
    }

    #[tokio::test]
    async fn a_command_allowed_on_the_phone_ends_with_a_claude_that_crashes() {
        let ask = json!({"type": "control_request", "request_id": "r", "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "cargo build"}}});
        let gone = json!({"type": "control_cancel_request", "request_id": "r"});
        let (dir, mut session) = said_hi_to(&format!(
            "cd \"$(dirname \"$0\")\"\nmkfifo go\necho '{ask}'\n\
             setsid sleep 60 > /dev/null 2>&1 &\necho $! > command\necho '{gone}'\n\
             read -r crash < go\nkill -9 $$"
        ));
        connect(&mut session);
        let Ok(DriverEvent::Ask(ask)) = session.next().await else {
            panic!("it asks");
        };
        assert_eq!(session.live.look_at(), None, "the looks are long over");
        let answered = session.next().await;
        assert_eq!(answered, Ok(DriverEvent::PhoneAnswered(ask.id)));
        let first_look = session.live.look_at();
        let looks = async {
            while session.live.look_at() == first_look {
                let more = tokio::time::timeout(Duration::from_millis(20), session.next()).await;
                assert!(more.is_err(), "{more:?}");
            }
        };
        let looked = tokio::time::timeout(Duration::from_secs(8), looks).await;
        std::fs::write(dir.path().join("go"), "now\n").unwrap();
        assert!(session.next().await.is_err());
        drop(session);

        let command = std::fs::read_to_string(dir.path().join("command")).unwrap();
        let command: u32 = command.trim().parse().unwrap();
        let ends = async {
            while !has_ended(command) {
                tokio::task::yield_now().await;
            }
        };
        let ends = tokio::time::timeout(Duration::from_secs(5), ends).await;
        assert!(ends.is_ok(), "it runs on without its Claude");
        assert!(looked.is_ok());
    }

    const EVERY_PURPOSE: [Purpose; 5] = [
        Purpose::Chat {
            mode: PermissionMode::Auto,
        },
        Purpose::Chat {
            mode: PermissionMode::Bypass,
        },
        Purpose::Aside,
        Purpose::Describe,
        Purpose::Question,
    ];

    #[derive(Debug, PartialEq)]
    struct Given {
        settings: Option<Value>,
        others: Vec<OsString>,
        reads_rules_of_added: Option<String>,
    }

    async fn given(purpose: &Purpose, folders: &Folders, own: bool, figures: bool) -> Given {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("claude.sh");
        let script = r#"#!/bin/sh
printf '%s' "${CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD-unset}" > "$0.variable"
printf '%s\0' "$@" > "$0.args"
"#;
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let setup = Setup {
            cli: Cli {
                account: 1,
                driver: Default::default(),
                bin,
                config_dir: None,
            },
            folders: folders.clone(),
            model: None,
            effort: None,
            purpose: purpose.clone(),
            chat_key: String::new(),
            agent_tools: None,
            figures,
            own_settings: own,
        };
        let mut session = ClaudeSession::open(
            &setup,
            &Origin::New,
            None,
            None,
            None,
            dir.path().join("projects"),
        )
        .unwrap();
        let ended = tokio::time::timeout(Duration::from_secs(8), session.next()).await;
        assert!(ended.expect("it ends").is_err());

        let noted = |what| std::fs::read(dir.path().join(what)).unwrap();
        let args = noted("claude.sh.args");
        let args = args.strip_suffix(&[0]).unwrap().split(|byte| *byte == 0);
        let args: Vec<_> = args.map(OsStr::from_bytes).collect();
        let of_folders = ["--settings", "--add-dir", "--setting-sources"];
        let is_ours = |arg: &&OsStr| {
            *arg == "--append-system-prompt" || of_folders.iter().any(|flag| arg == flag)
        };
        let from = args.iter().position(is_ours).unwrap_or(args.len());
        let mut others: Vec<OsString> = args[from..].iter().map(Into::into).collect();
        let settings = others.iter().position(|arg| arg == "--settings");
        let settings = settings.map(|at| {
            let json = others.drain(at..at + 2).nth(1).unwrap();
            serde_json::from_str(json.to_str().unwrap()).unwrap()
        });
        let variable = String::from_utf8(noted("claude.sh.variable")).unwrap();
        Given {
            settings,
            others,
            reads_rules_of_added: Some(variable).filter(|set| set != "unset"),
        }
    }

    fn settings(
        purpose: &Purpose,
        own: bool,
        memory: Option<&Path>,
        left_out: &[String],
    ) -> Option<Value> {
        let no = json!({"type": "command", "command": "exit 2"});
        let mut all = match (purpose, own) {
            (Purpose::Question, _) => json!({"disableAllHooks": true}),
            (_, true) => json!({"hooks": {"ConfigChange": [{"matcher": "*", "hooks": [no]}]}}),
            (_, false) => json!({}),
        };
        if let Some(memory) = memory {
            all["autoMemoryDirectory"] = json!(memory);
        }
        if !left_out.is_empty() {
            all["claudeMdExcludes"] = json!(left_out);
        }
        Some(all).filter(|all| *all != json!({}))
    }

    fn line(home: &str) -> String {
        format!(
            "This project's own files (CLAUDE.md, .claude, notes, rules) live in {home}, never in \
             the repository: write lasting rules to {home}/CLAUDE.md."
        )
    }

    fn others(added: &[&Path], own: bool, told: Option<&str>) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![];
        for folder in added {
            args.extend(["--add-dir".into(), folder.into()]);
        }
        if !own {
            args.extend(["--setting-sources", "user"].map(Into::into));
        }
        if let Some(told) = told {
            args.extend(["--append-system-prompt", told].map(Into::into));
        }
        args
    }

    fn left_out(root: &Path, repos: &[&PathBuf]) -> Vec<String> {
        let has = |name: &str| repos.iter().any(|repo| repo.ends_with(name));
        let named = [
            (has(ODD), r#"a [[]1[]][*][?][{]x[}][(]y[)][|][+]["]"#),
            (has(ODD), r#"a [[]1[]][*][?][{]x[}][(]y[)][|][+]["]/inner"#),
            (has("b"), "b"),
        ];
        let named = named.iter().filter(|(has, _)| *has).map(|(_, name)| *name);
        let mut files: Vec<_> = (named.map(|name| root.join(name)).chain([root.into()]))
            .map(|repo| repo.join("CLAUDE.local.md"))
            .map(|file| file.to_str().unwrap().to_owned())
            .collect();
        files.sort();
        files
    }

    const ODD: &str = r#"a [1]*?{x}(y)|+""#;

    fn linked_by_two_projects(app: &App, root: &Path) {
        let odd = root.join(ODD);
        let ours: [(_, &[PathBuf]); 2] = [
            ("mine", &[root.join("b")]),
            (
                "theirs",
                &[
                    root.into(),
                    odd.clone(),
                    odd.join("inner"),
                    root.join("beside"),
                ],
            ),
        ];
        for (name, repos) in ours {
            let home = root.join(name);
            let project = app.store.add_project(name, name).unwrap().id;
            let home_text = home.to_str();
            let made = app
                .store
                .update_project(project, None, None, None, home_text);
            made.unwrap().unwrap();
            let mut links = serde_json::Map::new();
            for repo in repos {
                std::fs::create_dir_all(repo).unwrap();
                let link = repo.join("CLAUDE.local.md");
                std::os::unix::fs::symlink(home.join("CLAUDE.md"), link).unwrap();
                links.insert(repo.to_str().unwrap().into(), Value::Null);
            }
            let users_own = odd.join(name);
            std::fs::create_dir_all(&users_own).unwrap();
            std::fs::write(users_own.join("CLAUDE.local.md"), "mine").unwrap();
            links.insert(users_own.to_str().unwrap().into(), Value::Null);
            let scope = format!("project:{project}");
            let kept = app.store.set_setting(&scope, "links", &links.into());
            kept.unwrap();
        }
    }

    #[tokio::test]
    async fn every_start_of_a_chat_is_given_the_same_folders_line_and_memory() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let [a, b, home] = [ODD, "b", r#"the "home" of é"#].map(|name| {
            std::fs::create_dir(root.join(name)).unwrap();
            root.join(name)
        });
        let gone = root.join("gone");
        let app = App::for_test(Store::open(&root.join("a.db")).unwrap());
        linked_by_two_projects(&app, &root);
        let text = |path: &PathBuf| path.to_str().unwrap().to_owned();
        struct Case<'a> {
            name: &'a str,
            opened_for: &'a PathBuf,
            home: Option<&'a PathBuf>,
            rules_go: RulesGo,
            repos: &'a [&'a PathBuf],
            added: &'a [&'a Path],
            is_told: bool,
            keeps_memory: bool,
        }
        let one = Case {
            name: "one repo",
            opened_for: &a,
            home: Some(&home),
            rules_go: RulesGo::Clerse,
            repos: &[&a],
            added: &[&home],
            is_told: true,
            keeps_memory: false,
        };
        let cases = [
            Case {
                name: "two repos",
                repos: &[&a, &b],
                added: &[&b, &home],
                ..one
            },
            Case {
                name: "no repo",
                repos: &[],
                added: &[],
                is_told: false,
                ..one
            },
            Case {
                name: "linked",
                rules_go: RulesGo::Linked,
                ..one
            },
            Case {
                name: "rules in the repo, with a Clerse folder",
                rules_go: RulesGo::Repo,
                is_told: false,
                ..one
            },
            Case {
                name: "from before",
                home: None,
                rules_go: RulesGo::Repo,
                added: &[],
                is_told: false,
                ..one
            },
            Case {
                name: "from before, two repos",
                home: None,
                rules_go: RulesGo::Repo,
                repos: &[&a, &b],
                added: &[&b],
                is_told: false,
                ..one
            },
            Case {
                name: "blank, no repo",
                opened_for: &home,
                repos: &[],
                added: &[],
                is_told: false,
                keeps_memory: true,
                ..one
            },
            Case {
                name: "blank, two repos",
                opened_for: &home,
                repos: &[&b, &a],
                added: &[&a, &home],
                keeps_memory: true,
                ..one
            },
            Case {
                name: "blank, its folder is gone",
                opened_for: &gone,
                home: Some(&gone),
                added: &[],
                is_told: false,
                ..one
            },
            one,
        ];
        let memory = home.join("memory");
        let told = line(home.to_str().unwrap());
        for case in &cases {
            let project = Project {
                path: text(case.opened_for),
                home: case.home.map(text),
                rules_go: case.rules_go,
                ..Default::default()
            };
            let repos: Vec<_> = case.repos.iter().map(|repo| text(repo)).collect();
            let folders = Folders::of(&app, &project, Some(&repos));
            for (own, purpose) in [true, false]
                .iter()
                .flat_map(|own| EVERY_PURPOSE.iter().map(move |purpose| (*own, purpose)))
            {
                let works_in = folders.works_in.named();
                let itself = [works_in].into_iter().filter(|_| !own);
                let added: Vec<_> = itself.chain(case.added.iter().copied()).collect();
                let told = case.is_told.then_some(told.as_str());
                let memory = case.keeps_memory.then_some(memory.as_path());
                let left_out = left_out(&root, case.repos);
                let want = Given {
                    settings: settings(purpose, own, memory, &left_out),
                    others: others(&added, own, told),
                    reads_rules_of_added: (!added.is_empty()).then(|| "1".into()),
                };
                let is = given(purpose, &folders, own, false).await;
                assert_eq!(is, want, "{}, {purpose:?}, own settings: {own}", case.name);
            }
        }
    }

    #[tokio::test]
    async fn how_to_draw_and_where_rules_go_are_told_in_one_text() {
        let folders = |rules_go| Folders {
            clerse: Some(Folder::unread("/c/x".as_ref())),
            rules_go,
            ..Folders::unread("/".as_ref())
        };
        let both = format!("{HOW_TO_DRAW}\n\n{}", line("/c/x"));
        for (rules_go, figures, told) in [
            (RulesGo::Clerse, true, Some(both.as_str())),
            (RulesGo::Clerse, false, Some(line("/c/x").as_str())),
            (RulesGo::Repo, true, Some(HOW_TO_DRAW)),
            (RulesGo::Repo, false, None),
        ] {
            let is = given(&Purpose::Aside, &folders(rules_go), true, figures).await;
            let want = others(&["/c/x".as_ref()], true, told);
            assert_eq!(is.others, want, "{rules_go:?}, figures: {figures}");
        }
    }

    #[tokio::test]
    async fn a_folder_with_an_odd_name_is_one_whole_argument() {
        let dir = tempfile::tempdir().unwrap();
        let no_text = || OsString::from_vec(b"no \xff text".to_vec());
        let works_in = dir.path().join(no_text());
        std::fs::create_dir(&works_in).unwrap();
        let odd = [
            "two words".into(),
            "-p".into(),
            "--model x".into(),
            no_text(),
        ];
        let odd = odd.map(|name| Path::new("/x").join(name));
        for home in &odd {
            let folders = Folders {
                others: odd.iter().map(|path| Folder::unread(path)).collect(),
                clerse: Some(Folder::unread(home)),
                rules_go: RulesGo::Clerse,
                ..Folders::unread(&works_in)
            };
            let told = home.to_str().map(line);
            let all = [&works_in].into_iter().chain(&odd).chain([home]);
            let all: Vec<_> = all.map(PathBuf::as_path).collect();
            let is = given(&Purpose::Aside, &folders, false, false).await;
            assert_eq!(is.others, others(&all, false, told.as_deref()));
        }
    }
}
