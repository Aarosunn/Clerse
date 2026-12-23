//! One real run (CLAUDE.md "Hard rules": real `claude` usage is capped at $50 in total, and every
//! run is logged in `docs/status/cost-ledger.csv`). [`RealRun::start`] is the first line of every
//! real test:
//! - Without `CLERSE_REAL=1` it prints a skip line and returns `None`: nothing is spawned.
//! - It resolves the official `claude` (an absolute path on `PATH`) and writes the run's wrapper,
//!   [`RealRun::claude_bin`] (for `Config::claude_bin`), which runs `dev/scripts/real/claude-capped.sh`:
//!   each process gets `--max-budget-usd PROCESS_CAP`, the run may start at most `max_processes`,
//!   and each process's stdout is kept in the run's dir. The daemon spawns the wrapper, so the
//!   daemon's env scrub covers it; this module never spawns `claude` itself. A `global/claude_bin`
//!   setting would bypass the wrapper: `client::run_daemon` checks it is unset and
//!   `Client::call` refuses to set it.
//! - It locks the ledger for the whole run (real runs go one at a time, so the budget check cannot
//!   race another run), refuses a ledger that is missing, malformed or not newline-terminated
//!   (never read as $0), and refuses the run if spent + its reserve (`PROCESS_CAP` ×
//!   `max_processes`) could pass [`CAP`].
//! - It appends a provisional row charging the whole reserve, so a run killed outright (SIGKILL,
//!   OOM, a cap-run timeout) is still counted. [`RealRun::record`] (or `Drop`, when the test
//!   panicked first) replaces that row with the real spend: it truncates the ledger to its length
//!   before the provisional row, then appends. The run has held the lock since it wrote that row,
//!   so it is still the last line; it is the only line ever rewritten.
//! - The real spend comes from the kept stdout, not from the daemon's nodes (a btw stores no cost,
//!   a turn's cost is clamped at 0): see [`process_cost`]. A process started with `--resume`
//!   reports its source session's total too, so a fork is counted high, never low. A run that
//!   started no process leaves no row.

use serde_json::Value;
use std::ffi::OsString;
use std::fmt;
use std::fs::{File, OpenOptions, Permissions, TryLockError};
use std::io::{Read, Seek, Write};
use std::mem::MaybeUninit;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Total real-tier spend ever allowed (owner, 2026-12-07).
pub const CAP: Usd = Usd::dollars(50);
/// `--max-budget-usd` for each `claude` process of a real run. A one-turn Haiku run costs a cent.
pub const PROCESS_CAP: Usd = Usd::dollars(1);
/// Model for real runs unless `CLERSE_REAL_MODEL` names another.
pub const DEFAULT_MODEL: &str = "haiku";
/// First line of the ledger.
const HEADER: &str = "date,test,model,total_cost_usd";

/// A dollar amount in whole micro-dollars, so ledger sums and the cap comparison are exact (ten
/// f64 rows of 0.1 add up to 0.9999999999999999).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Usd(u64);

impl Usd {
    pub const fn dollars(d: u64) -> Usd {
        Usd(d * 1_000_000)
    }

    /// A cost as the CLI reports it (`total_cost_usd`), rounded to the nearest micro-dollar.
    pub fn from_f64(usd: f64) -> Result<Usd, String> {
        if usd.is_finite() && usd >= 0.0 {
            Ok(Usd((usd * 1e6).round() as u64))
        } else {
            Err(format!("`{usd}` is not a cost"))
        }
    }

    /// A ledger cost field: decimal digits with at most one `.` between digits (`2`, `0.012346`).
    fn parse(field: &str) -> Result<Usd, String> {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let plain = match field.split_once('.') {
            Some((whole, fraction)) => digits(whole) && digits(fraction),
            None => digits(field),
        };
        if !plain {
            return Err(format!(
                "cost `{field}` is not a plain decimal like 0.012346"
            ));
        }
        field
            .parse::<f64>()
            .map_err(|e| format!("cost `{field}`: {e}"))
            .and_then(Usd::from_f64)
    }

