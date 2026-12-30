#![cfg(target_os = "linux")]

use clerse_shells::{Exit, Output, Shell, Shown, Size, Start, open};
use rustix::io::{FdFlags, fcntl_setfd};
use std::ffi::OsString;
use std::fs::{File, Permissions};
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tempfile::TempDir;
use tokio::task::yield_now;
use tokio::time::{Duration, timeout};

const HANGS: Duration = Duration::from_secs(60);
const PROMPT: &str = "<prompt>";
const CTRL_C: &[u8] = b"\x03";
const CTRL_Z: &[u8] = b"\x1a";
const MB: usize = 1024 * 1024;

const STARTUP: &str = "\
PS1='<prompt>'
set +o emacs +o vi
stty -echo
";

struct User {
    folder: TempDir,
    shell: Shell,
    output: Output,
    unread: Vec<u8>,
}

fn start(folder: &TempDir) -> Start {
    let startup = folder.path().join("startup");
    std::fs::write(&startup, STARTUP).unwrap();
    let env: [(&str, OsString); 3] = [
        ("PATH", std::env::var_os("PATH").unwrap()),
        ("ENV", startup.into()),
        ("GIVEN", "a word".into()),
    ];
    Start {
        program: "/bin/sh".into(),
        folder: folder.path().into(),
        env: env.map(|(name, value)| (name.into(), value)).into(),
        size: Size { cols: 91, rows: 31 },
    }
}

impl User {
    fn opens(folder: TempDir, start: &Start) -> Self {
        let (shell, output) = open(start).unwrap();
        Self {
            folder,
            shell,
            output,
            unread: vec![],
        }
    }

    async fn at_the_prompt() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let start = start(&folder);
        let mut user = Self::opens(folder, &start);
        user.until(PROMPT).await;
        user
    }

    async fn types(&self, keys: impl AsRef<[u8]>) {
        let write = self.shell.write(keys.as_ref());
        timeout(HANGS, write).await.unwrap().unwrap();
    }

    async fn enters(&self, line: &str) {
        self.types(format!("{line}\n")).await;
    }

    async fn until(&mut self, mark: &str) -> String {
        loop {
            let seen = String::from_utf8_lossy(&self.unread).into_owned();
            if let Some((before, after)) = seen.split_once(mark) {
                self.unread = after.into();
                return before.into();
            }
            match timeout(HANGS, self.output.next()).await {
                Ok(Ok(Some(Shown::Bytes(bytes)))) => self.unread.extend(bytes),
                other => panic!("{other:?} before {mark:?}, after {seen:?}"),
            }
        }
    }

    async fn runs(&mut self, line: &str) -> String {
        self.enters(line).await;
        self.until(PROMPT).await
    }

    async fn end(&mut self) -> (Vec<u8>, Exit) {
        let mut shown = std::mem::take(&mut self.unread);
        loop {
            match timeout(HANGS, self.output.next()).await.unwrap().unwrap() {
                Some(Shown::Bytes(bytes)) => shown.extend(bytes),
                Some(Shown::End(exit)) => {
                    assert_eq!(self.output.next().await.unwrap(), None);
                    return (shown, exit);
                }
                None => panic!("no end after {} bytes", shown.len()),
            }
        }
    }

    async fn closes(&self) {
        timeout(HANGS, self.shell.close()).await.unwrap().unwrap();
    }

    fn is_busy(&self) -> bool {
        self.shell.is_busy().unwrap()
    }
}

fn state(pid: &str) -> Option<char> {
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).ok()?;
    stat[stat.rfind(')')? + 1..].trim_start().chars().next()
}

fn runs(pid: &str) -> bool {
    state(pid).is_some_and(|state| state != 'Z')
}

#[repr(C, packed)]
struct Allowed {
    access: u64,
    folder: i32,
}

fn forbid_this_thread_to_read_below_proc() {
    const READ_FILE: u64 = 1 << 2;
    const PATH_BENEATH: i32 = 1;
    let handled = READ_FILE;
    let others = std::fs::read_dir("/").unwrap().map(|e| e.unwrap().path());
    let others: Vec<_> = (others.filter(|path| path != Path::new("/proc")))
        .map(|path| {
            File::options()
                .read(true)
                .custom_flags(libc::O_PATH)
                .open(path)
        })
        .collect::<Result<_, _>>()
        .unwrap();
    // SAFETY: landlock(7); each pointer is to a value of the size it asks for, which outlives the call.
    unsafe {
        let size = size_of_val(&handled);
        let rules = libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &raw const handled,
            size,
            0,
        );
        assert!(rules >= 0, "{}", std::io::Error::last_os_error());
        for folder in &others {
            let allowed = Allowed {
                access: READ_FILE,
                folder: folder.as_raw_fd(),
            };
            let (add, rule) = (libc::SYS_landlock_add_rule, &raw const allowed);
            assert_eq!(libc::syscall(add, rules, PATH_BENEATH, rule, 0), 0);
        }
        assert_eq!(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0);
        assert_eq!(libc::syscall(libc::SYS_landlock_restrict_self, rules, 0), 0);
        assert_eq!(libc::close(rules as i32), 0);
    }
    let refused = std::fs::read("/proc/1/stat").unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::PermissionDenied);
}

