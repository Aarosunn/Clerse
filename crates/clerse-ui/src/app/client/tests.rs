use super::*;
use clerse_protocol::{Event, PROTOCOL, Response, Work};
use std::io::{BufRead, Write};
use std::os::unix::net::UnixListener;
use std::sync::mpsc;

/// `script` run as the daemon; `$NOTE` is where it says what it does.
fn script(dir: &Path, script: &str) -> Started {
    let note = dir.join("note");
    let log = dir.join("daemon.log");
    Started {
        child: Some(
            Command::new("sh")
                .args(["-c", script])
                .env("NOTE", &note)
                .stderr(open_log(&log).unwrap())
                .spawn()
                .unwrap(),
        ),
        since: Instant::now(),
        note,
        log,
    }
}

/// `finder`'s tries until `is` says that what it finds is what the test waits for.
fn until(
    finder: &mut Finder,
    socket: &Path,
    is: impl Fn(&Result<(), NoDaemon>) -> bool,
) -> Result<(), NoDaemon> {
    let give_up = Instant::now() + Duration::from_secs(30);
    loop {
        let found = (finder.find_with(socket, None, |_| panic!("started unasked"))).map(|_| ());
        if is(&found) {
            return found;
        }
        assert!(Instant::now() < give_up, "{found:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn work(turns: u32) -> Work {
    Work {
        turns,
        ..Default::default()
    }
}

/// A daemon of protocol `protocol` (None: v0.1.0's, which knows neither call) with `turns`
/// running, served until it is told to stop. Every call it gets goes to `calls`.
fn fake_daemon(socket: &Path, protocol: Option<u32>, turns: u32, calls: mpsc::Sender<Call>) {
    fake_daemon_then(socket, protocol, turns, calls, || {});
}

/// `then`: what happens once it no longer listens, before it is over.
fn fake_daemon_then(
    socket: &Path,
    protocol: Option<u32>,
    turns: u32,
    calls: mpsc::Sender<Call>,
    then: impl FnOnce() + Send + 'static,
) {
    fake_daemon_with(socket, protocol, turns, calls, then, None, false);
}

/// `aside`: what it put aside, for its first answer. `replaced`: its program was.
fn fake_daemon_with(
    socket: &Path,
    protocol: Option<u32>,
    turns: u32,
    calls: mpsc::Sender<Call>,
    then: impl FnOnce() + Send + 'static,
    mut aside: Option<String>,
    replaced: bool,
) {
    let listener = UnixListener::bind(socket).unwrap();
    let path = socket.to_owned();
    let mut then = Some(then);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                let Ok(line) = line else { break };
                let req: Request = serde_json::from_str(&line).unwrap();
                let _ = calls.send(req.call.clone());
                let error = |code| Outcome::Error(RpcError::new(code, "no"));
                let stops = matches!(req.call, Call::DaemonStop { force } if force || turns == 0);
                let outcome = match (protocol, req.call) {
                    (None, _) => error(ErrorCode::BadRequest),
                    (Some(protocol), Call::DaemonVersion {}) => {
                        let v = DaemonVersion {
                            version: env!("CARGO_PKG_VERSION").into(),
                            protocol,
                            started_at: 1,
                            work: work(turns),
                            put_aside: aside.take(),
                            replaced,
                        };
                        Outcome::Result(serde_json::to_value(v).unwrap())
                    }
                    _ if stops => Outcome::Result(serde_json::Value::Null),
                    _ => error(ErrorCode::Busy),
                };
                let answer = encode(&Response {
                    id: req.id,
                    outcome,
                });
                stream.write_all(answer.as_bytes()).unwrap();
                if stops {
                    std::fs::remove_file(&path).unwrap();
                    (then.take().unwrap())();
                    return;
                }
            }
        }
    });
}

