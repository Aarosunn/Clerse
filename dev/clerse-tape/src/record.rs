//! Records what a client and the daemon say. Not beside agents: MESSAGES.md, "The recorder".

use crate::{Dir, Entry, key_of};
use clerse_protocol::{
    Call, ErrorCode, Request, RpcError, ShellName, Terminal, TerminalOutput, is_like_a_terminals,
    key_path, make_key, terminal_method,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufRead, BufReader, Write},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};

const NOT_RECORDED: &str = "(not recorded)";
const READ: &str = "terminal.read";

struct Log {
    file: File,
    start: Option<Instant>,
}

impl Log {
    fn push(&mut self, dir: Dir, msg: Value) -> io::Result<()> {
        let start = *self.start.get_or_insert_with(Instant::now);
        let t = start.elapsed().as_millis() as u64;
        let line = clerse_protocol::encode(&Entry { t, dir, msg });
        self.file.write_all(line.as_bytes())?;
        self.file.flush()
    }
}

pub fn record(daemon: &Path, listen: &Path, out: &Path) -> io::Result<()> {
    Recorder::new(daemon, listen, out)?.run()
}

struct Recorder<'a> {
    daemon: &'a Path,
    listener: UnixListener,
    key: String,
    log: Arc<Mutex<Log>>,
}

impl Recorder<'_> {
    fn new<'a>(daemon: &'a Path, listen: &Path, out: &Path) -> io::Result<Recorder<'a>> {
        let path = key_path(listen);
        let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
        let key = make_key(&path).map_err(named)?;
        let _ = std::fs::remove_file(listen);
        let listener = UnixListener::bind(listen)?;
        let (file, start) = (File::create(out)?, None);
        let log = Arc::new(Mutex::new(Log { file, start }));
        Ok(Recorder {
            daemon,
            listener,
            key,
            log,
        })
    }

    fn run(&self) -> io::Result<()> {
        for client in self.listener.incoming() {
            let server = UnixStream::connect(self.daemon)?;
            let talk = Arc::new(Talk {
                ours: self.key.clone(),
                theirs: key_of(self.daemon)?,
                asked: Mutex::default(),
            });
            proxy(client?, server, &talk, &self.log)?;
        }
        Ok(())
    }
}

struct Talk {
    ours: String,
    theirs: Option<String>,
    asked: Mutex<HashMap<u64, Asked>>,
}

impl Talk {
    fn hears(&self, msg: &Value) {
        if let Some(id) = msg["id"].as_u64() {
            let mut all = self.asked.lock().unwrap();
            let asked = all.entry(id).or_insert(Asked::Other);
            if matches!(asked, Asked::Other) {
                *asked = asked_in(msg);
            }
        }
    }

    fn asked(&self, answer: &Value) -> Asked {
        let all = self.asked.lock().unwrap();
        let asked = answer["id"].as_u64().and_then(|id| all.get(&id));
        asked.copied().unwrap_or(Asked::Unread)
    }

    fn exchange(&self, line: &mut String) {
        if let Ok(mut msg) = serde_json::from_str::<Value>(line)
            && msg["method"] == "daemon.version"
            && msg["params"]["key"] == self.ours.as_str()
        {
            msg["params"]["key"] = self.theirs.clone().into();
            *line = clerse_protocol::encode(&msg);
        }
    }
}

fn proxy(
    client: UnixStream,
    server: UnixStream,
    talk: &Arc<Talk>,
    log: &Arc<Mutex<Log>>,
) -> io::Result<()> {
    let (client_w, server_w) = (client.try_clone()?, server.try_clone()?);
    let d2c = {
        let (talk, log) = (Arc::clone(talk), Arc::clone(log));
        std::thread::spawn(move || pump(server, client_w, Dir::DaemonToClient, Some(&talk), &log))
    };
    let c2d = pump(client, server_w, Dir::ClientToDaemon, Some(talk), log);
    let d2c = d2c
        .join()
        .map_err(|_| io::Error::other("the pump from the daemon panicked"))?;
    c2d.and(d2c)
}

