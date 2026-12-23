//! Binary entry point for `clerse-daemon`: resolves socket, database, CLI, and transcript
//! paths from the environment (or OS defaults) and runs the daemon server.

use clerse_daemon::{Config, GUARD_ARG, RELAY_ARG, eprintln, run};
use std::path::PathBuf;
use std::process::ExitCode;

/// The database in the data folder. Not v0.1.0's `clerse.db`: that file is neither read nor
/// removed (ADR 0027).
const DB_FILE: &str = "canvas.db";

fn main() -> ExitCode {
    // A CLI starts this program too, for the tools of its chat (ADR 0031). Then it is no daemon.
    if std::env::args_os().nth(1).is_some_and(|a| a == RELAY_ARG) {
        return clerse_daemon::relay_agent_tools();
    }
    match std::env::args_os().nth(1) {
        // The daemon starts it, to end the CLIs if it cannot do so itself.
        Some(arg) if arg == GUARD_ARG => clerse_daemon::guard(),
        None => {
            clerse_daemon::memory::keep_little();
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

/// Started with an argument: it says something and ends, and no daemon starts.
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
    // Nobody reads it when the pipe is closed: no error.
    let _ = std::io::stdout().write_all(text.as_bytes());
    ExitCode::SUCCESS
}

// Two workers, not one per core: the daemon serves one user, and more threads only cost stacks and
// allocator arenas. A call of a client, and who waits for a lock, leaves its worker to the other tasks
// (`in_time::in_place`).
#[tokio::main(worker_threads = 2)]
async fn daemon() -> ExitCode {
    let program = std::env::current_exe().ok();
    if let Some(program) = &program {
        clerse_daemon::guard_with(program.clone());
    }
    let config = Config {
        socket: clerse_protocol::socket_path(),
        db_path: clerse_protocol::data_dir().join(DB_FILE),
        // The bare name is looked up on PATH, then in the usual folders, for each spawn.
        claude_bin: std::env::var_os("CLERSE_CLAUDE_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| "claude".into()),
        codex_bin: clerse_daemon::find_codex(),
        agy_bin: clerse_daemon::find_agy(),
        transcripts_dir: clerse_daemon::transcripts_dir(),
        agent_tools: program,
    };
    if let Err(e) = run(config).await {
        eprintln!("clerse-daemon: {e}");
        clerse_daemon::log::tell_starter(&e.to_string());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
