use super::door;
use super::slow::{Missed, Slow};
use crate::control::permissions;
use crate::data::store::{CANVAS_LAYOUT, Kind, MAX_SECTIONS, Thing, now_ms, still_at};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::pool::Pool;
use crate::execution::start;
use crate::execution::start::{MAX_AGENTS_IN_ALL, MAX_AGENTS_IN_CHAT, MAX_TURNS};
use crate::features::attachments::from_uploads;
use crate::features::canvas::Middle;
use crate::features::chat::BranchAt;
use crate::features::folder::{self, Folder};
use crate::features::repos::Look;
use crate::features::uploads::{Connected, Owner};
use crate::features::{
    accounts, actions, agents, canvas_chats, chat, clear, collections, commands, context, copies,
    describe, far, files, inbox, links, missed, mode, pictures, projects, remote, reports, repos,
    saved_prompts, schedules, session_files, session_line, session_open, shells, terminals, usage,
    views, wipe,
};
use crate::in_time::in_place;
use crate::{App, EVENTS_KEPT, NO_PROJECT, execution, lock};
use clerse_protocol::Can;
use clerse_protocol::{
    AwayTile, Call, CanvasLayout, CardKind, ChatRepos, ClientId, DaemonVersion, ErrorCode, Event,
    EventMsg, FreeWindow, Node, NodeId, Outcome, PROTOCOL, Place, ProjectId, Request, Response,
    RpcError, SectionLayout, SectionTile, ShellId, TileTree, View, ViewsStack, ViewsWindow, encode,
    is_like_a_terminals, terminal_method,
};
use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io;
use std::os::unix::fs::FileTypeExt;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{broadcast, mpsc, oneshot};

mod once;
pub(crate) use once::AtWork;
use once::{Ask, Claim, carry_out, take_up, taken_up};

pub(crate) async fn claim(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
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
        std::fs::remove_file(path).map_err(|e| lock::named(path, e))?;
    }
    Ok(lock)
}

pub(crate) fn listen(path: &Path) -> io::Result<UnixListener> {
    let listener = UnixListener::bind(path).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("Clerse can't listen on {}: {e}", path.display()),
        )
    })?;
    crate::private(path, 0o600)?;
    Ok(listener)
}

pub(crate) async fn accept_loop<F: Future<Output = ()> + Send + 'static>(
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
                if said != Some(e.kind()) {
                    eprintln!("clerse-daemon: accept failed, trying on: {e}");
                    said = Some(e.kind());
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}

pub(crate) async fn serve(app: Arc<App>, stream: UnixStream) {
    let Some((rd, wr, first)) = door::enter(&app, stream).await else {
        return;
    };
    let Some(client) = client_of(&first) else {
        return serve_open(app, rd, wr, &first).await;
    };
    let mut newer = close_the_older(&app, client).await;
    let is_over = serve_until(&mut newer, app.clone(), rd, wr, &first).await;
    drop(is_over);
    drop(newer);
    crate::in_time::lock(&app.apps).retain(|_, newer| !newer.is_closed());
}

type IsOver = oneshot::Sender<()>;
pub(crate) type Apps = Mutex<HashMap<ClientId, oneshot::Sender<IsOver>>>;

fn client_of(first: &str) -> Option<ClientId> {
    match serde_json::from_str::<Request>(first).ok()?.call {
        Call::DaemonVersion { client, .. } => client,
        _ => None,
    }
}

async fn close_the_older(app: &App, client: ClientId) -> oneshot::Receiver<IsOver> {
    let (this, newer) = oneshot::channel();
    let older = crate::in_time::lock(&app.apps).insert(client, this);
    let (is_over, over) = oneshot::channel();
    if older.is_some_and(|older| older.send(is_over).is_ok()) {
        let _ = over.await;
    }
    newer
}

const BEGUN_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

async fn serve_open(app: Arc<App>, rd: BufReader<OwnedReadHalf>, wr: OwnedWriteHalf, first: &str) {
    serve_until(&mut std::future::pending::<()>(), app, rd, wr, first).await;
}

async fn serve_until<T>(
    newer: &mut (impl Future<Output = T> + Unpin),
    app: Arc<App>,
    rd: BufReader<OwnedReadHalf>,
    wr: OwnedWriteHalf,
    first: &str,
) -> Option<T> {
    let (late_tx, late) = mpsc::unbounded_channel::<Late>();
    let (output_tx, output) = mpsc::unbounded_channel::<Late>();
    let lasts = Arc::new(());
    let sub = Sub {
        connection: Arc::downgrade(&lasts),
        output: Some(output_tx),
        ..Sub::opened(&app, first)
    };
    let _connected = Connected {
        app: app.clone(),
        owner: sub.owner.clone(),
    };
    let is_lean = sub.is_lean;
    let mut calls = Calls::new(app.clone(), late_tx, sub);
    calls.take(first);
    let over = tokio::select! {
        biased;
        over = newer => Some(over),
        () = talk(&app, rd, wr, &mut calls, Answers { late, output }, is_lean, lasts) => None,
    };
    let _ = tokio::time::timeout(BEGUN_WAIT, calls.finish_begun()).await;
    over
}

struct Answers {
    late: mpsc::UnboundedReceiver<Late>,
    output: mpsc::UnboundedReceiver<Late>,
}

