mod programs;

pub(super) use self::programs::Programs;
use self::programs::{Hex, Program, number};
use super::remote::Ssh;
use super::remote::first_line::{Marked, Skipped, marked};
use super::remote::ssh::{self, Line, Version};
use super::remote::words;
use crate::app::machines::{self, Machine};
use crate::state::no_daemon::{NoDaemon, update_waits};
use clerse_protocol::{FORCE_ARG, INSTALL, INSTALL_ARG, InstallLine, Installing, Work};
use std::fs::File;
use std::io::{self, BufReader, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const MOST_SAID: usize = 64 * 1024;
const MARK: &str = r#"{"clerse_install":"#;
const OF_SSH: i32 = 255;
const AT_ONCE: usize = 64 * 1024;

#[derive(Clone)]
pub(super) struct Patience {
    silent: Duration,
    longest: Duration,
}

impl Default for Patience {
    fn default() -> Patience {
        Patience {
            silent: Duration::from_secs(120),
            longest: Duration::from_secs(30 * 60),
        }
    }
}

#[derive(Clone)]
pub(super) struct Reach {
    pub(super) machine: Machine,
    pub(super) ssh: Ssh,
    pub(super) version: Option<Version>,
    pub(super) patience: Patience,
}

pub(super) enum What {
    Start,
    Put {
        programs: Arc<Programs>,
        force: bool,
    },
}

pub(super) enum Step {
    Doing(String),
    Ended(End),
}

pub(super) enum End {
    Done(Option<String>),
    Busy(Work),
    Newer,
    Failed(NoDaemon),
}

pub(super) fn begin(reach: Reach, what: What) -> Receiver<Step> {
    let (tell, steps) = channel();
    std::thread::spawn(move || {
        let doing = |what: &str| drop(tell.send(Step::Doing(format!("{what}…"))));
        let end = reach.install(&what, &doing);
        tell.send(Step::Ended(end))
    });
    steps
}

#[derive(Default)]
pub(super) struct Shipped {
    folder: Option<PathBuf>,
    read: OnceLock<Result<Arc<Programs>, String>>,
}

impl Shipped {
    pub(super) fn in_folder(folder: PathBuf) -> Shipped {
        Shipped {
            folder: Some(folder),
            read: OnceLock::new(),
        }
    }

    pub(super) fn beside_the_app() -> Shipped {
        let app = std::env::current_exe().ok();
        let folder = app.and_then(|app| app.parent().map(PathBuf::from));
        folder.map_or_else(Shipped::default, Shipped::in_folder)
    }

    pub(super) fn programs(&self) -> Option<Result<Arc<Programs>, String>> {
        let folder = self.folder.as_ref()?;
        let read = || Programs::in_folder(folder).map(Arc::new);
        Some(self.read.get_or_init(read).clone())
    }
}

pub enum Updated {
    Done,
    Waits(String),
    No(String),
}

#[derive(Clone)]
pub struct Updater {
    pub(super) reach: Reach,
    pub(super) shipped: Arc<Shipped>,
}

impl Updater {
    pub fn update(&self) -> Updated {
        let programs = match self.shipped.programs() {
            None => return Updated::Done,
            Some(Err(why)) => return Updated::No(why),
            Some(Ok(programs)) => programs,
        };
        let what = What::Put {
            programs,
            force: false,
        };
        match self.reach.install(&what, &|_| {}) {
            End::Done(_) | End::Newer => Updated::Done,
            End::Busy(work) => Updated::Waits(update_waits(&work)),
            End::Failed(no) => Updated::No(no.why()),
        }
    }
}

struct Said {
    lines: String,
    code: Option<i32>,
    errors: String,
}

impl Said {
    fn of(&self, mark: &str) -> Option<&str> {
        let mut lines = self.lines.lines().rev();
        lines.find_map(|line| Some(line.strip_prefix(mark)?.strip_prefix(' ')?.trim()))
    }

    fn sum(&self, mark: &str) -> Option<&str> {
        self.of(mark)?.split(' ').next()
    }
}

impl Reach {
    pub(super) fn start(&self, command: &str) -> Result<(Line, UnixStream), NoDaemon> {
        machines::check_ssh_name(&self.machine.ssh).map_err(words::needs_you)?;
        let ssh = ssh::to_run((self.ssh)(), &self.machine.ssh, self.version, command);
        Line::start(ssh).map_err(|e| words::cannot_start(&e))
    }

    pub(super) fn look(&self, programs: &Programs) -> Result<bool, NoDaemon> {
        let said = self.ask(&to_look(programs), None)?;
        if said.of("clerse_looked").is_none() {
            return Err(self.failed(&said));
        }
        let name = &self.machine.name;
        let system = said.of("clerse_system").unwrap_or_default();
        if system != "Linux x86_64" {
            return Err(words::wrong_system(name, system));
        }
        let glibc = said.of("clerse_glibc").unwrap_or_default();
        let there = glibc.strip_prefix("glibc ").and_then(number);
        if there < Some(programs.glibc) {
            return Err(words::old_glibc(name, programs.glibc, there));
        }
        if said.of("clerse_sha256sum").is_none_or(str::is_empty) {
            return Err(words::no_sums(name));
        }
        if said.sum("clerse_there") == Some(programs.seal().as_str()) {
            return Ok(true);
        }
        match said.of("clerse_room").and_then(free_bytes) {
            Some(free) if free < programs.bytes() => {
                Err(words::no_room(name, programs.bytes(), free))
            }
            _ => Ok(false),
        }
    }

    fn install(&self, what: &What, doing: &dyn Fn(&str)) -> End {
        let (folder, force) = match what {
            What::Start => {
                return match self.take_over("current", false, doing) {
                    End::Newer => End::Done(None),
                    end => end,
                };
            }
            What::Put { programs, force } => match self.put(programs, doing) {
                Ok(()) => (programs.build.as_str(), *force),
                Err(no) => return End::Failed(no),
            },
        };
        self.take_over(folder, force, doing)
    }

    fn put(&self, programs: &Programs, doing: &dyn Fn(&str)) -> Result<(), NoDaemon> {
        if self.look(programs)? {
            return Ok(());
        }
        let size = words::megabytes(programs.bytes());
        doing(&format!("Copying Clerse to {} ({size})", self.machine.name));
        let random = Hex::random().map_err(|e| words::not_copied(&self.machine.name, &e))?;
        let part = format!("{}.part-{}", programs.build.as_str(), random.as_str());
        for program in &programs.all {
            self.copy(program, &part)?;
        }
        let said = self.ask(&to_place(programs, &part), None)?;
        match said.sum("clerse_placed") == Some(programs.seal().as_str()) {
            true => Ok(()),
            false => Err(self.failed(&said)),
        }
    }

    fn copy(&self, program: &Program, part: &str) -> Result<(), NoDaemon> {
        let file = File::open(&program.here);
        let file = file.map_err(|e| words::not_copied(&self.machine.name, &e))?;
        let said = self.ask(&to_copy(program, part), Some(file))?;
        match said.sum("clerse_copied") == Some(program.sum.as_str()) {
            true => Ok(()),
            false => Err(self.failed(&said)),
        }
    }

    fn failed(&self, said: &Said) -> NoDaemon {
        match said.code {
            None | Some(OF_SSH) => words::of_ssh(&self.machine, said.code, &said.errors),
            _ => words::not_copied(&self.machine.name, &words::last_line(&said.errors)),
        }
    }

    fn ask(&self, command: &str, file: Option<File>) -> Result<Said, NoDaemon> {
        let (line, far) = self.start(command)?;
        if let Some(file) = file
            && let Err(e) = self.send(file, &far)
            && matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
        {
            line.end();
        }
        let _ = far.shutdown(Shutdown::Write);
        let lines = read_to_the_end(far, Instant::now() + self.patience.silent);
        let (code, errors) = line.end_and_why();
        Ok(Said {
            lines: String::from_utf8_lossy(&lines).into_owned(),
            code,
            errors,
        })
    }

    fn send(&self, mut file: File, mut far: &UnixStream) -> io::Result<()> {
        far.set_write_timeout(Some(self.patience.silent))?;
        let begun = Instant::now();
        let mut piece = vec![0; AT_ONCE];
        while begun.elapsed() < self.patience.longest {
            match file.read(&mut piece)? {
                0 => return Ok(()),
                n => far.write_all(&piece[..n])?,
            }
        }
        Err(ErrorKind::TimedOut.into())
    }

    fn take_over(&self, folder: &str, force: bool, doing: &dyn Fn(&str)) -> End {
        let force = if force { FORCE_ARG } else { "" };
        let program = format!(
            r#"exec "$HOME/.local/lib/clerse/{folder}/clerse-daemon" {INSTALL_ARG} {force}"#
        );
        let in_a_login_shell = format!(r#"exec "$SHELL" -l -c '{program}'"#);
        let ends = [&in_a_login_shell, &program].into_iter();
        let mut ends = ends.filter_map(|command| self.listen(command, doing));
        ends.next()
            .unwrap_or_else(|| End::Failed(words::no_clerse_answered(&self.machine.name)))
    }

    fn listen(&self, command: &str, doing: &dyn Fn(&str)) -> Option<End> {
        let (line, far) = match self.start(command) {
            Ok(started) => started,
            Err(no) => return Some(End::Failed(no)),
        };
        let mut far = BufReader::new(far);
        let until = Instant::now() + self.patience.longest;
        let mut last = None;
        loop {
            let silent = Instant::now() + self.patience.silent;
            let said = marked(&mut far, &mut Skipped::default(), silent.min(until), MARK);
            let said = match said {
                Marked::Line(said) => said,
                Marked::Ended => {
                    let (code, errors) = line.end_and_why();
                    let is_of_ssh = matches!(code, None | Some(OF_SSH));
                    let lost = || End::Failed(words::of_ssh(&self.machine, code, &errors));
                    return (is_of_ssh || last.is_some()).then(lost);
                }
                Marked::NotYet | Marked::TooMuch => {
                    line.end();
                    return Some(End::Failed(words::no_clerse_answered(&self.machine.name)));
                }
            };
            let said = serde_json::from_str::<InstallLine>(&said).ok();
            let said = said.filter(|said| said.clerse_install == INSTALL);
            let Some(said) = said else {
                line.end();
                return Some(End::Failed(words::no_clerse_answered(&self.machine.name)));
            };
            let why = said.why.as_deref().map(words::shown_at_length);
            match said.is {
                Installing::Doing if last == why => {}
                Installing::Doing => {
                    doing(why.as_deref().unwrap_or("Installing Clerse"));
                    last = why;
                }
                Installing::Done => return Some(End::Done(why)),
                Installing::Busy => return Some(End::Busy(said.work.unwrap_or_default())),
                Installing::Newer => return Some(End::Newer),
                Installing::Failed | Installing::Unknown => {
                    let why = why.unwrap_or_else(|| "Clerse could not be installed there.".into());
                    return Some(End::Failed(words::needs_you(why)));
                }
            }
        }
    }
}

fn read_to_the_end(mut far: UnixStream, until: Instant) -> Vec<u8> {
    let mut said = vec![];
    let mut piece = vec![0; 4096];
    while said.len() < MOST_SAID {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || far.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match far.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => said.extend_from_slice(&piece[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    said
}

fn free_bytes(row_of_df: &str) -> Option<u64> {
    let fields: Vec<_> = row_of_df.split_whitespace().collect();
    let used = fields.iter().position(|field| field.ends_with('%'))?;
    let free: u64 = fields.get(used.checked_sub(1)?)?.parse().ok()?;
    free.checked_mul(1024)
}

const ROOT: &str = r#""$HOME/.local/lib/clerse""#;

fn in_sh(script: &str) -> String {
    format!("exec sh -c '{script}'")
}

fn to_look(programs: &Programs) -> String {
    let (build, names) = (programs.build.as_str(), programs.names().join(" "));
    in_sh(&format!(
        r#"echo clerse_system "$(uname -s) $(uname -m)"; echo clerse_glibc "$(getconf GNU_LIBC_VERSION)"; echo clerse_sha256sum "$(command -v sha256sum)"; echo clerse_room "$(df -Pk "$HOME" | tail -n 1)"; echo clerse_there "$(cd {ROOT}/{build} && sha256sum {names} | sha256sum)"; echo clerse_looked yes"#
    ))
}

fn to_copy(program: &Program, part: &str) -> String {
    let (name, sum) = (program.name, program.sum.as_str());
    in_sh(&format!(
        r#"umask 077; d={ROOT}/{part}; mkdir -p "$d" && cat > "$d/{name}" && s=$(sha256sum < "$d/{name}") && [ "$s" = "{sum}  -" ] && chmod 700 "$d/{name}" && echo clerse_copied "$s" || {{ rm -rf "$d"; exit 1; }}"#
    ))
}

fn to_place(programs: &Programs, part: &str) -> String {
    let (build, names) = (programs.build.as_str(), programs.names().join(" "));
    in_sh(&format!(
        r#"cd {ROOT} && [ -d {part} ] || exit 1; if [ "$(cd {build} && sha256sum {names})" = "$(cd {part} && sha256sum {names})" ]; then rm -rf {part}; else [ ! -e {build} ] || mv {build} {part}.old; mv {part} {build}; fi; echo clerse_placed "$(cd {build} && sha256sum {names} | sha256sum)""#
    ))
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
