//! Unix-socket server: NDJSON requests in, responses + subscribed events out.

use crate::control::permissions;
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start;
use crate::execution::start::{MAX_AGENTS, MAX_TURNS};
use crate::features::{
    accounts, agents, chat, clear, collections, commands, context, files, folder, mode, shells,
    usage,
};
use crate::{App, EVENTS_KEPT, NO_PROJECT, execution, lock};
use clerse_protocol::{
    AwayTile, Call, CanvasLayout, DaemonVersion, ErrorCode, Event, Node, Outcome, PROTOCOL,
    ProjectId, Request, Response, RpcError, SectionLayout, SectionTile, TileTree, encode,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileTypeExt;
use std::path::Path;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;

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

/// One task per connection; one loop writes both responses and events. `biased` drains queued
/// events before reading the next request, so a client sees each response followed by the
/// events it caused, before anything about its next request. Long-running or blocking async RPCs
/// (`chat.describe`, `project.files`) run on spawned tasks and deliver their responses through
/// `resp_tx` ([`Late`]) so events and other RPCs on the same connection never block.
///
/// A client that missed events is let go of: it connects again and reads everything anew, where one
/// that is told nothing would show a chat without its permission card.
pub async fn serve(app: Arc<App>, stream: UnixStream) {
    let (rd, mut wr) = stream.into_split();
    let mut rd = BufReader::new(rd);
    let mut buf = Vec::new();
    let mut sub = Sub {
        project: None,
        canvases_seen: HashMap::new(),
        stop: false,
        rx: Some(app.events.subscribe()),
    };
    let (resp_tx, mut resp_rx) = tokio::sync::mpsc::unbounded_channel::<Late>();
    loop {
        let out = tokio::select! {
            biased;
            ev = next_event(&mut sub) => match ev {
                Next::Event(ev) => encode(&*ev),
                Next::Missed(n) => {
                    say_missed(n);
                    break;
                }
                Next::Closed => { sub.rx = None; continue } // don't spin on it
            },
            Some(late) = resp_rx.recv() => late(),
            line = read_line(&mut rd, &mut buf, MAX_LINE) => match line {
                Line::Got(line) if line.trim().is_empty() => continue,
                Line::Got(line) => match handle_line(&app, &line, &mut sub, &resp_tx) {
                    Some(resp) => resp,
                    None => continue,
                },
                Line::TooLong => {
                    // Answer, then drop the connection: the rest of the line cannot be trusted.
                    let r = Response {
                        id: 0,
                        outcome: Outcome::Error(bad_request(format!(
                            "request line over {} MB",
                            MAX_LINE >> 20
                        ))),
                    };
                    write(&mut wr, &sub, &encode(&r)).await;
                    // Discard what is still coming (not buffered), or closing with unread data
                    // resets the connection and the client never sees the answer.
                    let _ = tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        tokio::io::copy(&mut rd, &mut tokio::io::sink()),
                    )
                    .await;
                    break;
                }
                Line::Eof => break, // EOF or read error: client gone
            },
        };
        let written = write(&mut wr, &sub, &out).await;
        drop(out);
        app.worked.notify_one();
        if sub.stop {
            app.stop.notify_one();
        }
        if !written {
            break;
        }
    }
}

