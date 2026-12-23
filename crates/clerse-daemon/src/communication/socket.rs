//! Unix-socket server: NDJSON requests in, responses + subscribed events out.

use crate::control::permissions;
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start;
use crate::execution::start::{MAX_AGENTS, MAX_TURNS};
use crate::features::{
    accounts, agents, chat, clear, collections, commands, context, describe, files, folder, mode,
    projects, shells, usage,
};
use crate::in_time::in_place;
use crate::{App, EVENTS_KEPT, NO_PROJECT, execution, lock};
use clerse_protocol::{
    AwayTile, Call, CanvasLayout, DaemonVersion, ErrorCode, Event, Node, NodeId, Outcome, PROTOCOL,
    ProjectId, Request, Response, RpcError, SectionLayout, SectionTile, ShellId, TileTree, encode,
};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io;
use std::os::unix::fs::FileTypeExt;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{broadcast, mpsc, oneshot};

/// Claim the socket's path, refusing to steal it from a live daemon. Returns the lock file, which
/// the caller must keep for the daemon's lifetime: the exclusive lock on `<socket>.lock` is what
/// makes two daemons racing here resolve to exactly one winner. Nothing answers on the path until
/// [`listen`].
pub async fn claim(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        // The socket is the whole API; only this user may reach it (the socket itself is 0600).
        crate::create_private_dir(dir, 0o700)?;
    }
    let in_use = || {
        io::Error::new(
            io::ErrorKind::AddrInUse,
            format!(
                "another clerse daemon is already listening on {}",
                path.display()
            ),
        )
    };
    let Some(lock) = lock::take(path, || Some(path.to_owned())).await? else {
        return Err(in_use());
    };
    // We are the only daemon starting now. Anything at `path` is stale or someone else's.
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "{} is in the way (it is not a socket): move it away, then try again.",
                    path.display()
                ),
            ));
        }
        if UnixStream::connect(path).await.is_ok() {
            return Err(in_use());
        }
        // Nobody answers: a stale file from a daemon that crashed.
        std::fs::remove_file(path).map_err(|e| lock::named(path, e))?;
    }
    Ok(lock)
}

/// Bind the claimed path: from here on clients connect.
pub fn listen(path: &Path) -> io::Result<UnixListener> {
    let listener = UnixListener::bind(path).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("Clerse can't listen on {}: {e}", path.display()),
        )
    })?;
    crate::private(path, 0o600)?;
    Ok(listener)
}

/// Serves each connection to `listener` with `serve`, for as long as the daemon runs.
pub async fn accept_loop<F: Future<Output = ()> + Send + 'static>(
    app: Arc<App>,
    listener: UnixListener,
    serve: fn(Arc<App>, UnixStream) -> F,
) {
    let mut said = None;
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                said = None;
                app.spawn(serve(app.clone(), stream));
            }
            Err(e) => {
                // Once, not ten times a second for as long as it lasts (too many open files, say).
                if said != Some(e.kind()) {
                    eprintln!("clerse-daemon: accept failed, trying on: {e}");
                    said = Some(e.kind());
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}

/// One task per connection; one loop writes both responses and events. What the client asks is done in
/// tasks of its own ([`Calls`]), so that its Stop is read while something slow goes on. Meanwhile its
/// events wait: a client sees each response followed by the events it caused, before anything about
/// its next request, and never an answer that is older than an event before it. `biased` takes the
/// events that are there before the next request begins. RPCs that wait for something else
/// (`chat.describe`, `project.files`) deliver their responses through `late_tx` ([`Late`]), and events
/// and other RPCs on the same connection go on meanwhile.
///
/// A client that missed events is let go of: it connects again and reads everything anew, where one
/// that is told nothing would show a chat without its permission card.
pub async fn serve(app: Arc<App>, stream: UnixStream) {
    let (rd, mut wr) = stream.into_split();
    let mut rd = BufReader::new(rd);
    let mut buf = Vec::new();
    let mut rx = Some(app.events.subscribe());
    let (late_tx, mut late_rx) = mpsc::unbounded_channel::<Late>();
    let mut calls = Calls::new(app.clone(), late_tx);
    let mut end = None;
    loop {
        let (idle, project) = (calls.is_idle(), calls.project());
        let out = tokio::select! {
            biased;
            done = calls.done() => match done {
                Ok(Some(out)) => out,
                Ok(None) => continue,
                Err(_) => break,
            },
            ev = next_event(&mut rx, project), if idle => match ev {
                Next::Event(ev) => encode(&*ev),
                Next::Missed(n) => {
                    say_missed(n);
                    break;
                }
                Next::Closed => { rx = None; continue } // don't spin on it
            },
            Some(late) = late_rx.recv(), if idle => {
                calls.begin(Job::Late(late));
                continue;
            }
            () = std::future::ready(()), if idle && !calls.line.is_empty() => {
                calls.begin_next();
                continue;
            }
            // All that came before the end is done and answered.
            () = std::future::ready(()), if idle && end.is_some() => {
                if let Some(Line::TooLong) = end {
                    refuse_long(&mut rd, &mut wr, rx.as_ref()).await;
                }
                break;
            }
            line = read_line(&mut rd, &mut buf, MAX_LINE), if end.is_none() && calls.has_room() => {
                match line {
                    Line::Got(line) if line.trim().is_empty() => {}
                    Line::Got(line) => calls.take(&line),
                    Line::TooLong | Line::Eof => end = Some(line), // Eof: a read error too
                }
                continue;
            }
        };
        let written = write(&mut wr, rx.as_ref(), &out).await;
        drop(out);
        app.worked.notify_one();
        if calls.stops_daemon() {
            app.stop.notify_one();
        }
        if !written {
            break;
        }
    }
}

/// The rest of a line that is too long cannot be trusted: says so, and that is the end of the
/// connection.
async fn refuse_long(
    rd: &mut BufReader<OwnedReadHalf>,
    wr: &mut OwnedWriteHalf,
    rx: Option<&Events>,
) {
    let r = Response {
        id: 0,
        outcome: Outcome::Error(bad_request(format!(
            "request line over {} MB",
            MAX_LINE >> 20
        ))),
    };
    write(wr, rx, &encode(&r)).await;
    // Discard what is still coming (not buffered), or closing with unread data resets the connection
    // and the client never sees the answer.
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::io::copy(rd, &mut tokio::io::sink()),
    )
    .await;
}

/// False: the client is gone, or reads so slowly that it missed events meanwhile.
async fn write(wr: &mut OwnedWriteHalf, rx: Option<&Events>, out: &str) -> bool {
    tokio::select! {
        biased;
        written = wr.write_all(out.as_bytes()) => written.is_ok(),
        n = missed(rx) => {
            say_missed(n);
            false
        }
    }
}

