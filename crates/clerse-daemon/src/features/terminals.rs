use crate::App;
use crate::data::store::Card;
use crate::drivers::Folders;
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use crate::features::folder::Folder;
use crate::in_time::lock;
use clerse_protocol::keeper::{Call, HeldShell, Open, PROTOCOL};
use clerse_protocol::{
    ErrorCode, Event, NodeId, ProjectId, RpcError, ShellName, Terminal, TerminalBytes, TerminalId,
    TerminalOutput, TerminalState,
};
use keeper::{Fail, Hears, Keeper, Line, read as read_answer};
use keys::Keys;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};

mod keeper;
mod keys;
mod shell;
mod watch;

pub(crate) use watch::watch;

const ANSWER_WAIT: Duration = Duration::from_secs(5);
const CHANGE_WAIT: Duration = Duration::from_secs(15);
const READ_WAIT: Duration = Duration::from_secs(40);
const TRIES: usize = 4;
const MOST_TYPED: usize = 1024 * 1024;
const MAX_NAME: usize = 80;
const MOST_READ: u32 = 256 * 1024;
const ANSWERS_NOT_YET_SENT: usize = 32;

#[derive(Default)]
pub(crate) struct Terminals {
    keeper: Arc<Keeper>,
    look_again: Arc<Notify>,
    being_changed: Mutex<Vec<ShellName>>,
    told: Mutex<HashMap<TerminalId, Told>>,
    last_used_by: Mutex<HashMap<ShellName, Vec<u64>>>,
    windows: AtomicU64,
}

struct Told {
    project: ProjectId,
    last: Option<Event>,
}

impl Terminals {
    pub(crate) fn new(folder: PathBuf, program: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            keeper: Arc::new(Keeper::new(folder, program)),
            ..Self::default()
        })
    }

    pub(crate) fn are_installed(&self) -> bool {
        self.keeper.is_installed()
    }

    fn looks_again_after_this(&self) -> LooksAgain {
        LooksAgain(self.look_again.clone())
    }

    fn shows(&self, terminal: Terminal) -> Terminal {
        let mut told = lock(&self.told);
        let last = told.get(&terminal.id).and_then(|told| told.last.as_ref());
        if !matches!(last, Some(Event::TerminalUpdated { terminal: last }) if *last == terminal) {
            let to_be_told_anew = Told {
                project: terminal.project_id,
                last: None,
            };
            told.insert(terminal.id, to_be_told_anew);
            self.look_again.notify_one();
        }
        terminal
    }

    fn changes(self: &Arc<Self>, shell: &ShellName) -> BeingChanged {
        lock(&self.being_changed).push(shell.clone());
        BeingChanged(self.clone(), shell.clone())
    }

    async fn look(&self, line: &Line) -> (Seen, Vec<ShellName>) {
        let mut being_changed = lock(&self.being_changed).clone();
        let seen = look(line).await;
        being_changed.extend(lock(&self.being_changed).iter().cloned());
        (seen, being_changed)
    }

    fn is_used(&self, shell: &ShellName, window: u64) {
        let mut all = lock(&self.last_used_by);
        let windows = all.entry(shell.clone()).or_default();
        windows.retain(|other| *other != window);
        windows.push(window);
    }

    fn answers(&self, shell: &ShellName, window: u64) -> bool {
        let all = lock(&self.last_used_by);
        all.get(shell).and_then(|windows| windows.last()) == Some(&window)
    }

    fn forget(&self, shell: &ShellName) {
        lock(&self.last_used_by).remove(shell);
    }
}

struct LooksAgain(Arc<Notify>);

