use super::*;
use crate::data::store::Store;
use crate::drivers::event::BackgroundLine;
use crate::features::agents;
use crate::features::shells::Running;
use crate::features::spawned::Spawned;
use clerse_protocol::{
    Agent, AgentStatus, Event, EventMsg, HelperNote, HelperState, MessageState, Node, NodeContent,
    NodeStatus, ProjectId, Role, Shell, ShellStatus, Writer, read_helper_note,
};
use tokio::sync::broadcast;

struct Chat {
    dir: tempfile::TempDir,
    app: Arc<App>,
    project: ProjectId,
    head: NodeId,
    reply: NodeId,
    events: broadcast::Receiver<(ProjectId, Arc<EventMsg>)>,
}

struct Helper {
    id: AgentId,
    reply: Node,
    spawned: Spawned,
}

impl Chat {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let node = |parent, role| {
            let content = NodeContent::default();
            let node = store.insert_node(project, parent, role, NodeStatus::Done, content);
            node.unwrap().id
        };
        let head = node(None, Role::User);
        let reply = node(Some(head), Role::Assistant);
        let app = App::for_test(store);
        tokio::spawn(run(app.clone()));
        Self {
            dir,
            project,
            head,
            reply,
            events: app.events.subscribe(),
            app,
        }
    }

    fn helper(&self, name: &str) -> Helper {
        let agent = Agent {
            description: name.into(),
            account_id: Some(1),
            ..Agent::started(self.project, self.reply, name, 1)
        };
        let none = NodeContent::default;
        let (agent, _, reply) = (self.app.store)
            .insert_agent(&agent, none(), none())
            .unwrap();
        let mut spawned = Spawned::new(agent.clone(), false);
        spawned.begins(&self.app, reply.id);
        Helper {
            id: agent.id,
            reply,
            spawned,
        }
    }

    fn command(&self, running: &mut Running, task: &str, reply: NodeId) -> (Shell, PathBuf) {
        let shell = Some((format!("toolu_{task}"), format!("Wait for {task}")));
        let line = BackgroundLine::Started {
            task: task.into(),
            shell,
        };
        running.on_line(line, reply, &[], true);
        let file = self.dir.path().join(format!("{task}.output"));
        std::fs::write(&file, "").unwrap();
        writes_to(running, task, &file, reply);
        let shell = shells::list(&self.app, reply).unwrap().pop().unwrap();
        (shell, file)
    }

    fn notes(&self) -> Vec<About> {
        {
            let _order = self.app.clear_changes();
            inbox::remove_notes_not_owed(&self.app, self.head).unwrap();
        }
        let notes = self.app.store.waiting_notes(self.head).unwrap();
        notes.into_iter().map(|(_, about)| about).collect()
    }

    fn told_of_silence(&mut self) -> Vec<Option<i64>> {
        let events = std::iter::from_fn(|| self.events.try_recv().ok());
        let running = events.filter_map(|(_, msg)| match &msg.event {
            Event::AgentUpdated { agent } if agent.status == AgentStatus::Running => {
                Some(agent.quiet_since)
            }
            Event::ShellUpdated { shell } if shell.status == ShellStatus::Running => {
                Some(shell.quiet_since)
            }
            _ => None,
        });
        running.collect()
    }
}

fn writes_to(running: &mut Running, task: &str, file: &Path, reply: NodeId) {
    let line = BackgroundLine::Output {
        task: task.into(),
        path: file.into(),
        ours: false,
    };
    running.on_line(line, reply, &[], true);
}

impl Helper {
    fn ends(&mut self, app: &App) {
        self.reply.status = NodeStatus::Done;
        self.spawned.follow(app, &self.reply, Path::new("/p"));
    }

    fn quiet(&self, silence: Silence) -> About {
        About::Quiet(Runs::Helper(self.id), silence)
    }
}

const FIVE: Silence = Silence::FiveMinutes;
const FIFTEEN: Silence = Silence::FifteenMinutes;

pub(crate) async fn move_clock(time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        let step = Duration::from_secs(1).min(end - Instant::now());
        tokio::time::advance(step).await;
    }
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

async fn pass(minutes: u64) {
    move_clock(Duration::from_secs(minutes * 60)).await;
}

async fn at_second(second: u64, begun: Instant) {
    let settled = Duration::from_secs(second) + Duration::from_millis(100);
    move_clock(begun + settled - Instant::now()).await;
}