fn say_missed(n: u64) {
    eprintln!("clerse-daemon: a client that reads too slowly missed {n} events: disconnected");
}

/// Longest request line: 20 MB of images as base64 plus slack.
const MAX_LINE: usize = 32 * 1024 * 1024;

pub(super) enum Line {
    Got(String),
    TooLong,
    Eof,
}

/// One `\n`-terminated line, never buffering more than `max` bytes. `buf` keeps a partial line
/// between calls, so a `select!` that drops this future loses nothing.
pub(super) async fn read_line(
    rd: &mut BufReader<OwnedReadHalf>,
    buf: &mut Vec<u8>,
    max: usize,
) -> Line {
    loop {
        let chunk = match rd.fill_buf().await {
            Ok(c) if !c.is_empty() => c,
            _ => return Line::Eof,
        };
        let (take, done) = match chunk.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (chunk.len(), false),
        };
        if buf.len() + take > max {
            return Line::TooLong;
        }
        buf.extend_from_slice(&chunk[..take]);
        rd.consume(take);
        if done {
            let mut s = std::mem::take(buf);
            s.pop();
            return Line::Got(String::from_utf8_lossy(&s).into_owned());
        }
    }
}

/// What a connection receives of. It listens from the moment it connects, for the events about no one
/// workspace ([`NO_PROJECT`]: the lists a Hub with no workspace open still needs, e.g.
/// `project_updated`, `collections_updated`); `events.subscribe` adds a workspace (see [`forwards`]).
type Events = broadcast::Receiver<(ProjectId, Arc<Event>)>;

/// What the requests of one connection have made of it.
#[derive(Default)]
struct Sub {
    project: Option<ProjectId>,
    /// Of `App::canvases_stored`, what it has read or stored itself.
    canvases_seen: HashMap<ProjectId, u64>,
    /// `daemon.stop` was accepted: the daemon goes once the answer is written.
    stop: bool,
    /// What its requests have started that a `turn.cancel` further back in the line may be for.
    started: Vec<Started>,
}

enum Started {
    Reply(NodeId),
    /// The turn that tells how this shell ended (`shell.tell`).
    Telling(ShellId),
}

/// What a `turn.cancel` could do at once.
type Stopped = Arc<OnceLock<Result<(), RpcError>>>;

/// One thing to do for a connection.
enum Job {
    Call(Request),
    /// The `turn.cancel` `id` in its place: ends what the calls before it have started since.
    StopStarted {
        id: u64,
        node_id: Option<NodeId>,
        stopped: Stopped,
    },
    /// An answer to an earlier request, which is made now.
    Late(Late),
    /// To a line that is no request.
    Refuse(Response),
}

/// What does not wait for the others.
enum Ahead {
    Call(Box<Request>),
    /// A `turn.cancel` that is answered later, by its [`Job::StopStarted`].
    Stop(Option<NodeId>, Stopped),
}

struct Waiting {
    job: Job,
    /// Of its line, in bytes.
    size: usize,
}

/// Whether what comes after `job` can go ahead of it.
fn is_harmless(job: &Job) -> bool {
    match job {
        Job::Call(request) => changes_no_answer(&request.call),
        Job::StopStarted { .. } => false,
        Job::Late(_) | Job::Refuse(_) => true,
    }
}

/// `call` changes nothing about turns, rights, rules, accounts, folders or settings: a
/// `permission.respond` means the same before and after it, and it starts no turn that a Stop could be
/// for. Only what is known to be so. Each call is named, so that a new one is decided here.
fn changes_no_answer(call: &Call) -> bool {
    match call {
        // They read.
        Call::ProjectList {}
        | Call::CollectionList {}
        | Call::NodeList { .. }
        | Call::AsideList { .. }
        | Call::CanvasGet { .. }
        | Call::ViewList { .. }
        | Call::AttachmentGet { .. }
        | Call::ContextUsage { .. }
        | Call::PlanGet { .. }
        | Call::EventsSubscribe { .. }
        | Call::InboxList { .. }
        | Call::AllowRuleList {}
        | Call::FolderGet { .. }
        | Call::FolderList {}
        | Call::SettingsGet { .. }
        | Call::AccountList {}
        | Call::UsageLimits {}
        | Call::UsageCost { .. }
        | Call::DaemonVersion {}
        | Call::AgentList { .. }
        | Call::AgentNodes { .. }
        | Call::ShellList { .. }
        | Call::ShellRunning {}
        | Call::ShellOutput { .. }
        | Call::ChatGetMode { .. }
        | Call::ProjectFiles { .. } => true,
        // They change where something stands, what it is called, or how it is shown.
        Call::ProjectAdd { .. }
        | Call::ProjectUpdate { .. }
        | Call::ProjectUpdateMany { .. }
        | Call::CollectionAdd { .. }
        | Call::CollectionMove { .. }
        | Call::CollectionDelete { .. }
        | Call::CollectionRestore { .. }
        | Call::ChatUpdate { .. }
        | Call::ChatCanvas { .. }
        | Call::ReplyUpdate { .. }
        | Call::BranchDock { .. }
        | Call::CanvasSet { .. }
        | Call::ViewCreate { .. }
        | Call::ViewUpdate { .. }
        | Call::ViewDelete { .. }
        | Call::ViewRestore { .. } => true,
        Call::NodeDelete { .. }
        | Call::NodeRestore { .. }
        | Call::BranchCreate { .. }
        | Call::TurnSend { .. }
        | Call::TurnResend { .. }
        | Call::TurnRestore { .. }
        | Call::TurnCancel { .. }
        | Call::AsideAsk { .. }
        | Call::AsideCancel { .. }
        | Call::AsideDelete { .. }
        | Call::AsideRestore { .. }
        | Call::AsideBranch { .. }
        | Call::ContextRefresh { .. }
        | Call::PermissionRespond { .. }
        | Call::AllowRuleDelete { .. }
        | Call::AllowRuleRestore { .. }
        | Call::FolderAnswer { .. }
        | Call::SettingsSet { .. }
        | Call::AccountAdd { .. }
        | Call::AccountUpdate { .. }
        | Call::AccountModels { .. }
        | Call::UsageRefresh { .. }
        | Call::ChatCommands { .. }
        | Call::ChatDescribe { .. }
        | Call::ChatSetMode { .. }
        | Call::ChatClear { .. }
        | Call::ShellStop { .. }
        | Call::ShellTell { .. }
        | Call::DaemonStop { .. } => false,
    }
}

/// What is being done, until it gives a `T`.
type Doing<T> = Option<oneshot::Receiver<T>>;

