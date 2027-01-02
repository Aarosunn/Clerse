use super::*;
use crate::data::store::Store;

const KEY: &str = "0123456789abcdef";
const APP: &str = "5f0c00000000000000000000000000e1";
const ID: u64 = 3_921_740_012_345_678;

struct Line {
    lines: tokio::io::Lines<BufReader<OwnedReadHalf>>,
    wr: OwnedWriteHalf,
}

impl Line {
    async fn of(app: &Arc<App>) -> Line {
        let (ours, theirs) = UnixStream::pair().unwrap();
        app.spawn(serve(app.clone(), theirs));
        let (rd, wr) = ours.into_split();
        let lines = BufReader::new(rd).lines();
        let mut line = Line { lines, wr };
        let first = json!({"id": 0, "method": "daemon.version",
            "params": {"key": KEY, "client": APP}});
        line.say(&first).await;
        line
    }

    async fn opened(app: &Arc<App>) -> Line {
        let mut line = Line::of(app).await;
        assert!(line.hears().await["result"]["pid"].is_u64());
        line
    }

    async fn say(&mut self, asked: &Value) {
        let line = format!("{asked}\n");
        self.wr.write_all(line.as_bytes()).await.unwrap();
    }

    async fn hears(&mut self) -> Value {
        let line = tokio::time::timeout(LONG, self.lines.next_line()).await;
        let line = line.expect("in time").unwrap().expect("it is served");
        serde_json::from_str(&line).unwrap()
    }

    async fn has_read_all(&mut self) {
        self.say(&json!({"id": 2, "method": "aside.cancel", "params": {"aside_id": 99}}))
            .await;
        assert_eq!(self.hears().await["id"], 2);
    }

    async fn answer_to(&mut self, id: u64) -> Value {
        loop {
            let said = self.hears().await;
            if said["id"] == id {
                return said;
            }
        }
    }

    async fn is_closed(&mut self) {
        let end = async { while let Ok(Some(_)) = self.lines.next_line().await {} };
        tokio::time::timeout(LONG, end).await.expect("it is closed");
    }
}

fn app(dir: &tempfile::TempDir) -> Arc<App> {
    let store = Store::open(&dir.path().join("clerse.db")).unwrap();
    Arc::new(App {
        window_key: Some(KEY.into()),
        ..Arc::into_inner(App::for_test(store)).unwrap()
    })
}

fn once(app: &App, method: &str, params: Value) -> Value {
    json!({"id": ID, "once": {"since": app.stands_at()}, "method": method, "params": params})
}

fn kept_from_going_on(app: &Arc<App>, asked: &Value) -> Claim {
    let ask = Ask::new(
        serde_json::from_value(asked.clone()).unwrap(),
        &asked.to_string(),
    );
    let claim = take_up(app, &ask);
    assert!(matches!(claim, Claim::Mine(_)));
    claim
}

async fn serves_nobody(app: &App) {
    for _ in 0..10_000 {
        if app.events.receiver_count() == 0 {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the broken line is still served");
}

fn is_added(app: &App) -> bool {
    let all = app.store.list_collections().unwrap();
    all.iter().any(|c| c.name == "Work")
}

#[tokio::test(start_paused = true)]
async fn a_new_connection_is_answered_after_the_begun_request_of_the_older_one_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let add = once(&app, "collection.add", json!({"name": "Work"}));
    let mut older = Line::opened(&app).await;
    let gate = kept_from_going_on(&app, &add);
    older.say(&add).await;
    older.has_read_all().await;
    let mut newer = Line::of(&app).await;
    older.is_closed().await;
    let early = tokio::time::timeout(Duration::from_secs(1), newer.lines.next_line()).await;
    assert!(
        early.is_err(),
        "answered while the older one's request is not finished"
    );
    drop(gate);
    assert!(newer.hears().await["result"]["pid"].is_u64());
    assert!(is_added(&app));
}

#[tokio::test(start_paused = true)]
async fn what_a_line_had_begun_when_it_broke_is_waited_for_too() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let add = once(&app, "collection.add", json!({"name": "Work"}));
    let mut older = Line::opened(&app).await;
    let gate = kept_from_going_on(&app, &add);
    older.say(&add).await;
    older.has_read_all().await;
    let ahead = json!({"id": 3, "method": "aside.cancel", "params": {"aside_id": 99}});
    older.say(&ahead).await;
    drop(older);
    serves_nobody(&app).await;
    let mut newer = Line::of(&app).await;
    let early = tokio::time::timeout(Duration::from_secs(1), newer.lines.next_line()).await;
    assert!(
        early.is_err(),
        "answered while the older one's request is not finished"
    );
    drop(gate);
    assert!(newer.hears().await["result"]["pid"].is_u64());
    assert!(is_added(&app));
}

#[tokio::test(start_paused = true)]
async fn a_begun_request_that_stands_still_holds_up_the_new_connection_for_a_short_time_only() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let add = once(&app, "collection.add", json!({"name": "Work"}));
    let mut older = Line::opened(&app).await;
    let gate = kept_from_going_on(&app, &add);
    older.say(&add).await;
    older.has_read_all().await;
    let since = tokio::time::Instant::now();
    let mut newer = Line::of(&app).await;
    assert!(newer.hears().await["result"]["pid"].is_u64());
    let waited = since.elapsed();
    let short = Duration::from_secs(1)..Duration::from_secs(5);
    assert!(short.contains(&waited), "{waited:?}");
    newer
        .say(&json!({"id": 3, "method": "project.list", "params": {}}))
        .await;
    assert_eq!(newer.hears().await["id"], 3);
    let mut newest = Line::of(&app).await;
    let since = tokio::time::Instant::now();
    assert!(newest.hears().await["result"]["pid"].is_u64());
    assert_eq!(since.elapsed(), Duration::ZERO, "it held up one only");
    assert!(!is_added(&app));
    drop(gate);
    newest.say(&add).await;
    assert_eq!(newest.answer_to(ID).await["again"], true);
    assert!(is_added(&app), "it is not cut off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_that_was_begun_is_finished_though_a_new_connection_opens() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let (project, message, reply) = chat_in(&app);
    let slot = app.claim_turn(Some(message), 1).unwrap();
    slot.writes(reply);
    let stop = once(&app, "turn.cancel", json!({"node_id": reply}));
    let mut older = Line::opened(&app).await;
    let held = hold(&app);
    let slow = json!({"id": 1, "method": "project.update",
        "params": {"project_id": project, "state": "archived"}});
    older.say(&slow).await;
    let before_it = json!({"id": 2, "method": "settings.set",
        "params": {"scope": "global", "key": "not_begun", "value": 1}});
    older.say(&before_it).await;
    older.say(&stop).await;
    let stopped = tokio::time::timeout(LONG, slot.cancel.notified()).await;
    stopped.expect("at once");
    let mut newer = Line::of(&app).await;
    older.is_closed().await;
    drop(held);
    assert!(newer.hears().await["result"]["pid"].is_u64());
    newer.say(&stop).await;
    let said = newer.answer_to(ID).await;
    assert_eq!((&said["again"], said.get("error")), (&json!(true), None));
    let kept = app.store.get_setting("global", "not_begun").unwrap();
    assert_eq!(kept, None, "what was only read is dropped");
}
