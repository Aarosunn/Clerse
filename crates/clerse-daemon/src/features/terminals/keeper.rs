use crate::errors::{internal, not_found};
use crate::in_time::lock;
use clerse_protocol::keeper::{Call, Event, Hello, PROTOCOL, Request, Said};
use clerse_protocol::{ErrorCode, Outcome, Response, RpcError, encode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::process::Command;
use tokio::sync::{Notify, OwnedSemaphorePermit, RwLock, Semaphore, mpsc, oneshot};
use tokio::time::timeout;

const SOCKET: &str = "shells.sock";
const LOCK: &str = "shells.lock";
const HELLO_WAIT: Duration = Duration::from_secs(5);
const START_WAIT: Duration = Duration::from_secs(20);
const LONGEST_ANSWER: u64 = 4 * 1024 * 1024;
const CALLS_AT_ONCE: usize = 200;
const CALLS_IN_LINE: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Fail {
    NoKeeper,
    NotReached,
    NotAsked,
    NotAnswered,
    NotInTime,
    OtherVersion,
    TooManyCalls,
    Said(RpcError),
}

impl Fail {
    pub(super) fn into_words(self) -> RpcError {
        match self {
            Self::NoKeeper => not_found("This shell is gone."),
            Self::NotReached | Self::NotAsked | Self::NotInTime => {
                internal("Clerse can't reach this terminal right now.")
            }
            Self::NotAnswered => internal(
                "The process that keeps the terminals ended before it answered. Clerse can't tell \
                 whether this was done.",
            ),
            Self::OtherVersion => {
                internal("This terminal belongs to another version of Clerse and goes on running.")
            }
            Self::TooManyCalls => RpcError::new(
                ErrorCode::Busy,
                "Too many calls about terminals wait for an answer.",
            ),
            Self::Said(why) => why,
        }
    }
}

pub(super) fn read<T: DeserializeOwned>(answer: Value) -> Result<T, RpcError> {
    let unreadable = "The process that keeps the terminals gave an answer Clerse can't read.";
    serde_json::from_value(answer).map_err(|_| internal(unreadable))
}

#[derive(Default)]
pub(super) struct Keeper {
    folder: PathBuf,
    program: Option<PathBuf>,
    starts: RwLock<()>,
}

impl Keeper {
    pub(super) fn new(folder: PathBuf, program: Option<PathBuf>) -> Self {
        Self {
            folder,
            program,
            starts: RwLock::default(),
        }
    }

    fn lives(&self) -> io::Result<bool> {
        let lock = match File::open(self.folder.join(LOCK)) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            lock => lock?,
        };
        match lock.try_lock_shared() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    pub(super) fn is_installed(&self) -> bool {
        self.program
            .as_ref()
            .is_some_and(|program| program.is_file())
    }

    async fn connect(&self) -> Result<UnixStream, Fail> {
        let _none_is_just_starting = self.starts.read().await;
        let connected = UnixStream::connect(self.folder.join(SOCKET)).await;
        connected.map_err(|_| match self.lives() {
            Ok(false) => Fail::NoKeeper,
            Ok(true) | Err(_) => Fail::NotReached,
        })
    }

    pub(super) async fn start(&self) -> Result<(), RpcError> {
        let _alone = self.starts.write().await;
        if !matches!(self.lives(), Ok(false)) {
            return Ok(());
        }
        let failed = |why: &str| internal(format!("Clerse can't open a terminal: {why}"));
        let missing = || failed("its program clerse-shells is not installed.");
        let mut start = Command::new(self.program.as_ref().ok_or_else(missing)?);
        start
            .arg(&self.folder)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let first_process = start.spawn().map_err(|e| match e.kind() {
            ErrorKind::NotFound => missing(),
            _ => failed(&format!("its program clerse-shells does not start ({e}).")),
        })?;
        let ended = timeout(START_WAIT, first_process.wait_with_output()).await;
        let ended = ended
            .map_err(|_| failed("its program clerse-shells does not get ready."))?
            .map_err(|e| failed(&e.to_string()))?;
        match String::from_utf8_lossy(&ended.stderr).trim() {
            _ if ended.status.success() => Ok(()),
            "" => Err(failed("its program clerse-shells failed without a word.")),
            why => Err(failed(why)),
        }
    }
}

pub(super) struct Answer {
    pub value: Value,
    pub protocol: u32,
}

type Answered = Result<Answer, Fail>;

struct Reply {
    to: Option<oneshot::Sender<Answered>>,
    if_dropped: Fail,
}

impl Reply {
    fn is(&mut self, answered: Answered) {
        if let Some(to) = self.to.take() {
            let _who_asked_is_gone = to.send(answered);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.is(Err(self.if_dropped.clone()));
    }
}

struct Ask {
    call: Call,
    reply: Reply,
    only_while: Option<Weak<()>>,
}

pub(super) struct Waits(oneshot::Receiver<Answered>);

impl Ask {
    fn new(call: Call) -> (Self, Waits) {
        let (to, waits) = oneshot::channel();
        let reply = Reply {
            to: Some(to),
            if_dropped: Fail::NotAsked,
        };
        let ask = Self {
            call,
            reply,
            only_while: None,
        };
        (ask, Waits(waits))
    }

    fn is_too_late(&self) -> bool {
        let is_over = |lasts: &Weak<()>| lasts.strong_count() == 0;
        self.only_while.as_ref().is_some_and(is_over)
    }

    fn refuse(mut self, why: Fail) {
        self.reply.is(Err(why));
    }
}

impl Waits {
    pub(super) async fn answer(self) -> Answered {
        self.0.await.unwrap_or(Err(Fail::NotAsked))
    }

    pub(super) async fn answer_within(self, limit: Duration) -> Answered {
        let answer = timeout(limit, self.answer()).await;
        answer.unwrap_or(Err(Fail::NotInTime))
    }
}

pub(super) enum Hears {
    All(Arc<Notify>),
    Connected(Arc<Notify>),
}

impl Hears {
    fn is_connected(&self) -> HearsTheEnd<'_> {
        let (Self::All(wakes) | Self::Connected(wakes)) = self;
        wakes.notify_one();
        HearsTheEnd(self)
    }

    fn something_changed(&self) {
        if let Self::All(wakes) = self {
            wakes.notify_one();
        }
    }
}

struct HearsTheEnd<'a>(&'a Hears);

