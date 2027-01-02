use super::*;
use crate::execution::reply as writes;
use clerse_protocol::{NodeStatus, ServerMsg};

mod any_order;

const PIECES: usize = 40 * EVENTS_KEPT;

struct Reply {
    app: Arc<App>,
    node: Node,
    long_at: Vec<(u64, usize)>,
}

impl Reply {
    fn begins(app: &Arc<App>, project: ProjectId, message: NodeId) -> Self {
        let (role, runs) = (clerse_protocol::Role::Assistant, NodeStatus::Streaming);
        let node = (app.store).insert_node(project, Some(message), role, runs, Default::default());
        Self {
            app: app.clone(),
            node: node.unwrap(),
            long_at: vec![],
        }
    }

    fn says(&mut self, piece: &str) {
        writes::push_text(&self.app, &mut self.node, piece.into());
        self.noted();
    }

    fn is_told_whole(&mut self) {
        let node = self.node.clone();
        self.app
            .emit(self.node.project_id, Event::NodeUpdated { node });
        self.noted();
    }

    fn ends(&mut self) {
        self.node.status = NodeStatus::Done;
        self.app.store.save_node(&self.node).unwrap();
        self.is_told_whole();
    }

    fn noted(&mut self) {
        let n = self.app.stands_at().n;
        self.long_at.push((n, self.node.content.text.len()));
    }

    fn was_long_at(&self, n: u64) -> usize {
        let until = self.long_at.iter().take_while(|(at, _)| *at <= n);
        until.last().map_or(0, |(_, long)| *long)
    }
}

async fn resumes(app: &Arc<App>, project: ProjectId) -> Client {
    let mut client = Client::of(app).await;
    client
        .ask(1, "events.resume", json!({"project_id": project}))
        .await;
    assert_eq!(client.next().await, "1", "it is taken");
    client
}

async fn all_taken_in(app: &App) {
    let taken = async {
        while !app.events.is_empty() {
            tokio::task::yield_now().await;
        }
    };
    let taken = tokio::time::timeout(LONG, taken).await;
    taken.expect("the connection takes events in while nobody reads");
}

async fn stands_still(app: &App) {
    app.emit(NO_PROJECT, piece("x".repeat(4 << 20)));
    all_taken_in(app).await;
}

async fn event(client: &mut Client) -> EventMsg {
    let line = tokio::time::timeout(LONG, client.lines.next_line()).await;
    let line = line.expect("in time").unwrap().expect("it is served");
    match serde_json::from_str(&line).unwrap() {
        ServerMsg::Event(event) => *event,
        ServerMsg::Response(r) => panic!("nothing was asked: {r:?}"),
    }
}

#[tokio::test]
async fn a_slow_client_gets_all_of_two_replies_and_lacks_nothing_at_any_number() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, _) = with_chat(&dir);
    let mut client = resumes(&app, project).await;
    stands_still(&app).await;
    let mut replies = [(); 2].map(|()| Reply::begins(&app, project, message));
    for at in 0..PIECES {
        replies[at % 2].says(&format!("{at} "));
        if at % 500 == 499 {
            replies[0].is_told_whole();
        }
        all_taken_in(&app).await;
    }
    for reply in &mut replies {
        reply.ends();
    }
    let mut have = [String::new(), String::new()];
    let (mut lines, mut last, mut ended) = (0, 0, 0);
    while ended < 2 {
        let event = event(&mut client).await;
        lines += 1;
        let n = event.n.unwrap();
        assert!(n > last, "{n} after {last}");
        last = n;
        let its = |id| replies.iter().position(|r| r.node.id == id);
        match event.event {
            Event::AssistantDelta {
                node_id,
                text,
                offset,
            } => {
                let Some(its) = its(node_id) else { continue };
                let had = have[its].len() - offset.unwrap() as usize;
                have[its].push_str(text.get(had..).unwrap_or_default());
            }
            Event::NodeUpdated { node } => {
                ended += usize::from(node.status == NodeStatus::Done);
                have[its(node.id).unwrap()] = node.content.text;
            }
            other => panic!("{other:?}"),
        }
        for (have, reply) in have.iter().zip(&replies) {
            assert!(have.len() >= reply.was_long_at(n), "something lacks at {n}");
        }
    }
    for (have, reply) in have.iter().zip(&replies) {
        assert_eq!(*have, reply.node.content.text);
    }
    assert!(lines < EVENTS_KEPT, "{lines} lines");
}