fn wait_while(is_so: impl Fn() -> bool) {
    let began = Instant::now();
    while is_so() {
        assert!(began.elapsed() < HANGS);
        std::thread::yield_now();
    }
}

fn bytes_of_all_kinds(count: usize) -> Vec<u8> {
    let mut last = 1_u32;
    let next = || {
        last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (last >> 24) as u8
    };
    std::iter::repeat_with(next).take(count).collect()
}

#[tokio::test]
async fn a_shell_runs_in_the_folder_and_with_the_environment_it_was_given() {
    let mut user = User::at_the_prompt().await;
    assert_eq!(user.runs("echo hello").await, "hello\r\n");
    let folder = user.folder.path().canonicalize().unwrap();
    let shown = user.runs("pwd -P").await;
    assert_eq!(shown, format!("{}\r\n", folder.display()));
    let shown = user.runs("echo [$GIVEN] [$CARGO_MANIFEST_DIR]").await;
    assert_eq!(shown, "[a word] []\r\n");
}

#[tokio::test]
async fn a_program_that_is_not_there_is_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let program = PathBuf::from("/bin/no-such-shell");
    let start = Start {
        program,
        ..start(&folder)
    };
    let error = open(&start).err().map(|e| e.kind());
    assert_eq!(error, Some(ErrorKind::NotFound));
}

#[tokio::test]
async fn a_program_hears_of_a_new_size() {
    let mut user = User::at_the_prompt().await;
    assert_eq!(user.runs("stty size").await, "31 91\r\n");
    let program = "sh -c 'trap \"stty size; exit\" WINCH; echo started; sleep 1000 & wait'";
    user.enters(program).await;
    user.until("started\r\n").await;
    let size = Size {
        cols: 142,
        rows: 42,
    };
    user.shell.resize(size).unwrap();
    assert_eq!(user.until(PROMPT).await, "42 142\r\n");
    user.closes().await;
}

#[tokio::test]
async fn ctrl_c_ends_the_program_and_not_the_shell() {
    let mut user = User::at_the_prompt().await;
    user.enters("sh -c 'echo $$ started; exec sleep 1000'")
        .await;
    let program = user.until(" started").await;
    assert!(runs(&program));
    user.types(CTRL_C).await;
    user.until(PROMPT).await;
    assert!(!runs(&program));
    assert_eq!(user.runs("echo hello").await, "hello\r\n");
}

#[tokio::test]
async fn a_long_paste_arrives_whole_while_the_program_still_prints() {
    let mut user = User::at_the_prompt().await;
    let program = format!("stty raw; echo started; head -c {MB} /dev/zero; exec cat");
    user.enters(&program).await;
    user.until("started\n").await;
    let paste = bytes_of_all_kinds(MB);
    let mut shown = std::mem::take(&mut user.unread);
    let read = async {
        while shown.len() < 2 * MB {
            match user.output.next().await.unwrap() {
                Some(Shown::Bytes(bytes)) => shown.extend(bytes),
                other => panic!("{other:?} after {} bytes", shown.len()),
            }
        }
    };
    let both = async { tokio::join!(user.shell.write(&paste), read) };
    timeout(HANGS, both).await.unwrap().0.unwrap();
    assert!(shown[..MB].iter().all(|&b| b == 0));
    assert!(shown[MB..] == paste);
}

#[tokio::test]
async fn two_pastes_at_once_arrive_one_after_the_other() {
    let mut user = User::at_the_prompt().await;
    user.enters("stty raw; echo started; exec cat").await;
    user.until("started\n").await;
    let [first, second] = [vec![b'a'; MB / 4], vec![b'b'; MB / 4]];
    let mut shown = vec![];
    let read = async {
        while shown.len() < first.len() + second.len() {
            match user.output.next().await.unwrap() {
                Some(Shown::Bytes(bytes)) => shown.extend(bytes),
                other => panic!("{other:?} after {} bytes", shown.len()),
            }
        }
    };
    let writes = async { tokio::join!(user.shell.write(&first), user.shell.write(&second)) };
    let ((one, two), ()) = timeout(HANGS, async { tokio::join!(writes, read) })
        .await
        .unwrap();
    one.unwrap();
    two.unwrap();
    assert!(shown == [first, second].concat());
}