/// The requests of one connection. They are done one at a time, in the order they came: what one
/// does, the next one finds. Those that stop or answer something ([`Ahead`]) do not wait for the
/// others, and no other begins before they are done.
struct Calls {
    app: Arc<App>,
    late: mpsc::UnboundedSender<Late>,
    line: VecDeque<Waiting>,
    /// `None` while the request that is being done has it.
    sub: Option<Sub>,
    doing: Doing<(Sub, Option<String>)>,
    /// What is being done [`is_harmless`], or nothing is.
    is_harmless: bool,
    ahead: VecDeque<Ahead>,
    doing_ahead: Doing<Option<String>>,
}

/// So many requests of one connection may wait. A client that sends more is not read on until then.
const MAX_WAITING: usize = 1024;

impl Calls {
    fn new(app: Arc<App>, late: mpsc::UnboundedSender<Late>) -> Self {
        Self {
            app,
            late,
            line: VecDeque::new(),
            sub: Some(Sub::default()),
            doing: None,
            is_harmless: true,
            ahead: VecDeque::new(),
            doing_ahead: None,
        }
    }

    fn is_idle(&self) -> bool {
        self.doing.is_none() && self.doing_ahead.is_none()
    }

    fn has_room(&self) -> bool {
        self.line.len() + self.ahead.len() < MAX_WAITING
            && self.line.iter().map(|w| w.size).sum::<usize>() < MAX_LINE
    }

    fn project(&self) -> Option<ProjectId> {
        self.sub.as_ref()?.project
    }

    fn stops_daemon(&self) -> bool {
        self.sub.as_ref().is_some_and(|sub| sub.stop)
    }

    /// The client has sent `line`.
    fn take(&mut self, line: &str) {
        let size = line.len();
        let job = match serde_json::from_str::<Request>(line) {
            Ok(request) => match self.go_ahead(request) {
                Some(job) => job,
                None => return,
            },
            Err(e) => Job::Refuse(no_request(line, &e)),
        };
        self.line.push_back(Waiting { job, size });
    }

    /// Begins `request` now if it stops or answers what the client was already told of. What is left of
    /// it to do in its place in the line.
    fn go_ahead(&mut self, request: Request) -> Option<Job> {
        match &request.call {
            Call::TurnCancel { node_id } if !self.can_go_ahead() => {
                let (node_id, stopped) = (*node_id, Stopped::default());
                self.ahead.push_back(Ahead::Stop(node_id, stopped.clone()));
                self.begin_ahead();
                Some(Job::StopStarted {
                    id: request.id,
                    node_id,
                    stopped,
                })
            }
            Call::PermissionRespond { .. } if !self.can_go_ahead() => Some(Job::Call(request)),
            Call::TurnCancel { .. }
            | Call::AsideCancel { .. }
            | Call::ShellStop { .. }
            | Call::PermissionRespond { .. } => {
                self.ahead.push_back(Ahead::Call(Box::new(request)));
                self.begin_ahead();
                None
            }
            _ => Some(Job::Call(request)),
        }
    }

    /// All that is before it is harmless.
    fn can_go_ahead(&self) -> bool {
        self.is_harmless && self.line.iter().all(|w| is_harmless(&w.job))
    }

    fn begin_ahead(&mut self) {
        if self.doing_ahead.is_some() {
            return;
        }
        let Some(next) = self.ahead.pop_front() else {
            return;
        };
        let (app, late) = (self.app.clone(), self.late.clone());
        self.doing_ahead = Some(begin(&self.app, move || match next {
            // None of them asks or changes what the connection has.
            Ahead::Call(request) => answer(&app, *request, &mut Sub::default(), &late),
            Ahead::Stop(node_id, stopped) => {
                let _ = stopped.set(stop(&app, node_id)); // nobody else sets it
                None
            }
        }));
    }

    /// The next one of the line. Called when nothing is being done.
    fn begin_next(&mut self) {
        if let Some(next) = self.line.pop_front() {
            self.begin(next.job);
        }
    }

    /// Called when nothing is being done.
    fn begin(&mut self, job: Job) {
        self.is_harmless = is_harmless(&job);
        let mut sub = self.sub.take().expect("nothing is being done");
        let is_stop = |job: &Job| matches!(job, Job::StopStarted { .. });
        if !is_stop(&job) && !self.line.iter().any(|w| is_stop(&w.job)) {
            sub.started.clear(); // one that comes from here on ends these at once
        }
        let (app, late) = (self.app.clone(), self.late.clone());
        self.doing = Some(begin(&self.app, move || {
            let out = match job {
                Job::Call(request) => answer(&app, request, &mut sub, &late),
                Job::StopStarted {
                    id,
                    node_id,
                    stopped,
                } => {
                    let at_once = stopped.get().expect("it went ahead").clone();
                    let since = stop_started(&app, node_id, &sub.started);
                    let outcome = outcome(at_once.and(since).map(|()| Value::Null));
                    Some(encode(&Response { id, outcome }))
                }
                Job::Late(late) => Some(late()),
                Job::Refuse(no) => Some(encode(&no)),
            };
            (sub, out)
        }));
    }

    /// The answer of what is done next, if it has one now. Pends while nothing is being done. Cancel
    /// safe. Err: it panicked, and what it left half done nobody knows.
    async fn done(&mut self) -> Result<Option<String>, oneshot::error::RecvError> {
        async fn result<T>(doing: &mut Doing<T>) -> Result<T, oneshot::error::RecvError> {
            match doing {
                Some(doing) => doing.await,
                None => std::future::pending().await,
            }
        }
        tokio::select! {
            biased;
            out = result(&mut self.doing_ahead) => {
                self.doing_ahead = None;
                self.begin_ahead();
                out
            }
            done = result(&mut self.doing) => {
                (self.doing, self.is_harmless) = (None, true);
                let (sub, out) = done?;
                self.sub = Some(sub);
                Ok(out)
            }
        }
    }
}

/// Does `work` in a task of the daemon's, whose end waits for it, and keeps none of its threads from
/// the other tasks.
fn begin<T: Send + 'static>(
    app: &App,
    work: impl FnOnce() -> T + Send + 'static,
) -> oneshot::Receiver<T> {
    let (done, result) = oneshot::channel();
    app.spawn(async move {
        // Err: the connection is gone.
        let _ = done.send(in_place(work));
    });
    result
}

/// Whether a connection subscribed to `want` (if any) gets an event tagged `pid`. Permission
/// events go to every subscribed client: a user viewing project B must be able to approve a tool
/// for a turn running in A.
fn forwards(want: Option<ProjectId>, pid: ProjectId, ev: &Event) -> bool {
    pid == NO_PROJECT
        || want.is_some_and(|want| {
            pid == want
                || matches!(
                    ev,
                    Event::ControlRequest(_)
                        | Event::PermissionDeadline { .. }
                        | Event::PermissionResolved { .. }
                )
        })
}

