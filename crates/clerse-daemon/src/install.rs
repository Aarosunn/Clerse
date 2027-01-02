mod teller;

use clerse_protocol::{InstallLine, Installing};
use std::process::ExitCode;

pub fn install(_force: bool) -> ExitCode {
    let line = InstallLine::new(Installing::Failed);
    println!("{}", serde_json::to_string(&line).unwrap_or_default());
    ExitCode::SUCCESS
}