impl Drop for HearsTheEnd<'_> {
    fn drop(&mut self) {
        self.0.something_changed();
    }
}

#[derive(Clone)]
pub(super) struct Line(mpsc::Sender<Ask>);

impl Line {
    pub(super) fn to(keeper: Arc<Keeper>, hears: Hears) -> (Self, impl Future<Output = ()>) {
        let (line, asks) = mpsc::channel(CALLS_IN_LINE);
        (Self(line), serve(keeper, asks, hears))
    }

    pub(super) fn ask(&self, call: Call) -> Result<Waits, Fail> {
        let (ask, waits) = Ask::new(call);
        self.takes(ask).map(|()| waits)
    }

    pub(super) fn downgrade(&self) -> WeakLine {
        WeakLine(self.0.downgrade())
    }

    fn takes(&self, ask: Ask) -> Result<(), Fail> {
        match self.0.try_send(ask) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(Fail::NotReached),
            Err(mpsc::error::TrySendError::Full(_)) => Err(Fail::TooManyCalls),
        }
    }

    pub(super) async fn asks(&self, call: Call, limit: Duration) -> Answered {
        self.ask(call)?.answer_within(limit).await
    }
}

pub(super) struct WeakLine(mpsc::WeakSender<Ask>);

impl WeakLine {
    pub(super) fn ask_while(&self, lasts: Weak<()>, call: Call) -> Result<Waits, Fail> {
        let (mut ask, waits) = Ask::new(call);
        ask.only_while = Some(lasts);
        let line = self.0.upgrade().map(Line).ok_or(Fail::NotReached)?;
        line.takes(ask).map(|()| waits)
    }
}

async fn serve(keeper: Arc<Keeper>, mut asks: mpsc::Receiver<Ask>, hears: Hears) {
    while let Some(first) = asks.recv().await {
        match keeper.connect().await {
            Ok(stream) => Talk::new(&hears).goes_on(stream, first, &mut asks).await,
            Err(why) => first.refuse(why),
        }
    }
}

struct Waiting {
    reply: Reply,
    _place: OwnedSemaphorePermit,
}

struct Talk<'a> {
    waiting: Mutex<HashMap<u64, Waiting>>,
    places: Arc<Semaphore>,
    last_id: AtomicU64,
    protocol: AtomicU32,
    hears: &'a Hears,
}

enum Over {
    Connection,
    Line,
}

