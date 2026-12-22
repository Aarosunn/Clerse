//! Binary entry point for `clerse-daemon`: resolves socket, database, CLI, and transcript
//! paths from the environment (or OS defaults) and runs the daemon server.

use clerse_daemon::{Config, eprintln, run};
use std::path::PathBuf;
use std::process::ExitCode;

/// The database in the data folder. Not v0.1.0's `clerse.db`: that file is neither read nor
/// removed (ADR 0027).
const DB_FILE: &str = "canvas.db";

fn main() -> ExitCode {
    // A CLI starts this program too, for the tools of its chat (ADR 0031). Then it is no daemon.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "agent-tools")
    {
        return clerse_daemon::relay_agent_tools();
    }
    daemon()
}

// Two workers, not one per core: the daemon serves one user and its store is one connection, so
// more threads only cost stacks and allocator arenas. Two keeps the socket answering while one
// is inside a slow store call.
#[tokio::main(worker_threads = 2)]
async fn daemon() -> ExitCode {
    let config = Config {
        socket: clerse_protocol::socket_path(),
        db_path: clerse_protocol::data_dir().join(DB_FILE),
        // The bare name is looked up on PATH, then in the usual folders, for each spawn.
        claude_bin: std::env::var_os("CLERSE_CLAUDE_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| "claude".into()),
        codex_bin: clerse_daemon::find_codex(),
        transcripts_dir: clerse_daemon::transcripts_dir(),
        agent_tools: std::env::current_exe().ok(),
    };
    if let Err(e) = run(config).await {
        eprintln!("clerse-daemon: {e}");
        clerse_daemon::log::tell_starter(&e.to_string());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