async fn at_minute(minute: u64, begun: Instant) {
    at_second(minute * 60, begun).await;
}

#[tokio::test(start_paused = true)]
async fn a_silent_helper_is_noted_after_5_and_15_minutes_and_the_user_is_told_after_20() {
    let before = now_ms();
    let (mut chat, begun) = (Chat::new(), Instant::now());
    let helper = chat.helper("count \"all\" files");
    at_second(299, begun).await;
    assert_eq!(chat.notes(), []);
    at_minute(5, begun).await;
    assert_eq!(chat.notes(), [helper.quiet(FIVE)]);
    let said = &chat.app.store.chat_inbox(chat.head).unwrap().waiting[0];
    let id = helper.id;
    assert_eq!(
        said.text,
        format!(
            "Agent {id} (\"count all files\") still runs and has given no sign for at least 5 \
             minutes. Call agent_result to see what it does."
        )
    );
    assert_eq!((said.by.writer, said.goes_along), (Writer::Clerse, false));
    at_second(899, begun).await;
    assert_eq!(chat.notes(), [helper.quiet(FIVE)]);
    at_minute(15, begun).await;
    assert_eq!(chat.notes(), [helper.quiet(FIFTEEN)]);
    let said = &chat.app.store.chat_inbox(chat.head).unwrap().waiting[0];
    assert!(said.text.contains("at least 15 minutes"), "{}", said.text);

    at_second(1199, begun).await;
    assert_eq!(chat.told_of_silence(), []);
    let listed = |app: &App| agents::list(app, chat.head).unwrap()[0].quiet_since;
    assert_eq!(listed(&chat.app), None);
    at_minute(20, begun).await;
    let since = listed(&chat.app).unwrap();
    assert!((before..=now_ms()).contains(&since), "{since}");
    assert_eq!(chat.told_of_silence(), [Some(since)]);
    pass(120).await;
    assert_eq!(chat.told_of_silence(), []);
    assert_eq!(chat.notes(), [helper.quiet(FIFTEEN)], "and no third");
}

#[tokio::test(start_paused = true)]
async fn the_kept_note_about_silence_is_read_back() {
    let chat = Chat::new();
    let helper = chat.helper("a) is done");
    pass(6).await;
    let said = &chat.app.store.chat_inbox(chat.head).unwrap().waiting[0];
    let note = HelperNote {
        id: helper.id,
        name: Some("a) is done"),
        state: HelperState::Silent,
    };
    assert_eq!(read_helper_note(&said.text), Some(note), "{}", said.text);
}

