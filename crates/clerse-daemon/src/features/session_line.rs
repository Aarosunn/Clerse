use super::open_sessions::is_open_elsewhere;
use super::{accounts, inbox, mode, repos, transcripts};
use crate::App;
use crate::data::store::AccountRow;
use crate::drivers::process::guard;
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start::not_hidden;
use clerse_protocol::{Driver, Node, NodeId, RpcError, SessionElsewhere, SessionLine};
use std::path::Path;

struct LastSession {
    reply: Node,
    account: AccountRow,
    id: String,
}

enum NoSession {
    NothingSaid,
    OfAnAgent,
    OfAnotherCli(String),
    NoneYet,
    NotAtItsEnd,
}

impl NoSession {
    fn why(self) -> String {
        match self {
            Self::NothingSaid => "Nothing was said here yet, or nothing since /clear: there is \
                                  no Claude session to open in a terminal"
                .into(),
            Self::OfAnAgent => {
                "This chat belongs to an agent: it cannot be opened in a terminal".into()
            }
            Self::OfAnotherCli(account) => format!(
                "The last reply came from {account}, not from Claude: only a session of Claude \
                 can be opened in a terminal"
            ),
            Self::NoneYet => "The last reply has no Claude session yet, so there is none to open \
                              in a terminal"
                .into(),
            Self::NotAtItsEnd => "The Claude session of this chat is also a side question's, or \
                                  it went on in another chat or branch, or with messages that \
                                  are deleted. Send a message here first: then it has its own"
                .into(),
        }
    }
}

fn last_session(app: &App, node: NodeId) -> Result<Result<LastSession, NoSession>, RpcError> {
    let head = mode::window_head(&app.store, node)?;
    not_hidden(app, node)?;
    let Some(reply) = inbox::last_reply(app, head)? else {
        return Ok(Err(NoSession::NothingSaid));
    };
    if reply.content.session_epoch != app.store.window_epoch(head).map_err(internal)? {
        return Ok(Err(NoSession::NothingSaid));
    }
    if reply.content.agent_id.is_some() {
        return Ok(Err(NoSession::OfAnAgent));
    }
    let account = accounts::row(app, reply.account_id)?;
    if account.driver != Driver::Claude {
        return Ok(Err(NoSession::OfAnotherCli(account.name)));
    }
    let Some(id) = reply.claude_session_id.clone() else {
        return Ok(Err(NoSession::NoneYet));
    };
    let at_its_end = (app.store.ends_session(reply.id, &id, None)).map_err(internal)?;
    if !at_its_end {
        return Ok(Err(NoSession::NotAtItsEnd));
    }
    Ok(Ok(LastSession { reply, account, id }))
}

pub(crate) fn line(app: &App, node: NodeId) -> Result<SessionLine, RpcError> {
    let LastSession { reply, account, id } =
        last_session(app, node)?.map_err(|no| bad_request(no.why()))?;
    let project = (app.store.get_project(reply.project_id).map_err(internal)?)
        .ok_or_else(|| not_found(format!("no project {}", reply.project_id)))?;
    let folder = accounts::quoted(&repos::ran_in(app, &project, &reply)?);
    let login = account.config_dir.as_deref().map(Path::new);
    let claude = accounts::program(account.driver, login, account.bin.as_deref());
    let session = accounts::quoted(&id);
    Ok(SessionLine {
        line: format!("cd {folder} && {claude} --resume {session}"),
    })
}

pub(crate) async fn elsewhere(app: &App, node: NodeId) -> Result<SessionElsewhere, RpcError> {
    let Ok(session) = last_session(app, node)? else {
        return Ok(SessionElsewhere { open: false });
    };
    let login = session.account.config_dir.as_deref();
    let projects = transcripts::projects_dir(&app.transcripts_dir, login);
    let look = move || {
        let login = transcripts::login_folder(&projects);
        is_open_elsewhere(login, &session.id, &guard::roots())
    };
    let open = tokio::task::spawn_blocking(look).await.map_err(internal)?;
    Ok(SessionElsewhere { open })
}