/// False: the client is gone, or reads so slowly that it missed events meanwhile.
async fn write(wr: &mut OwnedWriteHalf, sub: &Sub, out: &str) -> bool {
    tokio::select! {
        biased;
        written = wr.write_all(out.as_bytes()) => written.is_ok(),
        n = missed(sub.rx.as_ref()) => {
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
    rd: &mut BufReader<tokio::net::unix::OwnedReadHalf>,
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

/// What one connection receives. It listens from the moment it connects, for the events about no
/// one workspace ([`NO_PROJECT`]: the lists a Hub with no workspace open still needs, e.g.
/// `project_updated`, `collections_updated`); `events.subscribe` adds a workspace (see [`forwards`]).
struct Sub {
    project: Option<ProjectId>,
    /// Of `App::canvases_stored`, what it has read or stored itself.
    canvases_seen: HashMap<ProjectId, u64>,
    /// `daemon.stop` was accepted: the daemon goes once the answer is written.
    stop: bool,
    /// `None` once the channel closed (the daemon is going away).
    rx: Option<broadcast::Receiver<(ProjectId, Arc<Event>)>>,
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
                    Event::ControlRequest(_) | Event::PermissionResolved { .. }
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

/// Next event this connection gets; pends forever once the channel closed.
async fn next_event(sub: &mut Sub) -> Next {
    let Sub { project, rx, .. } = sub;
    let Some(rx) = rx else {
        return std::future::pending().await;
    };
    loop {
        match rx.recv().await {
            Ok((pid, ev)) if forwards(*project, pid, &ev) => return Next::Event(ev),
            Ok(_) => continue,
            Err(broadcast::error::RecvError::Lagged(n)) => return Next::Missed(n),
            Err(broadcast::error::RecvError::Closed) => return Next::Closed,
        }
    }
}

/// Waits until `rx`, which nobody reads while a write is stuck, has missed events; how many.
async fn missed(rx: Option<&broadcast::Receiver<(ProjectId, Arc<Event>)>>) -> u64 {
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
fn spawn_async_response<F>(
    app: &Arc<App>,
    id: u64,
    resp_tx: &tokio::sync::mpsc::UnboundedSender<Late>,
    fut: F,
) where
    F: std::future::Future<Output = Result<Value, RpcError>> + Send + 'static,
{
    spawn_late(app, id, resp_tx, fut, |_, v| Ok(v));
}

/// [`spawn_async_response`] whose answer is `now` of what `fut` gave.
fn spawn_late<T: Send + 'static>(
    app: &Arc<App>,
    id: u64,
    resp_tx: &tokio::sync::mpsc::UnboundedSender<Late>,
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
    resp_tx: &tokio::sync::mpsc::UnboundedSender<Late>,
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
    tx: Option<tokio::sync::mpsc::UnboundedSender<Late>>,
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

fn handle_line(
    app: &Arc<App>,
    line: &str,
    sub: &mut Sub,
    resp_tx: &tokio::sync::mpsc::UnboundedSender<Late>,
) -> Option<String> {
    let resp = match serde_json::from_str::<Request>(line) {
        Ok(Request {
            id,
            call: Call::NodeList { project_id },
        }) => match node_list(app, id, project_id) {
            Ok(line) => return Some(line),
            Err(e) => Some(Response {
                id,
                outcome: Outcome::Error(e),
            }),
        },
        Ok(Request {
            id,
            call: Call::ChatDescribe { node_id },
        }) => {
            let app_c = app.clone();
            spawn_async_response(app, id, resp_tx, async move {
                chat::describe(&app_c, node_id).await.and_then(to_value)
            });
            None
        }
        Ok(Request {
            id,
            call:
                Call::ProjectFiles {
                    project_id,
                    query,
                    limit,
                },
        }) => {
            let app_c = app.clone();
            spawn_async_response(app, id, resp_tx, async move {
                files::list(&app_c, project_id, query, limit)
                    .await
                    .and_then(to_value)
            });
            None
        }
        // It waits until the shell is over.
        Ok(Request {
            id,
            call: Call::ShellStop { shell_id },
        }) => {
            let app_c = app.clone();
            spawn_async_response(app, id, resp_tx, async move {
                shells::stop(&app_c, shell_id).await.and_then(to_value)
            });
            None
        }
        Ok(Request {
            id,
            call: Call::TurnRestore { node_id },
        }) => {
            let app_c = app.clone();
            let restore = async move { Ok(vec![start::restore_attempt(&app_c, node_id).await?]) };
            // (`null`: it was deleted since.)
            answer_or_spawn(app, id, resp_tx, restore, |n| to_value(n.first()))
        }
        Ok(Request {
            id,
            call: Call::NodeDelete { node_id },
        }) => {
            let app_c = app.clone();
            let delete = async move {
                chat::delete_branch(&app_c, node_id).await?;
                Ok(vec![])
            };
            answer_or_spawn(app, id, resp_tx, delete, |_| Ok(Value::Null))
        }
        Ok(Request {
            id,
            call: Call::NodeRestore { node_id },
        }) => {
            let app_c = app.clone();
            let restore = async move { chat::restore_branch(&app_c, node_id).await };
            answer_or_spawn(app, id, resp_tx, restore, to_value)
        }
        Ok(req) => Some(Response {
            id: req.id,
            outcome: outcome(dispatch(app, req.id, req.call, sub)),
        }),
        Err(e) => {
            // Echo the id back if the line got that far, so the client can match the error.
            let id = serde_json::from_str::<Value>(line)
                .ok()
                .and_then(|v| v["id"].as_u64())
                .unwrap_or(0);
            Some(Response {
                id,
                outcome: Outcome::Error(bad_request(format!("invalid request: {e}"))),
            })
        }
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
        } => to_value(chat::update_project(app, project_id, collection_id, state)?),
        Call::ProjectUpdateMany { updates } => to_value(chat::update_projects(app, &updates)?),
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
            let canon =
                std::fs::canonicalize(&path).map_err(|e| bad_request(format!("{path}: {e}")))?;
            if !canon.is_dir() {
                return Err(bad_request(format!("{path} is not a directory")));
            }
            let path = canon
                .to_str()
                .ok_or_else(|| bad_request("path is not valid UTF-8"))?;
            let name = canon
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_owned());
            to_value(chat::add_project(app, path, &name, collection_id)?)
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
        } => to_value(start::start_turn(
            app,
            node_id,
            prompt,
            options,
            attachments,
            id,
        )?),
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
        Call::AsideBranch { aside_id } => to_value(crate::features::btw::branch(app, aside_id)?),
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
        Call::TurnResend { node_id, prompt } => {
            to_value(start::resend_turn(app, node_id, prompt, id)?)
        }
        Call::ContextUsage { node_id } => to_value(context::stored(app, node_id)?),
        Call::ContextRefresh { node_id } => to_value(context::refresh(app, node_id)?),
        Call::TurnCancel { node_id } => {
            let head = node_id
                .map(|id| mode::window_head(&app.store, id))
                .transpose()?;
            app.cancel_turns(head);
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
        Call::ShellTell { shell_id } => to_value(shells::tell(app, shell_id)?),
        Call::NodeList { .. }
        | Call::ChatDescribe { .. }
        | Call::ProjectFiles { .. }
        | Call::ShellStop { .. }
        | Call::NodeDelete { .. }
        | Call::NodeRestore { .. }
        | Call::TurnRestore { .. } => {
            unreachable!("handled in handle_line")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review fix 4: an event tagged `NO_PROJECT` reaches every connection, subscribed or not,
    /// whatever the event; nothing else reaches one that has not subscribed.
    #[test]
    fn a_no_project_event_reaches_every_connection_and_nothing_else_an_unsubscribed_one() {
        let any = Event::NodeDeleted { node_id: 1 };
        assert!(forwards(None, NO_PROJECT, &any));
        assert!(forwards(Some(5), NO_PROJECT, &any));
        assert!(!forwards(None, 5, &any));
        assert!(forwards(Some(5), 5, &any));
        assert!(!forwards(Some(5), 6, &any));
    }

    /// An app that serves one connection, whose other end this gives.
    fn served(dir: &tempfile::TempDir) -> (Arc<App>, UnixStream, tokio::task::JoinHandle<()>) {
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let app = App::for_test(store);
        let (client, server) = UnixStream::pair().unwrap();
        let serving = tokio::spawn(serve(app.clone(), server));
        (app, client, serving)
    }

    fn piece(text: String) -> Event {
        Event::AssistantDelta {
            node_id: 1,
            text,
            offset: None,
        }
    }

    const LONG: std::time::Duration = std::time::Duration::from_secs(20);

    /// It got the later events with nothing to tell that some were missing, a permission card's
    /// among them.
    #[tokio::test]
    async fn a_client_that_missed_events_is_disconnected_and_gets_none_after_them() {
        use tokio::io::AsyncReadExt;
        let dir = tempfile::tempdir().unwrap();
        for (events, stays) in [(EVENTS_KEPT, true), (EVENTS_KEPT + 1, false)] {
            let (app, mut client, serving) = served(&dir);
            client.write_all(b"{\"id\":1}\n").await.unwrap();
            let mut answer = [0; 1024];
            assert!(client.read(&mut answer).await.unwrap() > 0, "it listens");
            // This test's thread serves too: nothing is read between these.
            for i in 0..events {
                app.emit(NO_PROJECT, piece(format!("{i};")));
            }
            let mut lines = BufReader::new(client).lines();
            if stays {
                for _ in 0..events {
                    lines.next_line().await.unwrap().expect("each of them");
                }
                assert!(!serving.is_finished());
                continue;
            }
            assert_eq!(lines.next_line().await.unwrap(), None);
            tokio::time::timeout(LONG, serving).await.unwrap().unwrap();
        }
    }

    /// Nothing looked at the events while a write waited for the client, so one that never reads
    /// held up to [`EVENTS_KEPT`] of them, each as long as a reply, for as long as it lived.
    #[tokio::test]
    async fn a_client_that_never_reads_is_disconnected_once_it_missed_an_event() {
        let dir = tempfile::tempdir().unwrap();
        let (app, client, serving) = served(&dir);
        tokio::task::yield_now().await; // it listens
        // More than a socket takes: the write of the first is stuck.
        app.emit(NO_PROJECT, piece("x".repeat(4 << 20)));
        for _ in 0..EVENTS_KEPT {
            tokio::task::yield_now().await;
            assert!(!serving.is_finished(), "nothing is missed yet");
            app.emit(NO_PROJECT, piece("y".into()));
        }
        app.emit(NO_PROJECT, piece("y".into()));
        tokio::time::timeout(LONG, serving).await.unwrap().unwrap();
        assert_eq!(app.events.receiver_count(), 0, "nothing is held for it");
        drop(client);
    }

    /// As a list of nodes and a `Value` of it, the answer took ten times its own size to make.
    #[test]
    fn the_answer_to_node_list_needs_little_more_than_its_own_size() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        for i in 0..300 {
            let content = clerse_protocol::NodeContent {
                text: format!("{i} {}", "word ".repeat(300)),
                ..Default::default()
            };
            let (role, done) = (
                clerse_protocol::Role::User,
                clerse_protocol::NodeStatus::Done,
            );
            store
                .insert_node(project, None, role, done, content)
                .unwrap();
        }
        let app = App::for_test(store);
        let (line, peak) = crate::memory::counted::peak(|| node_list(&app, 7, project).unwrap());
        let answer: Response = serde_json::from_str(&line).unwrap();
        let want = serde_json::to_value(app.store.list_visible_nodes(project).unwrap()).unwrap();
        assert_eq!((answer.id, answer.outcome), (7, Outcome::Result(want)));
        // A string that grows doubles: at the worst the old and the new one are there together.
        assert!(peak < 3 * line.len() + 100_000, "{} -> {peak}", line.len());
        assert_eq!(
            node_list(&app, 7, 99).unwrap_err().code,
            clerse_protocol::ErrorCode::NotFound
        );
    }

    /// A restore that had to wait is answered after the events since, which the client has by then: with
    /// the message as it was, a deleted branch came back in the app.
    #[tokio::test]
    async fn a_late_answer_says_what_is_so_when_it_is_written() {
        use clerse_protocol::{NodeContent, NodeStatus, Role};
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let add = |parent, role, resend_of| {
            let content = NodeContent {
                resend_of,
                ..Default::default()
            };
            let node = store.insert_node(project, parent, role, NodeStatus::Done, content);
            node.unwrap().id
        };
        let root = add(None, Role::User, None);
        let reply = add(Some(root), Role::Assistant, None);
        let asked = add(Some(reply), Role::User, None);
        let again = add(Some(reply), Role::User, Some(asked));
        let app = App::for_test(store);
        let mut sub = Sub {
            project: None,
            canvases_seen: HashMap::new(),
            stop: false,
            rx: None,
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        // Request `method`, done but not written yet.
        let mut late = async |method: &str| {
            let line = format!(r#"{{"id":1,"method":"{method}","params":{{"node_id":{asked}}}}}"#);
            let before = app.undo_order.lock().await;
            assert_eq!(handle_line(&app, &line, &mut sub, &tx), None, "it waits");
            drop(before);
            rx.recv().await.unwrap()
        };
        let result = |late: Late| -> Value {
            serde_json::from_str::<Value>(&late()).unwrap()["result"].take()
        };
        let restored = late("turn.restore").await;
        assert_eq!(result(restored)["id"], asked);

        let restored = late("turn.restore").await;
        start::restore_attempt(&app, again).await.unwrap();
        assert_eq!(result(restored)["content"]["replaced"], true);

        let restored = late("turn.restore").await;
        chat::delete_branch(&app, asked).await.unwrap();
        assert_eq!(result(restored), Value::Null);

        let restored = late("node.restore").await;
        assert_eq!(result(restored).as_array().unwrap().len(), 2);
        chat::delete_branch(&app, asked).await.unwrap();
        let restored = late("node.restore").await;
        chat::delete_branch(&app, asked).await.unwrap();
        assert_eq!(result(restored), serde_json::json!([]));
    }

    #[tokio::test]
    async fn panicking_async_request_still_answers_with_internal_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let app = App::for_test(store);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

        spawn_async_response(&app, 99, &tx, async {
            panic!("simulated handler panic");
        });

        let line = rx.recv().await.expect("must answer panicking request")();
        let resp: Response = serde_json::from_str(&line).unwrap();
        assert_eq!(resp.id, 99);
        match resp.outcome {
            Outcome::Error(e) => assert_eq!(e.code, clerse_protocol::ErrorCode::Internal),
            Outcome::Result(v) => panic!("expected Internal error, got {v:?}"),
        }
    }

    #[tokio::test]
    async fn shutting_down_app_tasks_aborts_in_flight_async_request_handler() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let app = App::for_test(store);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (dropped_tx, dropped_rx) = tokio::sync::oneshot::channel();

        struct OnDrop(Option<tokio::sync::oneshot::Sender<()>>);
        impl Drop for OnDrop {
            fn drop(&mut self) {
                if let Some(tx) = self.0.take() {
                    let _ = tx.send(());
                }
            }
        }

        spawn_async_response(&app, 100, &tx, async move {
            let _guard = OnDrop(Some(dropped_tx));
            let _ = started_tx.send(());
            std::future::pending::<Result<Value, RpcError>>().await
        });

        started_rx.await.expect("handler must start");
        let mut tasks = std::mem::take(&mut *app.tasks.lock().unwrap());
        tasks.shutdown().await;

        tokio::time::timeout(std::time::Duration::from_secs(2), dropped_rx)
            .await
            .expect("in-flight async handler must be aborted when App.tasks shuts down")
            .expect("drop guard must signal");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_returns_only_after_an_in_flight_async_handler_is_gone() {
        // R-B3: `Handle::shutdown` flushes the store right after `tasks.shutdown()`. A handler in
        // a synchronous store write when shutdown starts must have finished it (and been
        // dropped) by then, not still be writing SQLite beside that flush.
        use std::sync::atomic::{AtomicBool, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let app = App::for_test(store);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let wrote = Arc::new(AtomicBool::new(false));
        let flag = wrote.clone();
        spawn_async_response(&app, 101, &tx, async move {
            let _ = started_tx.send(());
            // Stands in for a synchronous store write (no await point: abort can't cut it).
            std::thread::sleep(std::time::Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
            std::future::pending::<Result<Value, RpcError>>().await
        });
        started_rx.await.expect("handler must start");
        let mut tasks = std::mem::take(&mut *app.tasks.lock().unwrap());
        tasks.shutdown().await;
        assert!(
            wrote.load(Ordering::SeqCst),
            "shutdown returned while the handler was still writing"
        );
    }
}