    fn saturating_add(self, other: Usd) -> Usd {
        Usd(self.0.saturating_add(other.0))
    }
}

impl fmt::Display for Usd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:06}", self.0 / 1_000_000, self.0 % 1_000_000)
    }
}

/// The most a run that may start `max_processes` processes can spend.
pub fn reserve(max_processes: u32) -> Usd {
    Usd(PROCESS_CAP.0.saturating_mul(u64::from(max_processes)))
}

/// `docs/status/cost-ledger.csv`, tracked in git.
fn ledger_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/status/cost-ledger.csv")
}

/// `dev/scripts/real/claude-capped.sh`, the body of every run's wrapper.
fn capped_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dev/scripts/real/claude-capped.sh")
}

/// What a ledger's text says was spent. An error, never a silent $0, for an empty ledger, a last
/// line without its newline (the next row would join it), a wrong first line, or a malformed row
/// (named by its line number). Blank lines carry no cost.
pub fn spent(ledger: &str) -> Result<Usd, String> {
    if ledger.is_empty() {
        return Err(format!(
            "the ledger is empty; its first line must be `{HEADER}`"
        ));
    }
    if !ledger.ends_with('\n') {
        return Err(
            "the ledger's last line has no newline; a row appended now would join it".into(),
        );
    }
    let mut lines = ledger.lines();
    match lines.next() {
        Some(HEADER) => {}
        first => {
            return Err(format!(
                "the ledger starts with `{}`, not `{HEADER}`",
                first.unwrap_or_default()
            ));
        }
    }
    let mut total = Usd(0);
    for (i, line) in lines.enumerate() {
        if line.is_empty() {
            continue;
        }
        let cost = row_cost(line).map_err(|e| format!("ledger line {}: {e}: `{line}`", i + 2))?;
        total = total.saturating_add(cost);
    }
    Ok(total)
}

fn row_cost(line: &str) -> Result<Usd, String> {
    let fields: Vec<&str> = line.split(',').collect();
    let [date, test, model, cost] = fields[..] else {
        return Err(format!("{} fields, expected 4", fields.len()));
    };
    if [date, test, model].contains(&"") {
        return Err("an empty field".to_owned());
    }
    Usd::parse(cost)
}

/// The $50 stop: a run starts only if, after spending its whole reserve, the total is within the cap.
pub fn check_budget(spent: Usd, reserve: Usd, cap: Usd) -> Result<(), String> {
    if spent.saturating_add(reserve) <= cap {
        return Ok(());
    }
    Err(format!(
        "real tier refused: the ledger shows ${spent} spent and this run may cost up to ${reserve}, \
         which could pass the ${cap} cap (docs/status/cost-ledger.csv)"
    ))
}

/// One ledger line, `\n`-terminated. Fields are written as they are: see [`plain_field`].
pub fn format_row(date: &str, test: &str, model: &str, cost: Usd) -> Result<String, String> {
    plain_field("date", date)?;
    plain_field("test", test)?;
    plain_field("model", model)?;
    Ok(format!("{date},{test},{model},{cost}\n"))
}

/// A field that would need CSV quoting (comma, quote, line break), or an empty one, is refused
/// rather than escaped: the ledger stays readable by `awk -F,` and by `dev/scripts/lib/realrun.py`.
fn plain_field(name: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.contains([',', '"', '\n', '\r']) {
        return Err(format!(
            "ledger {name} {value:?} is empty or has a comma, quote or line break"
        ));
    }
    Ok(())
}

/// What one `claude` process spent, read from its kept stdout.
#[derive(Debug, PartialEq)]
pub struct ProcessCost {
    pub usd: Usd,
    /// Its last turn ended with a `result` carrying `total_cost_usd`, and no turn started after.
    pub settled: bool,
}