enum Next {
    Event(Arc<Event>),
    /// So many events are gone that this connection has not read.
    Missed(u64),
    /// The daemon is going away.
    Closed,
}

/// Next event of `project` or of none; pends forever once the channel closed.
async fn next_event(rx: &mut Option<Events>, project: Option<ProjectId>) -> Next {
    let Some(rx) = rx else {
        return std::future::pending().await;
    };
    loop {
        match rx.recv().await {
            Ok((pid, ev)) if forwards(project, pid, &ev) => return Next::Event(ev),
            Ok(_) => continue,
            Err(broadcast::error::RecvError::Lagged(n)) => return Next::Missed(n),
            Err(broadcast::error::RecvError::Closed) => return Next::Closed,
        }
    }
}

/// Waits until `rx`, which nobody reads while a write is stuck, has missed events; how many.
async fn missed(rx: Option<&Events>) -> u64 {
    let Some(rx) = rx else {
        return std::future::pending().await;
    };
    let mut later = rx.resubscribe();
    loop {
        if let Some(n @ 1..) = rx.len().checked_sub(EVENTS_KEPT) {
            return n as u64;
        }
        if let Err(broadcast::error::RecvError::Closed) = later.recv().await {
            return std::future::pending().await;
        }
    }
}

/// The line that answers a request which was not answered at once. Made when it is written: events
/// that came after what the request did are written before it, so it says what is so by then.
type Late = Box<dyn FnOnce() -> String + Send>;

/// Run an asynchronous RPC handler off the socket reader loop and deliver its response (or an
/// `internal` error if the handler panics) so every request `id` is answered.
///
/// The handler runs directly in the daemon's task set (one task, no inner spawn), so
/// `Handle::shutdown` waits until it is cancelled: a synchronous store write it was doing
/// finishes first and nothing outlives the shutdown's final flush.
fn spawn_async_response<F>(app: &Arc<App>, id: u64, resp_tx: &mpsc::UnboundedSender<Late>, fut: F)
where
    F: std::future::Future<Output = Result<Value, RpcError>> + Send + 'static,
{
    spawn_late(app, id, resp_tx, fut, |_, v| Ok(v));
}

/// [`spawn_async_response`] whose answer is `now` of what `fut` gave.
fn spawn_late<T: Send + 'static>(
    app: &Arc<App>,
    id: u64,
    resp_tx: &mpsc::UnboundedSender<Late>,
    fut: impl Future<Output = Result<T, RpcError>> + Send + 'static,
    now: impl FnOnce(&App, T) -> Result<Value, RpcError> + Send + 'static,
) {
    let mut answer = Answer {
        id,
        tx: Some(resp_tx.clone()),
    };
    let app_c = app.clone();
    app.spawn(async move {
        let res = fut.await;
        answer.send(move || res.and_then(|v| now(&app_c, v)));
    });
}

/// [`spawn_async_response`] for a request that only waits when a turn has to stop first, or for one
/// before it that does ([`App::undo_order`]). Else it is done here and now, so the connection's next
/// request finds it done, as with any other. `now`: the answer, from the nodes as they are when it is
/// written.
fn answer_or_spawn(
    app: &Arc<App>,
    id: u64,
    resp_tx: &mpsc::UnboundedSender<Late>,
    fut: impl Future<Output = Result<Vec<Node>, RpcError>> + Send + 'static,
    now: fn(Vec<Node>) -> Result<Value, RpcError>,
) -> Option<Response> {
    let mut fut = Box::pin(fut);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match fut.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(r) => Some(Response {
            id,
            outcome: outcome(r.and_then(now)),
        }),
        std::task::Poll::Pending => {
            spawn_late(app, id, resp_tx, fut, move |app, nodes| {
                now(as_they_are(app, nodes)?)
            });
            None
        }
    }
}

/// `nodes` as the store has them now, without those deleted since.
fn as_they_are(app: &App, nodes: Vec<Node>) -> Result<Vec<Node>, RpcError> {
    let mut now = vec![];
    for n in nodes {
        if !app.store.is_hidden(n.id).map_err(internal)? {
            now.extend(app.store.get_node(n.id).map_err(internal)?);
        }
    }
    Ok(now)
}

fn outcome(r: Result<Value, RpcError>) -> Outcome {
    match r {
        Ok(v) => Outcome::Result(v),
        Err(e) => Outcome::Error(e),
    }
}

/// Answers one async request exactly once: with the handler's result, or, when the handler
/// unwinds or is cancelled without one, with an `internal` error.
struct Answer {
    id: u64,
    tx: Option<mpsc::UnboundedSender<Late>>,
}

impl Answer {
    fn send(&mut self, res: impl FnOnce() -> Result<Value, RpcError> + Send + 'static) {
        let Some(tx) = self.tx.take() else { return };
        let id = self.id;
        // Err only means the connection is gone.
        let _ = tx.send(Box::new(move || {
            encode(&Response {
                id,
                outcome: outcome(res()),
            })
        }));
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        let e = if std::thread::panicking() {
            internal("request task panicked")
        } else {
            internal("request task aborted")
        };
        self.send(move || Err(e));
    }
}

/// The answer to a line that is no request. It echoes the id back if the line got that far, so the
/// client can match the error.
fn no_request(line: &str, e: &serde_json::Error) -> Response {
    let id = serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|v| v["id"].as_u64())
        .unwrap_or(0);
    Response {
        id,
        outcome: Outcome::Error(bad_request(format!("invalid request: {e}"))),
    }
}

/// Does what the client asks; `None`: the answer comes later, through `late`.
fn answer(
    app: &Arc<App>,
    request: Request,
    sub: &mut Sub,
    late: &mpsc::UnboundedSender<Late>,
) -> Option<String> {
    let Request { id, call } = request;
    let app_c = app.clone();
    let resp = match call {
        Call::NodeList { project_id } => match node_list(app, id, project_id) {
            Ok(line) => return Some(line),
            Err(e) => Some(Response {
                id,
                outcome: Outcome::Error(e),
            }),
        },
        Call::ChatDescribe { node_id } => {
            spawn_async_response(app, id, late, async move {
                describe::describe(&app_c, node_id).await.and_then(to_value)
            });
            None
        }
        Call::ProjectFiles {
            project_id,
            query,
            limit,
        } => {
            spawn_async_response(app, id, late, async move {
                files::list(&app_c, project_id, query, limit)
                    .await
                    .and_then(to_value)
            });
            None
        }
        // It waits until the shell is over.
        Call::ShellStop { shell_id } => {
            spawn_async_response(app, id, late, async move {
                shells::stop(&app_c, shell_id).await.and_then(to_value)
            });
            None
        }
        Call::TurnRestore { node_id } => {
            let restore = async move { Ok(vec![start::restore_attempt(&app_c, node_id).await?]) };
            // (`null`: it was deleted since.)
            answer_or_spawn(app, id, late, restore, |n| to_value(n.first()))
        }
        Call::NodeDelete { node_id } => {
            let delete = async move {
                chat::delete_branch(&app_c, node_id).await?;
                Ok(vec![])
            };
            answer_or_spawn(app, id, late, delete, |_| Ok(Value::Null))
        }
        Call::NodeRestore { node_id } => {
            let restore = async move { chat::restore_branch(&app_c, node_id).await };
            answer_or_spawn(app, id, late, restore, to_value)
        }
        call => Some(Response {
            id,
            outcome: outcome(dispatch(app, id, call, sub)),
        }),
    };
    resp.map(|r| encode(&r))
}