fn leave_out_values(msg: &mut Value) {
    if msg["method"] == "daemon.version" {
        msg["params"] = Value::Object(Default::default());
    }
    let found = msg
        .pointer_mut("/result/found")
        .and_then(Value::as_array_mut);
    for text in found
        .into_iter()
        .flatten()
        .filter_map(|item| item.get_mut("text"))
    {
        *text = "(not recorded)".into();
    }
}

#[derive(Clone, Copy)]
enum Asked {
    Other,
    Terminal(&'static str),
    Unread,
}

fn asked_in(msg: &Value) -> Asked {
    match msg["method"].as_str() {
        Some(method) if !is_like_a_terminals(method) => Asked::Other,
        method => (method.and_then(terminal_method)).map_or(Asked::Unread, Asked::Terminal),
    }
}

fn is_shell_name(name: &ShellName) -> bool {
    name.0.len() == 32 && name.0.bytes().all(|b| b.is_ascii_hexdigit())
}

fn known_of_request(msg: Value) -> Value {
    let asked = match asked_in(&msg) {
        Asked::Other => return msg,
        Asked::Terminal(method) => method,
        Asked::Unread => NOT_RECORDED,
    };
    let id = msg["id"].as_u64();
    let Ok(mut request) = serde_json::from_value::<Request>(msg) else {
        return json!({"id": id, "method": asked, "params": {}});
    };
    if let Call::TerminalWrite { data, .. } = &mut request.call {
        data.0.clear();
    }
    if let Call::TerminalWrite { shell, .. }
    | Call::TerminalRead { shell, .. }
    | Call::TerminalResize { shell, .. } = &mut request.call
        && !is_shell_name(shell)
    {
        shell.0.clear();
    }
    json!(request)
}

fn read_again<T: DeserializeOwned + Serialize>(result: Value) -> Value {
    serde_json::from_value::<T>(result).map_or(Value::Null, |read| json!(read))
}

fn output_without_bytes(result: Value) -> Value {
    let Ok(mut output) = serde_json::from_value::<TerminalOutput>(result) else {
        return Value::Null;
    };
    let pieces = output.shown.pieces.iter_mut().map(|piece| &mut piece.data);
    for bytes in pieces.chain(&mut output.shown.start) {
        bytes.0.clear();
    }
    json!(output)
}

fn known_of_answer(mut msg: Value, asked: &str) -> Value {
    let id = msg["id"].as_u64();
    if let Some(error) = msg.get("error") {
        let code = ErrorCode::deserialize(&error["code"]).unwrap_or(ErrorCode::Unknown);
        return json!({"id": id, "error": RpcError::new(code, NOT_RECORDED)});
    }
    let result = msg["result"].take();
    let known = match asked {
        READ => output_without_bytes(result),
        "terminal.list" => read_again::<Vec<Terminal>>(result),
        "terminal.open" | "terminal.start" | "terminal.rename" => read_again::<Terminal>(result),
        _ => Value::Null,
    };
    json!({"id": id, "result": known})
}

fn known_of_daemon(msg: Value, talk: Option<&Talk>) -> Value {
    if msg.get("event").is_some() {
        return msg;
    }
    match talk.map_or(Asked::Other, |talk| talk.asked(&msg)) {
        Asked::Other if msg.pointer("/result/pieces").is_some() => known_of_answer(msg, READ),
        Asked::Other => msg,
        Asked::Terminal(method) => known_of_answer(msg, method),
        Asked::Unread => known_of_answer(msg, NOT_RECORDED),
    }
}

fn pump(
    from: UnixStream,
    mut to: UnixStream,
    dir: Dir,
    talk: Option<&Talk>,
    log: &Mutex<Log>,
) -> io::Result<()> {
    let mut lines = BufReader::new(from);
    let mut line = String::new();
    loop {
        line.clear();
        if !matches!(lines.read_line(&mut line), Ok(n) if n > 0) {
            break;
        }
        let client = talk.filter(|_| dir == Dir::ClientToDaemon);
        if let Some(talk) = client {
            talk.exchange(&mut line);
        }
        let msg = serde_json::from_str::<Value>(&line).ok();
        if let (Some(talk), Some(msg)) = (client, &msg) {
            talk.hears(msg);
        }
        if to
            .write_all(line.as_bytes())
            .and_then(|_| to.flush())
            .is_err()
        {
            break;
        }
        if let Some(msg) = msg {
            let mut msg = match dir {
                Dir::ClientToDaemon => known_of_request(msg),
                Dir::DaemonToClient => known_of_daemon(msg, talk),
            };
            leave_out_values(&mut msg);
            if let Err(e) = log.lock().unwrap().push(dir, msg) {
                let _ = to.shutdown(Shutdown::Write);
                return Err(io::Error::new(
                    e.kind(),
                    format!("the tape could not be written: {e}"),
                ));
            }
        }
    }
    let _ = to.shutdown(Shutdown::Write);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::read_key;

    #[test]
    fn a_window_that_read_the_key_before_the_daemon_began_anew_gets_in() {
        let dir = std::env::temp_dir().join(format!("clerse-tape-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (daemon, listen, out) = (dir.join("d.sock"), dir.join("l.sock"), dir.join("tape"));
        let runs = UnixListener::bind(&daemon).unwrap();
        make_key(&key_path(&daemon)).unwrap();
        let recorder = Recorder::new(&daemon, &listen, &out).unwrap();
        let key = read_key(&key_path(&listen)).unwrap();
        let new = make_key(&key_path(&daemon)).unwrap();

        let shown = |sent: &str| {
            let opens = json!({"id": 1, "method": "daemon.version", "params": {"key": sent}});
            let mut window = UnixStream::connect(&listen).unwrap();
            window.write_all(format!("{opens}\n").as_bytes()).unwrap();
            window.shutdown(Shutdown::Write).unwrap();
            let got = io::read_to_string(runs.accept().unwrap().0).unwrap();
            serde_json::from_str::<Value>(&got).unwrap()["params"]["key"].clone()
        };
        let got = std::thread::scope(|s| {
            s.spawn(|| recorder.run());
            let got = [shown(&key), shown("wrong")];
            std::fs::remove_file(key_path(&daemon)).unwrap();
            let got = (got, shown(&key));
            std::fs::remove_file(&daemon).unwrap();
            UnixStream::connect(&listen).unwrap();
            got
        });
        assert_eq!(got.0, [new.as_str(), "wrong"]);
        assert_eq!(got.1, Value::Null, "a daemon from before the keys");
        let tape = std::fs::read_to_string(&out).unwrap();
        assert!(!tape.contains(&key) && !tape.contains(&new), "{tape}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_in_the_place_of_the_key_stays() {
        let dir = std::env::temp_dir().join(format!("clerse-tape-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let listen = dir.join("l.sock");
        std::fs::write(key_path(&listen), "somebody's own").unwrap();
        let why = record(&dir.join("d.sock"), &listen, &dir.join("tape")).unwrap_err();
        assert!(why.to_string().contains("l.sock.key"), "{why}");
        let there = std::fs::read_to_string(key_path(&listen)).unwrap();
        assert_eq!(there, "somebody's own");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folders_values_are_not_on_the_tape() {
        let path = std::env::temp_dir().join(format!("clerse-tape-{}.ndjson", std::process::id()));
        let log = Mutex::new(Log {
            file: File::create(&path).unwrap(),
            start: None,
        });
        let item = |kind| json!({"kind": kind, "file": "a", "name": "KEY", "text": "s3cret"});
        let found = [item("env"), item("server"), item("whole")];
        let card = json!({"id": 1, "result": {"files": ["a"], "found": found}});
        let other = json!({"id": 2, "result": {"text": "kept"}});
        let opens = json!({"id": 3, "method": "daemon.version", "params": {"key": "s3cret"}});
        let sent = format!("{card}\n{other}\n{opens}\n");

        let (mut daemon, from) = UnixStream::pair().unwrap();
        let (to, client) = UnixStream::pair().unwrap();
        daemon.write_all(sent.as_bytes()).unwrap();
        drop(daemon);
        pump(from, to, Dir::DaemonToClient, None, &log).unwrap();
        assert_eq!(io::read_to_string(client).unwrap(), sent);
        let tape = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!tape.contains("s3cret"), "{tape}");
        assert!(tape.contains("KEY") && tape.contains("kept"), "{tape}");
    }

    #[test]
    fn a_terminals_bytes_are_not_on_the_tape() {
        let path =
            std::env::temp_dir().join(format!("clerse-tape-term-{}.ndjson", std::process::id()));
        let log = Mutex::new(Log {
            file: File::create(&path).unwrap(),
            start: None,
        });
        let (plain, secret) = ("plum-tart", "cGx1bS10YXJ0");
        let write = json!({"id": 1, "method": "terminal.write",
                           "params": {"shell": "0f1e", "data": secret}});
        let plainly = json!({"id": 2, "method": "terminal.write",
                             "params": {"shell": "0f1e", "data": [plain]}});
        let piece = json!({"cols": 80, "rows": 24, "data": secret});
        let read = json!({"id": 3, "result": {"from": 5, "end": 14, "start": secret,
                          "pieces": [piece, piece], "answers": true}});
        let image = json!({"kind": "image", "name": "a.png", "data": "a2VwdA=="});
        let send = json!({"id": 4, "method": "turn.send",
                          "params": {"node_id": 1, "prompt": "", "attachments": [image]}});
        let other = json!({"id": 5, "result": {"start": "stays", "data": "too"}});
        let pass = |lines: &[&Value], dir| {
            let sent: String = lines.iter().map(|line| format!("{line}\n")).collect();
            let (mut says, from) = UnixStream::pair().unwrap();
            let (to, hears) = UnixStream::pair().unwrap();
            says.write_all(sent.as_bytes()).unwrap();
            drop(says);
            pump(from, to, dir, None, &log).unwrap();
            assert_eq!(io::read_to_string(hears).unwrap(), sent);
        };
        pass(&[&write, &plainly, &send], Dir::ClientToDaemon);
        pass(&[&read, &other], Dir::DaemonToClient);
        let tape = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!tape.contains(secret) && !tape.contains(plain), "{tape}");

        let tape = crate::Tape::parse(&tape).unwrap();
        let on_tape: Vec<_> = tape.entries.into_iter().map(|entry| entry.msg).collect();
        assert_eq!(on_tape[2..], [send, on_tape[3].clone(), other]);
        serde_json::from_value::<clerse_protocol::Request>(on_tape[0].clone()).unwrap();
        let result = on_tape[3]["result"].clone();
        let read: clerse_protocol::TerminalOutput = serde_json::from_value(result).unwrap();
        assert_eq!((read.shown.from, read.shown.end), (5, 14));
        assert_eq!(read.shown.pieces.len(), 2);
    }

    #[test]
    fn a_piece_of_any_shape_is_on_the_tape_without_its_bytes() {
        let path =
            std::env::temp_dir().join(format!("clerse-tape-odd-{}.ndjson", std::process::id()));
        let log = Mutex::new(Log {
            file: File::create(&path).unwrap(),
            start: None,
        });
        let answers = [
            json!({"from": 5, "end": 14, "answers": true, "pieces": [[80, 24, "cGx1bS10YXJ0"]]}),
            json!({"from": 5, "end": 14, "answers": true, "pieces": "plum-tart"}),
            json!({"from": 5, "end": 14, "pieces": [{"plum-tart": ["plum-tart"]}]}),
            json!({"from": 5, "end": 14, "pieces": [], "of_later": "plum-tart"}),
        ];
        let sent: String = (answers.iter())
            .map(|result| format!("{}\n", json!({"id": 1, "result": result})))
            .collect();
        let (mut daemon, from) = UnixStream::pair().unwrap();
        let (to, client) = UnixStream::pair().unwrap();
        daemon.write_all(sent.as_bytes()).unwrap();
        drop(daemon);
        pump(from, to, Dir::DaemonToClient, None, &log).unwrap();
        assert_eq!(io::read_to_string(client).unwrap(), sent);
        let tape = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(
            !tape.contains("cGx1bS10YXJ0") && !tape.contains("plum"),
            "{tape}"
        );
        let tape = crate::Tape::parse(&tape).unwrap();
        let results: Vec<_> = tape.entries.iter().map(|e| &e.msg["result"]).collect();
        let piece = json!({"cols": 80, "rows": 24, "data": ""});
        let whole = json!({"from": 5, "end": 14, "answers": true, "pieces": [piece]});
        let empty = json!({"from": 5, "end": 14, "answers": false, "pieces": []});
        assert_eq!(results, [&whole, &Value::Null, &Value::Null, &empty]);
    }

    #[test]
    fn a_connection_with_terminals_is_recorded_only_by_what_is_known_to_be_safe() {
        let dir = std::env::temp_dir().join(format!("clerse-tape-known-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (daemon, listen, out) = (dir.join("d.sock"), dir.join("l.sock"), dir.join("tape"));
        let runs = UnixListener::bind(&daemon).unwrap();
        let recorder = Recorder::new(&daemon, &listen, &out).unwrap();
        let shell = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
        let ask = |id: u64, method: &str, params: Value| {
            json!({"id": id, "method": method, "params": params}).to_string()
        };
        let done = |id: u64, result: Value| json!({"id": id, "result": result});
        let refused = |id: u64, code: &str| {
            let error = json!({"code": code, "message": "plum-tart", "path": "plum-tart"});
            json!({"id": id, "error": error})
        };
        let terminal = json!({"id": 4, "project_id": 2, "folder": "/a", "shell": shell,
                              "state": "open", "busy": false, "opened_at": 1000});
        let mut newer = terminal.clone();
        newer["shown"] = json!("plum-tart");
        let nothing = |id: u64| json!({"id": id, "method": "(not recorded)", "params": {}});
        let bare = |id: u64, method: &str| json!({"id": id, "method": method, "params": {}});
        let secret = "cGx1bS10YXJ0";
        let typed = json!({"shell": shell, "data": secret, "answer": true, "more": "plum-tart"});
        let talk = [
            (
                ask(1, "terminal.write", typed),
                done(1, json!("plum-tart")),
                ask(
                    1,
                    "terminal.write",
                    json!({"shell": shell, "data": "", "answer": true}),
                ),
                done(1, Value::Null),
            ),
            (
                ask(
                    2,
                    "terminal.write",
                    json!({"shell": "plum-tart", "data": secret}),
                ),
                refused(2, "bad_request"),
                ask(2, "terminal.write", json!({"shell": "", "data": ""})),
                json!({"id": 2, "error": {"code": "bad_request", "message": "(not recorded)"}}),
            ),
            (
                ask(3, "terminal.write", json!("plum-tart")),
                refused(3, "plum-tart"),
                bare(3, "terminal.write").to_string(),
                json!({"id": 3, "error": {"code": "unknown", "message": "(not recorded)"}}),
            ),
            (
                ask(4, "terminal.read", json!({"shell": shell, "from": 7})),
                done(4, json!({"start": "plum-tart"})),
                ask(4, "terminal.read", json!({"shell": shell, "from": 7})),
                done(4, Value::Null),
            ),
            (
                ask(5, "terminal.read", json!({"shell": shell, "from": 0})),
                done(5, json!([0, 9, "plum-tart", [[80, 24, "plum-tart"]]])),
                ask(5, "terminal.read", json!({"shell": shell, "from": 0})),
                done(5, Value::Null),
            ),
            (
                ask(6, "terminal.list", json!({"project_id": 2})),
                done(6, json!([newer])),
                ask(6, "terminal.list", json!({"project_id": 2})),
                done(6, json!([terminal])),
            ),
            (
                ask(7, "Terminal.write plum-tart", json!([secret])),
                refused(7, "bad_request"),
                nothing(7).to_string(),
                json!({"id": 7, "error": {"code": "bad_request", "message": "(not recorded)"}}),
            ),
            (
                json!({"id": 8, "params": {"data": "plum-tart"}}).to_string(),
                done(8, json!({"start": "plum-tart"})),
                nothing(8).to_string(),
                done(8, Value::Null),
            ),
            (
                "{\"id\": \"plum-tart".to_owned(),
                refused(0, "bad_request"),
                String::new(),
                json!({"id": 0, "error": {"code": "bad_request", "message": "(not recorded)"}}),
            ),
            (
                ask(9, "aside.cancel", json!({"aside_id": "kept"})),
                json!({"id": 9, "error": {"code": "bad_request", "message": "kept"}}),
                ask(9, "aside.cancel", json!({"aside_id": "kept"})),
                json!({"id": 9, "error": {"code": "bad_request", "message": "kept"}}),
            ),
            (
                ask(10, "project.list", json!({})),
                done(10, json!([{"start": "kept"}])),
                ask(10, "project.list", json!({})),
                done(10, json!([{"start": "kept"}])),
            ),
        ];
        std::thread::scope(|s| {
            s.spawn(|| recorder.run());
            let window = UnixStream::connect(&listen).unwrap();
            let mut hears = BufReader::new(window.try_clone().unwrap());
            let server = runs.accept().unwrap().0;
            let mut asked = BufReader::new(server.try_clone().unwrap());
            for (ask, answer, ..) in &talk {
                let mut line = String::new();
                (&window).write_all(format!("{ask}\n").as_bytes()).unwrap();
                asked.read_line(&mut line).unwrap();
                assert_eq!(line.trim_end(), ask);
                line.clear();
                (&server)
                    .write_all(format!("{answer}\n").as_bytes())
                    .unwrap();
                hears.read_line(&mut line).unwrap();
                assert_eq!(line.trim_end(), answer.to_string());
            }
            window.shutdown(Shutdown::Both).unwrap();
            server.shutdown(Shutdown::Both).unwrap();
            std::fs::remove_file(&daemon).unwrap();
            UnixStream::connect(&listen).unwrap();
        });
        let tape = std::fs::read_to_string(&out).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(!tape.contains("plum") && !tape.contains(secret), "{tape}");
        let tape = crate::Tape::parse(&tape).unwrap();
        let on_tape = |dir| {
            let entries = tape.entries.iter().filter(move |entry| entry.dir == dir);
            entries.map(|entry| entry.msg.clone()).collect::<Vec<_>>()
        };
        let asks = (talk.iter()).filter_map(|(_, _, ask, _)| serde_json::from_str(ask).ok());
        assert_eq!(on_tape(Dir::ClientToDaemon), asks.collect::<Vec<Value>>());
        let answers = talk.iter().map(|(.., answer)| answer.clone());
        assert_eq!(on_tape(Dir::DaemonToClient), answers.collect::<Vec<_>>());
    }

    #[test]
    fn a_tape_that_cannot_be_written_ends_the_recording_with_why() {
        let path =
            std::env::temp_dir().join(format!("clerse-tape-ro-{}.ndjson", std::process::id()));
        File::create(&path).unwrap();
        let log = Mutex::new(Log {
            file: File::open(&path).unwrap(),
            start: None,
        });
        let (mut daemon, from) = UnixStream::pair().unwrap();
        let (to, _client) = UnixStream::pair().unwrap();
        daemon
            .write_all(b"{\"id\": 1, \"result\": null}\n")
            .unwrap();
        drop(daemon);
        let err = pump(from, to, Dir::DaemonToClient, None, &log).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert!(
            err.to_string().contains("the tape could not be written"),
            "{err}"
        );
    }
}