#[tokio::test]
async fn typing_fails_when_the_shell_ends_and_does_not_wait() {
    let mut user = User::at_the_prompt().await;
    user.enters("stty raw; echo started; exec sleep 1000").await;
    user.until("started\n").await;
    let paste = vec![b'a'; MB];
    let both = async { tokio::join!(user.shell.write(&paste), user.shell.close()) };
    let (written, closed) = timeout(HANGS, both).await.unwrap();
    closed.unwrap();
    assert_eq!(written.unwrap_err().kind(), ErrorKind::BrokenPipe);
    let written = user.shell.write(b"a").await;
    assert_eq!(written.unwrap_err().kind(), ErrorKind::BrokenPipe);
}

#[tokio::test]
async fn erasing_takes_a_whole_letter() {
    let mut user = User::at_the_prompt().await;
    assert_eq!(user.runs("echo [aé\x7f]").await, "[a]\r\n");
}

#[tokio::test]
async fn the_end_comes_once_and_after_the_last_byte() {
    for _ in 0..5 {
        let mut user = User::at_the_prompt().await;
        user.enters("exec sh -c 'head -c 50000 /dev/zero; printf last; exit 7'")
            .await;
        let (shown, exit) = user.end().await;
        assert_eq!(exit, Exit::Code(7));
        assert!(shown == [vec![0; 50000], b"last".into()].concat());
        assert!(!user.is_busy());
    }
}

#[tokio::test]
async fn a_shell_that_was_killed_ends_with_the_signal() {
    let mut user = User::at_the_prompt().await;
    user.enters("kill -9 $$").await;
    assert_eq!(user.end().await, (vec![], Exit::Signal(9)));
}

#[tokio::test]
async fn the_end_is_told_while_a_background_program_holds_the_terminal() {
    let mut user = User::at_the_prompt().await;
    user.enters("sleep 1000 & echo $! started").await;
    let shown = user.until(" started").await;
    let program = shown.lines().last().unwrap().to_owned();
    user.until(PROMPT).await;
    user.enters("exit 3").await;
    assert_eq!(user.end().await.1, Exit::Code(3));
    assert!(runs(&program));
    user.closes().await;
    assert!(!runs(&program));
}

#[tokio::test]
async fn the_end_is_told_while_a_background_program_prints_on_and_on() {
    let mut user = User::at_the_prompt().await;
    user.enters("cat /dev/zero & echo $$ $! started; exec sh -c 'exit 3'")
        .await;
    let shown = user.until(" started").await.replace('\0', "");
    let pids = shown.lines().last().unwrap();
    let (shell, program) = pids.split_once(' ').unwrap();
    wait_while(|| runs(shell));
    let mut shown = 0;
    let exit = loop {
        wait_while(|| state(program) == Some('R'));
        match timeout(HANGS, user.output.next()).await.unwrap().unwrap() {
            Some(Shown::Bytes(bytes)) => shown += bytes.len(),
            Some(Shown::End(exit)) => break exit,
            None => panic!("no end"),
        }
        assert!(shown < 10 * MB, "the end does not come");
    };
    assert_eq!(exit, Exit::Code(3));
    user.closes().await;
}

#[tokio::test]
async fn a_shell_that_lets_go_of_its_terminal_can_come_back_to_it() {
    let mut user = User::at_the_prompt().await;
    let [away, back] = ["away", "back"].map(|name| user.folder.path().join(name));
    let line = "exec sh -c 'exec </dev/null >/dev/null 2>&1; : >away; \
                while [ ! -e back ]; do :; done; \
                head -c 500000 /dev/zero >/dev/tty; exit 3'";
    user.enters(line).await;
    let comes_back = async {
        while !away.exists() {
            yield_now().await;
        }
        for _ in 0..1000 {
            yield_now().await;
        }
        std::fs::write(back, "").unwrap();
    };
    let ((shown, exit), ()) = tokio::join!(user.end(), comes_back);
    assert_eq!((shown.len(), exit), (500_000, Exit::Code(3)));
}

#[tokio::test]
async fn closing_ends_what_ignores_the_hangup() {
    let mut user = User::at_the_prompt().await;
    let program = "sh -c 'trap \"echo hung up\" HUP; sleep 1000 & \
                   echo $PPID $$ $! started; while :; do sleep 1000 & wait; done'";
    user.enters(program).await;
    let shown = user.until(" started").await;
    let pids: Vec<_> = shown.split_whitespace().collect();
    assert_eq!(pids.len(), 3);
    assert!(pids.iter().all(|pid| runs(pid)));
    user.closes().await;
    assert!(!pids.iter().any(|pid| runs(pid)));
    let (shown, _) = user.end().await;
    assert!(String::from_utf8_lossy(&shown).contains("hung up"));
    user.closes().await;
}

