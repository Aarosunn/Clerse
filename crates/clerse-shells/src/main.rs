#[cfg(target_os = "linux")]
mod keeper;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    keeper::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("clerse-shells: Clerse cannot keep terminals on this system yet, only on Linux.");
    std::process::ExitCode::FAILURE
}
