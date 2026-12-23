//! `clerse-daemon guard`: a process beside the daemon that ends the CLIs if the daemon dies without
//! doing it. It is told of every [`KillTree`] through its stdin; the end of that pipe is the
//! daemon's death.

use super::{KillTree, Proc};
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The daemon's program is the guard when this is its first argument ([`run`]).
pub const GUARD_ARG: &str = "guard";
/// Not the daemon's: `killall clerse-daemon` must not take it along.
const NAME: &str = "clerse-guard";
const LIMIT: Duration = Duration::from_secs(2);

static GUARD: Mutex<Guard> = Mutex::new(Guard::new());

fn guard() -> MutexGuard<'static, Guard> {
    GUARD.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn guard_with(program: PathBuf) {
    guard().who = Who::Program(program);
}

/// `ending`: we are about to stop and kill the tree. True: if this process dies, somebody ends it.
pub(super) fn knows(root: Proc, others: &[Proc], ending: bool) -> bool {
    guard().knows(root, others, ending)
}

pub(super) fn gone(root: Proc) {
    guard().gone(root);
}

enum Who {
    Nobody,
    Program(PathBuf),
    /// This process is the guard.
    This,
}

pub(super) struct Guard {
    who: Who,
    process: Option<Child>,
    /// The last line about each tree, for a guard that has to start anew.
    trees: BTreeMap<Proc, String>,
}

impl Guard {
    pub(super) const fn new() -> Self {
        Self {
            who: Who::Nobody,
            process: None,
            trees: BTreeMap::new(),
        }
    }

    pub(super) fn knows(&mut self, root: Proc, others: &[Proc], ending: bool) -> bool {
        if matches!(self.who, Who::This) {
            return true;
        }
        let line = line(if ending { END } else { TREE }, root, others);
        let said = self.say(&line);
        self.trees.insert(root, line);
        said || self.start()
    }

    fn gone(&mut self, root: Proc) {
        if self.trees.remove(&root).is_some() {
            self.say(&line(GONE, root, &[]));
        }
    }

    fn say(&mut self, line: &str) -> bool {
        let stdin = self.process.as_mut().and_then(|p| p.stdin.as_mut());
        stdin.is_some_and(|to| to.write_all(line.as_bytes()).is_ok())
    }

    fn start(&mut self) -> bool {
        if let Some(mut old) = self.process.take() {
            // Killed before its pipe closes: that would tell it that the daemon is dead.
            let _ = old.kill();
            let _ = old.wait();
        }
        let Some(mut cmd) = self.command() else {
            return false;
        };
        cmd.current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        match cmd.spawn() {
            Ok(child) => self.process = Some(child),
            Err(e) => {
                eprintln!("clerse-daemon: warn: a CLI that hangs would outlive a crash: {e}");
                return false;
            }
        }
        let all: String = self.trees.values().map(String::as_str).collect();
        self.say(&all)
    }

    #[cfg(test)]
    pub(super) fn dies(&mut self) {
        let process = self.process.as_mut().unwrap();
        process.kill().unwrap();
        process.wait().unwrap();
    }

    fn command(&self) -> Option<Command> {
        match &self.who {
            Who::Program(program) => {
                let mut cmd = Command::new(program);
                cmd.arg(GUARD_ARG).env_clear();
                Some(cmd)
            }
            #[cfg(test)]
            Who::Nobody => Some(tests::this_program()),
            #[cfg(not(test))]
            Who::Nobody => None,
            Who::This => None,
        }
    }
}

const TREE: &str = "tree";
const END: &str = "end";
const GONE: &str = "gone";

/// `word pid/start pid/start …`, the root first. Without a start where it is not known.
fn line(word: &str, root: Proc, others: &[Proc]) -> String {
    let mut line = word.to_owned();
    for p in std::iter::once(&root).chain(others) {
        let start = p.started.map(|t| t.to_string()).unwrap_or_default();
        line += &format!(" {}/{start}", p.pid);
    }
    line + "\n"
}

#[derive(Debug, Default, PartialEq)]
struct Known {
    others: Vec<Proc>,
    ending: bool,
}

fn hear(trees: &mut BTreeMap<Proc, Known>, line: &str) {
    let proc = |word: &str| {
        let (pid, start) = word.split_once('/')?;
        let started = match start {
            "" => None,
            start => Some(start.parse().ok()?),
        };
        let pid = pid.parse().ok().filter(|pid| *pid > 1)?;
        Some(Proc { pid, started })
    };
    let mut words = line.split(' ');
    let word = words.next();
    let Some(procs) = words.map(proc).collect::<Option<Vec<_>>>() else {
        return;
    };
    let Some((root, others)) = procs.split_first() else {
        return;
    };
    match word {
        Some(GONE) => {
            trees.remove(root);
        }
        Some(word @ (TREE | END)) => {
            let known = Known {
                others: others.to_vec(),
                ending: word == END,
            };
            trees.insert(*root, known);
        }
        _ => {}
    }
}

pub fn run() -> ExitCode {
    let _ = std::fs::write("/proc/self/comm", NAME);
    guard().who = Who::This;
    let mut trees = BTreeMap::new();
    let mut from = std::io::stdin().lock();
    let mut line = String::new();
    // A line without its end: the daemon died while it wrote.
    while from.read_line(&mut line).is_ok() && line.ends_with('\n') {
        hear(&mut trees, line.trim_end());
        line.clear();
    }
    end(trees);
    ExitCode::SUCCESS
}

/// A CLI may end by itself, since its input has closed too. Not one that the daemon was killing:
/// some of it may be stopped.
fn end(trees: BTreeMap<Proc, Known>) {
    let mut left = vec![];
    for (root, Known { others, ending }) in trees {
        let mut tree = KillTree::of(root, others);
        if !ending {
            tree.note();
            left.push(tree);
        }
    }
    let until = Instant::now() + LIMIT;
    while Instant::now() < until && left.iter().any(KillTree::may_run) {
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(left);
}

#[cfg(test)]
mod tests {
    use super::*;

    const AS_GUARD: &str = "CLERSE_TEST_AS_GUARD";

    pub(super) fn this_program() -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "drivers::process::guard::tests::a_line_says_a_tree",
        ]);
        cmd.env_clear().env(AS_GUARD, "1");
        cmd
    }

    #[test]
    fn a_line_says_a_tree() {
        if std::env::var_os(AS_GUARD).is_some() {
            let _ = run();
            return;
        }
        let proc = |pid, started| Proc { pid, started };
        let (one, two) = (proc(7, Some(70)), proc(8, None));
        let mut trees = BTreeMap::new();
        hear(&mut trees, line(TREE, one, &[two]).trim_end());
        hear(&mut trees, line(TREE, two, &[]).trim_end());
        hear(&mut trees, line(END, one, &[two, one]).trim_end());
        // 0, 1 and what is below are more than one process to `kill`.
        for wrong in [
            "",
            "tree",
            "tree 9",
            "tree 9/x",
            "tree 9/1 -1/5",
            "end 1/1",
            "other 9/1",
        ] {
            hear(&mut trees, wrong);
        }
        let all = Known {
            others: vec![two, one],
            ending: true,
        };
        assert_eq!(trees, [(one, all), (two, Known::default())].into());
        hear(&mut trees, line(GONE, one, &[]).trim_end());
        assert_eq!(trees.into_keys().collect::<Vec<_>>(), [two]);
    }
}