impl Drop for LooksAgain {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

struct BeingChanged(Arc<Terminals>, ShellName);

impl Drop for BeingChanged {
    fn drop(&mut self) {
        let mut all = lock(&self.0.being_changed);
        if let Some(at) = all.iter().position(|shell| *shell == self.1) {
            all.remove(at);
        }
    }
}

pub(crate) struct Window {
    id: u64,
    line: Line,
    terminals: Arc<Terminals>,
    connection: Weak<()>,
    places: Arc<Semaphore>,
    keys: Mutex<Keys>,
}

impl Window {
    pub(crate) fn new(app: &App, connection: Weak<()>) -> Arc<Self> {
        let terminals = app.terminals.clone();
        let hears = Hears::Connected(terminals.look_again.clone());
        let (line, serves) = Line::to(terminals.keeper.clone(), hears);
        app.spawn(serves);
        Arc::new(Self {
            id: terminals.windows.fetch_add(1, Ordering::SeqCst),
            line,
            terminals,
            connection,
            places: Arc::new(Semaphore::new(ANSWERS_NOT_YET_SENT)),
            keys: Mutex::default(),
        })
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        for windows in lock(&self.terminals.last_used_by).values_mut() {
            windows.retain(|other| *other != self.id);
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Size {
    pub cols: u16,
    pub rows: u16,
}

enum Seen {
    Away,
    Nobody,
    Held {
        protocol: u32,
        shells: HashMap<ShellName, HeldShell>,
    },
}

async fn look(line: &Line) -> Seen {
    for _ in 0..TRIES {
        match line.asks(Call::List {}, ANSWER_WAIT).await {
            Ok(answer) => {
                let Ok(all) = read_answer::<Vec<HeldShell>>(answer.value) else {
                    return Seen::Away;
                };
                let named = all.into_iter().map(|held| (held.shell.clone(), held));
                return Seen::Held {
                    protocol: answer.protocol,
                    shells: named.collect(),
                };
            }
            Err(Fail::NoKeeper) => return Seen::Nobody,
            Err(Fail::NotAsked | Fail::NotAnswered) => {}
            Err(
                Fail::NotReached
                | Fail::NotInTime
                | Fail::OtherVersion
                | Fail::TooManyCalls
                | Fail::Said(_),
            ) => break,
        }
    }
    Seen::Away
}

impl Seen {
    fn terminal(&self, card: Card, being_changed: &[ShellName]) -> Terminal {
        let held = match self {
            Self::Held { shells, .. } => shells.get(&card.shell),
            Self::Away | Self::Nobody => None,
        };
        let state = match (self, held) {
            (Self::Held { .. }, Some(held)) if held.ended.is_some() => TerminalState::Ended,
            (Self::Held { protocol, .. }, Some(_)) if *protocol == PROTOCOL => TerminalState::Open,
            (Self::Held { .. }, Some(_)) => TerminalState::OtherVersion,
            (Self::Away, _) => TerminalState::Away,
            _ if being_changed.contains(&card.shell) => TerminalState::Away,
            (Self::Nobody | Self::Held { .. }, _) => TerminalState::Lost,
        };
        Terminal {
            id: card.id,
            project_id: card.project_id,
            folder: card.folder,
            name: card.name,
            shell: card.shell,
            state,
            busy: held.is_some_and(|held| held.busy),
            cols: held.map(|held| held.cols),
            rows: held.map(|held| held.rows),
            exit_code: held.and_then(|held| held.ended?.code),
            opened_at: card.opened_at,
        }
    }
}

fn just_opened(card: Card, held: HeldShell) -> Terminal {
    let seen = Seen::Held {
        protocol: PROTOCOL,
        shells: HashMap::from([(held.shell.clone(), held)]),
    };
    seen.terminal(card, &[])
}

fn no_terminal(id: TerminalId) -> RpcError {
    not_found(format!("no terminal {id}"))
}

fn open_card(app: &App, id: TerminalId) -> Result<Option<Card>, RpcError> {
    let card = app.store.terminal(id).map_err(internal)?;
    Ok(card.filter(|card| card.closed_at.is_none()))
}

fn is_of_an_open_card(app: &App, shell: &ShellName) -> Result<(), RpcError> {
    let card = app.store.terminal_of(shell).map_err(internal)?;
    card.map(drop)
        .ok_or_else(|| not_found("no terminal has this shell"))
}

pub(crate) async fn list(
    app: &App,
    window: &Window,
    project: ProjectId,
) -> Result<Vec<Terminal>, RpcError> {
    if app.store.get_project(project).map_err(internal)?.is_none() {
        return Err(not_found(format!("no project {project}")));
    }
    let shells = |cards: &[Card]| -> Vec<_> { cards.iter().map(|c| c.shell.clone()).collect() };
    let mut cards = app.store.terminals(project).map_err(internal)?;
    while !cards.is_empty() {
        let before = shells(&cards);
        let (seen, being_changed) = app.terminals.look(&window.line).await;
        cards = app.store.terminals(project).map_err(internal)?;
        if shells(&cards) == before {
            let cards = cards.into_iter();
            let all = cards.map(|card| seen.terminal(card, &being_changed));
            let all = all.map(|terminal| app.terminals.shows(terminal));
            return Ok(all.collect());
        }
    }
    Ok(vec![])
}

fn folder_is_gone(folder: &Path) -> RpcError {
    let shown = folder.display().to_string();
    let why = format!("The folder {shown} is not there or cannot be opened, so no terminal can.");
    RpcError::repo_missing(shown, why)
}

fn in_words_for_a_terminal(why: RpcError) -> RpcError {
    match (why.code, &why.path) {
        (ErrorCode::RepoMissing, Some(path)) => folder_is_gone(path.as_ref()),
        _ => why,
    }
}

fn find_folder(app: &App, project: ProjectId, node: Option<NodeId>) -> Result<String, RpcError> {
    let find_project = |id| {
        let project = app.store.get_project(id).map_err(internal)?;
        project.ok_or_else(|| not_found(format!("no project {id}")))
    };
    let canvas = find_project(project)?;
    let found = match node {
        None => Folder::found(app, canvas.path.as_ref()),
        Some(id) => {
            let node = app.store.get_node(id).map_err(internal)?;
            let node = node.ok_or_else(|| not_found(format!("no node {id}")))?;
            not_hidden(app, id)?;
            refuse_agents_chat(&node)?;
            let its_project = find_project(node.project_id)?;
            Folders::now(app, &its_project, id).map(|folders| folders.works_in)
        }
    };
    let found = found.map_err(in_words_for_a_terminal)?;
    if !found.is_there() {
        return Err(folder_is_gone(found.named()));
    }
    let folder = found.named().to_str().map(str::to_owned);
    folder.ok_or_else(|| bad_request("path is not valid UTF-8"))
}

enum NotOpened {
    Refused(RpcError),
    Full(RpcError),
    MayRun(RpcError),
}

async fn open_shell(
    app: &App,
    window: &Window,
    card: &Card,
    size: Size,
) -> Result<HeldShell, NotOpened> {
    let call = Call::Open(Open {
        shell: card.shell.clone(),
        program: shell::program(),
        args: shell::args(),
        folder: card.folder.clone(),
        env: shell::env(std::env::vars_os()),
        cols: size.cols,
        rows: size.rows,
    });
    let mut may_run = false;
    let mut why = Fail::NotReached.into_words();
    for _ in 0..TRIES {
        let fail = match window.line.asks(call.clone(), CHANGE_WAIT).await {
            Ok(answer) => {
                app.terminals.is_used(&card.shell, window.id);
                let held = read_answer(answer.value);
                return held.map_err(NotOpened::MayRun);
            }
            Err(fail) => fail,
        };
        match fail {
            Fail::NoKeeper => {
                may_run = false;
                why = internal("The process that keeps the terminals ends as it starts.");
                let started = app.terminals.keeper.start().await;
                started.map_err(NotOpened::Refused)?;
            }
            Fail::NotAsked | Fail::NotAnswered => {
                may_run |= fail == Fail::NotAnswered;
                why = fail.into_words();
            }
            Fail::OtherVersion => {
                return Err(NotOpened::Refused(internal(
                    "The terminals that are open belong to another version of Clerse. A new one \
                     can be opened once they are closed.",
                )));
            }
            Fail::Said(why) if why.code == ErrorCode::Busy => return Err(NotOpened::Full(why)),
            Fail::Said(why) => return Err(NotOpened::Refused(why)),
            Fail::NotInTime | Fail::NotReached | Fail::TooManyCalls => {
                may_run |= fail == Fail::NotInTime;
                why = fail.into_words();
                break;
            }
        }
    }
    Err(if may_run {
        NotOpened::MayRun(why)
    } else {
        NotOpened::Refused(why)
    })
}

async fn unless_closed_meanwhile(
    app: &App,
    window: &Window,
    card: Card,
    held: HeldShell,
) -> Result<Terminal, RpcError> {
    let still = app.store.terminal_of(&card.shell).map_err(internal)?;
    let Some(card) = still else {
        close_shell(&window.line, &card.shell, true).await?;
        return Err(no_terminal(card.id));
    };
    Ok(app.terminals.shows(just_opened(card, held)))
}

pub(crate) async fn open(
    app: &App,
    window: &Window,
    project: ProjectId,
    node: Option<NodeId>,
    size: Size,
) -> Result<Terminal, RpcError> {
    let _in_the_end = app.terminals.looks_again_after_this();
    let folder = find_folder(app, project, node)?;
    let name = shell::new_name().map_err(internal)?;
    let _opens = app.terminals.changes(&name);
    let card = app.store.add_terminal(project, &folder, &name);
    let card = card.map_err(internal)?;
    match open_shell(app, window, &card, size).await {
        Ok(held) => unless_closed_meanwhile(app, window, card, held).await,
        Err(NotOpened::MayRun(why)) => Err(why),
        Err(NotOpened::Refused(why) | NotOpened::Full(why)) => {
            app.store.remove_terminal(card.id).map_err(internal)?;
            Err(why)
        }
    }
}

pub(crate) async fn start(
    app: &App,
    window: &Window,
    id: TerminalId,
    size: Size,
) -> Result<Terminal, RpcError> {
    let _in_the_end = app.terminals.looks_again_after_this();
    let old = app.store.terminal(id).map_err(internal)?;
    let old = old.ok_or_else(|| no_terminal(id))?;
    let (seen, being_changed) = app.terminals.look(&window.line).await;
    let old_has_ended = match seen.terminal(old.clone(), &being_changed).state {
        TerminalState::Lost => false,
        TerminalState::Ended => true,
        TerminalState::Open => return Err(bad_request("the shell of this terminal runs")),
        TerminalState::OtherVersion => return Err(Fail::OtherVersion.into_words()),
        TerminalState::Away | TerminalState::Unknown => {
            return Err(Fail::NotReached.into_words());
        }
    };
    Folder::found(app, old.folder.as_ref()).map_err(in_words_for_a_terminal)?;
    let name = shell::new_name().map_err(internal)?;
    let _opens = app.terminals.changes(&name);
    let _keeps_its_text = old_has_ended.then(|| app.terminals.changes(&old.shell));
    let Some(card) = app.store.take_shell(&old, &name).map_err(internal)? else {
        open_card(app, id)?.ok_or_else(|| no_terminal(id))?;
        return Err(bad_request("this terminal has another shell by now"));
    };
    let mut opened = open_shell(app, window, &card, size).await;
    if old_has_ended
        && matches!(opened, Err(NotOpened::Full(_)))
        && close_shell(&window.line, &old.shell, true).await.is_ok()
    {
        opened = open_shell(app, window, &card, size).await;
    }
    match opened {
        Ok(held) => {
            app.terminals.forget(&old.shell);
            if old_has_ended && close_shell(&window.line, &old.shell, true).await.is_err() {
                eprintln!("clerse-daemon: the ended shell of a terminal could not be closed");
            }
            unless_closed_meanwhile(app, window, card, held).await
        }
        Err(NotOpened::MayRun(why)) => Err(why),
        Err(NotOpened::Refused(why) | NotOpened::Full(why)) => {
            let as_before = app.store.give_shell_back(&name, &old);
            as_before.map_err(internal)?;
            Err(why)
        }
    }
}

pub(crate) async fn get(
    app: &App,
    window: &Window,
    id: TerminalId,
) -> Result<Option<Terminal>, RpcError> {
    let (seen, being_changed) = app.terminals.look(&window.line).await;
    let card = open_card(app, id)?;
    Ok(card.map(|card| app.terminals.shows(seen.terminal(card, &being_changed))))
}

pub(crate) async fn rename(
    app: &App,
    window: &Window,
    id: TerminalId,
    name: &str,
) -> Result<Terminal, RpcError> {
    let name = name.trim();
    if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(bad_request(
            "a terminal's name: at most 80 characters, no control characters",
        ));
    }
    let _in_the_end = app.terminals.looks_again_after_this();
    let name = Some(name).filter(|name| !name.is_empty());
    let card = app.store.rename_terminal(id, name).map_err(internal)?;
    let card = card.ok_or_else(|| no_terminal(id))?;
    let (seen, being_changed) = app.terminals.look(&window.line).await;
    Ok(app.terminals.shows(seen.terminal(card, &being_changed)))
}

#[derive(PartialEq)]
enum Shell {
    Closed,
    WasNotThere,
}

async fn close_shell(line: &Line, shell: &ShellName, anyway: bool) -> Result<Shell, RpcError> {
    let call = Call::Close {
        shell: shell.clone(),
        anyway,
    };
    let mut last = Fail::NotReached;
    for _ in 0..TRIES {
        last = match line.asks(call.clone(), CHANGE_WAIT).await {
            Ok(_) => return Ok(Shell::Closed),
            Err(Fail::NoKeeper) => return Ok(Shell::WasNotThere),
            Err(Fail::Said(why)) if why.code == ErrorCode::NotFound => {
                return Ok(Shell::WasNotThere);
            }
            Err(why @ (Fail::NotAsked | Fail::NotAnswered)) => why,
            Err(why) => return Err(why.into_words()),
        }
    }
    Err(last.into_words())
}

async fn close_card(
    app: &App,
    line: &Line,
    shell: &ShellName,
    anyway: bool,
) -> Result<bool, RpcError> {
    let _closes = app.terminals.changes(shell);
    let was_there = close_shell(line, shell, anyway).await? == Shell::Closed;
    let closed = app.store.close_terminal(shell).map_err(internal)?;
    app.terminals.forget(shell);
    let may_have_opened_meanwhile = !was_there;
    if may_have_opened_meanwhile {
        close_shell(line, shell, true).await?;
    }
    Ok(closed.is_some())
}

pub(crate) async fn close(
    app: &App,
    window: &Window,
    id: TerminalId,
    anyway: bool,
) -> Result<(), RpcError> {
    let _in_the_end = app.terminals.looks_again_after_this();
    let mut card = open_card(app, id)?.ok_or_else(|| no_terminal(id))?;
    while !close_card(app, &window.line, &card.shell, anyway).await? {
        match open_card(app, id)? {
            Some(with_another_shell) => card = with_another_shell,
            None => break,
        }
    }
    Ok(())
}

pub(crate) struct Wanted {
    pub shell: ShellName,
    pub from: u64,
    pub wait: bool,
    pub most: Option<u32>,
    pub skip: bool,
}

#[derive(serde::Serialize)]
#[serde(transparent)]
pub(crate) struct Unsent {
    output: TerminalOutput,
    #[serde(skip)]
    _place: Option<OwnedSemaphorePermit>,
}

fn place_for(
    output: &TerminalOutput,
    places: Arc<Semaphore>,
) -> Result<Option<OwnedSemaphorePermit>, RpcError> {
    if output.shown.pieces.is_empty() {
        return Ok(None);
    }
    places.try_acquire_owned().map(Some).map_err(|_| {
        let why = "Too much of what terminals show waits for this window.";
        RpcError::new(ErrorCode::Busy, why)
    })
}

pub(crate) fn read(
    app: &App,
    window: &Window,
    wanted: Wanted,
) -> Result<impl Future<Output = Result<Unsent, RpcError>> + use<>, RpcError> {
    let Wanted {
        shell,
        from,
        wait,
        most,
        skip,
    } = wanted;
    if most.is_some_and(|most| !(1..=MOST_READ).contains(&most)) {
        return Err(bad_request("`most` is from 1 to 262144 bytes"));
    }
    is_of_an_open_card(app, &shell)?;
    let call = Call::Read {
        shell: shell.clone(),
        from,
        wait,
        most,
        skip,
    };
    let waits = window.line.ask(call).map_err(Fail::into_words)?;
    let (terminals, places) = (app.terminals.clone(), window.places.clone());
    let window = window.id;
    Ok(async move {
        let answer = waits.answer_within(READ_WAIT).await;
        let shown = read_answer(answer.map_err(Fail::into_words)?.value)?;
        let answers = terminals.answers(&shell, window);
        let output = TerminalOutput { shown, answers };
        let _place = place_for(&output, places)?;
        Ok(Unsent { output, _place })
    })
}

type Done = Result<(), RpcError>;

pub(crate) fn write(
    app: &App,
    window: &Window,
    shell: ShellName,
    data: TerminalBytes,
    answer: bool,
) -> Result<impl Future<Output = Done> + use<>, RpcError> {
    if data.0.len() > MOST_TYPED {
        return Err(bad_request("At most 1 MB can be typed at once."));
    }
    is_of_an_open_card(app, &shell)?;
    let turn = lock(&window.keys).next_turn(&shell, data.0.len())?;
    if !answer {
        app.terminals.is_used(&shell, window.id);
    }
    let call = Call::Write {
        shell,
        data,
        answer,
    };
    let (line, connection) = (window.line.downgrade(), window.connection.clone());
    Ok(turn.types(async move {
        let waits = line.ask_while(connection, call).map_err(Fail::into_words)?;
        waits.answer().await.map(drop).map_err(Fail::into_words)
    }))
}

pub(crate) fn resize(
    app: &App,
    window: &Window,
    shell: ShellName,
    Size { cols, rows }: Size,
) -> Result<impl Future<Output = Done> + use<>, RpcError> {
    is_of_an_open_card(app, &shell)?;
    app.terminals.is_used(&shell, window.id);
    let call = Call::Resize { shell, cols, rows };
    let waits = window.line.ask(call).map_err(Fail::into_words)?;
    Ok(async move {
        let answer = waits.answer_within(ANSWER_WAIT).await;
        answer.map(drop).map_err(Fail::into_words)
    })
}
