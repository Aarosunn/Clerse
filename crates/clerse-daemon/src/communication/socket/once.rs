use super::{Late, Sub, answer, respond};
use crate::App;
use crate::data::store::{Asked, Known, Noted, while_at};
use crate::errors::internal;
use crate::in_time::{in_place, lock};
use clerse_protocol::{Call, Can, ErrorCode, Once, Outcome, Request, Response, RpcError, encode};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

mod again;

pub(super) struct Ask {
    pub(super) request: Request,
    line: Option<String>,
}

impl Ask {
    pub(super) fn new(request: Request, line: &str) -> Self {
        let counts = request.needs().contains(&Can::Once);
        let line = counts.then(|| line.to_owned());
        Self { request, line }
    }
}

pub(super) enum Claim {
    AsEver,
    Mine(Arc<Working>),
    AtWork(oneshot::Receiver<()>),
    Said(Said),
}

pub(super) enum Said {
    Done(Vec<i64>),
    Refused(ErrorCode),
    Not(RpcError),
}

#[derive(Default)]
pub(crate) struct AtWork(Mutex<HashMap<u64, Entry>>);

struct Entry {
    asked: Asked,
    waiting: Vec<oneshot::Sender<()>>,
}

pub(super) struct Turn {
    app: Arc<App>,
    id: u64,
    is_over: AtomicBool,
}

impl Turn {
    fn is_over(&self) {
        if !self.is_over.swap(true, Ordering::SeqCst) {
            lock(&self.app.at_work.0).remove(&self.id);
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.is_over();
    }
}

pub(super) struct Working {
    turn: Turn,
    noted: Arc<Noted>,
}

pub(super) async fn taken_up(app: &Arc<App>, ask: &Ask) -> Claim {
    loop {
        match in_place(|| take_up(app, ask)) {
            Claim::AtWork(first) if !answers_late(&ask.request.call) => drop(first.await),
            claim => return claim,
        }
    }
}

fn answers_late(call: &Call) -> bool {
    matches!(
        call,
        Call::ChatDescribe { .. }
            | Call::ChatRemoteControl { .. }
            | Call::ChatWipe { .. }
            | Call::CopyMerge { .. }
            | Call::FileSave { .. }
            | Call::NodeDelete { .. }
            | Call::NodeRestore { .. }
            | Call::RepoAdd { .. }
            | Call::RepoRemove { .. }
            | Call::SessionOpen { .. }
            | Call::ShellStop { .. }
            | Call::TerminalClose { .. }
            | Call::TerminalOpen { .. }
            | Call::TerminalRename { .. }
            | Call::TerminalStart { .. }
            | Call::TurnCancel { .. }
            | Call::TurnRestore { .. }
    )
}

fn reaches_beyond_the_database(call: &Call) -> bool {
    matches!(
        call,
        Call::AsideCancel { .. }
            | Call::ChatDescribe { .. }
            | Call::ChatRemoteControl { .. }
            | Call::CopyMerge { .. }
            | Call::FileSave { .. }
            | Call::PermissionRespond { .. }
            | Call::ShellStop { .. }
            | Call::ShellTell { .. }
            | Call::TerminalClose { .. }
            | Call::TerminalOpen { .. }
            | Call::TerminalRename { .. }
            | Call::TerminalStart { .. }
            | Call::TurnCancel { .. }
    )
}

pub(super) fn take_up(app: &Arc<App>, ask: &Ask) -> Claim {
    match (&ask.line, &ask.request.once) {
        (Some(line), Some(once)) => {
            look(app, ask, line, once).unwrap_or_else(|e| Claim::Said(Said::Not(e)))
        }
        _ => Claim::AsEver,
    }
}

fn look(app: &Arc<App>, ask: &Ask, line: &str, once: &Once) -> Result<Claim, RpcError> {
    let not = |code| Ok(Claim::Said(Said::Not(in_words(code))));
    let asked = asked(app, ask.request.id, line)?;
    let turn = {
        let mut at_work = lock(&app.at_work.0);
        match at_work.get_mut(&asked.id) {
            Some(first) if first.asked != asked => return not(ErrorCode::UsedId),
            Some(first) => {
                let (tell, over) = oneshot::channel();
                first.waiting.push(tell);
                return Ok(Claim::AtWork(over));
            }
            None => {
                let entry = Entry {
                    asked: asked.clone(),
                    waiting: vec![],
                };
                at_work.insert(asked.id, entry);
            }
        }
        Turn {
            app: app.clone(),
            id: asked.id,
            is_over: AtomicBool::new(false),
        }
    };
    let known = app.store.known_request(&asked, &once.since);
    match known.map_err(internal)? {
        Known::New => {}
        Known::Done(made) => return Ok(Claim::Said(Said::Done(made))),
        Known::Refused(code) => return Ok(Claim::Said(Said::Refused(code))),
        Known::AnotherRequest => return not(ErrorCode::UsedId),
        Known::Dropped => return not(ErrorCode::Dropped),
        Known::Begun | Known::TooLongAgo => return not(ErrorCode::Unsure),
    }
    let n = app.next_number()?;
    let noted = Arc::new(Noted { asked, n });
    if once.drop {
        app.store.note_dropped(&noted).map_err(internal)?;
        return not(ErrorCode::Dropped);
    }
    if reaches_beyond_the_database(&ask.request.call) {
        app.store.note_begun(&noted).map_err(internal)?;
    }
    Ok(Claim::Mine(Arc::new(Working { turn, noted })))
}

fn asked(app: &App, id: u64, line: &str) -> Result<Asked, RpcError> {
    let mut request: BTreeMap<String, Value> = serde_json::from_str(line).map_err(internal)?;
    request.remove("id");
    request.remove("once");
    let method = request.get("method").and_then(Value::as_str);
    let method = method.unwrap_or_default().to_owned();
    let request = sorted(Value::Object(request.into_iter().collect()));
    let mut what = Sha256::new();
    what.update(app.store.requests_secret().map_err(internal)?);
    what.update(request.to_string());
    Ok(Asked {
        id,
        method,
        what: what.finalize().into(),
    })
}

fn sorted(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let fields: BTreeMap<String, Value> = fields.into_iter().collect();
            (fields.into_iter().map(|(name, v)| (name, sorted(v)))).collect()
        }
        Value::Array(all) => all.into_iter().map(sorted).collect(),
        plain => plain,
    }
}

