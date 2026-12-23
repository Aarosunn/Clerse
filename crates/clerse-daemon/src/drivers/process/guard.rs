//! A small process beside the daemon, `clerse-daemon guard`, that ends the CLIs if the daemon dies
//! without doing it (SIGKILL, out of memory, a crash). Most CLIs end by themselves when their input
//! closes; one that hangs would go on in the user's folder, and the next daemon has no hold on it.
//!
//! One for all CLIs, started with the first of them. It is told of every tree ([`KillTree`]) through its
//! stdin and sleeps otherwise. The end of that pipe is the daemon's death, whatever the cause: then it
//! ends what it knows and itself. A daemon that stops in the usual way has ended them all before, so
//! nothing is left to do.
//!
//! It has a process group of its own, so what ends the daemon's group leaves it alone. If it dies, the
//! next change of any tree starts another one, which is told of all of them.

use super::{KillTree, Proc};
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The daemon's program is the guard when this is its first argument ([`run`]).
pub const GUARD_ARG: &str = "guard";
/// How `ps` and `top` call it. Not as the daemon: `killall clerse-daemon` must not take it along.
const NAME: &str = "clerse-guard";
/// How long a CLI may take to end by itself once the daemon is dead.
const LIMIT: Duration = Duration::from_secs(2);

static GUARD: Mutex<Guard> = Mutex::new(Guard::new());

fn guard() -> MutexGuard<'static, Guard> {
    GUARD.lock().unwrap_or_else(|e| e.into_inner())
}

/// From now on the CLIs this process starts are guarded. `program`: the daemon's.
pub fn guard_with(program: PathBuf) {
    guard().who = Who::Program(program);
}

/// Says what is in the tree of `root` now; `ending`: we are about to stop and kill it. True: if this
/// process dies, somebody ends them.
pub(super) fn knows(root: Proc, others: &[Proc], ending: bool) -> bool {
    guard().knows(root, others, ending)
}

/// The tree is no more.
pub(super) fn gone(root: Proc) {
    guard().gone(root);
}

enum Who {
    Nobody,
    Program(PathBuf),
    /// This process is the guard, and nobody guards it.
    This,
}

/// The daemon's end of it.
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
            // Not heard: there is none, and the next one is not told of this tree.
            self.say(&line(GONE, root, &[]));
        }
    }

    fn say(&mut self, line: &str) -> bool {
        let stdin = self.process.as_mut().and_then(|p| p.stdin.as_mut());
        stdin.is_some_and(|to| to.write_all(line.as_bytes()).is_ok())
    }

    /// The first one, or one in place of one that died.
    fn start(&mut self) -> bool {
        if let Some(mut old) = self.process.take() {
            // It does not listen. Killed before its pipe closes, or it would end what we still run.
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

/// What the guard knows of a tree beside its root.
#[derive(Debug, Default, PartialEq)]
struct Known {
    others: Vec<Proc>,
    ending: bool,
}

/// Nothing that does not read as a whole counts.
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

/// `clerse-daemon guard`: listens until the daemon is gone, then ends what is left.
pub fn run() -> ExitCode {
    // Linux only; elsewhere it keeps the program's name.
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

/// As the daemon does it: a CLI may end by itself, since its input has closed too, and what is left is
/// killed. At once if the daemon was killing it: then some of it may be stopped.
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
    drop(left); // kills them
}

#[cfg(test)]
mod tests {
    use super::*;

    const AS_GUARD: &str = "CLERSE_TEST_AS_GUARD";

    /// The guard of unit tests, which have no `clerse-daemon`: this program, in the test below.
    pub(super) fn this_program() -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "drivers::process::guard::tests::a_line_says_a_tree",
        ]);
        cmd.env_clear().env(AS_GUARD, "1");
        cmd
    }

    /// Also the guard of all other tests.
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
        // Nothing of these is taken: 0, 1 and what is below are more than one process to `kill`.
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