/// Look for a daemon where `fake_daemon(protocol, turns)` runs; `started` is the protocol of
/// the one the app starts. Returns what was found and every call the daemons got.
fn found(
    protocol: Option<u32>,
    turns: u32,
    restart: bool,
    started: u32,
) -> (Result<(), NoDaemon>, Vec<Call>) {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("s.sock");
    let (tx, calls) = mpsc::channel();
    fake_daemon(&socket, protocol, turns, tx.clone());
    let start = |socket: &Path| {
        fake_daemon(socket, Some(started), 0, tx.clone());
        Ok(script(dir.path(), "exit 0"))
    };
    let pressed = restart.then_some(Press::RestartNow);
    let found = Finder::default().find_with(&socket, pressed, start);
    let found = found.map(|_| ());
    (found, calls.try_iter().collect())
}

const VERSION: Call = Call::DaemonVersion {};
const OLD: Option<u32> = Some(PROTOCOL - 1);

fn stop(force: bool) -> Call {
    Call::DaemonStop { force }
}

#[test]
fn only_an_older_daemon_is_stopped_and_only_when_idle_or_told_to() {
    let busy = NoDaemon::Old {
        work: work(2),
        restarting: false,
    };
    let same = Some(PROTOCOL);
    assert_eq!(found(same, 2, true, PROTOCOL), (Ok(()), vec![VERSION]));
    let newer = found(Some(PROTOCOL + 1), 0, true, PROTOCOL);
    assert_eq!(
        newer,
        (Err(NoDaemon::Newer { replaced: false }), vec![VERSION])
    );
    let first = found(None, 0, true, PROTOCOL);
    assert_eq!(first, (Err(NoDaemon::BeforeVersions), vec![VERSION]));
    assert_eq!(
        found(OLD, 2, false, PROTOCOL),
        (Err(busy), vec![VERSION, stop(false)])
    );
    for (turns, restart) in [(0, false), (2, true)] {
        assert_eq!(
            found(OLD, turns, restart, PROTOCOL),
            (Ok(()), vec![VERSION, stop(restart), VERSION])
        );
    }
}

/// The daemon says it once; the app until the user goes on.
#[test]
fn data_that_was_put_aside_is_told_until_the_user_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("s.sock");
    let (calls, _got) = mpsc::channel();
    let kept = "/data/canvas.db.old".to_owned();
    fake_daemon_with(
        &socket,
        Some(PROTOCOL),
        0,
        calls,
        || {},
        Some(kept.clone()),
        false,
    );
    let mut finder = Finder::default();
    let mut find =
        |pressed| (finder.find_with(&socket, pressed, |_| panic!("one runs"))).map(|_| ());
    let told = Err(NoDaemon::PutAside(kept));
    assert_eq!((find(None), find(None)), (told.clone(), told.clone()));
    assert_eq!(
        find(Some(Press::TryAgain)),
        told,
        "pressed before it was said"
    );
    assert_eq!(find(Some(Press::GoOn)), Ok(()));
}

/// Two builds of one release: the new app does not go on with the old daemon. A window that
/// worked with it does, or a lost connection would end what runs.
#[test]
fn a_daemon_whose_program_was_replaced_is_stopped_by_an_app_that_starts() {
    for connected in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("s.sock");
        let (tx, calls) = mpsc::channel();
        fake_daemon_with(&socket, Some(PROTOCOL), 0, tx.clone(), || {}, None, true);
        let start = |socket: &Path| {
            fake_daemon(socket, Some(PROTOCOL), 0, tx.clone());
            Ok(script(dir.path(), "exit 0"))
        };
        let mut finder = Finder {
            connected,
            ..Finder::default()
        };
        assert!(finder.find_with(&socket, None, start).is_ok());
        let stopped = [VERSION, stop(false), VERSION];
        let asked: Vec<Call> = calls.try_iter().collect();
        assert_eq!(asked, stopped[..if connected { 1 } else { 3 }]);
    }
}

/// An installation whose daemon is older than its app: said, not restarted forever.
#[test]
fn an_older_daemon_of_our_own_is_not_stopped_again() {
    let (found, calls) = found(OLD, 0, false, PROTOCOL - 1);
    assert!(matches!(&found, Err(NoDaemon::Down(why)) if why.contains("install Clerse again")));
    assert_eq!(calls, [VERSION, stop(false), VERSION]);
}