#[tokio::test]
async fn closing_lets_a_stopped_program_put_its_things_away() {
    let mut user = User::at_the_prompt().await;
    let program = "sh -c 'trap \"echo put away; exit\" HUP TERM; echo $$ started; \
                   while :; do sleep 1000 & wait; done'";
    user.enters(program).await;
    let program = user.until(" started").await;
    user.types(CTRL_Z).await;
    user.until(PROMPT).await;
    user.closes().await;
    assert!(!runs(&program));
    let (shown, _) = user.end().await;
    assert!(String::from_utf8_lossy(&shown).contains("put away"));
}

#[tokio::test]
async fn a_shell_is_asked_and_closed_also_where_processes_cannot_be_read() {
    let mut user = User::at_the_prompt().await;
    forbid_this_thread_to_read_below_proc();
    assert!(!user.is_busy());
    let program = "sh -c 'trap \"echo put away; exit\" HUP TERM; echo started; \
                   while :; do sleep 1000 & wait; done'";
    user.enters(program).await;
    user.until("started").await;
    assert!(user.is_busy());
    user.types(CTRL_Z).await;
    user.until(PROMPT).await;
    assert!(user.is_busy());
    user.closes().await;
    let (shown, _) = user.end().await;
    assert!(String::from_utf8_lossy(&shown).contains("put away"));
}

#[tokio::test]
async fn a_shell_nobody_holds_any_more_is_gone() {
    let mut user = User::at_the_prompt().await;
    let shell = user.runs("echo $$").await;
    let folder = PathBuf::from(format!("/proc/{}", shell.trim()));
    assert!(folder.exists());
    drop(user);
    assert!(!folder.exists());
}

#[tokio::test]
async fn a_program_gets_no_descriptor_but_its_terminal() {
    let _other = User::at_the_prompt().await;
    let mut user = User::at_the_prompt().await;
    let shown = user.runs("ls -1 /proc/self/fd").await;
    assert_eq!(shown, "0\r\n1\r\n2\r\n3\r\n");
}

#[tokio::test]
async fn a_program_gets_no_descriptor_that_we_were_started_with() {
    let inherited = File::open("/dev/null").unwrap();
    fcntl_setfd(&inherited, FdFlags::empty()).unwrap();
    let mut user = User::at_the_prompt().await;
    let shown = user.runs("ls -1 /proc/self/fd").await;
    assert_eq!(shown, "0\r\n1\r\n2\r\n3\r\n");
}

#[tokio::test]
async fn a_program_ignores_and_blocks_no_signal() {
    // SAFETY: no handler is set, and no other test uses these two signals.
    unsafe {
        libc::signal(libc::SIGUSR1, libc::SIG_IGN);
        let mut blocked = std::mem::zeroed();
        libc::sigemptyset(&raw mut blocked);
        libc::sigaddset(&raw mut blocked, libc::SIGUSR2);
        libc::pthread_sigmask(libc::SIG_BLOCK, &raw const blocked, std::ptr::null_mut());
    }
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("signals");
    let script = "#!/usr/bin/env -S grep -hE ^Sig(Blk|Ign) /proc/self/status\n";
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, Permissions::from_mode(0o700)).unwrap();
    let start = Start {
        program,
        ..start(&folder)
    };
    let (shown, _) = User::opens(folder, &start).end().await;
    let none = "0".repeat(16);
    let expected = format!("SigBlk:\t{none}\r\nSigIgn:\t{none}\r\n");
    assert_eq!(String::from_utf8(shown).unwrap(), expected);
}

#[tokio::test]
async fn a_shell_is_busy_with_a_program_in_front_or_a_stopped_one() {
    let mut user = User::at_the_prompt().await;
    assert!(!user.is_busy());
    let program = "sh -c 'echo started; exec sleep 1000'";
    user.enters(program).await;
    user.until("started").await;
    assert!(user.is_busy());
    user.types(CTRL_C).await;
    user.until(PROMPT).await;
    assert!(!user.is_busy());
    user.enters(program).await;
    user.until("started").await;
    user.types(CTRL_Z).await;
    user.until(PROMPT).await;
    assert!(user.is_busy());
    user.runs("kill -9 %1; wait").await;
    assert!(!user.is_busy());
    user.runs("sleep 1000 &").await;
    assert!(!user.is_busy());
    user.closes().await;
}

#[test]
fn debug_tells_only_how_much_was_shown() {
    let shown = [Shown::Bytes(b"secret".into()), Shown::End(Exit::Code(7))];
    assert_eq!(format!("{shown:?}"), "[Bytes(6 bytes), End(Code(7))]");
}