#[tokio::test(start_paused = true)]
async fn a_sign_starts_the_time_anew() {
    let (mut chat, begun) = (Chat::new(), Instant::now());
    let helper = chat.helper("count");
    at_minute(4, begun).await;
    helper.spawned.gave_a_sign();
    at_minute(8, begun).await;
    assert_eq!(chat.notes(), []);
    at_minute(10, begun).await;
    assert_eq!(chat.notes(), [helper.quiet(FIVE)]);
    at_minute(22, begun).await;
    assert_eq!(chat.told_of_silence(), []);
    at_minute(25, begun).await;
    assert_eq!(chat.told_of_silence().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn one_that_wakes_and_falls_silent_again_gets_no_note_twice() {
    let mut chat = Chat::new();
    let helper = chat.helper("count");
    pass(6).await;
    assert_eq!(chat.notes(), [helper.quiet(FIVE)]);
    helper.spawned.gave_a_sign();
    assert_eq!(chat.notes(), [], "it is not silent any more");
    pass(6).await;
    assert_eq!(chat.notes(), []);
    pass(10).await;
    assert_eq!(chat.notes(), [helper.quiet(FIFTEEN)]);
    pass(5).await;
    assert!(matches!(chat.told_of_silence()[..], [Some(_)]));
    helper.spawned.gave_a_sign();
    assert_eq!(chat.told_of_silence(), [None], "a sign takes it away");
    assert_eq!(chat.notes(), []);
    assert_eq!(
        agents::list(&chat.app, chat.head).unwrap()[0].quiet_since,
        None
    );
    pass(19).await;
    assert_eq!((chat.notes(), chat.told_of_silence()), (vec![], vec![]));
    pass(2).await;
    assert_eq!(chat.notes(), []);
    assert!(matches!(chat.told_of_silence()[..], [Some(_)]));
}

#[tokio::test(start_paused = true)]
async fn of_a_helper_that_ended_only_its_end_is_noted() {
    let mut chat = Chat::new();
    let mut helper = chat.helper("count");
    pass(14).await;
    assert_eq!(chat.notes(), [helper.quiet(FIVE)]);
    helper.ends(&chat.app);
    pass(30).await;
    assert_eq!(chat.notes(), [About::HelperDone(helper.id)]);
    assert_eq!(chat.told_of_silence(), []);
}

#[tokio::test(start_paused = true)]
async fn nothing_says_that_it_runs_after_its_end_was_told() {
    let mut chat = Chat::new();
    let mut helper = chat.helper("count");
    pass(21).await;
    assert_eq!(chat.told_of_silence().len(), 1);
    helper.ends(&chat.app);
    let (_, last) = chat.events.recv().await.unwrap();
    let Event::AgentUpdated { agent } = &last.event else {
        panic!("{last:?}");
    };
    assert_eq!((agent.status, agent.quiet_since), (AgentStatus::Done, None));
    helper.spawned.gave_a_sign();
    pass(21).await;
    assert_eq!(chat.told_of_silence(), []);
}

#[tokio::test(start_paused = true)]
async fn a_chat_that_watches_its_helper_gets_no_note_and_the_user_is_told_all_the_same() {
    let mut chat = Chat::new();
    let watching = chat.app.claim_turn(Some(chat.head), 1).unwrap();
    let helper = chat.helper("count");
    pass(21).await;
    assert_eq!(chat.notes(), []);
    assert_eq!(chat.told_of_silence().len(), 1);
    drop(watching);
    pass(1).await;
    assert_eq!(chat.notes(), [], "the user knows by now");

    helper.spawned.gave_a_sign();
    let watching = chat.app.claim_turn(Some(chat.head), 1).unwrap();
    pass(7).await;
    assert_eq!(chat.notes(), []);
    drop(watching);
    move_clock(Duration::from_secs(1)).await;
    assert_eq!(chat.notes(), [helper.quiet(FIVE)]);
}

#[tokio::test(start_paused = true)]
async fn a_helper_of_a_reply_from_before_a_clear_is_no_news_to_the_chat() {
    let mut chat = Chat::new();
    let _helper = chat.helper("count");
    let content = NodeContent {
        session_epoch: 1,
        ..Default::default()
    };
    let (after, user) = (Some(chat.reply), Role::User);
    let cleared =
        (chat.app.store).insert_node(chat.project, after, user, NodeStatus::Done, content);
    cleared.unwrap();
    pass(21).await;
    assert_eq!(chat.notes(), []);
    assert_eq!(chat.told_of_silence().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_silent_command_starts_no_reply_and_new_output_is_a_sign() {
    let mut chat = Chat::new();
    let mut running = Running::new(&chat.app, chat.project);
    let (command, file) = chat.command(&mut running, "b1", chat.reply);
    let quiet = |silence| About::Quiet(Runs::Command(command.id), silence);
    chat.told_of_silence();
    pass(4).await;
    std::fs::write(&file, "one line\n").unwrap();
    pass(4).await;
    assert_eq!(chat.notes(), []);
    writes_to(&mut running, "b1", &file, chat.reply);
    pass(2).await;
    assert_eq!(chat.notes(), [quiet(FIVE)]);
    let said = &chat.app.store.chat_inbox(chat.head).unwrap().waiting[0];
    assert!(said.goes_along);
    assert_eq!(
        said.text,
        format!(
            "Command {} (\"Wait for b1\"), which you left running in the background, still runs \
             and has written nothing for at least 5 minutes.",
            command.id
        )
    );
    pass(10).await;
    assert_eq!(chat.notes(), [quiet(FIFTEEN)]);
    pass(5).await;
    let since = shells::running(&chat.app).unwrap()[0].quiet_since;
    assert!(since.is_some());
    assert_eq!(chat.told_of_silence(), [since]);
    let listed = shells::list(&chat.app, chat.head).unwrap();
    assert_eq!(listed[0].quiet_since, since);
    std::fs::write(&file, "").unwrap();
    pass(1).await;
    assert_eq!(chat.told_of_silence(), [None]);
    assert_eq!(chat.notes(), []);
    drop(running);
    pass(30).await;
    assert_eq!(chat.told_of_silence(), []);
}

#[tokio::test(start_paused = true)]
async fn whatever_else_is_told_of_a_quiet_one_says_that_it_is_quiet() {
    let mut chat = Chat::new();
    let mut helper = chat.helper("count");
    let mut running = Running::new(&chat.app, chat.project);
    chat.command(&mut running, "b1", chat.reply);
    pass(21).await;
    let told = chat.told_of_silence();
    assert!(matches!(told[..], [None, Some(_), Some(_)]), "{told:?}");
    helper.reply.content.model = Some("haiku".into());
    let folder = Path::new("/p");
    helper.spawned.follow(&chat.app, &helper.reply, folder);
    let task = "b1".to_owned();
    running.on_line(BackgroundLine::Told { task }, chat.reply, &[], true);
    let told = chat.told_of_silence();
    assert!(matches!(told[..], [Some(_), Some(_)]), "{told:?}");
}

#[tokio::test(start_paused = true)]
async fn a_command_that_is_over_is_not_watched_again() {
    let mut chat = Chat::new();
    let mut running = Running::new(&chat.app, chat.project);
    let (command, file) = chat.command(&mut running, "b1", chat.reply);
    let end = BackgroundLine::Ended {
        task: "b1".into(),
        status: ShellStatus::Done,
        exit_code: Some(0),
        output: None,
    };
    running.on_line(end, chat.reply, &[], true);
    chat.told_of_silence();
    let elsewhere = file.with_extension("other");
    std::fs::write(&elsewhere, "").unwrap();
    writes_to(&mut running, "b1", &elsewhere, chat.reply);
    pass(21).await;
    assert_eq!(chat.told_of_silence(), []);
    assert_eq!(chat.notes(), [About::CommandDone(command.id)]);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_said_of_a_command_whose_output_cannot_be_looked_at() {
    let mut chat = Chat::new();
    let mut running = Running::new(&chat.app, chat.project);
    let (_, file) = chat.command(&mut running, "b1", chat.reply);
    let shell = Some(("toolu_b2".to_owned(), "Wait".to_owned()));
    let task = "b2".to_owned();
    running.on_line(
        BackgroundLine::Started { task, shell },
        chat.reply,
        &[],
        true,
    );
    chat.told_of_silence();
    std::fs::remove_file(&file).unwrap();
    pass(30).await;
    assert_eq!((chat.notes(), chat.told_of_silence()), (vec![], vec![]));
}

#[tokio::test(start_paused = true)]
async fn the_chat_hears_nothing_of_a_silent_command_of_its_helper() {
    let mut chat = Chat::new();
    let helper = chat.helper("count");
    let mut running = Running::new(&chat.app, chat.project);
    chat.command(&mut running, "b1", helper.reply.id);
    chat.told_of_silence();
    for _ in 0..21 {
        pass(1).await;
        helper.spawned.gave_a_sign();
    }
    let all = chat.app.store.windows_with_messages().unwrap();
    assert_eq!(all, Vec::<NodeId>::new());
    assert!(matches!(chat.told_of_silence()[..], [Some(_)]));
}

#[tokio::test(start_paused = true)]
async fn no_time_is_set_when_nothing_runs() {
    let chat = Chat::new();
    assert_eq!(look(&chat.app), None);
    let mut helper = chat.helper("count");
    assert_eq!(look(&chat.app), Some(Instant::now() + FIVE.time()));
    helper.ends(&chat.app);
    assert_eq!(look(&chat.app), None);
}

#[tokio::test(start_paused = true)]
async fn a_restart_takes_the_notes_about_silence_back_and_pauses_nothing_for_them() {
    let chat = Chat::new();
    let _helper = chat.helper("count");
    pass(6).await;
    let store = &chat.app.store;
    let (id, _) = store.waiting_notes(chat.head).unwrap()[0];
    let config = crate::Config {
        socket: chat.dir.path().join("clerse.sock"),
        db_path: chat.dir.path().join("clerse.db"),
        clerse_home: chat.dir.path().into(),
        claude_bin: "claude".into(),
        codex_bin: None,
        find_agy: Arc::new(|| None),
        transcripts_dir: chat.dir.path().into(),
        trash: None,
        agent_tools: None,
    };
    let again = crate::open_store(&config).unwrap();
    let note = again.message(id).unwrap().unwrap().0;
    assert_eq!(note.state, MessageState::Removed);
    assert_eq!(again.chat_inbox(chat.head).unwrap().paused, None);
}