#[test]
fn a_daemon_that_refuses_to_start_gives_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().join("data"); // made by `open_log`
    let start_error = |run: &str| {
        let find =
            Finder::default().find_with(&dir.join("s.sock"), None, |_| Ok(script(&dir, run)));
        match find.map(|_| ()) {
            Err(NoDaemon::Down(why)) => why,
            other => panic!("{other:?}"),
        }
    };
    let refused = "echo 'this data was upgraded' >$NOTE; exit 1";
    assert_eq!(start_error(refused), "this data was upgraded");
    // Not its own decision: what it was doing is no reason. Where to look.
    let said = start_error("echo 'Copying' >$NOTE; exit 101");
    assert!(said.contains("exit status: 101"), "{said}");
    assert!(said.contains("daemon.log"), "{said}");
    assert!(start_error("exit 1").contains("daemon.log"));
    assert!(!dir.join("note").exists());

    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("daemon.log")), 0o600);
}

/// A start that copies a large database: said while it lasts, then its reason, which stays until
/// the user has it tried again.
#[test]
fn a_slow_start_is_told_then_its_failure_and_the_next_one_only_when_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("s.sock");
    let gate = dir.path().join("gate");
    assert!(
        Command::new("mkfifo")
            .arg(&gate)
            .status()
            .unwrap()
            .success()
    );
    let slow = "echo Copying >$NOTE; read x <gate; echo 'the disk is full' >$NOTE; exit 1";
    let mut finder = Finder {
        start_wait: Duration::ZERO,
        ..Finder::default()
    };
    let first = finder.find_with(&socket, None, |_| {
        let run = format!("cd '{}'; {slow}", dir.path().display());
        Ok(script(dir.path(), &run))
    });
    assert!(matches!(first.map(|_| ()), Err(NoDaemon::Starting(_))));
    let copies = Err(NoDaemon::Starting(Some("Copying".into())));
    until(&mut finder, &socket, |f| *f == copies).unwrap_err();
    std::fs::write(&gate, "go\n").unwrap();
    let full = Err(NoDaemon::Down("the disk is full".into()));
    until(&mut finder, &socket, |f| *f == full).unwrap_err();
    until(&mut finder, &socket, |f| *f == full).unwrap_err();

    let (tx, _calls) = mpsc::channel();
    let again = finder.find_with(&socket, Some(Press::TryAgain), |socket| {
        fake_daemon(socket, Some(PROTOCOL), 0, tx.clone());
        Ok(script(dir.path(), "exit 0"))
    });
    assert_eq!(again.map(|_| ()), Ok(()));
}

/// "Try again" was pressed for another reason than an old daemon's work: that goes on.
#[test]
fn only_restart_now_ends_what_runs() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("s.sock");
    let (tx, calls) = mpsc::channel();
    fake_daemon(&socket, OLD, 1, tx);
    let mut finder = Finder::default();
    let mut press = |button| {
        let found = finder.find_with(&socket, Some(button), |_| Err("no".into()));
        found.map(|_| ())
    };
    // Also right after a try that found the old one: the press may be older than that.
    for _ in 0..2 {
        assert!(matches!(press(Press::TryAgain), Err(NoDaemon::Old { .. })));
    }
    let down = Err(NoDaemon::Down("no".into()));
    assert_eq!(press(Press::RestartNow), down, "it was ended");
    let calls: Vec<_> = calls.try_iter().collect();
    assert_eq!(
        calls,
        [
            VERSION,
            stop(false),
            VERSION,
            stop(false),
            VERSION,
            stop(true)
        ]
    );
}

/// Another updated app was faster: its daemon listens before the old one is over.
#[test]
fn the_daemon_that_took_over_is_not_taken_for_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("s.sock");
    let (tx, calls) = mpsc::channel();
    let next = (socket.clone(), tx.clone());
    fake_daemon_then(&socket, OLD, 0, tx, move || {
        fake_daemon(&next.0, Some(PROTOCOL), 0, next.1);
    });
    let found = Finder::default().find_with(&socket, None, |_| panic!("one runs"));
    assert_eq!(found.map(|_| ()), Ok(()));
    let calls: Vec<_> = calls.try_iter().collect();
    assert_eq!(calls, [VERSION, stop(false), VERSION]);
}

