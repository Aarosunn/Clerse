use clerse_protocol::keeper::Env;
use clerse_protocol::{ShellName, TerminalBytes};
use std::ffi::{CStr, OsStr, OsString};
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::ffi::{OsStrExt, OsStringExt};

const NAME: usize = 32;
const LONGEST_ENTRY: usize = 64 * 1024;
const TELLS_THE_PROGRAMS: [(&str, &str); 3] = [
    ("TERM", "xterm-256color"),
    ("COLORTERM", "truecolor"),
    ("TERM_PROGRAM", "clerse"),
];

pub(super) fn new_name() -> io::Result<ShellName> {
    let mut digits = clerse_protocol::new_key()?;
    digits.truncate(NAME);
    Ok(ShellName(digits))
}

pub(super) fn program() -> String {
    let given = || std::env::var("SHELL").ok().filter(|s| !s.is_empty());
    login_shell()
        .or_else(given)
        .unwrap_or_else(|| "/bin/sh".into())
}

pub(super) fn args() -> Vec<String> {
    let as_a_login_shell = cfg!(target_os = "macos").then(|| "-l".to_owned());
    as_a_login_shell.into_iter().collect()
}

pub(super) fn env(of_the_daemon: impl Iterator<Item = (OsString, OsString)>) -> Env {
    let is_replaced = |name: &OsStr| TELLS_THE_PROGRAMS.iter().any(|(ours, _)| name == *ours);
    let stays = |name: &OsStr| !name.as_bytes().starts_with(b"CLERSE_") && !is_replaced(name);
    let theirs = of_the_daemon.filter(|(name, _)| stays(name));
    let ours = TELLS_THE_PROGRAMS.map(|(name, value)| (name.into(), value.into()));
    let bytes = |text: OsString| TerminalBytes(text.into_vec());
    Env(theirs
        .chain(ours)
        .map(|(name, value)| (bytes(name), bytes(value)))
        .collect())
}

fn login_shell() -> Option<String> {
    let mut entry = MaybeUninit::<libc::passwd>::uninit();
    let mut text = vec![0; LONGEST_ENTRY];
    let mut found = std::ptr::null_mut();
    // SAFETY: all pointers are to our own live values; `found` is null or `entry`, its text in `text`.
    let shell = unsafe {
        let (to, size) = (text.as_mut_ptr(), text.len());
        let user = libc::getuid();
        let failed = libc::getpwuid_r(user, entry.as_mut_ptr(), to, size, &raw mut found);
        if failed != 0 || found.is_null() || (*found).pw_shell.is_null() {
            return None;
        }
        CStr::from_ptr((*found).pw_shell)
    };
    let shell = shell.to_str().ok().filter(|shell| !shell.is_empty());
    shell.map(str::to_owned)
}
