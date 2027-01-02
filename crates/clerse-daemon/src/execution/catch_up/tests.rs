use super::*;
use crate::data::store::{AccountRow, Store};
use clerse_protocol::{NodeContent, NodeStatus, Role};
use serde_json::{Value, json};
use std::fmt::Write as _;

const SESSION: &str = "11111111-1111-4111-8111-111111111111";
const FOLDER: &str = "/tmp/clerse-catch-up";
const ALL_READ: Option<Caught> = Some(Caught::Added {
    something_missing: false,
});

type Told = Vec<(&'static str, Node)>;

struct Chat {
    app: std::sync::Arc<App>,
    dir: tempfile::TempDir,
    project: Project,
    reply: NodeId,
    rows: String,
}

fn row(by: &str, uuid: &str, parent: Option<&str>, message: &Value) -> String {
    let row = json!({"type": message["role"], "uuid": uuid, "parentUuid": parent,
        "sessionId": SESSION, "timestamp": "2026-12-25T10:00:00.000Z", "entrypoint": by,
        "message": message});
    format!("{row}\n")
}

fn asks(text: &str) -> Value {
    json!({"role": "user", "content": text})
}

fn says(id: &str, text: &str) -> Value {
    json!({"role": "assistant", "id": id, "model": "m", "content": [{"type": "text", "text": text}]})
}

impl Chat {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::for_test(Store::open(&dir.path().join("a.db")).unwrap());
        let projects = dir.path().canonicalize().unwrap().join("projects");
        std::sync::Arc::get_mut(&mut app).unwrap().transcripts_dir = projects.clone();
        std::fs::create_dir_all(projects.join(transcripts::cwd_key(FOLDER))).unwrap();
        let project = app.store.add_project(FOLDER, "p").unwrap();
        let node = |parent, role, content| {
            let done = NodeStatus::Done;
            (app.store
                .insert_node(project.id, parent, role, done, content))
            .unwrap()
        };
        let content = NodeContent {
            repos: Some(vec![FOLDER.into()]),
            ..Default::default()
        };
        let message = node(None, Role::User, content).id;
        let mut reply = node(Some(message), Role::Assistant, NodeContent::default());
        reply.claude_session_id = Some(SESSION.into());
        app.store.save_node(&reply).unwrap();
        app.store.set_resume_point(reply.id, "a1").unwrap();
        let rows = row("clerse", "q1", None, &asks("one"))
            + &row("clerse", "a1", Some("q1"), &says("m1", "1"));
        Self {
            app,
            dir,
            project,
            reply: reply.id,
            rows,
        }
    }

    fn catches_up(&self, last: NodeId) -> (Option<(NodeId, Caught)>, Told) {
        let folder = transcripts::cwd_key(FOLDER);
        let folder = self.dir.path().join("projects").join(folder);
        std::fs::write(folder.join(format!("{SESSION}.jsonl")), &self.rows).unwrap();
        let mut events = self.app.events.subscribe();
        let caught = catch_up(&self.app, &self.project, &self.node(last));
        let mut told = vec![];
        while let Ok((_, msg)) = events.try_recv() {
            told.push(match &msg.event {
                Event::NodeCreated { node } => ("created", node.clone()),
                Event::NodeUpdated { node } => ("updated", node.clone()),
                other => panic!("{other:?}"),
            });
        }
        (caught, told)
    }

    fn node(&self, id: NodeId) -> Node {
        self.app.store.get_node(id).unwrap().unwrap()
    }
}

#[test]
fn what_is_new_is_told_in_order_and_has_the_repos_of_the_old_end() {
    let mut chat = Chat::new();
    assert_eq!(chat.catches_up(chat.reply), (None, vec![]));
    chat.rows += &row("cli", "q2", Some("a1"), &asks("two"));
    chat.rows += &row("cli", "a2", Some("q2"), &says("m2", "2"));
    let (caught, told) = chat.catches_up(chat.reply);
    let [("created", message), ("created", reply)] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!(message.parent_id, Some(chat.reply));
    assert_eq!(message.content.text, "two");
    assert_eq!(message.content.repos, Some(vec![FOLDER.to_owned()]));
    assert_eq!(reply.parent_id, Some(message.id));
    assert_eq!(reply.content.text, "2");
    assert_eq!(caught, ALL_READ.map(|all| (reply.id, all)));
    assert_eq!(chat.catches_up(reply.id), (None, vec![]));
}

