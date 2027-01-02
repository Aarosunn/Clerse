pub(super) mod first_line;
pub(super) mod ssh;
pub(super) mod words;

use self::first_line::{First, Skipped};
pub(super) use self::ssh::Line;
use self::ssh::Running;
use super::install::{self, End, Reach, Shipped, Step, Updater, What};
use super::updates::Told;
use super::{Connection, Link};
use crate::app::machines::{self, Machine};
use crate::state::no_daemon::{FarState, NoDaemon, Press};
use crate::state::unix_ms;
use clerse_protocol::{
    BridgeSays, Call, Can, ClientId, DaemonVersion, ErrorCode, Hex32, MachineId, NoBridge,
    PROTOCOL, Place, new_key, release,
};
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub type Ssh = Arc<dyn Fn() -> Command + Send + Sync>;

pub struct Patience {
    pub says_it_waits: Duration,
    pub gives_up: Duration,
}

impl Default for Patience {
    fn default() -> Patience {
        Patience {
            says_it_waits: Duration::from_secs(30),
            gives_up: Duration::from_secs(60),
        }
    }
}

const ANSWER_WAIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Met {
    pub machine: MachineId,
    pub can: Vec<Can>,
    pub at: Option<Place>,
    pub clock_ahead: i64,
}

pub struct Finder {
    machine: Machine,
    list: PathBuf,
    ssh: Ssh,
    patience: Patience,
    version: Option<Option<ssh::Version>>,
    opening: Option<Opening>,
    last: Option<Arc<Running>>,
    met: Option<MachineId>,
    daemon: i64,
    shipped: Arc<Shipped>,
    installing: Option<Receiver<Step>>,
    has_installed: bool,
    is_behind: bool,
    news: Option<String>,
}

struct Opening {
    line: Line,
    reader: BufReader<UnixStream>,
    skipped: Skipped,
    since: Instant,
    said_it_waits: bool,
}

impl Finder {
    pub fn new(machine: Machine, list: PathBuf) -> Finder {
        let ssh = || {
            let mut ssh = Command::new("ssh");
            crate::app::gpu::own_environment(&mut ssh);
            ssh
        };
        let mut finder = Finder::with(machine, list, Arc::new(ssh), Patience::default());
        finder.shipped = Arc::new(Shipped::beside_the_app());
        finder
    }

    pub fn that_installs_from(mut self, folder: PathBuf) -> Finder {
        self.shipped = Arc::new(Shipped::in_folder(folder));
        self
    }