#[tokio::test]
async fn a_slow_client_is_cut_when_too_much_waits_that_is_no_text() {
    let dir = tempfile::tempdir().unwrap();
    let (app, client, serving) = served(&dir);
    let (rd, wr) = client.into_split();
    let lines = BufReader::new(rd).lines();
    let mut client = Client { lines, wr };
    assert_eq!(client.next().await, "0");
    client.ask(1, "events.resume", json!({})).await;
    assert_eq!(client.next().await, "1", "it is taken");
    stands_still(&app).await;
    for node_id in 0..EVENTS_KEPT as i64 {
        app.emit(NO_PROJECT, Event::NodeDeleted { node_id });
        all_taken_in(&app).await;
        assert!(!serving.is_finished(), "{node_id} wait");
    }
    app.emit(NO_PROJECT, Event::NodeDeleted { node_id: -1 });
    tokio::time::timeout(LONG, serving).await.unwrap().unwrap();
    assert_eq!(app.events.receiver_count(), 0, "nothing is held for it");
}

#[tokio::test]
async fn a_connection_ends_when_text_that_was_left_out_of_it_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, _) = with_chat(&dir);
    let mut client = resumes(&app, project).await;
    stands_still(&app).await;
    let mut reply = Reply::begins(&app, project, message);
    for _ in 0..EVENTS_KEPT {
        reply.says("word ");
        all_taken_in(&app).await;
    }
    app.emit(project, Event::NodeDeleted { node_id: -1 });
    all_taken_in(&app).await;
    let db = rusqlite::Connection::open(dir.path().join("clerse.db")).unwrap();
    db.execute_batch("ALTER TABLE nodes RENAME TO away")
        .unwrap();
    let mut line = async || tokio::time::timeout(LONG, client.lines.next_line()).await;
    while let Some(line) = line().await.expect("in time").unwrap() {
        assert!(!line.contains("node_deleted"), "something lacks before it");
    }
}

#[tokio::test]
async fn what_was_left_out_of_a_reply_that_is_deleted_by_then_is_not_told() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, _) = with_chat(&dir);
    let mut client = resumes(&app, project).await;
    stands_still(&app).await;
    let mut reply = Reply::begins(&app, project, message);
    for _ in 0..PIECES {
        reply.says("word ");
        all_taken_in(&app).await;
    }
    let node_id = reply.node.id;
    reply.ends();
    app.store.soft_delete_node(node_id).unwrap();
    app.emit(project, Event::NodeDeleted { node_id });
    loop {
        match event(&mut client).await.event {
            Event::AssistantDelta { .. } => {}
            Event::NodeDeleted { node_id: gone } => break assert_eq!(gone, node_id),
            other => panic!("it stands no more: {other:?}"),
        }
    }
}

#[tokio::test]
async fn text_left_out_of_a_side_question_comes_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, _, reply) = with_chat(&dir);
    let aside = (app.store)
        .insert_aside(project, Some(reply), None, "why")
        .unwrap();
    let mut client = resumes(&app, project).await;
    stands_still(&app).await;
    let mut text = String::new();
    for at in 0..PIECES {
        let piece = format!("{at} ");
        let offset = Some(text.len() as u32);
        text += &piece;
        app.store.append_live_aside(aside.id, &piece, &text);
        let event = Event::AsideDelta {
            aside_id: aside.id,
            text: piece,
            offset,
        };
        app.emit(project, event);
        all_taken_in(&app).await;
    }
    loop {
        match event(&mut client).await.event {
            Event::AssistantDelta { .. } | Event::AsideDelta { .. } => {}
            Event::AsideUpdated { aside } => break assert_eq!(aside.content.text, text),
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn text_that_comes_while_a_call_is_carried_out_cuts_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, _) = with_chat(&dir);
    let mut client = resumes(&app, project).await;
    let held = hold(&app);
    client
        .ask(2, "collection.add", json!({"name": "Work"}))
        .await;
    let mut reply = Reply::begins(&app, project, message);
    for _ in 0..PIECES {
        reply.says("word ");
        all_taken_in(&app).await;
    }
    drop(held);
    while client.next().await != "2" {}
    reply.ends();
    let text = loop {
        if let Event::NodeUpdated { node } = event(&mut client).await.event
            && node.status == NodeStatus::Done
        {
            break node.content.text;
        }
    };
    assert_eq!(text, "word ".repeat(PIECES));
}

