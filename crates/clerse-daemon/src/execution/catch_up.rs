use crate::App;
use crate::data::store::Added;
use crate::errors::internal;
use crate::features::{repos, transcripts};
use crate::in_time::in_place;
use crate::{SessionRead, read_session_messages};
use clerse_protocol::{Driver, Event, Node, NodeId, Project, RpcError, SessionNote};
use std::io::{self, ErrorKind};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Caught {
    Added { something_missing: bool },
    Rewound,
    Unread,
}

impl Caught {
    pub(super) fn note(self) -> Option<SessionNote> {
        match self {
            Caught::Added {
                something_missing: false,
            } => None,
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
}

pub(super) fn catch_up(app: &App, project: &Project, last: &Node) -> Option<(NodeId, Caught)> {
    read_and_add(app, project, last).unwrap_or_else(|e| {
        let (reply, why) = (last.id, e.message);
        eprintln!("clerse-daemon: the session file of node {reply} is not read: {why}");
        Some((reply, Caught::Unread))
    })
}

fn read_and_add(
    app: &App,
    project: &Project,
    last: &Node,
) -> Result<Option<(NodeId, Caught)>, RpcError> {
    let account = app.store.account(last.account_id).map_err(internal)?;
    let Some(account) = account.filter(|a| a.driver == Driver::Claude) else {
        return Ok(None);
    };
    let Some(end) = app.store.session_end(last.id).map_err(internal)? else {
        return Ok(None);
    };
    let projects = transcripts::projects_dir(&app.transcripts_dir, account.config_dir.as_deref());
    let folder = repos::ran_in(app, project, last)?;
    let read = |after: Option<&str>| {
        in_place(|| read_session_messages(&projects, Path::new(&folder), &end.session, after))
    };
    let read = match read(end.read_after.as_deref()) {
        Ok(SessionRead::Messages(read)) => read,
        Ok(SessionRead::AfterNotInChat) => {
            let whole = read(None).map_err(internal)?;
            let is_rewound = ends_with_words_we_lack(app, &end.session, whole)?;
            return Ok(is_rewound.then_some((last.id, Caught::Rewound)));
        }
        Err(e) if is_no_file(&e) => return Ok(None),
        Err(e) => return Err(internal(e)),
    };
    let something_missing = read.something_missing;
    let _clear_order = app.clear_changes();
    let Added::Written { grown, new } = app.store.add_to_session(&end, read).map_err(internal)?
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

fn is_no_file(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::InvalidInput)
}

fn ends_with_words_we_lack(app: &App, session: &str, whole: SessionRead) -> Result<bool, RpcError> {
    let SessionRead::Messages(whole) = whole else {
        return Ok(false);
    };
    let last = whole.new.last().filter(|message| message.is_foreign());
    let Some(uuid) = last.and_then(|message| message.uuid.as_deref()) else {
        return Ok(false);
    };
    Ok(!app
        .store
        .is_last_of_a_reply(session, uuid)
        .map_err(internal)?)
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
