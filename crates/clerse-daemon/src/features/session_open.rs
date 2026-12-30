use super::session_files::folders;
use super::session_messages::{SessionMessages, SessionRead, read_session_messages};
use super::{accounts, canvas_chats, transcripts};
use crate::App;
use crate::data::store::Opened;
use crate::errors::{bad_request, internal, not_found};
use clerse_protocol::{AccountId, Driver, ProjectId, RpcError, SessionOpened};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;

pub(crate) enum Found {
    Known(Opened),
    Read {
        project: ProjectId,
        account: AccountId,
        session: String,
        repos: Option<Vec<String>>,
        read: SessionMessages,
    },
}

pub(crate) async fn find(
    app: &App,
    project: ProjectId,
    account: AccountId,
    session: &str,
) -> Result<Found, RpcError> {
    let folders = folders(app, project)?;
    let login = accounts::row(app, account)?;
    if login.driver != Driver::Claude {
        return Err(bad_request("only a session of Claude Code can be opened"));
    }
    let session = transcripts::parse_canonical_uuid(session)
        .ok_or_else(|| bad_request("this is not the id of a session"))?;
    if let Some(known) = app.store.known_session(&session).map_err(internal)? {
        return Ok(Found::Known(known));
    }
    let projects = transcripts::projects_dir(&app.transcripts_dir, login.config_dir.as_deref());
    let id = session.clone();
    let read = move || {
        let mut tries = folders.into_iter().map(|ran| {
            let read = read_session_messages(&projects, Path::new(&ran.folder), &id, None)?;
            Ok::<_, io::Error>((read, ran.repos))
        });
        let is_elsewhere = |e: &io::Error| e.kind() == ErrorKind::NotFound;
        let found = tries.find(|tried| !tried.as_ref().is_err_and(is_elsewhere));
        found.unwrap_or_else(|| Err(ErrorKind::NotFound.into()))
    };
    let read = tokio::task::spawn_blocking(read).await.map_err(internal)?;
    let read = read.map_err(|e| match e.kind() {
        ErrorKind::NotFound => not_found(format!("the file of this session is not there: {e}")),
        _ => internal(format!("the file of this session could not be read: {e}")),
    })?;
    match read {
        (SessionRead::Messages(read), repos) => Ok(Found::Read {
            project,
            account,
            session,
            repos,
            read,
        }),
        (SessionRead::AfterNotInChat, _) => Err(internal("the whole session was asked for")),
    }
}

pub(crate) fn open(app: &Arc<App>, found: Found) -> Result<SessionOpened, RpcError> {
    let opened = match found {
        Found::Known(known) => known,
        Found::Read {
            project,
            account,
            session,
            repos,
            read,
        } => {
            let store = || {
                let (title, messages) = (read.name, read.new);
                (app.store).open_session(project, account, &session, repos, title, messages)
            };
            canvas_chats::open_session(app, project, &session, store)?
        }
    };
    let head = match opened {
        Opened::New(head) | Opened::Known(head) => head,
        Opened::Hidden => {
            return Err(bad_request(
                "Clerse has this session only in messages that were deleted, replaced, cleared or \
                 wiped, so it cannot be opened",
            ));
        }
        Opened::Empty => return Err(bad_request("this session has no message yet")),
    };
    let chat_id = app.store.agents_chat(head).map_err(internal)?;
    Ok(SessionOpened { chat_id })
}
