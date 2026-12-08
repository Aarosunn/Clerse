//! Unix-socket server: NDJSON requests in, responses + subscribed events out.

use crate::control::permissions;
use crate::drivers::claude::{self, internal};
use crate::features::{chat, context};
use crate::{App, execution};
use clerse_protocol::{
    Call, CanvasLayout, Event, Node, NodeContent, NodeStatus, Outcome, ProjectId, Request,
    Response, Role, RpcError, encode, preorder,
};
use serde_json::{Value, json};
use std::fs::{File, TryLockError};
use std::io;
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;

/// Bind the socket, refusing to steal it from a live daemon. Returns the listener and the
/// lock file, which the caller must keep for the daemon's lifetime: the exclusive lock on
/// `<socket>.lock` is what makes two daemons racing here resolve to exactly one winner.
pub async fn bind(path: &Path) -> io::Result<(UnixListener, File)> {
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
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".lock");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&lock_path)?;
    // Never removed: unlinking a lock file lets two daemons lock different inodes.
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(in_use()),
        Err(TryLockError::Error(e)) => return Err(e),
    }
    // We are the only daemon starting now. Anything at `path` is stale or someone else's.
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "{} exists and is not a socket; not removing it",
                    path.display()
                ),
            ));
        }
        if UnixStream::connect(path).await.is_ok() {
            return Err(in_use());
        }
        // Nobody answers: a stale file from a daemon that crashed.
        std::fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)
        .map_err(|e| io::Error::new(e.kind(), format!("cannot bind {}: {e}", path.display())))?;
    crate::private(path, 0o600)?;
    Ok((listener, lock))
}