#[test]
fn a_reply_that_went_on_in_the_terminal_grows_where_it_stands() {
    let mut chat = Chat::new();
    chat.rows += &row("cli", "q2", Some("a1"), &asks("two"));
    chat.rows += &row("cli", "a2", Some("q2"), &says("m2", "first"));
    let (Some((end, _)), _) = chat.catches_up(chat.reply) else {
        panic!("two messages are new");
    };
    chat.rows += &row("cli", "a3", Some("a2"), &says("m2", "second"));
    let (caught, told) = chat.catches_up(end);
    let [("updated", reply)] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!(caught, ALL_READ.map(|all| (end, all)));
    assert_eq!(reply.id, end);
    assert!(reply.content.text.contains("second"), "{reply:?}");
}

#[test]
fn a_line_that_cannot_be_read_is_noted_with_and_without_new_messages() {
    let mut chat = Chat::new();
    writeln!(chat.rows, r#"{{"type":"user","entrypoint":"cli","mess"#).unwrap();
    let (caught, told) = chat.catches_up(chat.reply);
    assert_eq!((caught, told), (Some((chat.reply, Caught::Unread)), vec![]));
    assert!(Caught::Unread.fits_its_process(), "nothing was added");

    chat.rows += &row("cli", "q2", Some("a1"), &asks("two"));
    chat.rows += &row("cli", "a2", Some("q2"), &says("m2", "2"));
    let (caught, told) = chat.catches_up(chat.reply);
    assert_eq!(told.len(), 2);
    let caught = caught.unwrap().1;
    assert_eq!(caught.note(), Some(SessionNote::Unread));
    assert!(!caught.fits_its_process());
}

#[test]
fn only_words_of_the_terminal_beside_our_last_message_are_a_rewind() {
    for (by, rewound) in [("cli", true), ("clerse", false)] {
        let mut chat = Chat::new();
        chat.rows = row("clerse", "q0", None, &asks("zero"))
            + &row("clerse", "a0", Some("q0"), &says("m0", "0"))
            + &row("clerse", "q1", Some("a0"), &asks("one"))
            + &row("clerse", "a1", Some("q1"), &says("m1", "1"))
            + &row(by, "q2", Some("a0"), &asks("not one"))
            + &row(by, "a2", Some("q2"), &says("m2", "2"));
        let (caught, told) = chat.catches_up(chat.reply);
        assert_eq!(caught, rewound.then_some((chat.reply, Caught::Rewound)));
        assert_eq!(told, []);
    }
}

#[test]
fn the_session_of_another_cli_is_not_looked_for() {
    let mut chat = Chat::new();
    let codex = AccountRow {
        id: 0,
        driver: Driver::Codex,
        name: "c".into(),
        bin: None,
        config_dir: None,
    };
    let account_id = chat.app.store.add_account(&codex).unwrap();
    let node = |id| Node {
        account_id,
        ..chat.node(id)
    };
    let last = node(chat.reply);
    chat.rows += &row("cli", "q2", Some("a1"), &asks("two"));
    chat.rows += &row("cli", "a2", Some("q2"), &says("m2", "2"));
    chat.catches_up(chat.reply).0.expect("it is there");
    assert_eq!(catch_up(&chat.app, &chat.project, &last), None);
}

#[test]
fn a_session_without_a_file_is_gone_and_one_without_a_real_id_is_not_looked_for() {
    let chat = Chat::new();
    let gone = catch_up(&chat.app, &chat.project, &chat.node(chat.reply));
    assert_eq!(gone, Some((chat.reply, Caught::Gone)));
    assert_eq!(Caught::Gone.note(), None);
    assert!(!Caught::Gone.fits_its_process());

    let mut reply = chat.node(chat.reply);
    reply.claude_session_id = Some("no-uuid".into());
    chat.app.store.save_node(&reply).unwrap();
    assert_eq!(catch_up(&chat.app, &chat.project, &reply), None);
}

#[tokio::test]
async fn the_log_of_a_look_for_more_that_died_has_the_replys_number_and_no_words() {
    let chat = Chat::new();
    let reply = chat.reply;
    crate::log::take_said();
    assert!(may_hold_more_by(&chat.app, reply, |_| panic!("cut inside quokka")).await);
    let line = format!(
        "clerse-daemon: what was added after node {reply} is not known: the task that reads the \
         session died"
    );
    assert_eq!(crate::log::take_said(), [line]);

    let closed = |_: &SessionFile| Err(io::Error::other("the drive is gone"));
    assert!(may_hold_more_by(&chat.app, reply, closed).await);
    let line =
        format!("clerse-daemon: what was added after node {reply} is not known: the drive is gone");
    assert_eq!(crate::log::take_said(), [line]);
}