/// Found by an app that has worked with a daemon, a newer one means that its window is old;
/// else that an older version was installed.
#[test]
fn a_newer_daemon_means_an_old_window_or_an_old_installation() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, _calls) = mpsc::channel();
    let [ours, newer] = ["ours", "newer"].map(|n| dir.path().join(n));
    fake_daemon(&ours, Some(PROTOCOL), 0, tx.clone());
    fake_daemon(&newer, Some(PROTOCOL + 1), 0, tx);
    let mut finder = Finder::default();
    let mut find = |socket: &Path| {
        let found = finder.find_with(socket, None, |_| panic!("one runs"));
        found.map(|_| ())
    };
    assert_eq!(find(&newer), Err(NoDaemon::Newer { replaced: false }));
    assert_eq!(find(&ours), Ok(()));
    assert_eq!(find(&newer), Err(NoDaemon::Newer { replaced: true }));
}

/// A daemon that says it started at `started_at` and goes on until what is returned is dropped.
fn runs(socket: &Path, started_at: i64, put_aside: Option<String>) -> mpsc::Sender<()> {
    let listener = UnixListener::bind(socket).unwrap();
    let (runs, over) = mpsc::channel();
    std::thread::spawn(move || {
        let mut stream = listener.accept().unwrap().0;
        let mut line = String::new();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        reader.read_line(&mut line).unwrap();
        let version = DaemonVersion {
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL,
            started_at,
            work: work(0),
            put_aside,
            replaced: false,
        };
        let answer = encode(&Response {
            id: serde_json::from_str::<Request>(&line).unwrap().id,
            outcome: Outcome::Result(serde_json::to_value(version).unwrap()),
        });
        stream.write_all(answer.as_bytes()).unwrap();
        over.recv().unwrap_err();
    });
    runs
}

#[test]
fn the_wait_ends_with_the_daemon_that_let_the_app_go() {
    let dir = tempfile::tempdir().unwrap();
    let socket = |name| dir.path().join(name);
    let mut finder = Finder {
        daemon: 1,
        ..Default::default()
    };
    let mut waited = |socket: &Path, wait| {
        let since = Instant::now();
        finder.wait(socket, wait);
        (since.elapsed(), finder.put_aside.clone())
    };
    let (some, long) = (Duration::from_millis(200), Duration::from_secs(60));

    let _same = runs(&socket("same"), 1, None);
    assert!(waited(&socket("same"), some).0 >= some);

    let ends = runs(&socket("ends"), 1, None);
    std::thread::spawn(move || {
        std::thread::sleep(some);
        drop(ends);
    });
    assert!(waited(&socket("ends"), long).0 < long / 2);

    assert!(waited(&socket("nobody"), long).0 < long / 2);

    let _new = runs(&socket("new"), 2, Some("/data/clerse.db.old".into()));
    let (time, put_aside) = waited(&socket("new"), long);
    assert!(time < long / 2);
    let kept = Some("/data/clerse.db.old");
    assert_eq!(put_aside.as_deref(), kept, "it says so once");
}

#[test]
fn no_two_connections_have_the_same_request_ids() {
    let ids: HashSet<u64> = (0..100).map(|_| first_id()).collect();
    let far = |a: &u64| ids.iter().all(|b| a == b || a.abs_diff(*b) > 1 << 20);
    assert!(ids.len() == 100 && ids.iter().all(far), "{ids:?}");
}

