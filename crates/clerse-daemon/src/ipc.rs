//! Unix-socket server: NDJSON requests in, responses + subscribed events out.

use crate::claude::{self, internal};
use crate::{App, permissions};
use clerse_protocol::{
    Call, Event, NodeContent, NodeStatus, Outcome, ProjectId, Request, Response, Role, RpcError,
    encode, preorder,
};
use serde_json::{Value, json};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;

/// Bind the socket, refusing to steal it from a live daemon.
pub async fn bind(path: &Path) -> io::Result<UnixListener> {
    if let Some(dir) = path.parent()
        && !dir.exists()
    {
        // The socket is the whole API; only this user may reach it.
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    if path.exists() {
        if UnixStream::connect(path).await.is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!(
                    "another clerse daemon is already listening on {}",
                    path.display()
                ),
            ));
        }
        // Nobody answers: a stale file from a daemon that crashed.
        std::fs::remove_file(path)?;
    }
    UnixListener::bind(path)
        .map_err(|e| io::Error::new(e.kind(), format!("cannot bind {}: {e}", path.display())))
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
    let mut lines = BufReader::new(rd).lines();
    let mut sub: Option<(ProjectId, broadcast::Receiver<(ProjectId, Event)>)> = None;
    loop {
        let out = tokio::select! {
            biased;
            ev = next_event(&mut sub) => match ev {
                Some(ev) => encode(&ev),
                None => { sub = None; continue } // channel closed; don't spin on it
            },
            line = lines.next_line() => match line {
                Ok(Some(line)) if line.trim().is_empty() => continue,
                Ok(Some(line)) => encode(&handle_line(&app, &line, &mut sub)),
                _ => break, // EOF or read error: client gone
            },
        };
        if wr.write_all(out.as_bytes()).await.is_err() {
            break;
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
            Ok((pid, ev)) if pid == *want => return Some(ev),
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
        Call::ProjectList {} => to_value(store.list_projects().map_err(internal)?),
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
            to_value(store.add_project(path, &name).map_err(internal)?)
        }
        Call::NodeList { project_id } => {
            project_exists(project_id)?;
            let nodes = store.list_nodes(project_id).map_err(internal)?;
            let ordered: Vec<_> = preorder(&nodes)
                .into_iter()
                .map(|(i, _)| &nodes[i])
                .collect();
            to_value(ordered)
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
        Call::TurnSend { node_id, prompt } => to_value(claude::start_turn(app, node_id, prompt)?),
        Call::EventsSubscribe { project_id } => {
            project_exists(project_id)?;
            // Subscribe before snapshotting, so a request raised in between is not lost.
            *sub = Some((project_id, app.events.subscribe()));
            to_value(app.perms.pending_for(project_id))
        }
        Call::PermissionRespond {
            request_id,
            decision,
            updated_input,
            message,
        } => {
            permissions::respond(app, &request_id, decision, updated_input, message)?;
            Ok(Value::Null)
        }
        Call::SettingsGet { scope, key } => Ok(store
            .get_setting(&scope, &key)
            .map_err(internal)?
            .unwrap_or(json!(null))),
        Call::SettingsSet { scope, key, value } => {
            store.set_setting(&scope, &key, &value).map_err(internal)?;
            Ok(Value::Null)
        }
    }
}
