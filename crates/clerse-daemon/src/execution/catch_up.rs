use crate::App;
use crate::data::store::{Added, DbResult, SessionEnd};
use crate::errors::internal;
use crate::features::session_messages::{
    LeftRow, SessionMessages, SessionRead, read_session_messages,
};
use crate::features::{repos, transcripts};
use crate::in_time::in_place;
use clerse_protocol::{Driver, Event, Node, NodeId, Project, RpcError, SessionNote};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Caught {
    Added { something_missing: bool },
    Rewound,
    Unread,
    Gone,
}

impl Caught {
    pub(super) fn note(self) -> Option<SessionNote> {
        match self {
            Caught::Added {
                something_missing: false,
            }
            | Caught::Gone => None,
            Caught::Added {
                something_missing: true,
            }
            | Caught::Unread => Some(SessionNote::Unread),
            Caught::Rewound => Some(SessionNote::Rewound),
        }
    }

    pub(super) fn fits_its_process(self) -> bool {
        self == Caught::Unread
    }

    pub(super) fn hides_the_total(self) -> bool {
        self != Caught::Gone
    }
}

pub(super) fn catch_up(app: &App, project: &Project, last: &Node) -> Option<(NodeId, Caught)> {
    read_and_add(app, project, last).unwrap_or_else(|e| {
        let (reply, why) = (last.id, e.message);
        eprintln!("clerse-daemon: the session file of node {reply} is not read: {why}");
        Some((reply, Caught::Unread))
    })
}

struct SessionFile {
    projects: PathBuf,
    folder: String,
    end: SessionEnd,
}

impl SessionFile {
    fn of(
        app: &App,
        project: &Project,
        last: &Node,
        end: impl FnOnce(NodeId) -> DbResult<Option<SessionEnd>>,
    ) -> Result<Option<Self>, RpcError> {
        let account = app.store.account(last.account_id).map_err(internal)?;
        let Some(account) = account.filter(|a| a.driver == Driver::Claude) else {
            return Ok(None);
        };
        let Some(end) = end(last.id).map_err(internal)? else {
            return Ok(None);
        };
        let config_dir = account.config_dir.as_deref();
        Ok(Some(Self {
            projects: transcripts::projects_dir(&app.transcripts_dir, config_dir),
            folder: repos::ran_in(app, project, last)?,
            end,
        }))
    }

    fn read(&self, after: Option<&str>) -> io::Result<SessionRead> {
        let folder = Path::new(&self.folder);
        read_session_messages(&self.projects, folder, &self.end.session, after)
    }
}

pub(super) async fn may_hold_more(app: &App, reply: NodeId) -> bool {
    may_hold_more_by(app, reply, |file| file.read(file.end.read_after.as_deref())).await
}

async fn may_hold_more_by(
    app: &App,
    reply: NodeId,
    read: impl FnOnce(&SessionFile) -> io::Result<SessionRead> + Send + 'static,
) -> bool {
    holds_more(app, reply, read).await.unwrap_or_else(|e| {
        let why = e.message;
        eprintln!("clerse-daemon: what was added after node {reply} is not known: {why}");
        true
    })
}

async fn holds_more(
    app: &App,
    reply: NodeId,
    read: impl FnOnce(&SessionFile) -> io::Result<SessionRead> + Send + 'static,
) -> Result<bool, RpcError> {
    let Some(last) = app.store.get_node(reply).map_err(internal)? else {
        return Ok(false);
    };
    let project = app.store.get_project(last.project_id).map_err(internal)?;
    let project = project.ok_or_else(|| internal("node's project is missing"))?;
    let read_from = |reply| app.store.read_from(reply);
    let Some(file) = SessionFile::of(app, &project, &last, read_from)? else {
        return Ok(false);
    };
    let ours = app.store.our_labels().map_err(internal)?;
    let look = move || read(&file);
    let read = tokio::task::spawn_blocking(look).await;
    let read = read.map_err(|_| internal("the task that reads the session died"))?;
    match read {
        Ok(SessionRead::Messages(read)) => {
            let mut added = read.new.iter().chain(&read.grown);
            Ok(read.something_missing || added.any(|message| message.is_foreign(&ours)))
        }
        Ok(SessionRead::AfterNotInChat) => Ok(true),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::InvalidInput) => Ok(false),
        Err(e) => Err(internal(e)),
    }
}

fn read_and_add(
    app: &App,
    project: &Project,
    last: &Node,
) -> Result<Option<(NodeId, Caught)>, RpcError> {
    let session_end = |reply| app.store.session_end(reply);
    let Some(file) = SessionFile::of(app, project, last, session_end)? else {
        return Ok(None);
    };
    let end = &file.end;
    let read = |after: Option<&str>| in_place(|| file.read(after));
    let ours = app.store.our_labels().map_err(internal)?;
    let ends_with_foreign = |read: &SessionMessages| {
        let last = read.new.last();
        last.is_some_and(|message| message.is_foreign(&ours))
    };
    let read = match read(end.read_after.as_deref()) {
        Ok(SessionRead::Messages(read)) => read,
        Ok(SessionRead::AfterNotInChat) => {
            let SessionRead::Messages(whole) = read(None).map_err(internal)? else {
                return Ok(None);
            };
            let is_left = whole.left.iter().any(|row| row.uuid == end.read_after);
            let caught = if whole.something_missing && !is_left {
                Some(Caught::Unread)
            } else if ends_with_foreign(&whole) && !ends_with_a_reply_we_have(app, end, &whole)? {
                Some(Caught::Rewound)
            } else {
                None
            };
            return Ok(caught.map(|caught| (last.id, caught)));
        }
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Some((last.id, Caught::Gone))),
        Err(e) if e.kind() == ErrorKind::InvalidInput => return Ok(None),
        Err(e) => return Err(internal(e)),
    };
    let has_no_point = (app.store.resume_point(last.id).map_err(internal)?).is_none();
    let is_ours = |row: &LeftRow| row.is_typed && ours.has(row.entrypoint.as_deref());
    if has_no_point && ends_with_foreign(&read) && read.left.iter().any(is_ours) {
        return Ok(Some((last.id, Caught::Rewound)));
    }
    let something_missing = read.something_missing;
    let _clear_order = app.clear_changes();
    let Added::Written { grown, new } = app.store.add_to_session(end, read).map_err(internal)?
    else {
        return Ok(None);
    };
    tell(app, &grown, |node| Event::NodeUpdated { node });
    tell(app, &new, |node| Event::NodeCreated { node });
    let end = new.last().copied().unwrap_or(last.id);
    let caught = match (grown.is_empty() && new.is_empty(), something_missing) {
        (true, false) => return Ok(None),
        (true, true) => Caught::Unread,
        (false, something_missing) => Caught::Added { something_missing },
    };
    Ok(Some((end, caught)))
}

fn ends_with_a_reply_we_have(
    app: &App,
    end: &SessionEnd,
    whole: &SessionMessages,
) -> Result<bool, RpcError> {
    let last = whole.new.last().and_then(|message| message.uuid.as_deref());
    last.map_or(Ok(true), |uuid| {
        app.store.is_last_of_a_reply(&end.session, uuid)
    })
    .map_err(internal)
}

fn tell(app: &App, ids: &[NodeId], event: impl Fn(Node) -> Event) {
    for &id in ids {
        match app.store.get_node(id) {
            Ok(Some(node)) => app.emit(node.project_id, event(node)),
            Ok(None) => {}
            Err(e) => eprintln!("clerse-daemon: could not read node {id}: {e}"),
        }
    }
}

#[cfg(test)]
mod tests;