#[test]
fn round_trip_over_a_real_socket() {
    let dir = std::env::temp_dir().join(format!("clerse-ui-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s.sock");
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();

    // Fake daemon: answer one request, push one event, hang up.
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(s.try_clone().unwrap())
            .read_line(&mut line)
            .unwrap();
        let req: Request = serde_json::from_str(&line).unwrap();
        assert_eq!(req.call, Call::ProjectList {});
        let resp = Response {
            id: req.id,
            outcome: Outcome::Result(serde_json::json!([])),
        };
        s.write_all(encode(&resp).as_bytes()).unwrap();
        s.write_all(b"not json\n").unwrap(); // must be skipped
        let ev = Event::AssistantDelta {
            node_id: 1,
            text: "hi".into(),
            offset: None,
        };
        s.write_all(encode(&ev).as_bytes()).unwrap();
    });

    let (mut conn, mut rx) = Link::open(&path).unwrap().run().unwrap();
    let id = conn.send(Call::ProjectList {}).unwrap();
    let next = |rx: &mut UnboundedReceiver<Incoming>| {
        futures::executor::block_on(futures::StreamExt::next(rx))
    };
    match next(&mut rx) {
        Some(Incoming::Msg(m)) => match *m {
            ServerMsg::Response(r) => {
                assert_eq!(r.id, id, "send returns the id the response carries");
                assert_eq!(conn.take(r.id), Some(Call::ProjectList {}));
            }
            _ => panic!("expected a response"),
        },
        _ => panic!("expected a message"),
    }
    assert!(matches!(
        next(&mut rx),
        Some(Incoming::Msg(m)) if matches!(&*m, ServerMsg::Event(e) if matches!(**e, Event::AssistantDelta { .. }))
    ));
    assert!(matches!(next(&mut rx), Some(Incoming::Closed(_))));
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The answer to `node.list` is never a tree of values (see [`Incoming::Nodes`]); any other
/// answer is, also a refusal of that call and a list that is empty of something else.
#[test]
fn a_list_of_nodes_is_read_as_nodes() {
    let node = serde_json::json!({
        "id": 7, "project_id": 1, "parent_id": null, "role": "user", "status": "done",
        "content": {"text": "hi"}, "claude_session_id": null, "x": 0.0, "y": 0.0, "created_at": 0
    });
    let answer = |id, outcome| encode(&Response { id, outcome });
    let lists = Lists::default();
    lists.lock().unwrap().extend([4, 5]);
    let ok = |v: serde_json::Value| Outcome::Result(v);

    let line = answer(3, ok(serde_json::json!([])));
    assert!(matches!(read(&line, &lists), Ok(Incoming::Msg(_))));
    let line = answer(4, ok(serde_json::json!([node])));
    assert!(matches!(read(&line, &lists), Ok(Incoming::Nodes(4, n)) if n[0].id == 7));
    let line = answer(5, Outcome::Error(RpcError::new(ErrorCode::NotFound, "no")));
    assert!(matches!(read(&line, &lists), Ok(Incoming::Msg(_))));
    assert!(lists.lock().unwrap().is_empty());
}

/// A connection to a daemon that is there and reads nothing: its end of it, for the test to read.
fn standing(
    limits: Limits,
) -> (
    Conn,
    UnboundedReceiver<Incoming>,
    UnixStream,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let (conn, rx) = Link::open(&path).unwrap().run_with(limits).unwrap();
    (conn, rx, listener.accept().unwrap().0, dir)
}

fn soon(most: usize) -> Limits {
    Limits {
        most,
        patience: Duration::from_millis(200),
    }
}

/// A message of `size` bytes, more than a socket holds from a few 100 KB on.
fn message(node_id: i64, size: usize) -> Call {
    Call::TurnSend {
        node_id,
        prompt: "x".repeat(size),
        options: Default::default(),
        attachments: vec![],
    }
}

fn next(rx: &mut UnboundedReceiver<Incoming>) -> Option<Incoming> {
    futures::executor::block_on(futures::StreamExt::next(rx))
}

const MB: usize = 1024 * 1024;

/// The window goes on at once, whatever waits. The daemon gets all of it in order when it goes on.
#[test]
fn a_daemon_that_stands_still_does_not_hold_the_window() {
    let (mut conn, mut rx, daemon, _dir) = standing(soon(100 * MB));
    let calls = [message(1, 3 * MB), Call::ProjectList {}, message(2, 2 * MB)];
    let since = Instant::now();
    for call in &calls {
        conn.send(call.clone()).unwrap();
    }
    assert!(since.elapsed() < Duration::from_secs(10));
    assert!(matches!(next(&mut rx), Some(Incoming::Stuck(true))));

    let mut lines = BufReader::new(&daemon).lines();
    for call in &calls {
        let got: Request = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert!(got.call == *call);
    }
    assert!(matches!(next(&mut rx), Some(Incoming::Stuck(false))));
}