/// Its events wait while one of its requests is carried out: a client sees an answer, then what it
/// caused (PROTOCOL.md, Transport). `biased`: events that are there go out before the next request.
async fn talk(
    app: &Arc<App>,
    mut rd: BufReader<OwnedReadHalf>,
    mut wr: OwnedWriteHalf,
    calls: &mut Calls,
    mut answers: Answers,
    is_lean: bool,
    lasts: Arc<()>,
) {
    let mut is_connected = Some(lasts);
    let mut buf = Vec::new();
    let mut rx = Some(app.events.subscribe());
    let mut slow: Option<Slow> = None;
    let mut end = None;
    loop {
        let (idle, project) = (calls.is_idle(), calls.project());
        let out = tokio::select! {
            biased;
            done = calls.done() => match done {
                Ok(Some(out)) => match calls.resumed() {
                    Some((at, to)) => {
                        let slow = slow.get_or_insert_default();
                        let before = match slow.before(rx.as_mut(), app, at, to) {
                            Ok(before) => before,
                            Err(Missed(n)) => {
                                say_missed(n);
                                break;
                            }
                        };
                        let before = before.iter().map(|event| event_line(event, is_lean));
                        before.chain([out]).collect()
                    }
                    None => out,
                },
                Ok(None) => continue,
                Err(_) => break,
            },
            ev = heard(app, &mut rx, slow.as_mut(), project, idle),
                if idle || slow.is_some() => match ev {
                Next::Event(ev) => event_line(&ev, is_lean),
                Next::Missed(n) => {
                    say_missed(n);
                    break;
                }
                Next::Closed => { rx = None; continue }
            },
            Some(late) = answers.late.recv(), if idle => {
                calls.begin(Job::Late(late));
                continue;
            }
            () = std::future::ready(()), if idle && !calls.line.is_empty() => {
                calls.begin_next();
                continue;
            }
            line = read_line(&mut rd, &mut buf, MAX_LINE), if end.is_none() && calls.has_room() => {
                match line {
                    Line::Got(line, _) if line.trim().is_empty() => {}
                    Line::Got(line, _) => calls.take(&line),
                    Line::TooLong => end = Some(line),
                    Line::Eof => {
                        end = Some(line);
                        drop(is_connected.take());
                    }
                }
                continue;
            }
            Some(output) = answers.output.recv(), if idle => {
                calls.begin(Job::Late(output));
                continue;
            }
            () = std::future::ready(()), if idle && end.is_some() => {
                if let Some(Line::TooLong) = end {
                    refuse_long(&mut rd, &mut wr, rx.as_ref()).await;
                }
                break;
            }
        };
        let written = match &mut slow {
            Some(slow) => match slow.write(&mut wr, rx.as_mut(), &out).await {
                Ok(written) => written,
                Err(Missed(n)) => {
                    say_missed(n);
                    false
                }
            },
            None => write(&mut wr, rx.as_ref(), &out).await,
        };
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

async fn refuse_long(
    rd: &mut BufReader<OwnedReadHalf>,
    wr: &mut OwnedWriteHalf,
    rx: Option<&Events>,
) {
    let r = Response {
        id: 0,
        again: false,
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

const MAX_LINE: usize = 32 * 1024 * 1024;

pub(super) enum Line {
    Got(String, usize),
    TooLong,
    Eof,
}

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
            let size = s.len();
            s.pop();
            return Line::Got(String::from_utf8_lossy(&s).into_owned(), size);
        }
    }
}

pub(super) type Events = broadcast::Receiver<(ProjectId, Arc<EventMsg>)>;

#[derive(Default)]
struct Sub {
    project: Option<ProjectId>,
    canvases_seen: HashMap<ProjectId, u64>,
    views_seen: crate::features::views::Seen,
    looks: canvas_chats::Looks,
    terminals: Option<Arc<terminals::Window>>,
    connection: Weak<()>,
    output: Option<mpsc::UnboundedSender<Late>>,
    owner: Owner,
    is_lean: bool,
    stop: bool,
    started: Vec<Started>,
    resumed: Option<(u64, Option<ProjectId>)>,
}

impl Sub {
    fn opened(app: &App, first: &str) -> Self {
        let (client, is_lean) = match serde_json::from_str::<Request>(first).map(|r| r.call) {
            Ok(Call::DaemonVersion { client, lean, .. }) => (client, lean),
            _ => (None, false),
        };
        Self {
            owner: app.uploads.owner(client),
            is_lean,
            ..Self::default()
        }
    }

    fn another(&mut self, app: &App) -> Self {
        Self {
            terminals: Some(its_window(app, self)),
            connection: self.connection.clone(),
            output: self.output.clone(),
            owner: self.owner.clone(),
            is_lean: self.is_lean,
            ..Self::default()
        }
    }

    fn shown(&self, view: View) -> View {
        match self.is_lean {
            true => pictures::left_out(view),
            false => view,
        }
    }
}

fn event_line(event: &EventMsg, is_lean: bool) -> String {
    match &event.event {
        Event::ViewUpdated { view } if is_lean && view.item.data.is_some() => {
            let view = pictures::left_out(view.clone());
            encode(&EventMsg {
                from_agent: event.from_agent,
                n: event.n,
                event: Event::ViewUpdated { view },
            })
        }
        _ => encode(event),
    }
}

enum Started {
    Reply(NodeId),
    Telling(ShellId),
    Inbox(NodeId),
}

type Stopped = Arc<OnceLock<(Claim, Result<(), RpcError>)>>;

enum Job {
    Call(Box<Ask>),
    StopStarted {
        ask: Arc<Ask>,
        node_id: Option<NodeId>,
        stopped: Stopped,
    },
    Late(Late),
    Refuse(Response),
}

enum Ahead {
    Call(Box<Ask>),
    Stop(Arc<Ask>, Option<NodeId>, Stopped),
}

struct Waiting {
    job: Job,
    size: usize,
}

fn is_harmless(job: &Job) -> bool {
    match job {
        Job::Call(ask) => changes_no_answer(&ask.request.call),
        Job::StopStarted { .. } => false,
        Job::Late(_) | Job::Refuse(_) => true,
    }
}

fn changes_no_answer(call: &Call) -> bool {
    match call {
        Call::ProjectList {}
        | Call::CollectionList {}
        | Call::NodeList { .. }
        | Call::ChatNodes { .. }
        | Call::AsideList { .. }
        | Call::CanvasGet { .. }
        | Call::CanvasChats { .. }
        | Call::RepoList { .. }
        | Call::ViewList { .. }
        | Call::AttachmentGet { .. }
        | Call::ContextUsage { .. }
        | Call::PlanGet { .. }
        | Call::EventsSubscribe { .. }
        | Call::InboxList { .. }
        | Call::InboxListSaved { .. }
        | Call::MessageInbox { .. }
        | Call::MessageWaiting {}
        | Call::MessageSent { .. }
        | Call::ScheduleList {}
        | Call::AllowRuleList {}
        | Call::FolderGet { .. }
        | Call::FolderList {}
        | Call::SettingsGet { .. }
        | Call::AccountList {}
        | Call::UsageLimits {}
        | Call::UsageCost { .. }
        | Call::DaemonVersion { .. }
        | Call::AgentList { .. }
        | Call::AgentNodes { .. }
        | Call::AgentWaiting {}
        | Call::ShellList { .. }
        | Call::ShellRunning {}
        | Call::ShellOutput { .. }
        | Call::TerminalList { .. }
        | Call::TerminalRead { .. }
        | Call::ToolOutput { .. }
        | Call::ChatGetMode { .. }
        | Call::ChatGetRemoteControl { .. }
        | Call::ProjectFiles { .. }
        | Call::CopyList { .. }
        | Call::CopyDiff { .. }
        | Call::SessionList { .. }
        | Call::SessionLine { .. }
        | Call::SessionElsewhere { .. }
        | Call::EventsResume { .. }
        | Call::PictureRead { .. }
        | Call::DirList { .. }
        | Call::FileRead { .. }
        | Call::WipeList {} => true,
        Call::ProjectAdd { .. }
        | Call::ProjectCreate { .. }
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
        | Call::CanvasShow { .. }
        | Call::CanvasPin { .. }
        | Call::ViewCreate { .. }
        | Call::ViewUpdate { .. }
        | Call::ViewDelete { .. }
        | Call::ViewRestore { .. }
        | Call::InboxSave { .. }
        | Call::InboxUpdate { .. }
        | Call::InboxMove { .. }
        | Call::InboxDelete { .. }
        | Call::InboxRestore { .. }
        | Call::UploadBegin { .. }
        | Call::UploadPiece { .. }
        | Call::UploadDrop { .. } => true,
        Call::NodeDelete { .. }
        | Call::NodeRestore { .. }
        | Call::BranchCreate { .. }
        | Call::RepoAdd { .. }
        | Call::RepoRemove { .. }
        | Call::TurnSend { .. }
        | Call::InboxSend { .. }
        | Call::MessagePost { .. }
        | Call::MessageDelete { .. }
        | Call::MessageGoOn { .. }
        | Call::MessageReceive { .. }
        | Call::ScheduleAdd { .. }
        | Call::ScheduleChange { .. }
        | Call::ScheduleDelete { .. }
        | Call::ScheduleSend { .. }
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
        | Call::ChatRemoteControl { .. }
        | Call::ChatClear { .. }
        | Call::ChatWipe { .. }
        | Call::ChatUnwipe { .. }
        | Call::CopyMerge { .. }
        | Call::SessionOpen { .. }
        | Call::ShellStop { .. }
        | Call::ShellTell { .. }
        | Call::FileSave { .. }
        | Call::TerminalOpen { .. }
        | Call::TerminalStart { .. }
        | Call::TerminalRename { .. }
        | Call::TerminalClose { .. }
        | Call::TerminalWrite { .. }
        | Call::TerminalResize { .. }
        | Call::DaemonStop { .. } => false,
    }
}

const CAN: &[Can] = &[Can::Numbers, Can::Once, Can::Files];

fn can_do(request: &Request) -> bool {
    request.needs().iter().all(|need| CAN.contains(need))
}

fn can(app: &App) -> Vec<Can> {
    let terminals = (app.terminals.are_installed()).then_some(Can::Terminals);
    CAN.iter().copied().chain(terminals).collect()
}

fn cannot_yet() -> RpcError {
    bad_request("This daemon cannot do that yet.")
}

type Doing<T> = Option<oneshot::Receiver<T>>;

/// One at a time, in the order they came, but for [`Ahead`] (PROTOCOL.md, Transport).
struct Calls {
    app: Arc<App>,
    late: mpsc::UnboundedSender<Late>,
    line: VecDeque<Waiting>,
    sub: Option<Sub>,
    doing: Doing<(Sub, Option<String>)>,
    is_harmless: bool,
    ahead: VecDeque<Ahead>,
    doing_ahead: Doing<Option<String>>,
}

const MAX_WAITING: usize = 1024;

impl Calls {
    fn new(app: Arc<App>, late: mpsc::UnboundedSender<Late>, sub: Sub) -> Self {
        Self {
            app,
            late,
            line: VecDeque::new(),
            sub: Some(sub),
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

    fn resumed(&mut self) -> Option<(u64, Option<ProjectId>)> {
        self.sub.as_mut()?.resumed.take()
    }

    fn stops_daemon(&self) -> bool {
        self.sub.as_ref().is_some_and(|sub| sub.stop)
    }

    fn take(&mut self, line: &str) {
        let size = line.len();
        let job = match serde_json::from_str::<Request>(line) {
            Ok(request) if !can_do(&request) => Job::Refuse(Response {
                id: request.id,
                again: false,
                outcome: Outcome::Error(cannot_yet()),
            }),
            Ok(request) => match self.go_ahead(Box::new(Ask::new(request, line))) {
                Some(job) => job,
                None => return,
            },
            Err(e) => Job::Refuse(no_request(line, &e)),
        };
        self.line.push_back(Waiting { job, size });
    }

    fn go_ahead(&mut self, ask: Box<Ask>) -> Option<Job> {
        match &ask.request.call {
            Call::TurnCancel { node_id } if !self.can_go_ahead() => {
                let (node_id, stopped) = (*node_id, Stopped::default());
                let ask = Arc::new(*ask);
                (self.ahead).push_back(Ahead::Stop(ask.clone(), node_id, stopped.clone()));
                self.begin_ahead();
                Some(Job::StopStarted {
                    ask,
                    node_id,
                    stopped,
                })
            }
            Call::PermissionRespond { .. } if !self.can_go_ahead() => Some(Job::Call(ask)),
            Call::TurnCancel { .. }
            | Call::AsideCancel { .. }
            | Call::ShellStop { .. }
            | Call::PermissionRespond { .. } => {
                self.ahead.push_back(Ahead::Call(ask));
                self.begin_ahead();
                None
            }
            _ => Some(Job::Call(ask)),
        }
    }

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
        self.doing_ahead = Some(begin(&self.app, async {}, move |()| match next {
            Ahead::Call(ask) => {
                let claim = take_up(&app, &ask);
                carry_out(&app, *ask, claim, &mut Sub::default(), &late)
            }
            Ahead::Stop(ask, node_id, stopped) => {
                let claim = take_up(&app, &ask);
                let done = match claim {
                    Claim::AsEver | Claim::Mine(_) => stop(&app, node_id),
                    Claim::AtWork(_) | Claim::Said(_) => Ok(()),
                };
                let _ = stopped.set((claim, done));
                None
            }
        }));
    }

    fn begin_next(&mut self) {
        if let Some(next) = self.line.pop_front() {
            self.begin(next.job);
        }
    }

    fn begin(&mut self, job: Job) {
        self.is_harmless = is_harmless(&job);
        let mut sub = self.sub.take().expect("nothing is being done");
        let is_stop = |job: &Job| matches!(job, Job::StopStarted { .. });
        if !is_stop(&job) && !self.line.iter().any(|w| is_stop(&w.job)) {
            sub.started.clear();
        }
        let (app, late) = (self.app.clone(), self.late.clone());
        let clears = match &job {
            Job::Call(ask) => match ask.request.call {
                Call::ChatClear { node_id } => Some(node_id),
                _ => None,
            },
            _ => None,
        };
        let app_c = self.app.clone();
        let before = async move {
            let claim = match &job {
                Job::Call(ask) => taken_up(&app_c, ask).await,
                _ => Claim::AsEver,
            };
            if let (Some(node_id), Claim::AsEver | Claim::Mine(_)) = (clears, &claim) {
                clear::switch_remote_off(&app_c, node_id).await;
            }
            (job, claim)
        };
        self.doing = Some(begin(&self.app, before, move |(job, claim)| {
            let out = match job {
                Job::Call(ask) => carry_out(&app, *ask, claim, &mut sub, &late),
                Job::StopStarted {
                    ask,
                    node_id,
                    stopped,
                } => {
                    let stopped = Arc::into_inner(stopped).and_then(OnceLock::into_inner);
                    let (claim, at_once) = stopped.expect("it went ahead");
                    let ask = Arc::into_inner(ask).expect("it went ahead");
                    let working = match claim {
                        Claim::Mine(working) => Some(working),
                        Claim::AsEver => None,
                        claim => {
                            return (sub, carry_out(&app, ask, claim, &mut Sub::default(), &late));
                        }
                    };
                    let since = stop_started(&app, node_id, &sub.started);
                    let outcome = outcome(at_once.and(since).map(|()| Value::Null));
                    let said = Response {
                        id: ask.request.id,
                        again: false,
                        outcome,
                    };
                    Some(encode(&match working {
                        Some(working) => working.over(said),
                        None => said,
                    }))
                }
                Job::Late(late) => late().map(|said| encode(&said)),
                Job::Refuse(no) => Some(encode(&no)),
            };
            (sub, out)
        }));
    }

    fn drop_what_is_not_begun(&mut self) {
        self.ahead.clear();
        self.line.retain(|waiting| match &waiting.job {
            Job::StopStarted { stopped, .. } => {
                Arc::strong_count(stopped) > 1 || stopped.get().is_some()
            }
            _ => false,
        });
    }

    async fn finish_begun(&mut self) {
        self.drop_what_is_not_begun();
        loop {
            if !self.is_idle() {
                let _ = self.done().await;
            } else if self.sub.is_some() && !self.line.is_empty() {
                self.begin_next();
            } else {
                return;
            }
        }
    }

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

fn begin<B: Send + 'static, T: Send + 'static>(
    app: &App,
    before: impl Future<Output = B> + Send + 'static,
    work: impl FnOnce(B) -> T + Send + 'static,
) -> oneshot::Receiver<T> {
    let (done, result) = oneshot::channel();
    app.spawn(async move {
        let before = before.await;
        let _ = done.send(in_place(|| work(before)));
    });
    result
}

pub(super) fn forwards(want: Option<ProjectId>, pid: ProjectId, ev: &Event) -> bool {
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

pub(super) enum Next {
    Event(Arc<EventMsg>),
    Missed(u64),
    Closed,
}

async fn heard(
    app: &App,
    rx: &mut Option<Events>,
    slow: Option<&mut Slow>,
    project: Option<ProjectId>,
    idle: bool,
) -> Next {
    match slow {
        Some(slow) if idle => slow.next(rx, app, project).await,
        Some(slow) => slow.while_nobody_reads(rx).await,
        None => next_event(rx, project).await,
    }
}

async fn next_event(rx: &mut Option<Events>, project: Option<ProjectId>) -> Next {
    let Some(rx) = rx else {
        return std::future::pending().await;
    };
    loop {
        match rx.recv().await {
            Ok((pid, ev)) if forwards(project, pid, &ev.event) => return Next::Event(ev),
            Ok(_) => continue,
            Err(broadcast::error::RecvError::Lagged(n)) => return Next::Missed(n),
            Err(broadcast::error::RecvError::Closed) => return Next::Closed,
        }
    }
}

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

type Late = Box<dyn FnOnce() -> Option<Response> + Send>;

fn spawn_async_response<F>(app: &Arc<App>, id: u64, resp_tx: &mpsc::UnboundedSender<Late>, fut: F)
where
    F: std::future::Future<Output = Result<Value, RpcError>> + Send + 'static,
{
    spawn_late(app, id, resp_tx, fut, |_, v| Ok(v));
}

fn spawn_late<T: Send + 'static>(
    app: &Arc<App>,
    id: u64,
    resp_tx: &mpsc::UnboundedSender<Late>,
    fut: impl Future<Output = Result<T, RpcError>> + Send + 'static,
    now: impl FnOnce(&App, T) -> Result<Value, RpcError> + Send + 'static,
) {
    let mut answer = Answer::to(id, resp_tx);
    let app_c = app.clone();
    let fut = still_at(fut);
    app.spawn(async move {
        let res = fut.await;
        answer.send(move || res.and_then(|v| now(&app_c, v)));
    });
}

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
            again: false,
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

struct Answer {
    id: u64,
    again: bool,
    tx: Option<mpsc::UnboundedSender<Late>>,
}

impl Answer {
    fn to(id: u64, tx: &mpsc::UnboundedSender<Late>) -> Self {
        let tx = Some(tx.clone());
        Self {
            id,
            again: false,
            tx,
        }
    }

    fn again(mut self, again: bool) -> Self {
        self.again = again;
        self
    }

    fn send(&mut self, res: impl FnOnce() -> Result<Value, RpcError> + Send + 'static) {
        self.send_or_go_on(|_| Some(res()));
    }

    fn send_or_go_on(
        &mut self,
        res: impl FnOnce(&dyn Fn() -> Answer) -> Option<Result<Value, RpcError>> + Send + 'static,
    ) {
        let Some(tx) = self.tx.take() else { return };
        let (id, again, later) = (self.id, self.again, tx.clone());
        let _ = tx.send(Box::new(move || {
            let next = || Answer::to(id, &later).again(again);
            let outcome = outcome(res(&next)?);
            Some(Response { id, again, outcome })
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

pub(super) fn no_request(line: &str, e: &serde_json::Error) -> Response {
    let given = serde_json::from_str::<Value>(line).unwrap_or_default();
    let why = match given["method"].as_str() {
        Some(method) if !is_like_a_terminals(method) => e.to_string(),
        _ if !e.is_data() => e.to_string(),
        method => match method.and_then(terminal_method) {
            Some(method) => format!("the params of {method} do not read"),
            None => "it is no call that reads".to_owned(),
        },
    };
    Response {
        id: given["id"].as_u64().unwrap_or(0),
        again: false,
        outcome: Outcome::Error(bad_request(format!("invalid request: {why}"))),
    }
}

fn answer(
    app: &Arc<App>,
    request: Request,
    sub: &mut Sub,
    late: &mpsc::UnboundedSender<Late>,
) -> Option<String> {
    if let Call::NodeList { project_id } = request.call {
        let id = request.id;
        return Some(node_list(app, id, project_id).unwrap_or_else(|e| {
            encode(&Response {
                id,
                again: false,
                outcome: Outcome::Error(e),
            })
        }));
    }
    if let Call::EventsResume {
        project_id,
        common,
        projects,
    } = request.call
    {
        let asked = missed::Asked {
            project_id,
            common,
            projects,
        };
        let id = request.id;
        return Some(resume(app, id, asked, sub).unwrap_or_else(|e| {
            encode(&Response {
                id,
                again: false,
                outcome: Outcome::Error(e),
            })
        }));
    }
    respond(app, request, sub, late).map(|said| encode(&said))
}

fn respond(
    app: &Arc<App>,
    request: Request,
    sub: &mut Sub,
    late: &mpsc::UnboundedSender<Late>,
) -> Option<Response> {
    let Request { id, call, .. } = request;
    let app_c = app.clone();
    match call {
        Call::ChatDescribe { node_id } => {
            spawn_async_response(app, id, late, async move {
                describe::describe(&app_c, node_id).await.and_then(to_value)
            });
            None
        }
        Call::ProjectFiles {
            project_id,
            node_id,
            query,
            limit,
        } => {
            spawn_async_response(app, id, late, async move {
                files::list(&app_c, project_id, node_id, query, limit)
                    .await
                    .and_then(to_value)
            });
            None
        }
        call @ (Call::PictureRead { .. }
        | Call::DirList { .. }
        | Call::FileRead { .. }
        | Call::FileSave { .. }
        | Call::UploadBegin { .. }
        | Call::UploadPiece { .. }
        | Call::UploadDrop { .. }) => match app.far.place() {
            Ok(place) => {
                let done = far::carry_out(app_c, sub.owner.clone(), call);
                spawn_async_response(app, id, late, async move {
                    let _place = place;
                    done.await
                });
                None
            }
            Err(e) => Some(Response {
                id,
                again: false,
                outcome: Outcome::Error(e),
            }),
        },
        Call::CopyList { project_id } => {
            spawn_async_response(app, id, late, async move {
                copies::list(&app_c, project_id).await.and_then(to_value)
            });
            None
        }
        Call::CopyDiff { project_id, path } => {
            spawn_async_response(app, id, late, async move {
                (copies::diff(&app_c, project_id, &path).await).and_then(to_value)
            });
            None
        }
        Call::CopyMerge {
            project_id,
            path,
            head,
        } => {
            spawn_async_response(app, id, late, async move {
                (copies::merge(&app_c, project_id, &path, &head).await).and_then(to_value)
            });
            None
        }
        Call::SessionList { project_id } => {
            let find = async move { session_files::find(&app_c, project_id).await };
            spawn_late(app, id, late, find, |app, found| {
                to_value(found.unknown_to(&app.store)?)
            });
            None
        }
        Call::SessionOpen {
            project_id,
            account_id,
            session_id,
        } => {
            let to_store = app.clone();
            let find = async move {
                session_open::find(&app_c, project_id, account_id, &session_id).await
            };
            spawn_late(app, id, late, find, move |_, found| {
                to_value(session_open::open(&to_store, found)?)
            });
            None
        }
        Call::SessionElsewhere { node_id } => {
            spawn_async_response(app, id, late, async move {
                (session_line::elsewhere(&app_c, node_id).await).and_then(to_value)
            });
            None
        }
        Call::ChatWipe {
            node_id,
            keep_window,
            now: true,
        } => {
            wipe_now(app, Answer::to(id, late), node_id, keep_window);
            None
        }
        Call::ChatWipe {
            node_id,
            keep_window,
            now: false,
        } => {
            let look = wipe::look(app.clone(), node_id);
            spawn_late(app, id, late, look, move |app, ()| {
                to_value(wipe::wipe(app, node_id, keep_window)?)
            });
            None
        }
        Call::ChatRemoteControl {
            node_id,
            enabled: false,
        } => match remote::switch_off(app, node_id) {
            Ok(off) => {
                spawn_late(app, id, late, off, |_, chat| to_value(chat));
                None
            }
            Err(e) => Some(Response {
                id,
                again: false,
                outcome: Outcome::Error(e),
            }),
        },
        Call::RepoList { project_id } => {
            let look = Look::new(repos::Of::Project(project_id));
            say_repos(app, Answer::to(id, late), look, to_value);
            None
        }
        Call::RepoAdd { node_id, path } => {
            repos_changed(app, id, late, repos::add(app, node_id, &path))
        }
        Call::RepoRemove { node_id, path } => {
            repos_changed(app, id, late, repos::remove(app, node_id, &path))
        }
        Call::ShellStop { shell_id } => {
            spawn_async_response(app, id, late, async move {
                shells::stop(&app_c, shell_id).await.and_then(to_value)
            });
            None
        }
        Call::TurnRestore { node_id } => {
            let restore = async move { Ok(vec![start::restore_attempt(&app_c, node_id).await?]) };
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
        Call::TerminalList { project_id } => {
            let window = its_window(app, sub);
            spawn_async_response(app, id, late, async move {
                (terminals::list(&app_c, &window, project_id).await).and_then(to_value)
            });
            None
        }
        Call::TerminalOpen {
            project_id,
            node_id,
            cols,
            rows,
        } => {
            let (window, size) = (its_window(app, sub), terminals::Size { cols, rows });
            spawn_async_response(app, id, late, async move {
                let opened = terminals::open(&app_c, &window, project_id, node_id, size);
                opened.await.and_then(to_value)
            });
            None
        }
        Call::TerminalStart {
            terminal_id,
            cols,
            rows,
        } => {
            let (window, size) = (its_window(app, sub), terminals::Size { cols, rows });
            spawn_async_response(app, id, late, async move {
                (terminals::start(&app_c, &window, terminal_id, size).await).and_then(to_value)
            });
            None
        }
        Call::TerminalRename { terminal_id, name } => {
            let window = its_window(app, sub);
            spawn_async_response(app, id, late, async move {
                (terminals::rename(&app_c, &window, terminal_id, &name).await).and_then(to_value)
            });
            None
        }
        Call::TerminalClose {
            terminal_id,
            anyway,
        } => {
            let window = its_window(app, sub);
            spawn_async_response(app, id, late, async move {
                (terminals::close(&app_c, &window, terminal_id, anyway).await).and_then(to_value)
            });
            None
        }
        Call::TerminalRead {
            shell,
            from,
            wait,
            most,
            skip,
        } => {
            let wanted = terminals::Wanted {
                shell,
                from,
                wait,
                most,
                skip,
            };
            let asked = terminals::read(app, &its_window(app, sub), wanted);
            when_done(app, id, sub.output.as_ref().unwrap_or(late), asked)
        }
        Call::TerminalWrite {
            shell,
            data,
            answer,
        } => {
            let asked = terminals::write(app, &its_window(app, sub), shell, data, answer);
            when_done(app, id, late, asked)
        }
        Call::TerminalResize { shell, cols, rows } => {
            let size = terminals::Size { cols, rows };
            let asked = terminals::resize(app, &its_window(app, sub), shell, size);
            when_done(app, id, late, asked)
        }
        call => Some(Response {
            id,
            again: false,
            outcome: outcome(dispatch(app, id, call, sub)),
        }),
    }
}

fn resume(app: &App, id: u64, asked: missed::Asked, sub: &mut Sub) -> Result<String, RpcError> {
    let to = asked.project_id;
    let (resumed, events) = missed::since(app, asked)?;
    sub.resumed = Some((resumed.at.n, sub.project));
    sub.project = to.or(sub.project);
    let answer = encode(&Response {
        id,
        again: false,
        outcome: Outcome::Result(to_value(resumed)?),
    });
    let is_lean = sub.is_lean;
    let events = events.iter().map(|event| event_line(event, is_lean));
    Ok([answer].into_iter().chain(events).collect())
}

fn its_window(app: &App, sub: &mut Sub) -> Arc<terminals::Window> {
    let window = sub
        .terminals
        .get_or_insert_with(|| terminals::Window::new(app, sub.connection.clone()));
    window.clone()
}

fn when_done<T: serde::Serialize + Send + 'static>(
    app: &Arc<App>,
    id: u64,
    late: &mpsc::UnboundedSender<Late>,
    asked: Result<impl Future<Output = Result<T, RpcError>> + Send + 'static, RpcError>,
) -> Option<Response> {
    match asked {
        Ok(done) => {
            spawn_late(app, id, late, done, |_, done| to_value(done));
            None
        }
        Err(e) => Some(Response {
            id,
            again: false,
            outcome: Outcome::Error(e),
        }),
    }
}

fn repos_changed(
    app: &Arc<App>,
    id: u64,
    late: &mpsc::UnboundedSender<Late>,
    changed: Result<repos::Changed, RpcError>,
) -> Option<Response> {
    match changed {
        Ok(changed) => {
            let (app_c, mut answer) = (app.clone(), Answer::to(id, late));
            app.spawn(async move {
                match repos::tell(&app_c, changed).await {
                    Ok(look) => say_repos(&app_c, answer, look, |mut chats| to_value(chats.pop())),
                    Err(e) => answer.send(|| Err(e)),
                }
            });
            None
        }
        Err(e) => Some(Response {
            id,
            again: false,
            outcome: Outcome::Error(e),
        }),
    }
}

fn wipe_now(app: &Arc<App>, mut answer: Answer, node: NodeId, keep_window: bool) {
    let app_c = app.clone();
    app.spawn(async move {
        let quiet = wipe::quiet(app_c.clone(), node).await;
        answer.send_or_go_on(move |answer| {
            match quiet.and_then(|quiet| wipe::wipe_now(&app_c, node, keep_window, quiet)) {
                Ok(rest) => {
                    let mut answer = answer();
                    let finished = wipe::finish_now(app_c.clone(), rest);
                    app_c.spawn(async move {
                        let wiped = finished.await;
                        answer.send(move || to_value(wiped));
                    });
                }
                Err(e) => return Some(Err(e)),
            }
            None
        });
    });
}

fn say_repos(
    app: &Arc<App>,
    mut answer: Answer,
    mut look: Look,
    said: fn(Vec<ChatRepos>) -> Result<Value, RpcError>,
) {
    let app_c = app.clone();
    app.spawn(async move {
        let looked = look.at_new_ones(&app_c).await;
        answer.send_or_go_on(move |answer| {
            match looked.and_then(|()| look.if_all_seen(&app_c)) {
                Ok(Some(chats)) => return Some(said(chats)),
                Ok(None) => say_repos(&app_c, answer(), look, said),
                Err(e) => return Some(Err(e)),
            }
            None
        });
    });
}

fn check_layout(l: &CanvasLayout) -> Result<(), RpcError> {
    let bad = |m: &str| Err(bad_request(m));
    if l.sections.len() > MAX_SECTIONS {
        return bad(&format!("at most {MAX_SECTIONS} sections"));
    }
    if let Some(c) = l.camera
        && !(c.x.is_finite() && c.y.is_finite() && c.zoom.is_finite() && c.zoom > 0.0)
    {
        return bad("camera needs finite x, y and a zoom > 0");
    }
    let mut roots = std::collections::HashSet::new();
    for s in &l.sections {
        if !roots.insert(s.root) {
            return bad("one section per chat");
        }
        check_section(s).map_err(bad_request)?;
    }
    let in_sections = l.sections.iter().flat_map(|s| &s.windows);
    let windows = in_sections.chain(l.free.iter().flat_map(|w| &w.tabs));
    let cards = windows.flat_map(|w| w.cards.iter().copied());
    let cards = cards.chain(l.free_cards.iter().map(|c| c.card()));
    let (views, terminals): (Vec<_>, Vec<_>) = cards.partition(|c| c.kind() == CardKind::View);
    if !distinct(&views) {
        return bad("a View may be in one section");
    }
    if !distinct(&terminals) {
        return bad("a terminal may stand in one place");
    }
    check_free(l)
}

fn check_free(l: &CanvasLayout) -> Result<(), RpcError> {
    let bad = |m: &str| Err(bad_request(m));
    if l.free.len() > MAX_TILES {
        return bad("at most 256 free windows");
    }
    if l.free_cards.len() > MAX_CARDS {
        return bad("at most 4096 free cards");
    }
    let windows = l.free.iter().map(|w| w.place);
    let places = windows.chain(l.free_cards.iter().map(|c| c.place));
    places.into_iter().try_for_each(views::check_place)?;
    let ids: Vec<_> = l.free.iter().map(|w| w.id).collect();
    let tabs: Vec<_> = l.free.iter().flat_map(|w| &w.tabs).collect();
    let tab_ids: Vec<_> = tabs.iter().map(|w| w.id).collect();
    if !ids.iter().chain(&tab_ids).all(|id| WINDOW_IDS.contains(id)) {
        return bad("a free window's id must be 1 to 65535");
    }
    if !distinct(&ids) || !distinct(&tab_ids) {
        return bad("a free window and its tab may be there once");
    }
    let shows_one = |w: &FreeWindow| w.tabs.iter().any(|t| t.id == w.shown);
    if tabs.len() > MAX_TILES || !l.free.iter().all(shows_one) {
        return bad("a free window shows one of its tabs, at most 256 in all");
    }
    for w in tabs {
        check_window(w).map_err(bad_request)?;
        if w.kind() == Some(CardKind::View) {
            return bad("a free window holds only terminals");
        }
    }
    Ok(())
}

const MAX_TILES: usize = 256;
const MAX_CARDS: usize = 4096;
const WINDOW_IDS: std::ops::RangeInclusive<i64> = 1..=0xFFFF;
const MAX_VIEWS_NAME: usize = 80;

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
        return Err("a window, a card and a tab may be in one section once");
    }
    if tabs.len() > MAX_TILES || !s.stacks.iter().all(|k| k.tabs.contains(&k.shown)) {
        return Err("a stack shows one of its at most 256 tabs");
    }
    let one_kind = |k: &ViewsStack| {
        let tabs = s.windows.iter().filter(|w| k.tabs.contains(&w.id));
        let kinds: HashSet<_> = tabs.filter_map(ViewsWindow::kind).collect();
        kinds.len() < 2
    };
    if !s.stacks.iter().all(one_kind) {
        return Err("a stack holds Views or terminals, not both");
    }
    s.windows.iter().try_for_each(check_window)
}

fn check_window(w: &ViewsWindow) -> Result<(), &'static str> {
    if w.name.chars().count() > MAX_VIEWS_NAME || w.name.chars().any(char::is_control) {
        return Err("a window's name: at most 80 characters, no control characters");
    }
    if w.cards.len() > MAX_CARDS {
        return Err("at most 4096 cards in a window");
    }
    if w.is_mixed() {
        return Err("a window holds Views or terminals, not both");
    }
    check_tiles(w.tree.as_ref(), &w.away)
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

fn canvas_get(app: &App, project: ProjectId, sub: &mut Sub) -> Result<CanvasLayout, RpcError> {
    let stored = app.canvases_stored();
    let layout = read_layout(app, project)?;
    let times = stored.get(&project).copied().unwrap_or(0);
    sub.canvases_seen.insert(project, times);
    Ok(layout)
}

fn canvas_set(
    app: &App,
    project: ProjectId,
    layout: CanvasLayout,
    seen: Option<&Place>,
    sub: &mut Sub,
) -> Result<(), RpcError> {
    let conflict = || {
        let why = "another window changed this canvas: read it again";
        Err(RpcError::new(ErrorCode::Conflict, why))
    };
    let its = Thing::of(Kind::Layout, project);
    let mut stored = app.canvases_stored();
    let times = stored.entry(project).or_default();
    match sub.canvases_seen.get(&project) {
        Some(seen) if seen != times => return conflict(),
        Some(_) => {}
        None => {
            if let Some(seen) = seen
                && !missed::has_not_changed(app, its, seen)?
            {
                return conflict();
            }
            drop(read_layout(app, project)?);
        }
    }
    (app.store.set_canvas_layout(project, layout)).map_err(internal)?;
    *times += 1;
    sub.canvases_seen.insert(project, *times);
    app.note(its, project);
    Ok(())
}

fn read_layout(app: &App, project: ProjectId) -> Result<CanvasLayout, RpcError> {
    let stored = app.store.canvas_layout(project).map_err(internal)?;
    let layout = stored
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
        .set_setting_aside(&format!("project:{project}"), CANVAS_LAYOUT, now_ms()))
    .map_err(internal)?
    {
        eprintln!("clerse-daemon: the canvas of workspace {project} does not read: kept beside");
    }
    Ok(CanvasLayout::default())
}

fn stop(app: &Arc<App>, node_id: Option<NodeId>) -> Result<(), RpcError> {
    let waited = app.store.windows_with_messages().map_err(internal);
    let replied = app.windows_replying_at(node_id);
    let running = stop_running(app, node_id);
    inbox::reply_stopped(app, &replied)?;
    let waited = waited?;
    if !waited.is_empty() {
        inbox::stop(app, node_id, &waited)?;
    }
    running
}

fn stop_running(app: &Arc<App>, node_id: Option<NodeId>) -> Result<(), RpcError> {
    let stopped = node_id.is_some_and(|id| app.cancel_turn_of(id));
    let untold = shells::untell(app, node_id, None);
    let Some(id) = node_id else {
        let replies = app.replies();
        app.cancel_turns(None);
        let agents = replies.iter().map(|&reply| Pool::stop_agents(app, reply));
        return agents.fold(untold, Result::and);
    };
    if stopped {
        let agents = Pool::stop_agents(app, id).and(app.stop_helpers_in_window_of(id));
        return untold.and(agents);
    }
    let _order = app.clear_changes();
    let head = mode::window_head(&app.store, id)?;
    let found = app.find_windows();
    let stopped = app.cancel_turns(Some(head));
    let agents = Pool::stop_agents(app, id).and(app.stop_helpers_in_window_of(id));
    let found = if stopped { Ok(()) } else { found };
    untold.and(agents).and(found)
}

fn stop_started(app: &App, node_id: Option<NodeId>, started: &[Started]) -> Result<(), RpcError> {
    if started.is_empty() {
        return Ok(());
    }
    for one in started {
        if let Started::Telling(shell) = one {
            shells::untell(app, node_id, Some(*shell))?;
        }
        if let Started::Inbox(head) = one {
            inbox::stop(app, node_id, &[*head])?;
        }
    }
    let order = app.clear_changes();
    let window = |id| mode::window_head(&app.store, id);
    let head = node_id.map(window).transpose()?;
    let mut agents = Ok(());
    let mut replied = vec![];
    for one in started {
        let reply = match one {
            Started::Reply(reply) => Some(*reply),
            Started::Telling(shell) => shells::reply_telling(app, *shell)?,
            Started::Inbox(_) => None,
        };
        if let Some(reply) = reply
            && (head.is_none() || head == Some(window(reply)?))
        {
            replied.extend(app.windows_replying_at(Some(reply)));
            agents = agents.and(match app.cancel_turn_of(reply) {
                true => Pool::stop_agents(app, reply),
                false => Pool::stop_what_follows(app, reply),
            });
            let follows = |by| reports::lead_from(&app.store, reply, by);
            agents = agents.and(app.stop_helpers(follows));
        }
    }
    drop(order);
    inbox::reply_stopped(app, &replied).and(agents)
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
            rules_go,
        } => to_value(projects::update_project(
            app,
            project_id,
            collection_id,
            state,
            rules_go,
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
        } => {
            let patch = chat::ChatPatch {
                title,
                tab_named,
                description,
                by,
                collection,
                state,
                off_canvas: None,
            };
            to_value(match state {
                Some(_) => canvas_chats::set_state(app, node_id, patch)?,
                None => chat::update_chat(app, node_id, patch)?,
            })
        }
        Call::ChatCanvas {
            node_id,
            off_canvas,
        } => to_value(canvas_chats::set_off(app, node_id, off_canvas)?),
        Call::CanvasChats { project_id } => {
            project_exists(project_id)?;
            to_value(canvas_chats::list(app, project_id)?)
        }
        Call::CanvasShow {
            project_id,
            node_id,
        } => to_value(canvas_chats::show(
            app,
            project_id,
            node_id,
            &mut sub.looks,
        )?),
        Call::CanvasPin { node_id, pinned } => to_value(canvas_chats::pin(app, node_id, pinned)?),
        Call::ReplyUpdate {
            node_id,
            hidden,
            display_text,
        } => to_value(chat::update_reply(app, node_id, hidden, display_text)?),
        Call::ProjectAdd {
            path,
            collection_id,
        } => {
            let (path, name) = projects::folder_at(&app.looking, &path)?;
            to_value(projects::add_project(app, &path, &name, collection_id)?)
        }
        Call::ProjectCreate {
            name,
            collection_id,
        } => to_value(projects::create_project(
            app,
            name.as_deref(),
            collection_id,
        )?),
        Call::PlanGet { node_id } => {
            store
                .get_node(node_id)
                .map_err(internal)?
                .ok_or_else(|| not_found(format!("no node {node_id}")))?;
            let tasks = store.plan_at(node_id).map_err(internal)?;
            to_value(tasks.map_or_default(|p| p.0))
        }
        Call::BranchCreate {
            project_id,
            parent_id,
            message_id,
            options,
            repos,
        } => {
            project_exists(project_id)?;
            let at = match (parent_id, message_id) {
                (Some(_), Some(_)) => {
                    return Err(bad_request("give parent_id or message_id, not both"));
                }
                (Some(reply), None) => BranchAt::Reply(reply),
                (None, Some(message)) => BranchAt::Message(message),
                (None, None) => {
                    let first = repos::first(app, project_id, repos)?;
                    let make = || chat::create_chat(app, project_id, options, first);
                    let middle = |new: &Node| Middle::Takes(new.id);
                    return to_value(canvas_chats::with_room(app, project_id, middle, make)?);
                }
            };
            if repos.is_some() {
                return Err(bad_request("a branch has the repos of its chat"));
            }
            to_value(chat::create_branch(app, project_id, at, options, None)?)
        }
        Call::BranchDock { node_id, docked } => to_value(chat::dock_branch(app, node_id, docked)?),
        Call::TurnSend {
            node_id,
            prompt,
            options,
            mut attachments,
            goes_on,
        } => {
            let used = from_uploads(&app.uploads, &sub.owner, &mut attachments)?;
            let turn = start::start_turn(app, node_id, prompt, options, attachments, id, goes_on)?;
            app.uploads.remove(&sub.owner, used);
            sub.started.push(Started::Reply(turn.assistant_node.id));
            to_value(turn)
        }
        Call::AsideAsk {
            node_id,
            prompt,
            view_id,
            formula,
        } => {
            let aside = crate::features::btw::ask(app, node_id, prompt, view_id, formula)?;
            to_value(aside)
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
            let views = crate::features::views::list(app, project_id, &mut sub.views_seen)?;
            let views = views.into_iter().map(|view| sub.shown(view));
            to_value(views.collect::<Vec<_>>())
        }
        Call::ViewCreate {
            project_id,
            node_id,
            linked_id,
            state,
            item,
        } => {
            let view = crate::features::views::create(
                app,
                project_id,
                node_id,
                linked_id,
                state,
                item,
                &mut sub.views_seen,
            )?;
            to_value(sub.shown(view))
        }
        Call::ViewUpdate {
            view_id,
            state,
            item,
            linked_id,
            unlink,
            place,
            tile,
            seen,
        } => {
            let patch = crate::features::views::Patch {
                state,
                item,
                linked_id,
                unlink,
                place,
                tile,
                seen,
            };
            let view = crate::features::views::update(app, view_id, patch, &mut sub.views_seen)?;
            to_value(sub.shown(view))
        }
        Call::ViewDelete { view_id } => {
            crate::features::views::delete(app, view_id)?;
            Ok(Value::Null)
        }
        Call::ViewRestore { view_id } => {
            let view = crate::features::views::restore(app, view_id, &mut sub.views_seen)?;
            to_value(sub.shown(view))
        }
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
            sub.project = Some(project_id);
            to_value(app.perms.pending())
        }
        Call::InboxList {} => to_value(permissions::inbox(app)),
        Call::InboxListSaved { project_id } => {
            project_exists(project_id)?;
            to_value(saved_prompts::list(app, project_id)?)
        }
        Call::InboxSave {
            node_id,
            text,
            mut attachments,
        } => {
            let used = from_uploads(&app.uploads, &sub.owner, &mut attachments)?;
            let saved = saved_prompts::save(app, node_id, &text, attachments)?;
            app.uploads.remove(&sub.owner, used);
            to_value(saved)
        }
        Call::InboxUpdate {
            saved_prompt_id,
            version,
            text,
            mut attachments,
        } => {
            let files = attachments.as_deref_mut().unwrap_or_default();
            let used = from_uploads(&app.uploads, &sub.owner, files)?;
            let saved = saved_prompts::update(app, saved_prompt_id, version, text, attachments)?;
            app.uploads.remove(&sub.owner, used);
            to_value(saved)
        }
        Call::InboxMove {
            saved_prompt_id,
            to,
        } => to_value(saved_prompts::move_to(app, saved_prompt_id, to)?),
        Call::InboxDelete { saved_prompt_id } => {
            to_value(saved_prompts::delete(app, saved_prompt_id)?)
        }
        Call::InboxRestore { saved_prompt_id } => {
            to_value(saved_prompts::restore(app, saved_prompt_id)?)
        }
        Call::InboxSend {
            saved_prompt_id,
            options,
        } => {
            let turn = start::start_saved_turn(app, saved_prompt_id, options, id)?;
            sub.started.push(Started::Reply(turn.assistant_node.id));
            to_value(turn)
        }
        Call::MessageInbox { node_id } => to_value(inbox::get(app, node_id)?),
        Call::MessageWaiting {} => to_value(inbox::waiting(app)?),
        Call::MessageSent { node_id } => to_value(inbox::sent(app, node_id)?),
        Call::MessagePost {
            node_id,
            text,
            options,
            mut attachments,
        } => {
            let used = from_uploads(&app.uploads, &sub.owner, &mut attachments)?;
            let posted = inbox::post(app, node_id, &text, &options, attachments)?;
            app.uploads.remove(&sub.owner, used);
            sub.started.push(Started::Inbox(posted.node_id));
            to_value(posted)
        }
        Call::MessageDelete { message_id } => {
            inbox::delete(app, message_id)?;
            Ok(Value::Null)
        }
        Call::MessageGoOn { node_id } => {
            let open = inbox::go_on(app, node_id)?;
            sub.started.push(Started::Inbox(open.node_id));
            to_value(open)
        }
        Call::MessageReceive { node_id, on } => to_value(inbox::receive(app, node_id, on)?),
        Call::ScheduleList {} => to_value(schedules::list(app)?),
        Call::ScheduleAdd {
            node_id,
            text,
            when,
        } => to_value(schedules::add(app, node_id, &text, when)?),
        Call::ScheduleChange {
            schedule_id,
            text,
            when,
        } => to_value(schedules::change(app, schedule_id, &text, when)?),
        Call::ScheduleDelete { schedule_id } => {
            schedules::delete(app, schedule_id)?;
            Ok(Value::Null)
        }
        Call::ScheduleSend { schedule_id } => {
            let sent = schedules::send(app, schedule_id)?;
            sub.started.push(Started::Inbox(sent.node_id));
            to_value(sent)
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
        Call::FolderGet {
            project_id,
            path,
            driver,
        } => {
            let folder = Folder::asked(app, project_id, path)?;
            to_value(folder::get(app, project_id, &folder, driver)?)
        }
        Call::FolderAnswer {
            project_id,
            path,
            driver,
            answer,
            seen,
        } => {
            let is_turned_unseen = path.is_some() && seen.is_none();
            let mut folder = Folder::asked(app, project_id, path)?;
            if is_turned_unseen {
                folder = folder.where_kept(app, driver, answer)?;
            }
            let seen = seen.as_deref();
            to_value(folder::answer(
                app, project_id, &folder, driver, answer, seen,
            )?)
        }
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
        Call::CanvasSet {
            project_id,
            layout,
            seen,
        } => {
            project_exists(project_id)?;
            check_layout(&layout)?;
            canvas_set(app, project_id, layout, seen.as_ref(), sub)?;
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
            if links::is_protected_setting(&key) {
                return Err(bad_request("links cannot be set: Clerse keeps them itself"));
            }
            if crate::data::store::is_the_mark_of_old_words(&key) {
                return Err(bad_request(
                    "old_words_gone cannot be set: Clerse sets it once the old words are gone",
                ));
            }
            if crate::data::store::is_the_floor(&key) {
                return Err(bad_request(
                    "events_floor cannot be set: Clerse keeps it itself",
                ));
            }
            if crate::data::store::is_kept_by_clerse(&key) {
                return Err(bad_request(format!(
                    "{key} cannot be set: Clerse keeps it itself"
                )));
            }
            if scope == "global" && key == "model" {
                match &value {
                    Value::Null => {}
                    Value::String(m) if m.is_empty() => {}
                    Value::String(m) => start::check_model(m)?,
                    _ => return Err(bad_request("model must be a string or null")),
                }
            }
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
            let typed = match (scope.as_str(), key.as_str()) {
                ("global", permissions::TIMEOUT_KEY) => Some(("a number", value.is_number())),
                (
                    "global",
                    permissions::QUESTIONS_WAIT_KEY
                    | "context_by_resume"
                    | crate::features::figures::SETTING,
                ) => Some(("true, false", value.is_boolean())),
                ("global", key) if actions::is_switch(key) => {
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
            let range = match (scope.as_str(), key.as_str()) {
                ("global", "live_memory_mb") => Some(0..=execution::pool::MAX_MEMORY_MB),
                ("global", "live_idle_secs") => Some(1..=86_400),
                ("global", "max_agents_per_chat") => Some(0..=MAX_AGENTS_IN_CHAT),
                ("global", "max_agents") => Some(0..=MAX_AGENTS_IN_ALL),
                ("global", "max_canvas_chats") => Some(canvas_chats::MAX_CHATS),
                ("global", "agent_messages_in_row") => Some(1..=inbox::MOST_IN_ROW),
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
            if key == "max_canvas_chats" {
                app.inbox_changed.notify_waiters();
            }
            Ok(Value::Null)
        }
        Call::UsageCost {
            days,
            tz,
            tz_offset_min,
        } => {
            if !(1..=365).contains(&days) {
                return Err(bad_request("days must be 1-365"));
            }
            if !(-840..=840).contains(&tz_offset_min) {
                return Err(bad_request("tz_offset_min must be -840..=840"));
            }
            let zone = match tz.as_deref().map(TimeZone::get) {
                Some(Ok(zone)) if !zone.is_unknown() => zone,
                _ => (Offset::from_seconds(tz_offset_min * 60).map_err(internal)?).to_time_zone(),
            };
            let now = Timestamp::now().to_zoned(zone);
            let report = store.cost_report(days, &now).map_err(internal)?;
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
        Call::ChatRemoteControl {
            node_id,
            enabled: true,
        } => to_value(remote::switch_on(app, node_id)?),
        Call::ChatGetRemoteControl { node_id } => to_value(remote::get(app, node_id)?),
        Call::SessionLine { node_id } => to_value(session_line::line(app, node_id)?),
        Call::ChatClear { node_id } => to_value(clear::clear_window(app, node_id)?),
        Call::ChatUnwipe { wipe_id } => to_value(wipe::unwipe(app, wipe_id)?),
        Call::WipeList {} => to_value(wipe::list(app)?),
        Call::DaemonVersion { tells_user, .. } => to_value(DaemonVersion {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol: PROTOCOL,
            started_at: app.started_at,
            work: app.work(),
            put_aside: (tells_user.then(|| app.store.put_aside()).flatten())
                .map(|p| p.display().to_string()),
            replaced: (app.program.as_ref()).is_some_and(super::super::program::Program::replaced),
            locked: false,
            pid: std::process::id(),
            can: can(app),
            machine: app.machine.clone(),
            at: Some(app.stands_at()),
            now: Some(now_ms()),
            lean: sub.is_lean,
        }),
        Call::DaemonStop { force } => {
            app.accept_stop(force)?;
            sub.stop = true;
            Ok(Value::Null)
        }
        Call::AgentList { node_id } => to_value(agents::list(app, node_id)?),
        Call::AgentNodes { agent_id } => to_value(agents::nodes(app, agent_id)?),
        Call::ChatNodes { node_id } => {
            let chat = app.store.chat_nodes(node_id).map_err(internal)?;
            to_value(chat.ok_or_else(|| not_found(format!("no node {node_id}")))?)
        }
        Call::AgentWaiting {} => to_value(app.store.agents_that_wait().map_err(internal)?),
        Call::ShellList { node_id } => to_value(shells::list(app, node_id)?),
        Call::ShellRunning {} => to_value(shells::running(app)?),
        Call::ShellOutput { shell_id, from } => to_value(shells::output(app, shell_id, from)?),
        Call::ToolOutput {
            node_id,
            tool_use_id,
        } => {
            let output = app.store.output(node_id, &tool_use_id).map_err(internal)?;
            let none = || not_found(format!("no more output of {tool_use_id} in node {node_id}"));
            to_value(output.ok_or_else(none)?)
        }
        Call::ShellTell { shell_id } => {
            let shell = shells::tell(app, shell_id)?;
            sub.started.push(Started::Telling(shell_id));
            to_value(shell)
        }
        Call::NodeList { .. }
        | Call::EventsResume { .. }
        | Call::ChatDescribe { .. }
        | Call::ProjectFiles { .. }
        | Call::PictureRead { .. }
        | Call::DirList { .. }
        | Call::FileRead { .. }
        | Call::FileSave { .. }
        | Call::UploadBegin { .. }
        | Call::UploadPiece { .. }
        | Call::UploadDrop { .. }
        | Call::CopyList { .. }
        | Call::CopyDiff { .. }
        | Call::CopyMerge { .. }
        | Call::RepoList { .. }
        | Call::RepoAdd { .. }
        | Call::RepoRemove { .. }
        | Call::SessionList { .. }
        | Call::SessionOpen { .. }
        | Call::SessionElsewhere { .. }
        | Call::ChatWipe { .. }
        | Call::ChatRemoteControl { enabled: false, .. }
        | Call::ShellStop { .. }
        | Call::NodeDelete { .. }
        | Call::NodeRestore { .. }
        | Call::TurnRestore { .. }
        | Call::TerminalList { .. }
        | Call::TerminalOpen { .. }
        | Call::TerminalStart { .. }
        | Call::TerminalRename { .. }
        | Call::TerminalClose { .. }
        | Call::TerminalRead { .. }
        | Call::TerminalWrite { .. }
        | Call::TerminalResize { .. } => {
            unreachable!("handled in answer")
        }
    }
}

#[cfg(test)]
mod tests;