fn in_words(code: ErrorCode) -> RpcError {
    let words = match code {
        ErrorCode::UsedId => "This id was another request's. This one was not carried out.",
        ErrorCode::Dropped => "This was not carried out, and will not be.",
        ErrorCode::Unsure => {
            "Clerse can't tell whether this was carried out. Look before you try again."
        }
        _ => "This was refused before, and nothing was done.",
    };
    RpcError::new(code, words)
}

pub(super) fn carry_out(
    app: &Arc<App>,
    ask: Ask,
    claim: Claim,
    sub: &mut Sub,
    late: &mpsc::UnboundedSender<Late>,
) -> Option<String> {
    let said = match claim {
        Claim::AsEver => return answer(app, ask.request, sub, late),
        claim => carry_out_once(app, ask, claim, sub, late),
    };
    said.map(|said| encode(&said))
}

fn carry_out_once(
    app: &Arc<App>,
    ask: Ask,
    claim: Claim,
    sub: &mut Sub,
    late: &mpsc::UnboundedSender<Late>,
) -> Option<Response> {
    match claim {
        Claim::AsEver => respond(app, ask.request, sub, late),
        Claim::Mine(working) => working.carry_out(app, ask.request, sub, late),
        Claim::Said(said) => said.respond(app, ask.request, sub, late),
        Claim::AtWork(first) => {
            let (app_c, late, mut sub) = (app.clone(), late.clone(), sub.another(app));
            app.spawn(async move {
                let _ = first.await;
                let to = late.clone();
                let _ = late.send(Box::new(move || {
                    let claim = take_up(&app_c, &ask);
                    carry_out_once(&app_c, ask, claim, &mut sub, &to)
                }));
            });
            None
        }
    }
}

impl Said {
    pub(super) fn respond(
        self,
        app: &Arc<App>,
        request: Request,
        sub: &mut Sub,
        late: &mpsc::UnboundedSender<Late>,
    ) -> Option<Response> {
        let id = request.id;
        let (again, outcome) = match self {
            Self::Done(made) => return again::respond(app, request, &made, sub, late),
            Self::Refused(code) => (true, Outcome::Error(in_words(code))),
            Self::Not(e) => (false, Outcome::Error(e)),
        };
        Some(Response { id, again, outcome })
    }
}

impl Working {
    fn carry_out(
        self: Arc<Self>,
        app: &Arc<App>,
        request: Request,
        sub: &mut Sub,
        late: &mpsc::UnboundedSender<Late>,
    ) -> Option<Response> {
        let (to, mut pieces) = mpsc::unbounded_channel::<Late>();
        let now = while_at(&self.noted, || respond(app, request, sub, &to));
        if let Some(said) = now {
            return Some(self.over(said));
        }
        drop(to);
        let late = late.clone();
        app.spawn(async move {
            while let Some(piece) = pieces.recv().await {
                let mut piece = Piece {
                    piece: Some(piece),
                    working: self.clone(),
                };
                let _ = late.send(Box::new(move || piece.carry_out()));
            }
        });
        None
    }

    pub(super) fn over(&self, said: Response) -> Response {
        let store = &self.turn.app.store;
        let noted = match &said.outcome {
            Outcome::Result(made) => store.note_done(&self.noted, &again::made_in(made)),
            Outcome::Error(e) if e.code == ErrorCode::Internal => Ok(()),
            Outcome::Error(e) if e.code == ErrorCode::NoUpload => store.note_not_begun(&self.noted),
            Outcome::Error(e) => store.note_refused(&self.noted, e.code),
        };
        if let Err(e) = noted {
            eprintln!(
                "clerse-daemon: what came of request {} is not noted: {e}",
                said.id
            );
        }
        self.turn.is_over();
        said
    }
}

struct Piece {
    piece: Option<Late>,
    working: Arc<Working>,
}

impl Piece {
    fn carry_out(&mut self) -> Option<Response> {
        let piece = self.piece.take()?;
        let said = while_at(&self.working.noted, piece)?;
        Some(self.working.over(said))
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        let app = &self.working.turn.app;
        if self.piece.is_none() || Handle::try_current().is_err() || app.not_stopping().is_err() {
            return;
        }
        let (piece, working) = (self.piece.take(), self.working.clone());
        app.spawn(async move {
            in_place(|| Self { piece, working }.carry_out());
        });
    }
}