/// A call that the socket has room for is not read either.
#[test]
fn a_small_call_that_nobody_reads_is_said_too() {
    let (mut conn, mut rx, mut daemon, _dir) = standing(soon(MB));
    conn.send(Call::ProjectList {}).unwrap();
    assert!(matches!(next(&mut rx), Some(Incoming::Stuck(true))));
    std::io::Read::read(&mut daemon, &mut [0; 1024]).unwrap();
    assert!(matches!(next(&mut rx), Some(Incoming::Stuck(false))));
}

/// A daemon that reads now and then is slow, not gone.
#[test]
fn a_daemon_that_reads_late_is_not_said_to_stand() {
    let (mut conn, mut rx, mut daemon, _dir) = standing(Limits {
        most: 100 * MB,
        patience: Duration::from_secs(2),
    });
    conn.send(message(1, 2 * MB)).unwrap();
    let mut some = vec![0; 128 * 1024];
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(250));
        std::io::Read::read_exact(&mut daemon, &mut some).unwrap();
    }
    assert!(rx.try_recv().is_err());
}

/// What is known about each call when the daemon goes away: a line it got in part it did not get.
#[test]
fn a_call_that_still_waited_is_known_not_to_have_arrived() {
    let (mut conn, mut rx, daemon, _dir) = standing(soon(100 * MB));
    let calls = [
        Call::ProjectList {},
        message(1, 3 * MB),
        Call::ProjectList {},
    ];
    for call in &calls {
        conn.send(call.clone()).unwrap();
    }
    assert!(matches!(next(&mut rx), Some(Incoming::Stuck(true))));
    drop(daemon);
    assert!(matches!(next(&mut rx), Some(Incoming::Closed(_))));
    let open = conn.drain();
    assert!(open.iter().map(|o| &o.call).eq(&calls));
    assert!(open.iter().map(|o| o.written).eq([true, false, false]));
    let error = conn.send(Call::ProjectList {}).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
}

/// Too much waits: the app hangs up. The daemon still reads what it has, then closes, and only then
/// is the connection gone for the app.
#[test]
fn the_app_hangs_up_when_too_much_waits() {
    let (mut conn, mut rx, daemon, _dir) = standing(soon(4 * MB));
    conn.send(Call::ProjectList {}).unwrap();
    conn.send(message(1, 3 * MB)).unwrap();
    let error = conn.send(message(2, 3 * MB)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    std::thread::sleep(Duration::from_millis(300));
    while let Ok(said) = rx.try_recv() {
        assert!(matches!(said, Incoming::Stuck(_)));
    }

    let mut all = String::new();
    std::io::Read::read_to_string(&mut &daemon, &mut all).unwrap();
    let whole: Vec<&str> = all.split_inclusive('\n').collect();
    assert!(whole[0].ends_with('\n') && !whole[1].ends_with('\n'));
    drop(daemon);
    while !matches!(next(&mut rx), Some(Incoming::Closed(_))) {}
    assert!(conn.drain().iter().map(|o| o.written).eq([true, false]));
}

/// One call is taken whatever its size: the daemon is the one to refuse it.
#[test]
fn a_single_call_is_never_too_much() {
    let (mut conn, _rx, _daemon, _dir) = standing(soon(MB));
    conn.send(message(1, 3 * MB)).unwrap();
}

#[test]
fn the_end_of_the_app_waits_for_the_last_call_but_not_for_ever() {
    let (mut conn, _rx, daemon, _dir) = standing(soon(100 * MB));
    conn.send(message(1, 3 * MB)).unwrap();
    let reads = std::thread::spawn(move || {
        let mut line = String::new();
        BufReader::new(&daemon).read_line(&mut line).unwrap();
        (line.ends_with('\n'), daemon)
    });
    conn.finish(Duration::from_secs(20));
    drop(conn);
    assert!(reads.join().unwrap().0);

    let (mut conn, _rx, _daemon, _dir) = standing(soon(100 * MB));
    conn.send(message(1, 3 * MB)).unwrap();
    let since = Instant::now();
    conn.finish(Duration::from_millis(300));
    conn.finish(Duration::from_secs(20));
    assert!(since.elapsed() < Duration::from_secs(10));
}