/// `canvas.set` input: finite numbers, zoom > 0, sizes >= 0, known kinds, at most 4096 windows,
/// every section sound ([`check_section`]), and each View in one of them.
fn check_layout(l: &CanvasLayout) -> Result<(), RpcError> {
    let bad = |m: &str| Err(bad_request(m));
    if l.windows.len() > 4096 || l.sections.len() > 4096 {
        return bad("at most 4096 windows and 4096 sections");
    }
    if let Some(c) = l.camera
        && !(c.x.is_finite() && c.y.is_finite() && c.zoom.is_finite() && c.zoom > 0.0)
    {
        return bad("camera needs finite x, y and a zoom > 0");
    }
    for w in &l.windows {
        if w.kind == clerse_protocol::WindowKind::Unknown {
            return bad("window kind must be chat, branch or view");
        }
        if ![w.x, w.y, w.w, w.h].iter().all(|n| n.is_finite()) || w.w < 0.0 || w.h < 0.0 {
            return bad("window needs finite x, y and a size >= 0");
        }
    }
    let mut roots = std::collections::HashSet::new();
    for s in &l.sections {
        if !roots.insert(s.root) {
            return bad("one section per chat");
        }
        check_section(s).map_err(bad_request)?;
    }
    let cards = |s: &SectionLayout| s.windows.iter().flat_map(|w| w.cards.clone()).collect();
    let cards: Vec<Vec<_>> = l.sections.iter().map(cards).collect();
    if !distinct(&cards.concat()) {
        return bad("a View may be in one section");
    }
    Ok(())
}

/// Tiles one section tree or its memory of left tiles may hold; as many windows, own widths and
/// tabs.
const MAX_TILES: usize = 256;
/// Views one Views window may own.
const MAX_CARDS: usize = 4096;
/// Ids of Views windows: the client packs one with its chat's id into a window id, 16 bits wide.
const WINDOW_IDS: std::ops::RangeInclusive<i64> = 1..=0xFFFF;
/// Longest name of a Views window (the rename field's limit).
const MAX_VIEWS_NAME: usize = 80;

/// One section of a `canvas.set`: a finite box with a size, the chat on top of the left column and
/// nowhere else, shares inside their split, every tile, window and tab at most once. Ids of
/// branches, Views and windows that do not exist are fine: the client drops them.
fn check_section(s: &SectionLayout) -> Result<(), &'static str> {
    let width = |n: f64| n.is_finite() && n > 0.0;
    if ![s.x, s.y].iter().all(|n| n.is_finite()) || ![s.w, s.h, s.chat_w].into_iter().all(width) {
        return Err("section needs finite x, y and a size > 0");
    }
    if !s.col.chat_on_top() {
        return Err("the chat must be the top tile of col");
    }
    let tiles: Vec<&SectionTile> = (s.col.leaves().into_iter())
        .chain(s.tree.iter().flat_map(|t| t.leaves()))
        .collect();
    if !distinct(&tiles) {
        return Err("a tile may be in a section once");
    }
    let many = [s.widths.len(), s.windows.len(), s.stacks.len()];
    if many.into_iter().any(|n| n > MAX_TILES) {
        return Err("at most 256 widths, windows and stacks in a section");
    }
    if !s.widths.iter().all(|t| width(t.w)) {
        return Err("a tile's own width must be > 0");
    }
    let was = |a: &AwayTile<SectionTile>| {
        (a.section.as_ref()).is_none_or(|w| width(w.w) && width(w.chat_w))
    };
    if !s.away.iter().all(was) {
        return Err("a left tile's section needs widths > 0");
    }
    if s.away.iter().any(|a| tiles.contains(&&a.tile)) {
        return Err("a tile that shows has no place it left");
    }
    let named = (tiles.iter().copied())
        .chain(s.widths.iter().map(|w| &w.tile))
        .chain(s.away.iter().flat_map(|a| a.beside.iter().chain([&a.tile])))
        .filter_map(|t| match t {
            SectionTile::Views(id) => Some(*id),
            _ => None,
        })
        .chain(s.windows.iter().map(|w| w.id))
        .chain(s.stacks.iter().flat_map(|k| k.tabs.iter().copied()));
    if !named.into_iter().all(|id| WINDOW_IDS.contains(&id)) {
        return Err("a Views window's id must be 1 to 65535");
    }
    check_tiles(Some(&s.col), &[])?;
    check_tiles(s.tree.as_ref(), &s.away)?;
    let ids: Vec<_> = s.windows.iter().map(|w| w.id).collect();
    let cards: Vec<_> = s.windows.iter().flat_map(|w| &w.cards).collect();
    let tabs: Vec<_> = s.stacks.iter().flat_map(|k| &k.tabs).collect();
    if !distinct(&ids) || !distinct(&cards) || !distinct(&tabs) {
        return Err("a Views window, a View and a tab may be in a section once");
    }
    if tabs.len() > MAX_TILES || !s.stacks.iter().all(|k| k.tabs.contains(&k.shown)) {
        return Err("a stack shows one of its at most 256 tabs");
    }
    for w in &s.windows {
        if w.name.chars().count() > MAX_VIEWS_NAME || w.name.chars().any(char::is_control) {
            return Err("a window's name: at most 80 characters, no control characters");
        }
        if w.cards.len() > MAX_CARDS {
            return Err("at most 4096 Views in a window");
        }
        check_tiles(w.tree.as_ref(), &w.away)?;
    }
    Ok(())
}

fn distinct<T: Eq + std::hash::Hash>(all: &[T]) -> bool {
    all.iter().collect::<std::collections::HashSet<_>>().len() == all.len()
}

