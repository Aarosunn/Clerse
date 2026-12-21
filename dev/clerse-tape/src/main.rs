//! CLI entry point for `clerse-tape` (`record`, `play`, `synth`, `drive`).

use clerse_tape::{Tape, drive, record, serve, synth};
use std::{io, os::unix::net::UnixListener, path::PathBuf, process::ExitCode};

const USAGE: &str = "usage:
  clerse-tape record --daemon <socket> --listen <socket> --out <tape>
  clerse-tape play <tape> --listen <socket> [--speed <f>]
  clerse-tape synth --deltas <N> [--threads <T>] [--gap-ms <G>] --out <tape>
  clerse-tape drive <socket> <allow|deny|ask|fork|archive|collections|allow-rule|cost> <project-path>";

/// Value of `--name` in `args`.
fn flag(args: &[String], name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).cloned()
}

fn need(args: &[String], name: &str) -> io::Result<PathBuf> {
    flag(args, name).map(PathBuf::from).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("missing {name}\n{USAGE}"),
        )
    })
}

fn run(args: &[String]) -> io::Result<()> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{m}\n{USAGE}"));
    match args.first().map(String::as_str) {
        Some("record") => record(
            &need(args, "--daemon")?,
            &need(args, "--listen")?,
            &need(args, "--out")?,
        ),
        Some("play") => {
            let tape = Tape::load(&PathBuf::from(
                args.get(1).ok_or_else(|| bad("missing tape"))?,
            ))?;
            let listen = need(args, "--listen")?;
            let speed = match flag(args, "--speed") {
                Some(s) => s.parse().map_err(|_| bad("bad --speed"))?,
                None => 1.0,
            };
            let _ = std::fs::remove_file(&listen);
            serve(tape, UnixListener::bind(listen)?, speed)
        }
        Some("synth") => {
            let num = |name: &str, default: usize| match flag(args, name) {
                Some(s) => s.parse().map_err(|_| bad(&format!("bad {name}"))),
                None => Ok(default),
            };
            let deltas = flag(args, "--deltas").ok_or_else(|| bad("missing --deltas"))?;
            let deltas = deltas.parse().map_err(|_| bad("bad --deltas"))?;
            let tape = synth(deltas, num("--threads", 10)?, num("--gap-ms", 15)? as u64);
            std::fs::write(need(args, "--out")?, tape.to_ndjson())
        }
        Some("drive") => match args {
            [_, socket, scenario, path] => drive(socket.as_ref(), scenario, path.as_ref()),
            _ => Err(bad("drive needs <socket> <scenario> <project-path>")),
        },
        _ => Err(bad("unknown command")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("clerse-tape: {e}");
            ExitCode::FAILURE
        }
    }
}