    pub fn with(machine: Machine, list: PathBuf, ssh: Ssh, patience: Patience) -> Finder {
        Finder {
            machine,
            list,
            ssh,
            patience,
            version: None,
            opening: None,
            last: None,
            met: None,
            daemon: 0,
            shipped: Arc::default(),
            installing: None,
            has_installed: false,
            is_behind: false,
            news: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.machine.name
    }

    pub fn daemon(&self) -> i64 {
        self.daemon
    }

    pub fn out_of_reach(&self) -> NoDaemon {
        words::out_of_reach(self.name(), None)
    }

    pub fn take_news(&mut self) -> Option<String> {
        self.news.take()
    }

    pub fn updater(&mut self) -> Option<Updater> {
        let is_behind = self.is_behind;
        is_behind.then(|| Updater {
            reach: self.reach(),
            shipped: self.shipped.clone(),
        })
    }

    pub fn press(&mut self, press: Press) {
        self.has_installed = false;
        let force = press == Press::RestartNow;
        if (force || press == Press::Install)
            && let Some(Ok(programs)) = self.shipped.programs()
        {
            self.begin(What::Put { programs, force });
        }
    }

    pub fn find(&mut self) -> Result<Connection, NoDaemon> {
        if let Some(steps) = self.installing.take() {
            self.go_on_installing(steps)?;
        }
        let mut opening = match self.opening.take() {
            Some(opening) => opening,
            None => self.open()?,
        };
        let wait = match opening.said_it_waits {
            false => self.patience.says_it_waits,
            true => self.patience.gives_up,
        };
        let until = opening.since + wait;
        let first = first_line::read(&mut opening.reader, &mut opening.skipped, until);
        let line = match first {
            First::Line(line) => line,
            First::NotYet if !opening.said_it_waits => {
                opening.said_it_waits = true;
                self.opening = Some(opening);
                return Err(words::waits(FarState::Opening));
            }
            First::NotYet => {
                opening.line.end();
                return Err(words::waits(FarState::NeedsYou));
            }
            First::Ended => {
                return Err(match self.why_it_ended(&opening.line) {
                    NoDaemon::Far {
                        is: FarState::NoClerse,
                        why,
                    } => self.may_install(why),
                    no => no,
                });
            }
            First::NoBridge => {
                opening.line.end();
                return Err(words::no_clerse_answered(self.name()));
            }
        };
        match line.says {
            BridgeSays::Key { key } => self.enter(opening, key),
            BridgeSays::No { no, why } => {
                opening.line.end();
                Err(match no {
                    NoBridge::NoDaemon => self.start(),
                    _ => words::needs_you(words::shown(&why)),
                })
            }
        }
    }

    fn open(&mut self) -> Result<Opening, NoDaemon> {
        if let Some(last) = self.last.take() {
            last.end();
        }
        machines::check_ssh_name(&self.machine.ssh).map_err(words::needs_you)?;
        let (line, ours) = self.reach().start(ssh::THE_BRIDGE)?;
        self.last = Some(line.running());
        Ok(Opening {
            line,
            reader: BufReader::new(ours),
            skipped: Skipped::default(),
            since: Instant::now(),
            said_it_waits: false,
        })
    }

    fn reach(&mut self) -> Reach {
        let version = *(self.version).get_or_insert_with(|| ssh::version((self.ssh)()));
        Reach {
            machine: self.machine.clone(),
            ssh: self.ssh.clone(),
            version,
            patience: Default::default(),
        }
    }

    fn begin(&mut self, what: What) {
        self.installing = Some(install::begin(self.reach(), what));
    }

    fn go_on_installing(&mut self, steps: Receiver<Step>) -> Result<(), NoDaemon> {
        match steps.recv() {
            Ok(Step::Doing(what)) => {
                self.installing = Some(steps);
                Err(words::far(FarState::Opening, what))
            }
            Ok(Step::Ended(End::Done(news))) => {
                self.has_installed = true;
                self.news = news;
                Ok(())
            }
            Ok(Step::Ended(End::Busy(work))) => Err(NoDaemon::Old {
                work,
                restarting: false,
            }),
            Ok(Step::Ended(End::Newer)) => Err(words::is_newer(self.name())),
            Ok(Step::Ended(End::Failed(no))) => Err(no),
            Err(_) => Err(words::no_clerse_answered(self.name())),
        }
    }

    fn may_install(&mut self, why: String) -> NoDaemon {
        let programs = match self.shipped.programs() {
            None => return words::far(FarState::NoClerse, why),
            Some(Err(why)) => return words::nothing_to_copy(self.name(), &why),
            Some(Ok(programs)) => programs,
        };
        match self.reach().look(&programs) {
            Ok(_) => words::may_install(
                self.name(),
                &programs.names().join(" and "),
                programs.bytes(),
            ),
            Err(no) => no,
        }
    }

    fn start(&mut self) -> NoDaemon {
        if self.has_installed {
            return words::no_daemon(self.name());
        }
        self.begin(What::Start);
        words::far(
            FarState::Opening,
            format!("Starting Clerse on {}…", self.name()),
        )
    }

    fn update(&mut self) -> NoDaemon {
        match self.shipped.programs() {
            Some(Ok(programs)) if !self.has_installed => {
                let force = false;
                self.begin(What::Put { programs, force });
                let doing = format!("Updating Clerse on {}…", self.name());
                words::far(FarState::Opening, doing)
            }
            _ => words::is_older(self.name()),
        }
    }

    fn why_it_ended(&self, line: &Line) -> NoDaemon {
        let (code, said) = line.end_and_why();
        words::of_ssh(&self.machine, code, &said)
    }

    fn enter(&mut self, opening: Opening, key: String) -> Result<Connection, NoDaemon> {
        let Opening { line, reader, .. } = opening;
        let lost = |_| words::needs_you("The connection cannot be used: no file is free.".into());
        let writer = reader.get_ref().try_clone().map_err(lost)?;
        (writer.set_read_timeout(Some(ANSWER_WAIT))).map_err(lost)?;
        let mut link = Link {
            socket: None,
            key: Err(String::new()),
            reader,
            writer,
            next_id: super::first_id(),
            put_aside: None,
            started_at: 0,
            line: None,
            told: Default::default(),
        };
        let asked_at = unix_ms();
        let answer = link.ask(Call::DaemonVersion {
            key: Some(key),
            tells_user: false,
            client: Some(this_app()),
            lean: false,
        });
        let here = asked_at + (unix_ms() - asked_at) / 2;
        let version = match answer {
            Err(_) => return Err(self.why_it_ended(&line)),
            Ok(Err(e)) => {
                line.end();
                return Err(match e.code {
                    ErrorCode::BadRequest => self.update(),
                    _ => words::needs_you(words::shown(&e.message)),
                });
            }
            Ok(Ok(version)) => serde_json::from_value::<DaemonVersion>(version),
        };
        let met = match version {
            Ok(version) => {
                link.told = Told::by(&version);
                self.meet(version, here)
            }
            Err(_) => Err(words::no_clerse_answered(self.name())),
        };
        let met = met.inspect_err(|_| line.end())?;
        link.line = Some(line);
        let (mut conn, said) = link.run().map_err(lost)?;
        conn.met = Some(met);
        Ok((conn, said))
    }

    fn meet(&mut self, far: DaemonVersion, here: i64) -> Result<Met, NoDaemon> {
        if far.protocol > PROTOCOL {
            return Err(words::is_newer(self.name()));
        }
        let (PROTOCOL, Some(machine)) = (far.protocol, far.machine) else {
            return Err(self.update());
        };
        if self.met.as_ref().is_some_and(|met| *met != machine.id) {
            return Err(words::is_another());
        }
        machines::met(&self.list, self.name(), &machine.id).map_err(words::needs_you)?;
        self.met = Some(machine.id.clone());
        self.daemon = far.started_at;
        self.has_installed = false;
        self.is_behind = release(&far.version) < release(env!("CARGO_PKG_VERSION"));
        Ok(Met {
            machine: machine.id,
            can: far.can,
            at: far.at,
            clock_ahead: far.now.map_or(0, |now| now.saturating_sub(here)),
        })
    }
}

fn this_app() -> ClientId {
    static THIS_APP: OnceLock<ClientId> = OnceLock::new();
    let random = || {
        let digits = new_key().expect("/dev/urandom is there");
        let id = Hex32::try_from(digits[..32].to_owned());
        ClientId(id.expect("they are hex digits"))
    };
    THIS_APP.get_or_init(random).clone()
}

#[cfg(all(test, target_os = "linux"))]
pub(super) mod tests;