/// One process's spend from its stdout (`claude-<n>.ndjson`): the last `result`'s
/// `total_cost_usd` (cumulative for the process's session) when no turn started after it.
/// Otherwise (a turn in flight, a kill, no result at all) the most the CLI let the process spend,
/// `cap`, or its last reported total if higher. A turn starts with `system:init` and streams
/// `stream_event`/`assistant`/`user` lines (`dev/fixtures/claude/multiturn.ndjson`); control answers and
/// other notices after a `result` are not a turn. A `conversation_reset` (`/clear`) starts a new
/// session in the same process whose totals start again from 0
/// (`dev/fixtures/claude/session_clear.ndjson`): the last total before it is banked and added. Lines
/// that are not JSON (cut off by a kill) are skipped. `process_cost` in `dev/scripts/lib/realrun.py`
/// applies the same rules (this one is the reference).
pub fn process_cost(stdout: &str, cap: Usd) -> ProcessCost {
    // What the sessions this process cleared away spent.
    let mut banked = Usd(0);
    let mut last_total = None;
    let mut settled = false;
    for line in stdout.lines() {
        let Ok(m) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match m["type"].as_str() {
            Some("result") => match m["total_cost_usd"].as_f64().map(Usd::from_f64) {
                Some(Ok(total)) => {
                    last_total = Some(total);
                    settled = true;
                }
                _ => settled = false,
            },
            Some("conversation_reset") => {
                banked = banked.saturating_add(last_total.take().unwrap_or_default());
            }
            Some("stream_event" | "assistant" | "user") => settled = false,
            Some("system") if m["subtype"] == "init" => settled = false,
            _ => {}
        }
    }
    match last_total {
        Some(total) if settled => ProcessCost {
            usd: banked.saturating_add(total),
            settled: true,
        },
        _ => ProcessCost {
            usd: banked.saturating_add(cap.max(last_total.unwrap_or_default())),
            settled: false,
        },
    }
}

/// What a whole run spent: every `claude-<n>.ndjson` in its dir.
#[derive(Debug, Default, PartialEq)]
pub struct RunSpend {
    pub usd: Usd,
    pub processes: usize,
    pub unsettled: usize,
}

fn run_spend(dir: &Path, cap: Usd) -> Result<RunSpend, String> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    let mut spend = RunSpend::default();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot list {}: {e}", dir.display()))?
            .path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !(name.starts_with("claude-") && name.ends_with(".ndjson")) {
            continue;
        }
        let bytes =
            std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let cost = process_cost(&String::from_utf8_lossy(&bytes), cap);
        spend.usd = spend.usd.saturating_add(cost.usd);
        spend.processes += 1;
        spend.unsettled += usize::from(!cost.settled);
    }
    Ok(spend)
}

/// Local wall-clock time, ISO 8601 without an offset (`2026-12-08T03:14:15`), as `date +%FT%T`
/// prints it and `dev/scripts/lib/realrun.py` writes it. std has no time zones; `libc` is already ours.
fn local_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is after 1970")
        .as_secs();
    let t = libc::time_t::try_from(secs).expect("now fits in time_t");
    let mut tm = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: `localtime_r` only reads `t` and writes `tm`; a non-null return means it filled `tm`.
    // It reads `TZ` from the environment, which nothing in this test binary changes (no `set_var`).
    let tm = unsafe {
        if libc::localtime_r(&t, tm.as_mut_ptr()).is_null() {
            panic!("localtime_r failed");
        }
        tm.assume_init()
    };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

/// The gate: exactly `CLERSE_REAL=1`.
fn enabled(clerse_real: Option<&str>) -> bool {
    clerse_real == Some("1")
}

fn model_from(clerse_real_model: Option<String>) -> String {
    clerse_real_model
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| DEFAULT_MODEL.to_owned())
}