fn check_tiles<T: Eq + std::hash::Hash>(
    tree: Option<&TileTree<T>>,
    away: &[AwayTile<T>],
) -> Result<(), &'static str> {
    let inside = |r: f64| r > 0.0 && r < 1.0;
    if let Some(t) = tree {
        let leaves = t.leaves();
        if leaves.len() > MAX_TILES {
            return Err("at most 256 tiles in a section");
        }
        if !distinct(&leaves) {
            return Err("a tile may be in a section once");
        }
        if !t.shares().into_iter().all(inside) {
            return Err("a split's share must be between 0 and 1");
        }
    }
    if away.len() > MAX_TILES || away.iter().any(|a| a.beside.len() > MAX_TILES) {
        return Err("at most 256 tiles in a section");
    }
    if !away.iter().all(|a| inside(a.share)) {
        return Err("a left tile needs a share between 0 and 1");
    }
    Ok(())
}

fn to_value<T: serde::Serialize>(v: T) -> Result<Value, RpcError> {
    serde_json::to_value(v).map_err(internal)
}

/// The whole answer to `node.list`, one line. It is by far the longest the daemon gives, so it is
/// written message by message: as a list and then as a `Value` it took ten times its own size.
fn node_list(app: &App, id: u64, project: ProjectId) -> Result<String, RpcError> {
    let store = &app.store;
    if store.get_project(project).map_err(internal)?.is_none() {
        return Err(not_found(format!("no project {project}")));
    }
    let mut line = format!(r#"{{"id":{id},"result":["#).into_bytes();
    let mut first = true;
    store
        .each_visible_node(project, |n| {
            if !std::mem::take(&mut first) {
                line.push(b',');
            }
            serde_json::to_writer(&mut line, &n).expect("protocol types always serialize");
        })
        .map_err(internal)?;
    line.extend_from_slice(b"]}\n");
    String::from_utf8(line).map_err(internal)
}

/// `canvas.get`: the connection has seen the canvas as it is now.
fn canvas_get(app: &App, project: ProjectId, sub: &mut Sub) -> Result<CanvasLayout, RpcError> {
    let stored = app.canvases_stored();
    let layout = read_layout(app, project)?;
    let times = stored.get(&project).copied().unwrap_or(0);
    sub.canvases_seen.insert(project, times);
    Ok(layout)
}

/// `canvas.set`: a layout is stored whole, so one made from an older one than is there would take
/// back what another window did.
fn canvas_set(
    app: &App,
    project: ProjectId,
    layout: CanvasLayout,
    sub: &mut Sub,
) -> Result<(), RpcError> {
    let mut stored = app.canvases_stored();
    let times = stored.entry(project).or_default();
    match sub.canvases_seen.get(&project) {
        Some(seen) if seen != times => {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "another window changed this canvas: read it again",
            ));
        }
        Some(_) => {}
        None => drop(read_layout(app, project)?), // so one that does not read is not lost
    }
    let layout = to_value(layout)?;
    (app.store
        .set_setting(&format!("project:{project}"), CANVAS, &layout))
    .map_err(internal)?;
    *times += 1;
    sub.canvases_seen.insert(project, *times);
    Ok(())
}

/// The setting a workspace's canvas is stored in.
// ponytail: one row per project (`project:<id>/canvas_layout`), no table of its own: always read
// and written whole.
const CANVAS: &str = "canvas_layout";

/// The stored canvas; an empty one when there is none, or when it does not read (`settings.set`
/// can write the row, and an older version may have allowed more): that one is kept beside.
fn read_layout(app: &App, project: ProjectId) -> Result<CanvasLayout, RpcError> {
    let scope = format!("project:{project}");
    let v = app.store.get_setting(&scope, CANVAS).map_err(internal)?;
    let layout = v
        .and_then(|v| serde_json::from_value::<CanvasLayout>(v).ok())
        // One stored before that was refused may list a View in two sections.
        .map(|mut l| {
            l.one_place(&[]);
            l
        })
        .filter(|l| check_layout(l).is_ok());
    if let Some(l) = layout {
        return Ok(l);
    }
    if (app
        .store
        .set_setting_aside(&scope, CANVAS, crate::data::store::now_ms()))
    .map_err(internal)?
    {
        eprintln!("clerse-daemon: the canvas of workspace {project} does not read: kept beside");
    }
    Ok(CanvasLayout::default())
}

/// `turn.cancel`: ends the turn of the window that `node_id` is in, else the agents that work on
/// there; without one, every turn. A shell that waits there to be told is not: a reply would begin
/// behind the Stop.
fn stop(app: &Arc<App>, node_id: Option<NodeId>) -> Result<(), RpcError> {
    let stopped = node_id.is_some_and(|id| app.cancel_turn_of(id));
    // Before the look for a turn: one that tells a shell either is there by then or never comes.
    shells::untell(app, node_id, None)?;
    if stopped {
        return Ok(());
    }
    let Some(id) = node_id else {
        app.cancel_turns(None);
        return Ok(());
    };
    // No turn's window changes between the look and the Stop.
    let _order = app.clear_changes();
    let head = mode::window_head(&app.store, id)?;
    if !app.cancel_turns(Some(head)) {
        execution::pool::Pool::stop_agents(app, head);
    }
    Ok(())
}

/// Ends those of `started` that are in the window of `node_id`, or all. No other turn: one that runs
/// there by now can be a later one, of another client.
fn stop_started(app: &App, node_id: Option<NodeId>, started: &[Started]) -> Result<(), RpcError> {
    if started.is_empty() {
        return Ok(());
    }
    for one in started {
        if let Started::Telling(shell) = one {
            shells::untell(app, node_id, Some(*shell))?;
        }
    }
    let _order = app.clear_changes();
    let window = |id| mode::window_head(&app.store, id);
    let head = node_id.map(window).transpose()?;
    for one in started {
        let reply = match one {
            Started::Reply(reply) => Some(*reply),
            Started::Telling(shell) => shells::reply_telling(app, *shell)?,
        };
        if let Some(reply) = reply
            && (head.is_none() || head == Some(window(reply)?))
        {
            app.cancel_turn_of(reply);
        }
    }
    Ok(())
}

