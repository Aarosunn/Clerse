mod connection;
mod door;
mod held;
mod leave;
mod lock;
mod shells;

use door::Door;
use leave::{Side, Starter};
use rustix::process::{DumpableBehavior, Pid, getppid, set_dumpable_behavior};
use shells::{Shells, Times};
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::time::sleep;

const USAGE: &str = "\
Usage: clerse-shells <data folder> [--empty-ms <n>] [--alone-ms <n>]
Keeps the shells of Clerse's terminals. The Clerse daemon starts it by itself.";

const TIMES: Times = Times {
    empty: Duration::from_secs(60),
    alone: Duration::from_secs(60 * 60),
};
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

pub(crate) fn main() -> ExitCode {
    let Some((folder, times)) = asked(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match start(&folder, times) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("clerse-shells: {e}");
            ExitCode::FAILURE
        }
    }
}

fn asked(mut args: impl Iterator<Item = OsString>) -> Option<(PathBuf, Times)> {
    let folder = args.next().filter(|folder| !folder.is_empty())?;
    let mut times = TIMES;
    while let Some(name) = args.next() {
        let time = match name.to_str()? {
            "--empty-ms" => &mut times.empty,
            "--alone-ms" => &mut times.alone,
            _ => return None,
        };
        *time = Duration::from_millis(args.next()?.to_str()?.parse().ok()?);
    }
    Some((folder.into(), times))
}

fn start(folder: &Path, times: Times) -> io::Result<()> {
    leave::drop_what_was_inherited()?;
    set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    let folder = std::path::absolute(folder)?;
    let door = Door::of(&folder);
    if !door.is_holder(getppid().map(Pid::as_raw_pid)) {
        return Err(io::Error::other(format!(
            "Only the Clerse daemon that has {} open can start this program.",
            folder.display()
        )));
    }
    let socket = lock::socket(&folder)?;
    let Some(lock) = lock::take(&folder, &socket)? else {
        return Ok(());
    };
    let listener = lock::listen(&socket)?;
    match leave::fork()? {
        Side::Starter(news) => news.wait(),
        Side::Keeper(starter) => keep(lock, listener, door, times, starter),
    }
}

fn keep(lock: File, listener: UnixListener, door: Door, times: Times, starter: Starter) -> ! {
    let ready = leave::parent().and_then(|()| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _inside = runtime.enter();
            listener.set_nonblocking(true)?;
            tokio::net::UnixListener::from_std(listener)?
        };
        Ok((runtime, listener))
    });
    let (runtime, listener) = match ready {
        Ok(ready) => ready,
        Err(e) => {
            starter.hears_why_not(&e);
            std::process::exit(1);
        }
    };
    starter.hears_it_is_ready();
    runtime.block_on(async {
        let shells = Shells::new(times);
        tokio::spawn(let_in(listener, Arc::new(door), shells.clone()));
        shells.until_nobody_needs_them().await;
    });
    drop(lock);
    std::process::exit(0);
}

async fn let_in(listener: tokio::net::UnixListener, door: Arc<Door>, shells: Arc<Shells>) {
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