#[tokio::test]
async fn a_reply_that_still_runs_comes_with_its_text_so_far_also_after_an_orderly_end() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, _) = with_chat(&dir);
    let mut reply = Reply::begins(&app, project, message);
    reply.says("before ");
    let here = app.stands_at();
    reply.says("after");
    let told = || {
        let asked = crate::features::missed::Asked {
            project_id: None,
            common: None,
            projects: vec![clerse_protocol::ReadUpTo {
                project_id: project,
                after: here.clone(),
            }],
        };
        let (_, events) = crate::features::missed::since(&app, asked).unwrap();
        let text = |e: EventMsg| match e.event {
            Event::NodeUpdated { node } => (node.id, node.content.text, e.n),
            other => panic!("{other:?}"),
        };
        events.into_iter().map(text).collect::<Vec<_>>()
    };
    let n = app.stands_at().n;
    let whole = [(reply.node.id, "before after".to_owned(), Some(n))];
    assert_eq!(told(), whole, "while it runs");
    app.numbers().end(&app.store).unwrap();
    let rows = app.store.changed_since(project, here.n, 9).unwrap();
    let its = crate::data::store::Thing::of(crate::data::store::Kind::Node, reply.node.id);
    assert_eq!(rows, [(its, n)], "for the next run");
}

#[tokio::test]
async fn what_waits_from_before_goes_to_the_old_canvas_and_what_comes_after_to_the_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let (app, old, ..) = with_chat(&dir);
    let new = app.store.add_project("/p/new", "new").unwrap().id;
    let mut rx = Some(app.events.subscribe());
    for (canvas, node_id) in [(old, 1), (new, 2)] {
        app.emit(canvas, Event::NodeDeleted { node_id });
    }
    let at = app.stands_at().n;
    for (canvas, node_id) in [(old, 3), (new, 4)] {
        app.emit(canvas, Event::NodeDeleted { node_id });
    }
    let gone = |event: &EventMsg| match event.event {
        Event::NodeDeleted { node_id } => node_id,
        ref other => panic!("{other:?}"),
    };
    let mut slow = Slow::default();
    let before = slow.before(rx.as_mut(), &app, at, Some(old));
    let before = before.ok().expect("little waits");
    assert_eq!(before.iter().map(|e| gone(e)).collect::<Vec<_>>(), [1]);
    match slow.next(&mut rx, &app, Some(new)).await {
        Next::Event(event) => assert_eq!(gone(&event), 4),
        Next::Missed(_) | Next::Closed => panic!("it waits"),
    }
}

#[tokio::test]
async fn each_answered_permission_tells_the_reply_with_the_answer_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _, reply) = with_chat(&dir);
    let mut node = app.store.get_node(reply).unwrap().unwrap();
    let tool = json!({"id": "call", "name": "Bash", "kind": "command", "input": {}});
    node.content
        .tools
        .push(serde_json::from_value(tool).unwrap());
    assert!(writes::ask_tool(&app, &mut node, "call"));
    let mut events = app.events.subscribe();
    let allowed = clerse_protocol::PermissionOutcome::Allowed;
    let answer = permissions::PermUpdate {
        tool_use_id: "call".into(),
        outcome: allowed,
        resolved_at: now_ms(),
        message: None,
        answers: None,
    };
    assert!(writes::answer_tool(&app, &mut node, &answer));
    let (_, told) = events.try_recv().expect("it is told");
    let Event::NodeUpdated { node } = &told.event else {
        panic!("{told:?}");
    };
    let permission = node.content.tools[0].permission.as_ref().unwrap();
    assert_eq!(permission.outcome, allowed);
}
