use clerse_daemon::{Config, DB_FILE, GUARD_ARG, RELAY_ARG, eprintln, run};
use clerse_protocol::{BRIDGE_ARG, FORCE_ARG, INSTALL_ARG};
use clerse_sprig::{TextHalf, switched_off};
use std::path::PathBuf;
use std::process::ExitCode;

const BUNDLED_SPRIGS: [TextHalf; 0] = [];

fn main() -> ExitCode {
    clerse_daemon::log::panics_without_words();
    if std::env::args_os().nth(1).is_some_and(|a| a == RELAY_ARG) {
        return clerse_daemon::relay_agent_tools();
    }
    match std::env::args_os().nth(1) {
        Some(arg) if arg == GUARD_ARG => clerse_daemon::guard(),
        Some(arg) if arg == BRIDGE_ARG => {
            clerse_daemon::memory::stay_off_the_disk();
            clerse_daemon::connect()
        }
        #[cfg(target_os = "linux")]
        Some(arg) if arg == INSTALL_ARG => {
            clerse_daemon::memory::stay_off_the_disk();
            clerse_daemon::install(std::env::args_os().nth(2).is_some_and(|a| a == FORCE_ARG))
        }
        None => {
            clerse_daemon::memory::stay_off_the_disk();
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

Commands:
  connect        pass a window on another machine on to the running one (used over ssh)
  install        start this version in the place of the one that runs (used over ssh)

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

#[tokio::main(worker_threads = 2)]
async fn daemon() -> ExitCode {
    let program = std::env::current_exe().ok();
    if let Some(program) = &program {
        clerse_daemon::guard_with(program.clone());
    }
    let data_dir = clerse_protocol::data_dir();
    let off = switched_off(&data_dir, |why| eprintln!("clerse-daemon: {why}"));
    clerse_sprig::start(BUNDLED_SPRIGS, &off);
    let config = Config {
        socket: clerse_protocol::socket_path(),
        db_path: data_dir.join(DB_FILE),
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