impl<'a> Talk<'a> {
    fn new(hears: &'a Hears) -> Self {
        Self {
            waiting: Mutex::default(),
            places: Arc::new(Semaphore::new(CALLS_AT_ONCE)),
            last_id: AtomicU64::new(0),
            protocol: AtomicU32::new(0),
            hears,
        }
    }

    async fn goes_on(self, stream: UnixStream, first: Ask, asks: &mut mpsc::Receiver<Ask>) {
        let (rd, wr) = stream.into_split();
        tokio::select! {
            () = self.hear(rd) => {}
            Over::Connection | Over::Line = self.speak(wr, first, asks) => {}
        }
    }

    async fn hear(&self, rd: OwnedReadHalf) {
        let mut rd = BufReader::new(rd);
        loop {
            let mut line = vec![];
            let read = (&mut rd)
                .take(LONGEST_ANSWER)
                .read_until(b'\n', &mut line)
                .await;
            if read.is_err() || !line.ends_with(b"\n") {
                return;
            }
            match serde_json::from_slice(&line) {
                Ok(Said::Response(response)) => self.answered(response),
                Ok(Said::Event(Event::ShellChanged(_))) => self.hears.something_changed(),
                Ok(Said::Event(Event::Unknown)) | Err(_) => {}
            }
        }
    }

    fn answered(&self, Response { id, outcome, .. }: Response) {
        let waiting = lock(&self.waiting).remove(&id);
        let protocol = self.protocol.load(Ordering::SeqCst);
        if let Some(mut waiting) = waiting {
            waiting.reply.is(match outcome {
                Outcome::Result(value) => Ok(Answer { value, protocol }),
                Outcome::Error(why) => Err(Fail::Said(why)),
            });
        }
    }

    async fn send(&self, wr: &mut OwnedWriteHalf, mut ask: Ask) -> Result<(), Over> {
        let place = self.places.clone().acquire_owned().await;
        let _place = place.map_err(|_| Over::Connection)?;
        if ask.is_too_late() {
            return Ok(());
        }
        let id = self.last_id.fetch_add(1, Ordering::SeqCst) + 1;
        ask.reply.if_dropped = Fail::NotAnswered;
        let reply = ask.reply;
        lock(&self.waiting).insert(id, Waiting { reply, _place });
        let line = encode(&Request { id, call: ask.call });
        let written = wr.write_all(line.as_bytes()).await;
        written.map_err(|_| Over::Connection)
    }

    async fn speak(
        &self,
        mut wr: OwnedWriteHalf,
        first: Ask,
        asks: &mut mpsc::Receiver<Ask>,
    ) -> Over {
        let Err(over) = self.carry(&mut wr, first, asks).await;
        over
    }

    async fn carry(
        &self,
        wr: &mut OwnedWriteHalf,
        first: Ask,
        asks: &mut mpsc::Receiver<Ask>,
    ) -> Result<std::convert::Infallible, Over> {
        let (hello, Waits(mut greeting)) = Ask::new(Call::Hello {});
        self.send(wr, hello).await?;
        let (greeted, mut next) = match timeout(HELLO_WAIT, &mut greeting).await {
            Ok(greeted) => (greeted, Some(first)),
            Err(_) => {
                first.refuse(Fail::NotReached);
                (refuse_until(&mut greeting, asks).await?, None)
            }
        };
        let hello = match greeted {
            Ok(Ok(answer)) => read::<Hello>(answer.value),
            Ok(Err(why)) => Err(why.into_words()),
            Err(_) => return Err(Over::Connection),
        };
        let Ok(Hello { protocol, .. }) = hello else {
            if let Some(first) = next {
                first.refuse(Fail::NotReached);
            }
            return Err(Over::Connection);
        };
        self.protocol.store(protocol, Ordering::SeqCst);
        let _until_it_ends = self.hears.is_connected();
        loop {
            let ask = match next.take() {
                Some(ask) => ask,
                None => asks.recv().await.ok_or(Over::Line)?,
            };
            if protocol == PROTOCOL || matches!(ask.call, Call::List {} | Call::Close { .. }) {
                self.send(wr, ask).await?;
            } else {
                ask.refuse(Fail::OtherVersion);
            }
        }
    }
}

async fn refuse_until<T>(
    comes: &mut oneshot::Receiver<T>,
    asks: &mut mpsc::Receiver<Ask>,
) -> Result<Result<T, oneshot::error::RecvError>, Over> {
    loop {
        tokio::select! {
            biased;
            it = &mut *comes => return Ok(it),
            ask = asks.recv() => ask.ok_or(Over::Line)?.refuse(Fail::NotReached),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
