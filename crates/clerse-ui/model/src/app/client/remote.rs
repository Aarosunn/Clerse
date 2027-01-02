mod first_line;
pub(super) mod ssh;
mod words;

use self::first_line::{First, Skipped};
pub(super) use self::ssh::Line;
use self::ssh::Running;
use super::install::Updater;
use super::{Connection, Link};
use crate::app::machines::{self, Machine};
use crate::state::no_daemon::{FarState, NoDaemon, Press};
use crate::state::unix_ms;
use clerse_protocol::{
    BridgeSays, Call, Can, ClientId, DaemonVersion, ErrorCode, Hex32, MachineId, NoBridge,
    PROTOCOL, Place, new_key,
};
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;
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
        Finder::with(machine, list, Arc::new(ssh), Patience::default())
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

    pub fn that_installs_from(self, _folder: PathBuf) -> Finder {
        self
    }

    pub fn press(&mut self, _press: Press) {}

    pub fn updater(&mut self) -> Option<Updater> {
        None
    }

    pub fn find(&mut self) -> Result<Connection, NoDaemon> {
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
            First::Ended => return Err(self.why_it_ended(&opening.line)),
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
                    NoBridge::NoDaemon => words::no_daemon(self.name()),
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
        let version = *(self.version).get_or_insert_with(|| ssh::version((self.ssh)()));
        let command = ssh::to_run((self.ssh)(), &self.machine.ssh, version, ssh::THE_BRIDGE);
        let (line, ours) = Line::start(command).map_err(|e| words::cannot_start(&e))?;
        self.last = Some(line.running());
        Ok(Opening {
            line,
            reader: BufReader::new(ours),
            skipped: Skipped::default(),
            since: Instant::now(),
            said_it_waits: false,
        })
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
                    ErrorCode::BadRequest => words::is_older(self.name()),
                    _ => words::needs_you(words::shown(&e.message)),
                });
            }
            Ok(Ok(version)) => serde_json::from_value::<DaemonVersion>(version),
        };
        let met = match version {
            Ok(version) => self.meet(version, here),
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
            return Err(words::is_older(self.name()));
        };
        if self.met.as_ref().is_some_and(|met| *met != machine.id) {
            return Err(words::is_another());
        }
        machines::met(&self.list, self.name(), &machine.id).map_err(words::needs_you)?;
        self.met = Some(machine.id.clone());
        self.daemon = far.started_at;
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
