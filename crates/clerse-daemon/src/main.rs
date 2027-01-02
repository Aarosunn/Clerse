use clerse_daemon::{Config, GUARD_ARG, RELAY_ARG, eprintln, run};
use std::path::PathBuf;
use std::process::ExitCode;

/// Not v0.1.0's `clerse.db` (ADR 0027).
const DB_FILE: &str = "canvas.db";

fn main() -> ExitCode {
    clerse_daemon::log::panics_without_words();
    if std::env::args_os().nth(1).is_some_and(|a| a == RELAY_ARG) {
        return clerse_daemon::relay_agent_tools();
    }
    match std::env::args_os().nth(1) {
        Some(arg) if arg == GUARD_ARG => clerse_daemon::guard(),
        None => {
            clerse_daemon::memory::keep_little();
            if let Err(e) = no_core_dump() {
                eprintln!("clerse-daemon: a crash report may hold what terminals show: {e}");
            }
            daemon()
        }
        Some(arg) => answer(&arg.to_string_lossy()),
    }
}

const HELP: &str = "\
Usage: clerse-daemon

The part of Clerse that runs in the background: it keeps the chats and runs the CLIs.
`clerse` starts it by itself.

Options:
  -h, --help     print this and exit
  -V, --version  print the version and exit
";

fn answer(arg: &str) -> ExitCode {
    use std::io::Write;
    let text = match arg {
        "-h" | "--help" => HELP,
        "-V" | "--version" => concat!("clerse-daemon ", env!("CARGO_PKG_VERSION"), "\n"),
        _ => {
            eprintln!("clerse-daemon: unknown option {arg:?} (clerse-daemon --help lists them)");
            return ExitCode::from(2);
        }
    };
    let _ = std::io::stdout().write_all(text.as_bytes());
    ExitCode::SUCCESS
}

#[cfg(target_os = "linux")]
fn no_core_dump() -> std::io::Result<()> {
    // SAFETY: the call takes two numbers and touches no memory of ours.
    match unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(not(target_os = "linux"))]
fn no_core_dump() -> std::io::Result<()> {
    Ok(())
}

#[tokio::main(worker_threads = 2)]
async fn daemon() -> ExitCode {
    let program = std::env::current_exe().ok();
    if let Some(program) = &program {
        clerse_daemon::guard_with(program.clone());
    }
    let config = Config {
        socket: clerse_protocol::socket_path(),
        db_path: clerse_protocol::data_dir().join(DB_FILE),
        clerse_home: clerse_protocol::clerse_home(),
        claude_bin: std::env::var_os("CLERSE_CLAUDE_BIN")
            .map_or_else(|| "claude".into(), PathBuf::from),
        codex_bin: clerse_daemon::find_codex(),
        find_agy: std::sync::Arc::new(clerse_daemon::find_agy),
        transcripts_dir: clerse_daemon::transcripts_dir(),
        trash: clerse_daemon::Trash::of_this_system(),
        agent_tools: program,
    };
    if let Err(e) = run(config).await {
        eprintln!("clerse-daemon: {e}");
        clerse_daemon::log::tell_starter(&e.to_string());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
