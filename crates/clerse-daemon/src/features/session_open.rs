use super::session_files::{RunsIn, folders};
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
    let read = move || read_first_with_a_message(&projects, folders, &id);
    let read = tokio::task::spawn_blocking(read).await.map_err(internal)?;
    let (read, repos) = read.map_err(|e| match e.kind() {
        ErrorKind::NotFound => not_found(format!("the file of this session is not there: {e}")),
        _ => internal(format!("the file of this session could not be read: {e}")),
    })?;
    Ok(Found::Read {
        project,
        account,
        session,
        repos,
        read,
    })
}

type ReadIn = (SessionMessages, Option<Vec<String>>);

fn read_first_with_a_message(
    projects: &Path,
    folders: Vec<RunsIn>,
    session: &str,
) -> io::Result<ReadIn> {
    let (mut refused, mut without_message) = (None, None);
    for RunsIn { folder, repos } in folders {
        let read = match read_session_messages(projects, Path::new(&folder), session, None) {
            Ok(SessionRead::Messages(read)) => read,
            Ok(SessionRead::AfterNotInChat) => {
                return Err(io::Error::other("the whole session was asked for"));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                eprintln!("clerse-daemon: could not read the session {session} of {folder}: {e}");
                refused.get_or_insert(e);
                continue;
            }
        };
        if !read.new.is_empty() {
            return Ok((read, repos));
        }
        without_message.get_or_insert((read, repos));
    }
    match refused {
        Some(e) => Err(e),
        None => without_message.ok_or_else(|| ErrorKind::NotFound.into()),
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
