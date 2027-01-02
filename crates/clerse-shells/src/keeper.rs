mod connection;
mod door;
mod held;
mod leave;
mod lock;
mod shells;

use door::Door;
use rustix::process::{DumpableBehavior, Pid, getppid, set_dumpable_behavior};
use shells::{Shells, Times};
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::net::UnixListener;
use tokio::runtime::Builder;
use tokio::time::sleep;

const USAGE: &str = "\
Usage: clerse-shells <data folder> [--empty-ms <n>] [--alone-ms <n>]
Keeps the shells of Clerse's terminals. The Clerse daemon starts it by itself.";

const EMPTY: &str = "--empty-ms";
const ALONE: &str = "--alone-ms";
const SECOND_PROCESS: &str = "--second-process";

const TIMES: Times = Times {
    empty: Duration::from_secs(60),
    alone: Duration::from_secs(60 * 60),
};
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

struct Asked {
    folder: PathBuf,
    times: Times,
    is_second_process: bool,
}

pub(crate) fn main() -> ExitCode {
    let Some(asked) = asked(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let (begin, says): (fn(&Asked) -> io::Result<()>, _) = match asked.is_second_process {
        false => (start, "clerse-shells: "),
        true => (keep, ""),
    };
    let no_dump = set_dumpable_behavior(DumpableBehavior::NotDumpable);
    match no_dump.map_err(Into::into).and_then(|()| begin(&asked)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{says}{e}");
            ExitCode::FAILURE
        }
    }
}

fn asked(mut args: impl Iterator<Item = OsString>) -> Option<Asked> {
    let folder = args.next().filter(|folder| !folder.is_empty())?;
    let mut asked = Asked {
        folder: std::path::absolute(folder).ok()?,
        times: TIMES,
        is_second_process: false,
    };
    while let Some(name) = args.next() {
        let time = match name.to_str()? {
            EMPTY => &mut asked.times.empty,
            ALONE => &mut asked.times.alone,
            SECOND_PROCESS => {
                asked.is_second_process = true;
                continue;
            }
            _ => return None,
        };
        *time = Duration::from_millis(args.next()?.to_str()?.parse().ok()?);
    }
    Some(asked)
}

impl Asked {
    fn for_the_second_process(&self) -> [OsString; 6] {
        let ms = |time: Duration| time.as_millis().to_string().into();
        [
            self.folder.clone().into(),
            EMPTY.into(),
            ms(self.times.empty),
            ALONE.into(),
            ms(self.times.alone),
            SECOND_PROCESS.into(),
        ]
    }
}

fn start(asked: &Asked) -> io::Result<()> {
    let folder = &asked.folder;
    if !Door::of(folder).is_holder(getppid().map(Pid::as_raw_pid)) {
        return Err(io::Error::other(format!(
            "Only the Clerse daemon that has {} open can start this program.",
            folder.display()
        )));
    }
    let socket = lock::socket(folder)?;
    let Some(lock) = lock::take(folder, &socket)? else {
        return Ok(());
    };
    let listener = lock::listen(&socket)?;
    leave::hand_over(lock, listener, asked.for_the_second_process().into_iter())
}

fn keep(asked: &Asked) -> io::Result<()> {
    let (_lock_held_until_the_end, listener) = leave::take_over(&asked.folder)?;
    listener.set_nonblocking(true)?;
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let listener = {
        let _inside = runtime.enter();
        UnixListener::from_std(listener)?
    };
    leave::tell_that_one_answers()?;
    runtime.block_on(async {
        let shells = Shells::new(asked.times);
        tokio::spawn(let_in(listener, Door::of(&asked.folder), shells.clone()));
        shells.until_nobody_needs_them().await;
    });
    std::process::exit(0);
}

async fn let_in(listener: UnixListener, door: Door, shells: Arc<Shells>) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let pid = stream.peer_cred().ok().and_then(|peer| peer.pid());
                if door.is_holder(pid) {
                    tokio::spawn(connection::serve(shells.clone(), stream));
                } else {
                    tokio::spawn(connection::refuse(stream));
                }
            }
            Err(_no_descriptor_is_free) => sleep(ACCEPT_AGAIN).await,
        }
    }
}

fn locked<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