/// The first executable file called `name` in an absolute directory of `path` (a `PATH` value).
/// Relative entries are skipped: they would resolve against whatever the cwd is.
fn find_on_path(name: &str, path: Option<OsString>) -> Option<PathBuf> {
    std::env::split_paths(&path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// Quoted for `sh`: inside single quotes only `'` itself needs care.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The run's `claude`: hands the daemon's argv to `claude-capped.sh` with the run's limits.
fn wrapper_script(capped: &str, claude: &str, cap: Usd, max_processes: u32, dir: &str) -> String {
    format!(
        "#!/bin/sh\n# Real tier run wrapper (crates/clerse-daemon/tests/real/run.rs).\n\
         exec bash {} {} {cap} {max_processes} {} \"$@\"\n",
        sh_quote(capped),
        sh_quote(claude),
        sh_quote(dir)
    )
}

/// The ledger file, open for reading and appending, exclusively locked until dropped. The lock is
/// `flock(2)`, the same one `dev/scripts/lib/realrun.py` takes.
struct Ledger {
    file: File,
}

impl Ledger {
    /// Never creates the file: a missing ledger must not read as $0 spent.
    fn open_locked(path: &Path) -> Result<Ledger, String> {
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("cannot open the ledger {}: {e}", path.display()))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                eprintln!("real tier: waiting for another real run to finish (ledger lock)");
                file.lock()
                    .map_err(|e| format!("cannot lock the ledger: {e}"))?;
            }
            Err(TryLockError::Error(e)) => return Err(format!("cannot lock the ledger: {e}")),
        }
        Ok(Ledger { file })
    }

    fn read(&mut self) -> Result<String, String> {
        let mut text = String::new();
        self.file
            .rewind()
            .and_then(|()| self.file.read_to_string(&mut text))
            .map_err(|e| format!("cannot read the ledger: {e}"))?;
        Ok(text)
    }

    /// `O_APPEND`: the row lands at the end whatever the read position.
    fn append(&mut self, row: &str) -> Result<(), String> {
        self.file
            .write_all(row.as_bytes())
            .map_err(|e| format!("cannot write the ledger: {e}"))
    }

    /// Cuts the file back to `len` bytes: drops this run's provisional row (we hold the lock).
    fn truncate(&mut self, len: u64) -> Result<(), String> {
        self.file
            .set_len(len)
            .map_err(|e| format!("cannot truncate the ledger: {e}"))
    }
}

/// One real run: holds the ledger lock and its provisional row from [`start`](Self::start) until
/// [`record`](Self::record) (or `Drop`) writes the real row. Owns the run's dir.
pub struct RealRun {
    test: String,
    model: String,
    ledger: Ledger,
    /// The ledger's length before the provisional row.
    start_len: u64,
    dir: tempfile::TempDir,
    claude_bin: PathBuf,
    /// The real row was written (or attempted): `Drop` must not do it again.
    recorded: bool,
}

impl RealRun {
    /// `None`, after a skip line, unless `CLERSE_REAL=1`. Otherwise fails the test if there is no
    /// `claude` on `PATH`, the ledger is unusable, or this run could pass the cap. `max_processes`:
    /// the most `claude` processes the test starts (a spawn, a fork, a btw each start one; a turn
    /// that continues a live process does not).
    pub fn start(test: &str, max_processes: u32) -> Option<RealRun> {
        let model = model_from(std::env::var("CLERSE_REAL_MODEL").ok());
        RealRun::start_with(test, max_processes, &model)
    }

    /// [`start`](Self::start) on a given model rather than `CLERSE_REAL_MODEL`: for a test about
    /// one model (a `--model` alias capture). The ledger row names it.
    pub fn start_with(test: &str, max_processes: u32, model: &str) -> Option<RealRun> {
        if !enabled(std::env::var("CLERSE_REAL").ok().as_deref()) {
            eprintln!("skipped {test}: real tier, set CLERSE_REAL=1 to run it (spends quota)");
            return None;
        }
        let claude = find_on_path("claude", std::env::var_os("PATH"))
            .expect("real tier: no `claude` in an absolute PATH directory");
        let run = RealRun::open(test, max_processes, model, &ledger_path(), &claude);
        Some(run.unwrap_or_else(|e| panic!("{e}")))
    }