fn dispatch(app: &Arc<App>, id: u64, call: Call, sub: &mut Sub) -> Result<Value, RpcError> {
    let store = &app.store;
    let project_exists = |id: ProjectId| -> Result<(), RpcError> {
        match store.get_project(id).map_err(internal)? {
            Some(_) => Ok(()),
            None => Err(not_found(format!("no project {id}"))),
        }
    };
    match call {
        Call::ProjectList {} => to_value(store.list_projects().map_err(internal)?),
        Call::ProjectUpdate {
            project_id,
            collection_id,
            state,
        } => to_value(projects::update_project(
            app,
            project_id,
            collection_id,
            state,
        )?),
        Call::ProjectUpdateMany { updates } => to_value(projects::update_projects(app, &updates)?),
        Call::CollectionList {} => to_value(collections::list(app)?),
        Call::CollectionAdd { name } => to_value(collections::add(app, &name)?),
        Call::CollectionMove { collection_id, to } => {
            to_value(collections::move_to(app, collection_id, to)?)
        }
        Call::CollectionDelete { collection_id } => {
            to_value(collections::delete(app, collection_id)?)
        }
        Call::CollectionRestore {
            collection_id,
            project_ids,
        } => to_value(collections::restore(app, collection_id, &project_ids)?),
        Call::ChatUpdate {
            node_id,
            title,
            tab_named,
            description,
            by,
            collection,
            state,
        } => to_value(chat::update_chat(
            app,
            node_id,
            chat::ChatPatch {
                title,
                tab_named,
                description,
                by,
                collection,
                state,
                off_canvas: None,
            },
        )?),
        Call::ChatCanvas {
            node_id,
            off_canvas,
        } => to_value(chat::update_chat(
            app,
            node_id,
            chat::ChatPatch {
                title: None,
                tab_named: None,
                description: None,
                by: clerse_protocol::Author::Owner,
                collection: None,
                state: None,
                off_canvas: Some(off_canvas),
            },
        )?),
        Call::ReplyUpdate {
            node_id,
            hidden,
            display_text,
        } => to_value(chat::update_reply(app, node_id, hidden, display_text)?),
        Call::ProjectAdd {
            path,
            collection_id,
        } => {
            let (path, name) = projects::folder_at(app, &path)?;
            to_value(projects::add_project(app, &path, &name, collection_id)?)
        }
        Call::PlanGet { node_id } => {
            store
                .get_node(node_id)
                .map_err(internal)?
                .ok_or_else(|| not_found(format!("no node {node_id}")))?;
            let tasks = store.plan_at(node_id).map_err(internal)?;
            to_value(tasks.map(|p| p.0).unwrap_or_default())
        }
        Call::BranchCreate {
            project_id,
            parent_id,
            message_id,
            options,
        } => {
            project_exists(project_id)?;
            to_value(chat::create_branch(
                app, project_id, parent_id, message_id, options,
            )?)
        }
        Call::BranchDock { node_id, docked } => to_value(chat::dock_branch(app, node_id, docked)?),
        Call::TurnSend {
            node_id,
            prompt,
            options,
            attachments,
        } => {
            let turn = start::start_turn(app, node_id, prompt, options, attachments, id)?;
            sub.started.push(Started::Reply(turn.assistant_node.id));
            to_value(turn)
        }
        Call::AsideAsk { node_id, prompt } => {
            to_value(crate::features::btw::ask(app, node_id, prompt)?)
        }
        Call::AsideList { project_id } => {
            project_exists(project_id)?;
            to_value(store.list_asides(project_id).map_err(internal)?)
        }
        Call::AsideCancel { aside_id } => {
            crate::features::btw::cancel(app, aside_id);
            Ok(Value::Null)
        }
        Call::AsideDelete { aside_id } => {
            crate::features::btw::delete(app, aside_id)?;
            Ok(Value::Null)
        }
        Call::AsideRestore { aside_id } => to_value(crate::features::btw::restore(app, aside_id)?),
        Call::AsideBranch { aside_id } => {
            let aside = crate::features::btw::branch(app, aside_id)?;
            let reply = aside.branch_node_id.and_then(|head| app.reply_in(head));
            sub.started.extend(reply.map(Started::Reply));
            to_value(aside)
        }
        Call::ViewList { project_id } => {
            project_exists(project_id)?;
            to_value(store.list_views(project_id).map_err(internal)?)
        }
        Call::ViewCreate {
            project_id,
            node_id,
            linked_id,
            state,
            item,
        } => to_value(crate::features::views::create(
            app, project_id, node_id, linked_id, state, item,
        )?),
        Call::ViewUpdate {
            view_id,
            state,
            item,
            linked_id,
            unlink,
            place,
            tile,
        } => to_value(crate::features::views::update(
            app,
            view_id,
            crate::features::views::Patch {
                state,
                item,
                linked_id,
                unlink,
                place,
                tile,
            },
        )?),
        Call::ViewDelete { view_id } => {
            crate::features::views::delete(app, view_id)?;
            Ok(Value::Null)
        }
        Call::ViewRestore { view_id } => to_value(crate::features::views::restore(app, view_id)?),
        Call::AttachmentGet { id } => match store.get_attachment(id).map_err(internal)? {
            Some(a) => to_value(a),
            None => Err(not_found(format!("no attachment {id}"))),
        },
        Call::TurnResend {
            node_id,
            prompt,
            options,
        } => {
            let turn = start::resend_turn(app, node_id, prompt, options, id)?;
            sub.started.push(Started::Reply(turn.assistant_node.id));
            to_value(turn)
        }
        Call::ContextUsage { node_id } => to_value(context::stored(app, node_id)?),
        Call::ContextRefresh { node_id } => to_value(context::refresh(app, node_id)?),
        Call::TurnCancel { node_id } => {
            stop(app, node_id)?;
            Ok(Value::Null)
        }
        Call::EventsSubscribe { project_id } => {
            project_exists(project_id)?;
            // The connection has listened since it connected, so a request raised before the
            // snapshot below is not lost.
            sub.project = Some(project_id);
            to_value(app.perms.pending())
        }
        Call::InboxList { since } => to_value(permissions::inbox(app, since)?),
        Call::PermissionRespond {
            request_id,
            decision,
            updated_input,
            message,
        } => {
            permissions::respond(app, &request_id, decision, updated_input, message)?;
            Ok(Value::Null)
        }
        Call::AccountList {} => to_value(accounts::list(app)?),
        Call::AccountAdd {
            driver,
            name,
            bin,
            config_dir,
        } => to_value(accounts::add(app, driver, name, bin, config_dir)?),
        Call::AccountUpdate {
            account_id,
            name,
            bin,
            config_dir,
        } => to_value(accounts::update(app, account_id, name, bin, config_dir)?),
        Call::AccountModels { account_id } => {
            accounts::ask_models(app, account_id)?;
            Ok(Value::Null)
        }
        Call::UsageLimits {} => to_value(app.store.usage_limits().map_err(internal)?),
        Call::UsageRefresh { account_id } => to_value(usage::refresh(app, account_id)?),
        Call::FolderGet { project_id, driver } => to_value(folder::get(app, project_id, driver)?),
        Call::FolderAnswer {
            project_id,
            driver,
            claude,
            seen,
        } => to_value(folder::answer(
            app,
            project_id,
            driver,
            claude,
            seen.as_deref(),
        )?),
        Call::FolderList {} => to_value(folder::list(app)?),
        Call::AllowRuleList {} => to_value(permissions::allow_rules(app)?),
        Call::AllowRuleDelete { rule_id } => {
            permissions::delete_rule(app, rule_id)?;
            Ok(Value::Null)
        }
        Call::AllowRuleRestore { rule_id } => {
            permissions::restore_rule(app, rule_id)?;
            Ok(Value::Null)
        }
        Call::CanvasGet { project_id } => {
            project_exists(project_id)?;
            to_value(canvas_get(app, project_id, sub)?)
        }
        Call::CanvasSet { project_id, layout } => {
            project_exists(project_id)?;
            check_layout(&layout)?;
            canvas_set(app, project_id, layout, sub)?;
            Ok(Value::Null)
        }
        Call::SettingsGet { scope, key } => Ok(store
            .get_setting(&scope, &key)
            .map_err(internal)?
            .unwrap_or(json!(null))),
        Call::SettingsSet { scope, key, value } => {
            if mode::is_protected_setting(&scope, &key) {
                return Err(bad_request(
                    "permission_mode cannot be set through settings.set; use chat.set_mode",
                ));
            }
            if folder::is_protected_setting(&key) {
                return Err(bad_request("use folder.answer"));
            }
            // `global/model` goes straight to `--model`: same check as a turn's own model.
            // `null` or "" clears it (the settings sheet's "claude's default").
            if scope == "global" && key == "model" {
                match &value {
                    Value::Null => {}
                    Value::String(m) if m.is_empty() => {}
                    Value::String(m) => start::check_model(m)?,
                    _ => return Err(bad_request("model must be a string or null")),
                }
            }
            // How many windows may run a turn at once (ADR 0008), or null for 2.
            if scope == "global" && key == "max_concurrent_turns" {
                match value.as_u64() {
                    Some(1..=MAX_TURNS) => {}
                    _ if value.is_null() => {}
                    _ => {
                        return Err(bad_request(format!(
                            "max_concurrent_turns must be 1-{MAX_TURNS} or null"
                        )));
                    }
                }
            }
            // What a timed-out request does besides being denied: "continue" or "stop" the turn.
            if scope == "global"
                && key == permissions::ON_TIMEOUT_KEY
                && !value.is_null()
                && !value
                    .as_str()
                    .is_some_and(|v| permissions::ON_TIMEOUT_VALUES.contains(&v))
            {
                return Err(bad_request(format!(
                    "{key} must be \"continue\", \"stop\" or null"
                )));
            }
            // What reads these takes no other type for the default (`Store::global`).
            let typed = match (scope.as_str(), key.as_str()) {
                ("global", permissions::TIMEOUT_KEY) => Some(("a number", value.is_number())),
                ("global", permissions::QUESTIONS_WAIT_KEY | "context_by_resume") => {
                    Some(("true, false", value.is_boolean()))
                }
                ("global", "claude_bin") => Some(("a string", value.is_string())),
                _ => None,
            };
            if let Some((what, false)) = typed
                && !value.is_null()
            {
                return Err(bad_request(format!("{key} must be {what} or null")));
            }
            // Persistent processes (ADR 0009): the memory of idle ones and how long they stay (seconds). Agents that
            // chats start, at once (ADR 0031).
            let range = match (scope.as_str(), key.as_str()) {
                ("global", "live_memory_mb") => Some(0..=execution::pool::MAX_MEMORY_MB),
                ("global", "live_idle_secs") => Some(1..=86_400),
                ("global", "max_agents") => Some(0..=MAX_AGENTS),
                _ => None,
            };
            if let Some(range) = range
                && !value.is_null()
                && !value.as_u64().is_some_and(|n| range.contains(&n))
            {
                return Err(bad_request(format!(
                    "{key} must be {}-{} or null",
                    range.start(),
                    range.end()
                )));
            }
            if scope == "global" && key == permissions::QUESTIONS_WAIT_KEY {
                permissions::set_questions_wait(app, &value)?;
                return Ok(Value::Null);
            }
            store.set_setting(&scope, &key, &value).map_err(internal)?;
            if matches!(key.as_str(), "live_memory_mb" | "live_idle_secs") {
                app.live.trim(app);
            }
            Ok(Value::Null)
        }
        Call::UsageCost {
            days,
            tz_offset_min,
        } => {
            if !(1..=365).contains(&days) {
                return Err(bad_request("days must be 1-365"));
            }
            if !(-840..=840).contains(&tz_offset_min) {
                return Err(bad_request("tz_offset_min must be -840..=840"));
            }
            let report = store
                .cost_report(days, tz_offset_min, crate::data::store::now_ms())
                .map_err(internal)?;
            to_value(report)
        }
        Call::ChatCommands {
            node_id,
            account_id,
        } => to_value(commands::list(app, node_id, account_id)?),
        Call::ChatSetMode {
            node_id,
            mode,
            account_id,
        } => to_value(mode::set_mode(app, node_id, mode, account_id)?),
        Call::ChatGetMode { node_id } => to_value(mode::get_mode(app, node_id)?),
        Call::ChatClear { node_id } => to_value(clear::clear_window(app, node_id)?),
        Call::DaemonVersion {} => to_value(DaemonVersion {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol: PROTOCOL,
            started_at: app.started_at,
            work: app.work(),
            put_aside: (app.store.put_aside()).map(|p| p.display().to_string()),
            replaced: (app.program.as_ref()).is_some_and(|p| p.replaced()),
        }),
        Call::DaemonStop { force } => {
            app.accept_stop(force)?;
            sub.stop = true;
            Ok(Value::Null)
        }
        Call::AgentList { node_id } => to_value(agents::list(app, node_id)?),
        Call::AgentNodes { agent_id } => to_value(agents::nodes(app, agent_id)?),
        Call::ShellList { node_id } => to_value(shells::list(app, node_id)?),
        Call::ShellRunning {} => to_value(app.store.running_shells().map_err(internal)?),
        Call::ShellOutput { shell_id, from } => to_value(shells::output(app, shell_id, from)?),
        Call::ShellTell { shell_id } => {
            let shell = shells::tell(app, shell_id)?;
            sub.started.push(Started::Telling(shell_id));
            to_value(shell)
        }
        Call::NodeList { .. }
        | Call::ChatDescribe { .. }
        | Call::ProjectFiles { .. }
        | Call::ShellStop { .. }
        | Call::NodeDelete { .. }
        | Call::NodeRestore { .. }
        | Call::TurnRestore { .. } => {
            unreachable!("handled in answer")
        }
    }
}

#[cfg(test)]
mod tests;
