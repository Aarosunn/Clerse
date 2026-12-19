//! Project picker (V010-SPEC 1): `$TERMINAL -e yazi --cwd-file=<file>`; the user quits yazi
//! inside the wanted folder and yazi writes that folder to the file. The caller falls back to the
//! system folder dialog (gpui's `prompt_for_paths`, the desktop portal) when this returns `Err`.
use std::path::Path;
use std::process::Command;

/// The folder yazi wrote, or `None` when there is nothing to read (the user quit without
/// changing folder is still a path; a missing or empty file means yazi never wrote one).
pub fn read_cwd_file(path: &Path) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?;
    let s = s.trim_end_matches(['\n', '\r']);
    (!s.is_empty()).then(|| s.to_string())
}

/// `$TERMINAL -e yazi --cwd-file=<file>`. `None` when `terminal` is blank.
// ponytail: `$TERMINAL` is split on whitespace ("kitty --single-instance" works, a path with
// spaces does not); use shell-words if someone needs quoting.
pub fn yazi_command(terminal: &str, cwd_file: &Path) -> Option<Command> {
    let mut words = terminal.split_whitespace();
    let mut cmd = Command::new(words.next()?);
    cmd.args(words)
        .arg("-e")
        .arg("yazi")
        .arg(format!("--cwd-file={}", cwd_file.display()));
    Some(cmd)
}

/// Why no folder came back when yazi could not run (`why`) and the folder dialog then failed
/// (`dialog` = its error) or closed without a folder (`None`: cancelled, or no portal answered).
/// What to do comes first: the Hub footer cuts a long line, and a dialog error can be long. The
/// dialog error keeps its first line only.
pub fn no_folder(why: &str, dialog: Option<&str>) -> String {
    match dialog {
        Some(e) => {
            let e = e.lines().next().unwrap_or_default();
            format!("no folder picker, type a path with ctrl-n ({why}; folder dialog: {e})")
        }
        None => format!("no folder picked, type a path with ctrl-n ({why}; folder dialog closed)"),
    }
}

/// Is `name` an executable file on `$PATH`?
fn on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

/// Runs yazi in a terminal and blocks until it exits (call it off the UI thread).
/// `Ok(None)` = the user closed it without a folder; `Err` = yazi or `$TERMINAL` is missing or
/// failed to start (fall back to the folder dialog).
pub fn pick_with_yazi() -> Result<Option<String>, String> {
    if !on_path("yazi") {
        return Err("yazi is not installed".into());
    }
    let terminal = std::env::var("TERMINAL").unwrap_or_default();
    // In the user's own data dir, not a shared /tmp: nobody else can plant the answer.
    let dir = clerse_protocol::data_dir().join("picker");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join(format!("cwd-{}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let mut cmd = yazi_command(&terminal, &file).ok_or("$TERMINAL is not set")?;
    let status = crate::app::gpu::own_environment(&mut cmd)
        .status()
        .map_err(|e| format!("could not start {terminal}: {e}"))?;
    let picked = read_cwd_file(&file);
    let _ = std::fs::remove_file(&file);
    if picked.is_none() && !status.success() {
        return Err(format!("{terminal} exited with {status}"));
    }
    Ok(picked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cwd_file_is_read_without_its_line_end_and_missing_or_empty_is_none() {
        let d = std::env::temp_dir().join(format!("clerse-picker-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("cwd");
        for (text, want) in [
            ("/home/a/proj", Some("/home/a/proj")),
            ("/home/a/proj\n", Some("/home/a/proj")),
            ("/home/a/my proj \r\n", Some("/home/a/my proj ")),
            ("", None),
            ("\n", None),
        ] {
            std::fs::write(&f, text).unwrap();
            assert_eq!(read_cwd_file(&f).as_deref(), want, "{text:?}");
        }
        std::fs::remove_file(&f).unwrap();
        assert_eq!(read_cwd_file(&f), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_or_closed_dialog_says_why_and_how_to_go_on() {
        let failed = no_folder("yazi is not installed", Some("no portal"));
        let closed = no_folder("$TERMINAL is not set", None);
        for (msg, why) in [(&failed, "yazi is not installed"), (&closed, "$TERMINAL")] {
            assert!(msg.contains(why) && msg.contains("ctrl-n"), "{msg}");
        }
        assert!(failed.contains("no portal"), "{failed}");
        // The way on survives the footer cutting the line.
        assert!(failed.find("ctrl-n") < failed.find("yazi"), "{failed}");
    }

    #[test]
    fn the_terminal_runs_yazi_with_the_cwd_file() {
        let f = Path::new("/run/x/cwd");
        let c = yazi_command("kitty --single-instance", f).unwrap();
        assert_eq!(c.get_program(), "kitty");
        let args: Vec<_> = c.get_args().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(
            args,
            ["--single-instance", "-e", "yazi", "--cwd-file=/run/x/cwd"]
        );
        assert!(yazi_command("  ", f).is_none());
    }
}