pub async fn accept_loop(app: Arc<App>, listener: UnixListener) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => app.spawn(serve(app.clone(), stream)),
            Err(e) => {
                eprintln!("clerse-daemon: accept failed: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}

/// One task per connection; one loop writes both responses and events. `biased` drains queued
/// events before reading the next request, so a client sees each response followed by the
/// events it caused, before anything about its next request.
async fn serve(app: Arc<App>, stream: UnixStream) {
    let (rd, mut wr) = stream.into_split();
    let mut rd = BufReader::new(rd);
    let mut buf = Vec::new();
    let mut sub: Option<(ProjectId, broadcast::Receiver<(ProjectId, Event)>)> = None;
    loop {
        let out = tokio::select! {
            biased;
            ev = next_event(&mut sub) => match ev {
                Some(ev) => encode(&ev),
                None => { sub = None; continue } // channel closed; don't spin on it
            },
            line = read_line(&mut rd, &mut buf) => match line {
                Line::Got(line) if line.trim().is_empty() => continue,
                Line::Got(line) => encode(&handle_line(&app, &line, &mut sub)),
                Line::TooLong => {
                    // Answer, then drop the connection: the rest of the line cannot be trusted.
                    let r = Response {
                        id: 0,
                        outcome: Outcome::Error(err(
                            "bad_request",
                            format!("request line over {} MB", MAX_LINE >> 20),
                        )),
                    };
                    let _ = wr.write_all(encode(&r).as_bytes()).await;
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
        if wr.write_all(out.as_bytes()).await.is_err() {
            break;
        }
    }
}

/// Longest request line: 20 MB of images as base64 plus slack (review-5 #7).
const MAX_LINE: usize = 32 * 1024 * 1024;

enum Line {
    Got(String),
    TooLong,
    Eof,
}

/// One `\n`-terminated line, never buffering more than `MAX_LINE`. `buf` keeps a partial line
/// between calls, so a `select!` that drops this future loses nothing.
async fn read_line(rd: &mut BufReader<tokio::net::unix::OwnedReadHalf>, buf: &mut Vec<u8>) -> Line {
    loop {
        let chunk = match rd.fill_buf().await {
            Ok(c) if !c.is_empty() => c,
            _ => return Line::Eof,
        };
        let (take, done) = match chunk.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (chunk.len(), false),
        };
        if buf.len() + take > MAX_LINE {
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

/// Next event for the subscribed project; pends forever while unsubscribed.
async fn next_event(
    sub: &mut Option<(ProjectId, broadcast::Receiver<(ProjectId, Event)>)>,
) -> Option<Event> {
    let Some((want, rx)) = sub else {
        return std::future::pending().await;
    };
    loop {
        match rx.recv().await {
            // Permission events go to every client: a user viewing project B must be able to approve
            // a tool for a turn running in A.
            Ok((pid, ev))
                if pid == *want
                    || matches!(
                        ev,
                        Event::ControlRequest(_)
                            | Event::PermissionResolved { .. }
                            | Event::ProjectUpdated { .. }
                    ) =>
            {
                return Some(ev);
            }
            Ok(_) => continue,
            // ponytail: a client this far behind silently misses events. Upgrade path: send it a
            // "resync" error event so it re-runs node.list.
            Err(broadcast::error::RecvError::Lagged(n)) => {
                eprintln!("clerse-daemon: slow client skipped {n} events");
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

fn handle_line(
    app: &Arc<App>,
    line: &str,
    sub: &mut Option<(ProjectId, broadcast::Receiver<(ProjectId, Event)>)>,
) -> Response {
    let outcome = |r: Result<Value, RpcError>| match r {
        Ok(v) => Outcome::Result(v),
        Err(e) => Outcome::Error(e),
    };
    match serde_json::from_str::<Request>(line) {
        Ok(req) => Response {
            id: req.id,
            outcome: outcome(dispatch(app, req.call, sub)),
        },
        Err(e) => {
            // Echo the id back if the line got that far, so the client can match the error.
            let id = serde_json::from_str::<Value>(line)
                .ok()
                .and_then(|v| v["id"].as_u64())
                .unwrap_or(0);
            Response {
                id,
                outcome: Outcome::Error(err("bad_request", format!("invalid request: {e}"))),
            }
        }
    }
}

fn err(code: &str, message: impl Into<String>) -> RpcError {
    RpcError {
        code: code.into(),
        message: message.into(),
    }
}

/// `canvas.set` input: finite numbers, zoom > 0, sizes >= 0, known kinds, at most 4096 windows.
fn check_layout(l: &CanvasLayout) -> Result<(), RpcError> {
    let bad = |m: &str| Err(err("bad_request", m));
    if l.windows.len() > 4096 {
        return bad("at most 4096 windows");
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
    Ok(())
}

fn to_value<T: serde::Serialize>(v: T) -> Result<Value, RpcError> {
    serde_json::to_value(v).map_err(internal)
}

fn dispatch(
    app: &Arc<App>,
    call: Call,
    sub: &mut Option<(ProjectId, broadcast::Receiver<(ProjectId, Event)>)>,
) -> Result<Value, RpcError> {
    let store = &app.store;
    let project_exists = |id: ProjectId| -> Result<(), RpcError> {
        match store.get_project(id).map_err(internal)? {
            Some(_) => Ok(()),
            None => Err(err("not_found", format!("no project {id}"))),
        }
    };
    match call {
        Call::ProjectList { include_trashed } => {
            to_value(store.list_projects(include_trashed).map_err(internal)?)
        }
        Call::ProjectUpdate {
            project_id,
            starred,
            collection,
            state,
        } => to_value(chat::update_project(
            app, project_id, starred, collection, state,
        )?),
        Call::ChatUpdate {
            node_id,
            title,
            description,
            by,
            starred,
            collection,
            state,
        } => to_value(chat::update_chat(
            app,
            node_id,
            chat::ChatPatch {
                title,
                description,
                by,
                starred,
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
                description: None,
                by: clerse_protocol::Author::Owner,
                starred: None,
                collection: None,
                state: None,
                off_canvas: Some(off_canvas),
            },
        )?),
        Call::ProjectAdd { path } => {
            let canon = std::fs::canonicalize(&path)
                .map_err(|e| err("bad_request", format!("{path}: {e}")))?;
            if !canon.is_dir() {
                return Err(err("bad_request", format!("{path} is not a directory")));
            }
            let path = canon
                .to_str()
                .ok_or_else(|| err("bad_request", "path is not valid UTF-8"))?;
            let name = canon
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_owned());
            let p = store.add_project(path, &name).map_err(internal)?;
            // Adding a workspace you trashed brings it back (else it would answer "trashed" and
            // never show in any list).
            if p.state == clerse_protocol::ItemState::Trashed {
                let p = chat::update_project(
                    app,
                    p.id,
                    None,
                    None,
                    Some(clerse_protocol::ItemState::Active),
                )?;
                return to_value(p);
            }
            to_value(p)
        }
        Call::PlanGet { node_id } => {
            store
                .get_node(node_id)
                .map_err(internal)?
                .ok_or_else(|| err("not_found", format!("no node {node_id}")))?;
            let tasks = store.plan_at(node_id).map_err(internal)?;
            to_value(tasks.map(|p| p.0).unwrap_or_default())
        }
        Call::NodeList { project_id } => {
            project_exists(project_id)?;
            let nodes = store.list_visible_nodes(project_id).map_err(internal)?;
            let ordered: Vec<_> = preorder(&nodes)
                .into_iter()
                .map(|(i, _)| &nodes[i])
                .collect();
            to_value(ordered)
        }
        Call::NodeDelete { node_id } => {
            let node = store
                .get_node(node_id)
                .map_err(internal)?
                .ok_or_else(|| err("not_found", format!("no node {node_id}")))?;
            claude::not_hidden(app, node_id)?;
            if node.parent_id.is_none() {
                return Err(err(
                    "bad_request",
                    "a chat goes to the trash: chat.update with state \"trashed\"",
                ));
            }
            let sub = store.subtree(node_id).map_err(internal)?;
            if sub.iter().any(|n| n.status == NodeStatus::Streaming) {
                return Err(err(
                    "bad_request",
                    "stop the branch's turn before deleting it",
                ));
            }
            store.soft_delete_node(node_id).map_err(internal)?;
            app.emit(node.project_id, Event::NodeDeleted { node_id });
            Ok(Value::Null)
        }
        Call::NodeRestore { node_id } => {
            let node = store
                .get_node(node_id)
                .map_err(internal)?
                .ok_or_else(|| err("not_found", format!("no node {node_id}")))?;
            if !store.restore_node(node_id).map_err(internal)? {
                return to_value(Vec::<Node>::new());
            }
            // What is visible now under it: a deeper branch deleted on its own stays deleted.
            let sub: std::collections::HashSet<_> = store
                .subtree(node_id)
                .map_err(internal)?
                .iter()
                .map(|n| n.id)
                .collect();
            let nodes = store
                .list_visible_nodes(node.project_id)
                .map_err(internal)?;
            let back: Vec<Node> = preorder(&nodes)
                .into_iter()
                .map(|(i, _)| nodes[i].clone())
                .filter(|n| sub.contains(&n.id))
                .collect();
            for n in &back {
                app.emit(node.project_id, Event::NodeCreated { node: n.clone() });
            }
            to_value(back)
        }
        Call::BranchCreate {
            project_id,
            parent_id,
        } => {
            project_exists(project_id)?;
            if let Some(pid) = parent_id {
                let parent = store.get_node(pid).map_err(internal)?;
                if parent.is_none_or(|p| p.project_id != project_id) {
                    return Err(err(
                        "not_found",
                        format!("no node {pid} in project {project_id}"),
                    ));
                }
                claude::not_hidden(app, pid)?;
            }
            let node = store
                .insert_node(
                    project_id,
                    parent_id,
                    Role::User,
                    NodeStatus::Draft,
                    NodeContent::default(),
                )
                .map_err(internal)?;
            app.emit(project_id, Event::NodeCreated { node: node.clone() });
            to_value(node)
        }
        Call::TurnSend {
            node_id,
            prompt,
            options,
            attachments,
        } => to_value(claude::start_turn(
            app,
            node_id,
            prompt,
            options,
            attachments,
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
            tabs,
        } => to_value(crate::features::views::create(
            app, project_id, node_id, linked_id, state, tabs,
        )?),
        Call::ViewUpdate {
            view_id,
            state,
            tabs,
            linked_id,
            unlink,
        } => to_value(crate::features::views::update(
            app, view_id, state, tabs, linked_id, unlink,
        )?),
        Call::ViewDelete { view_id } => {
            crate::features::views::delete(app, view_id)?;
            Ok(Value::Null)
        }
        Call::ViewRestore { view_id } => to_value(crate::features::views::restore(app, view_id)?),
        Call::AttachmentGet { id } => match store.get_attachment(id).map_err(internal)? {
            Some(a) => to_value(a),
            None => Err(err("not_found", format!("no attachment {id}"))),
        },
        Call::TurnResend { node_id, prompt } => {
            to_value(claude::resend_turn(app, node_id, prompt)?)
        }
        Call::ContextUsage { node_id } => {
            let node = store
                .get_node(node_id)
                .map_err(internal)?
                .ok_or_else(|| err("not_found", format!("no node {node_id}")))?;
            let stored = store
                .get_setting(&context::setting_scope(node.id), context::SETTING_KEY)
                .map_err(internal)?;
            match stored.and_then(|v| context::normalise(&v, node.id)) {
                Some(u) => to_value(u),
                None => Ok(Value::Null),
            }
        }
        Call::TurnCancel { node_id } => {
            let root = node_id.map(|id| claude::root_of(app, id)).transpose()?;
            app.cancel_turns(root);
            Ok(Value::Null)
        }
        Call::EventsSubscribe { project_id } => {
            project_exists(project_id)?;
            // Subscribe before snapshotting, so a request raised in between is not lost.
            *sub = Some((project_id, app.events.subscribe()));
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
        // ponytail: the layout is one settings row per project (`project:<id>/canvas_layout`),
        // no table of its own: always read and written whole, like the UI's `ui.fork_heads`.
        Call::CanvasGet { project_id } => {
            project_exists(project_id)?;
            let v = store
                .get_setting(&format!("project:{project_id}"), "canvas_layout")
                .map_err(internal)?;
            to_value(
                // `settings.set` can write the row around `canvas.set`: never hand out a bad one.
                v.and_then(|v| serde_json::from_value::<CanvasLayout>(v).ok())
                    .filter(|l| check_layout(l).is_ok())
                    .unwrap_or_default(),
            )
        }
        Call::CanvasSet { project_id, layout } => {
            project_exists(project_id)?;
            check_layout(&layout)?;
            store
                .set_setting(
                    &format!("project:{project_id}"),
                    "canvas_layout",
                    &to_value(layout)?,
                )
                .map_err(internal)?;
            Ok(Value::Null)
        }
        Call::SettingsGet { scope, key } => Ok(store
            .get_setting(&scope, &key)
            .map_err(internal)?
            .unwrap_or(json!(null))),
        Call::SettingsSet { scope, key, value } => {
            // `global/model` goes straight to `--model`: same check as a turn's own model.
            // `null` or "" clears it (the settings sheet's "claude's default").
            if scope == "global" && key == "model" {
                match &value {
                    Value::Null => {}
                    Value::String(m) if m.is_empty() => {}
                    Value::String(m) => claude::check_model(m)?,
                    _ => return Err(err("bad_request", "model must be a string or null")),
                }
            }
            // How many chats may run a turn at once (ADR 0008): a whole number 1-8, or null for 2.
            if scope == "global" && key == "max_concurrent_turns" {
                match value.as_u64() {
                    Some(1..=8) => {}
                    _ if value.is_null() => {}
                    _ => {
                        return Err(err(
                            "bad_request",
                            "max_concurrent_turns must be 1-8 or null",
                        ));
                    }
                }
            }
            // Persistent processes (ADR 0009): idle ones kept (0-8) and how long (seconds).
            let live_range = match (scope.as_str(), key.as_str()) {
                ("global", "max_live_processes") => Some(0..=8),
                ("global", "live_idle_secs") => Some(1..=86_400),
                _ => None,
            };
            if let Some(range) = live_range
                && !value.is_null()
                && !value.as_u64().is_some_and(|n| range.contains(&n))
            {
                return Err(err(
                    "bad_request",
                    format!("{key} must be {}-{} or null", range.start(), range.end()),
                ));
            }
            store.set_setting(&scope, &key, &value).map_err(internal)?;
            if key == "max_live_processes" {
                app.live.trim(execution::pool::max_live(app));
            }
            Ok(Value::Null)
        }
    }
}