    /// [`start`](Self::start) past the gate, with the ledger and `claude` given (the tier's own
    /// tests pass a scratch ledger and a fake). Everything that can fail without spending is
    /// checked before the ledger is touched.
    pub fn open(
        test: &str,
        max_processes: u32,
        model: &str,
        ledger: &Path,
        claude: &Path,
    ) -> Result<RealRun, String> {
        plain_field("test", test)?;
        plain_field("model", model)?;
        if max_processes == 0 {
            return Err("a real run starts at least one process".into());
        }
        let claude = claude
            .to_str()
            .filter(|_| claude.is_absolute())
            .ok_or_else(|| {
                format!(
                    "claude must be an absolute UTF-8 path: {}",
                    claude.display()
                )
            })?;
        let dir = tempfile::Builder::new()
            .prefix("clerse-real-")
            .tempdir()
            .map_err(|e| format!("cannot create the run dir: {e}"))?;
        let dir_str = dir.path().to_str().ok_or("the run dir is not UTF-8")?;
        let capped = capped_script();
        let capped = capped.to_str().ok_or("the repo path is not UTF-8")?;
        let claude_bin = dir.path().join("claude");
        std::fs::write(
            &claude_bin,
            wrapper_script(capped, claude, PROCESS_CAP, max_processes, dir_str),
        )
        .and_then(|()| std::fs::set_permissions(&claude_bin, Permissions::from_mode(0o755)))
        .map_err(|e| format!("cannot write the run's wrapper: {e}"))?;

        let mut ledger = Ledger::open_locked(ledger)?;
        let text = ledger.read()?;
        let spent = spent(&text)?;
        let reserve = reserve(max_processes);
        check_budget(spent, reserve, CAP)?;
        let provisional = format!("{test} (running or killed; reserve charged)");
        ledger.append(&format_row(&local_now(), &provisional, model, reserve)?)?;
        eprintln!(
            "real tier: {test} on {model}, at most {max_processes} process(es); ${spent} of ${CAP} \
             spent before it, ${reserve} reserved"
        );
        Ok(RealRun {
            test: test.to_owned(),
            model: model.to_owned(),
            ledger,
            start_len: text.len() as u64,
            dir,
            claude_bin,
            recorded: false,
        })
    }

    /// The model this run is logged under; `client::run_daemon` sets it as `global/model`.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The run's dir: the wrapper, each process's `claude-<n>.ndjson`, and room for the daemon's
    /// socket and DB. Deleted when the run is dropped.
    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// The run's `claude` for `Config::claude_bin`.
    pub fn claude_bin(&self) -> &Path {
        &self.claude_bin
    }

    /// Ends the run: replaces its provisional row with what its processes spent (see the module
    /// doc) and releases the ledger. Stop the daemon first, so no process is still running, and
    /// call it before asserting. Fails the test if the ledger cannot be written.
    pub fn record(mut self) {
        self.finish().unwrap_or_else(|e| panic!("real tier: {e}"));
    }

    fn finish(&mut self) -> Result<(), String> {
        self.recorded = true;
        // Everything that can fail is done before the provisional row goes.
        let spend = run_spend(self.dir.path(), PROCESS_CAP)?;
        let row = (spend.processes > 0)
            .then(|| {
                let test = match spend.unsettled {
                    0 => self.test.clone(),
                    n => format!(
                        "{} ({n} of {} processes without a final result; cap charged)",
                        self.test, spend.processes
                    ),
                };
                format_row(&local_now(), &test, &self.model, spend.usd)
            })
            .transpose()?;
        self.ledger.truncate(self.start_len)?;
        match row {
            Some(row) => {
                self.ledger.append(&row)?;
                eprintln!("real tier: ledger row {}", row.trim_end());
            }
            None => eprintln!("real tier: {} started no claude process, no row", self.test),
        }
        Ok(())
    }
}

impl Drop for RealRun {
    /// The test ended (most likely panicked) before [`RealRun::record`]: record it now.
    fn drop(&mut self) {
        if self.recorded {
            return;
        }
        eprintln!(
            "real tier: {} ended before `record`; recording it now",
            self.test
        );
        // No panic here: this may run while a panic unwinds.
        if let Err(e) = self.finish() {
            eprintln!("real tier: {e}");
        }
    }
}

#[cfg(test)]
mod tests;
