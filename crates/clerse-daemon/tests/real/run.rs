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
mod tests {
    use super::*;

    const ROW: &str = "2026-12-08T01:02:03,some_test,haiku";

    fn micros(m: u64) -> Usd {
        Usd(m)
    }

    fn ledger_file(dir: &Path, text: &str) -> PathBuf {
        let path = dir.join("cost-ledger.csv");
        std::fs::write(&path, text).unwrap();
        path
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    fn result_line(total: f64) -> String {
        format!("{{\"type\":\"result\",\"subtype\":\"success\",\"total_cost_usd\":{total}}}\n")
    }

    const INIT: &str = "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s\"}\n";
    const DELTA: &str =
        "{\"type\":\"stream_event\",\"event\":{\"type\":\"content_block_delta\"}}\n";
    const CONTROL: &str =
        "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\"}}\n";

    /// A stand-in for the official binary: prints its argv on stderr and one `result` per call.
    fn fake_claude(dir: &Path, total: f64) -> PathBuf {
        let path = dir.join("fake-claude");
        let line = result_line(total);
        std::fs::write(
            &path,
            format!("#!/bin/sh\necho \"argv $*\" >&2\nprintf '%s' '{line}'\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// A run on a scratch ledger whose `claude` is never executed.
    fn open(path: &Path, test: &str, max_processes: u32) -> Result<RealRun, String> {
        RealRun::open(
            test,
            max_processes,
            "haiku",
            path,
            Path::new("/nonexistent/claude"),
        )
    }

    /// What a finished process leaves in the run's dir.
    fn captured(run: &RealRun, n: u32, stdout: &str) {
        std::fs::write(run.dir().join(format!("claude-{n}.ndjson")), stdout).unwrap();
    }

    // ---------- ledger text ----------

    #[test]
    fn a_ledger_with_only_its_header_has_spent_nothing() {
        assert_eq!(spent(&format!("{HEADER}\n")), Ok(Usd(0)));
    }

    #[test]
    fn the_ledger_sum_is_exact_to_the_micro_dollar() {
        // Ten rows of 0.1 drift in f64 (0.9999999999999999); micro-dollars do not.
        let rows: String = (0..10).map(|_| format!("{ROW},0.100000\n")).collect();
        let text = format!("{HEADER}\n{rows}{ROW},48.999999\n{ROW},0.000001\n");
        assert_eq!(spent(&text), Ok(Usd::dollars(50)));
    }

    #[test]
    fn ledger_costs_may_have_fewer_or_more_decimals() {
        let text = format!("{HEADER}\n{ROW},2\n{ROW},0.5\n{ROW},0.0123456\n");
        assert_eq!(
            spent(&text),
            Ok(micros(2_512_346)),
            "0.0123456 rounds to 0.012346"
        );
    }

    #[test]
    fn blank_lines_and_crlf_endings_carry_no_cost() {
        let text = format!("{HEADER}\r\n{ROW},1.5\r\n\r\n{ROW},0.25\n\n");
        assert_eq!(spent(&text), Ok(micros(1_750_000)));
    }

    #[test]
    fn an_empty_ledger_is_an_error_not_zero() {
        let e = spent("").unwrap_err();
        assert!(e.contains("empty"), "{e}");
    }

    #[test]
    fn a_ledger_whose_last_line_has_no_newline_is_an_error() {
        for text in [HEADER.to_owned(), format!("{HEADER}\n{ROW},0.5")] {
            let e = spent(&text).unwrap_err();
            assert!(e.contains("newline"), "{text:?}: {e}");
        }
    }

    #[test]
    fn a_ledger_without_its_header_is_an_error() {
        let e = spent(&format!("{ROW},1.0\n")).unwrap_err();
        assert!(e.contains(HEADER), "{e}");
        assert!(spent("date,test,model\n").is_err(), "a short header");
    }

    #[test]
    fn a_malformed_row_is_an_error_naming_its_line() {
        for bad in [
            "2026-12-08T01:02:03,some_test,0.5".to_owned(), // a field missing
            format!("{ROW},0.5,extra"),
            format!("{ROW},"),
            format!("{ROW},abc"),
            format!("{ROW},-0.5"),
            format!("{ROW},+0.5"),
            format!("{ROW},1.2.3"),
            format!("{ROW},.5"),
            format!("{ROW},5."),
            format!("{ROW},1e3"),
            format!("{ROW},NaN"),
            format!("{ROW},inf"),
            format!("{ROW}, 0.5"),
            ",some_test,haiku,0.5".to_owned(),
            "2026-12-08T01:02:03,,haiku,0.5".to_owned(),
            "2026-12-08T01:02:03,some_test,,0.5".to_owned(),
        ] {
            let text = format!("{HEADER}\n{ROW},0.1\n{bad}\n");
            let e = spent(&text).expect_err(&bad);
            assert!(e.contains("line 3"), "{bad}: {e}");
        }
    }

    // ---------- the $50 stop ----------

    #[test]
    fn a_run_may_start_when_its_reserve_ends_exactly_at_the_cap() {
        let spent = Usd::dollars(49);
        assert_eq!(
            check_budget(spent, Usd::dollars(1), Usd::dollars(50)),
            Ok(())
        );
        assert_eq!(
            check_budget(Usd(0), Usd::dollars(1), Usd::dollars(50)),
            Ok(())
        );
    }

    #[test]
    fn a_run_that_could_pass_the_cap_is_refused() {
        let spent = micros(49_000_001);
        let e = check_budget(spent, Usd::dollars(1), Usd::dollars(50)).unwrap_err();
        assert!(e.contains("49.000001"), "names what was spent: {e}");
        assert!(e.contains("50.000000"), "names the cap: {e}");
        assert!(check_budget(Usd::dollars(51), Usd(0), Usd::dollars(50)).is_err());
    }

    #[test]
    fn a_run_reserves_the_process_cap_for_each_process_it_may_start() {
        assert_eq!(PROCESS_CAP, Usd::dollars(1));
        assert_eq!(reserve(1), Usd::dollars(1));
        assert_eq!(reserve(3), Usd::dollars(3));
        assert_eq!(CAP, Usd::dollars(50));
        assert_eq!(DEFAULT_MODEL, "haiku");
    }

    // ---------- amounts and rows ----------

    #[test]
    fn reported_costs_round_to_the_micro_dollar() {
        assert_eq!(Usd::from_f64(0.1 + 0.2), Ok(micros(300_000)));
        assert_eq!(Usd::from_f64(0.0123456), Ok(micros(12_346)));
        assert_eq!(Usd::from_f64(0.0), Ok(Usd(0)));
        for bad in [-0.01, f64::NAN, f64::INFINITY] {
            assert!(Usd::from_f64(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn amounts_print_with_six_decimals() {
        assert_eq!(micros(12_346).to_string(), "0.012346");
        assert_eq!(Usd::dollars(50).to_string(), "50.000000");
        assert_eq!(Usd(0).to_string(), "0.000000");
    }

    #[test]
    fn a_row_is_one_plain_csv_line() {
        let row = format_row("2026-12-08T01:02:03", "a_test", "haiku", micros(12_346));
        assert_eq!(
            row,
            Ok("2026-12-08T01:02:03,a_test,haiku,0.012346\n".to_owned())
        );
        let line = row.unwrap();
        assert_eq!(
            spent(&format!("{HEADER}\n{line}")),
            Ok(micros(12_346)),
            "reads back"
        );
    }

    #[test]
    fn a_row_refuses_fields_that_would_need_csv_quoting() {
        for (date, test, model) in [
            ("d", "a,b", "haiku"),
            ("d", "a\"b", "haiku"),
            ("d", "a\nb", "haiku"),
            ("d", "a\rb", "haiku"),
            ("d", "t", "hai,ku"),
            ("d,x", "t", "haiku"),
            ("", "t", "haiku"),
            ("d", "", "haiku"),
            ("d", "t", ""),
        ] {
            assert!(
                format_row(date, test, model, Usd(0)).is_err(),
                "{test:?} {model:?}"
            );
        }
    }

    #[test]
    fn the_row_date_is_local_time_as_date_prints_it() {
        let date = || {
            let out = std::process::Command::new("date")
                .arg("+%FT%T")
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        let before = date();
        let now = local_now();
        let after = date();
        // Same format, so string order is time order: UTC on a non-UTC machine falls outside.
        assert_eq!(now.len(), 19, "{now}");
        assert!(
            before <= now && now <= after,
            "{before} <= {now} <= {after}"
        );
    }

    // ---------- what a process spent ----------

    #[test]
    fn a_finished_process_costs_its_last_reported_total() {
        let one_turn = format!("{INIT}{DELTA}{}", result_line(0.0123456));
        assert_eq!(
            process_cost(&one_turn, PROCESS_CAP),
            ProcessCost {
                usd: micros(12_346),
                settled: true
            }
        );
        // A live process's totals are cumulative: the last one is the process's spend. The
        // context answer after a result is not a turn.
        let two_turns = format!(
            "{one_turn}{CONTROL}{INIT}{DELTA}{}{CONTROL}",
            result_line(0.02)
        );
        assert_eq!(
            process_cost(&two_turns, PROCESS_CAP),
            ProcessCost {
                usd: micros(20_000),
                settled: true
            }
        );
    }

    const RESET: &str = "{\"type\":\"conversation_reset\",\"trigger\":\"clear\"}\n";

    #[test]
    fn a_clear_inside_a_process_keeps_the_spend_before_it() {
        // `/clear` starts a new session in the same process, and its totals start again from 0
        // (dev/fixtures/claude/session_clear.ndjson): the session before it is added, not lost.
        let stdout = format!(
            "{INIT}{DELTA}{}{RESET}{INIT}{}{INIT}{DELTA}{}",
            result_line(0.004),
            result_line(0.0),
            result_line(0.005)
        );
        assert_eq!(
            process_cost(&stdout, PROCESS_CAP),
            ProcessCost {
                usd: micros(9_000),
                settled: true
            }
        );
        // In flight after a clear: the cap on top of what the earlier session spent.
        let in_flight = format!("{INIT}{}{RESET}{INIT}{DELTA}", result_line(0.004));
        assert_eq!(
            process_cost(&in_flight, PROCESS_CAP),
            ProcessCost {
                usd: PROCESS_CAP.saturating_add(micros(4_000)),
                settled: false
            }
        );
    }

    #[test]
    fn the_recorded_clear_capture_costs_both_of_its_sessions() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../dev/fixtures/claude/session_clear.ndjson");
        // Its results: 0.00438981 (the first turn), 0 (`/clear`), 0.00441356 (the next turn);
        // each session's total rounds to the micro-dollar: 4390 + 4414.
        assert_eq!(
            process_cost(&read(&path), PROCESS_CAP),
            ProcessCost {
                usd: micros(8_804),
                settled: true
            }
        );
    }

    #[test]
    fn a_process_without_a_final_result_costs_the_cap() {
        let first = format!("{INIT}{DELTA}{}", result_line(0.02));
        for (stdout, why) in [
            (String::new(), "started, nothing printed"),
            (format!("{INIT}{DELTA}"), "killed mid-turn"),
            (format!("{first}{INIT}"), "a second turn started"),
            (format!("{first}{DELTA}"), "a second turn streaming"),
            (
                format!("{INIT}{{\"type\":\"result\",\"subtype\":\"error\"}}\n"),
                "a result without a total",
            ),
        ] {
            assert_eq!(
                process_cost(&stdout, PROCESS_CAP),
                ProcessCost {
                    usd: PROCESS_CAP,
                    settled: false
                },
                "{why}"
            );
        }
    }

    #[test]
    fn an_unsettled_process_with_a_higher_total_costs_that_total() {
        let stdout = format!("{INIT}{}{INIT}", result_line(1.5));
        assert_eq!(process_cost(&stdout, PROCESS_CAP).usd, micros(1_500_000));
    }

    #[test]
    fn a_line_cut_off_by_a_kill_is_skipped() {
        let stdout = format!("{INIT}{}{{\"type\":\"stream_ev", result_line(0.25));
        assert_eq!(
            process_cost(&stdout, PROCESS_CAP),
            ProcessCost {
                usd: micros(250_000),
                settled: true
            }
        );
    }

    // ---------- gate, model, PATH, wrapper ----------

    #[test]
    fn the_gate_opens_only_on_clerse_real_1() {
        assert!(enabled(Some("1")));
        for off in [
            None,
            Some(""),
            Some("0"),
            Some("true"),
            Some("yes"),
            Some(" 1"),
        ] {
            assert!(!enabled(off), "{off:?}");
        }
    }

    #[test]
    fn the_model_is_haiku_unless_overridden() {
        assert_eq!(model_from(None), "haiku");
        assert_eq!(model_from(Some(String::new())), "haiku");
        assert_eq!(model_from(Some("sonnet".into())), "sonnet");
    }

    #[test]
    fn claude_is_the_first_executable_in_an_absolute_path_dir() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            dir.path().join("a"),
            dir.path().join("b"),
            dir.path().join("c"),
        );
        for d in [&a, &b, &c] {
            std::fs::create_dir(d).unwrap();
        }
        std::fs::write(a.join("claude"), "not executable").unwrap();
        for d in [&b, &c] {
            fake_claude(d, 0.0);
            std::fs::rename(d.join("fake-claude"), d.join("claude")).unwrap();
        }
        let path = std::env::join_paths([&a, &b, &c]).unwrap();
        assert_eq!(find_on_path("claude", Some(path)), Some(b.join("claude")));
        assert_eq!(find_on_path("claude", Some(a.into_os_string())), None);
        assert_eq!(find_on_path("claude", None), None);
        let relative = std::env::join_paths([Path::new("rel"), &c]).unwrap();
        assert_eq!(
            find_on_path("claude", Some(relative)),
            Some(c.join("claude")),
            "a relative entry is skipped"
        );
    }

    #[test]
    fn the_run_wrapper_hands_its_argv_to_claude_capped() {
        let s = wrapper_script(
            "/r/dev/scripts/real/claude-capped.sh",
            "/b/claude",
            Usd::dollars(1),
            3,
            "/t/run",
        );
        assert!(s.starts_with("#!/bin/sh\n"), "{s}");
        assert!(
            s.ends_with(
                "\nexec bash '/r/dev/scripts/real/claude-capped.sh' '/b/claude' 1.000000 3 '/t/run' \"$@\"\n"
            ),
            "{s}"
        );
        let quoted = wrapper_script("/c.sh", "/tmp/it's/claude", Usd::dollars(1), 1, "/t");
        assert!(quoted.contains(r"'/tmp/it'\''s/claude'"), "{quoted}");
    }

    #[test]
    fn the_capped_wrapper_keeps_each_process_stdout_and_stops_at_the_max() {
        let scratch = tempfile::tempdir().unwrap();
        let ledger = ledger_file(scratch.path(), &format!("{HEADER}\n"));
        let claude = fake_claude(scratch.path(), 0.25);
        let run = RealRun::open("wrapped", 2, "haiku", &ledger, &claude).unwrap();
        let spawn = || {
            std::process::Command::new(run.claude_bin())
                .args(["-p", "--model", "haiku"])
                .output()
                .unwrap()
        };
        for n in 1..=2 {
            let out = spawn();
            assert!(out.status.success(), "{out:?}");
            let stdout = String::from_utf8(out.stdout).unwrap();
            assert_eq!(stdout, result_line(0.25), "stdout passes through");
            let argv = String::from_utf8(out.stderr).unwrap();
            assert_eq!(
                argv.trim(),
                "argv --max-budget-usd 1.000000 -p --model haiku"
            );
            let kept = std::fs::read_to_string(run.dir().join(format!("claude-{n}.ndjson")));
            assert_eq!(kept.unwrap(), stdout, "process {n}'s stdout is kept");
        }
        let third = spawn();
        assert!(!third.status.success(), "a third process is refused");
        assert!(
            String::from_utf8_lossy(&third.stderr).contains("at most 2"),
            "{third:?}"
        );
        run.record();
        let text = read(&ledger);
        assert!(text.ends_with(",wrapped,haiku,0.500000\n"), "{text}");
        assert_eq!(text.lines().count(), 2, "{text}");
    }

    // ---------- runs against a ledger file ----------

    #[test]
    fn a_started_run_has_its_reserve_on_the_ledger_until_it_is_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let path = ledger_file(dir.path(), &format!("{HEADER}\n{ROW},0.5\n"));
        let run = open(&path, "killed", 3).unwrap();
        let text = read(&path);
        assert!(
            text.contains(",killed (running or killed; reserve charged),haiku,3.000000\n"),
            "{text}"
        );
        assert_eq!(spent(&text), Ok(micros(3_500_000)));
        // SIGKILL runs no destructor: the provisional row is what the ledger keeps. (This leaks
        // the run's lock on a scratch ledger nobody else opens.)
        std::mem::forget(run);
        assert_eq!(read(&path), text);
    }

    #[test]
    fn a_recorded_run_replaces_its_reserve_row_with_what_it_spent() {
        let dir = tempfile::tempdir().unwrap();
        let before = format!("{HEADER}\n{ROW},0.5\n");
        let path = ledger_file(dir.path(), &before);
        let run = open(&path, "two_processes", 2).unwrap();
        captured(&run, 1, &format!("{INIT}{}", result_line(0.0123456)));
        captured(&run, 2, &format!("{INIT}{}", result_line(0.25)));
        run.record();
        let text = read(&path);
        let added = text.strip_prefix(&before).expect("earlier rows untouched");
        assert!(added.ends_with(",two_processes,haiku,0.262346\n"), "{text}");
        assert_eq!(added.lines().count(), 1, "{text}");
    }

    #[test]
    fn a_process_without_a_final_result_is_charged_the_cap_and_named() {
        let dir = tempfile::tempdir().unwrap();
        let path = ledger_file(dir.path(), &format!("{HEADER}\n"));
        let run = open(&path, "timed_out", 2).unwrap();
        captured(&run, 1, &format!("{INIT}{}", result_line(0.25)));
        captured(&run, 2, &format!("{INIT}{DELTA}"));
        run.record();
        let text = read(&path);
        assert!(
            text.ends_with(
                ",timed_out (1 of 2 processes without a final result; cap charged),haiku,1.250000\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_run_that_started_no_process_leaves_no_row() {
        let dir = tempfile::tempdir().unwrap();
        let before = format!("{HEADER}\n{ROW},0.5\n");
        let path = ledger_file(dir.path(), &before);
        open(&path, "nothing", 1).unwrap().record();
        assert_eq!(read(&path), before);
    }

    #[test]
    fn a_run_dropped_before_recording_is_recorded_from_its_captures() {
        let dir = tempfile::tempdir().unwrap();
        let path = ledger_file(dir.path(), &format!("{HEADER}\n"));
        let run = open(&path, "panicked", 1).unwrap();
        captured(&run, 1, &format!("{INIT}{}", result_line(0.125)));
        drop(run); // what unwinding does when the test panics before `record`
        let text = read(&path);
        assert!(text.ends_with(",panicked,haiku,0.125000\n"), "{text}");
        assert_eq!(text.lines().count(), 2, "{text}");
    }

    #[test]
    fn a_run_whose_reserve_could_pass_the_cap_is_refused_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let before = format!("{HEADER}\n{ROW},47.500000\n");
        let path = ledger_file(dir.path(), &before);
        let e = open(&path, "too_many", 3).err().unwrap();
        assert!(e.contains("47.500000") && e.contains("3.000000"), "{e}");
        assert_eq!(read(&path), before);
        open(&path, "fits", 2).unwrap().record();
        assert_eq!(read(&path), before, "2 processes fit: 47.5 + 2 <= 50");
    }

    #[test]
    fn a_run_on_a_broken_or_missing_ledger_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.csv");
        assert!(open(&missing, "t", 1).is_err());
        assert!(!missing.exists(), "a missing ledger is not created as $0");
        for broken in [
            format!("{HEADER}\n{ROW},oops\n"),
            format!("{HEADER}\n{ROW},0.5"),
        ] {
            let path = ledger_file(dir.path(), &broken);
            assert!(open(&path, "t", 1).is_err(), "{broken:?}");
            assert_eq!(read(&path), broken, "nothing appended");
        }
    }

    #[test]
    fn what_can_fail_without_spending_is_refused_before_the_ledger_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        let before = format!("{HEADER}\n");
        let path = ledger_file(dir.path(), &before);
        assert!(
            open(&path, "a,b", 1).is_err(),
            "a name the ledger cannot hold"
        );
        assert!(open(&path, "t", 0).is_err(), "no process");
        let relative = RealRun::open("t", 1, "haiku", &path, Path::new("bin/claude"));
        assert!(relative.is_err(), "a relative claude");
        assert_eq!(read(&path), before);
    }

    #[test]
    fn a_run_waits_for_the_one_before_it_and_sees_its_cost() {
        let dir = tempfile::tempdir().unwrap();
        let path = ledger_file(dir.path(), &format!("{HEADER}\n{ROW},48.500000\n"));
        let first = open(&path, "first", 1).unwrap();
        captured(&first, 1, &result_line(0.6));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            let path = &path;
            s.spawn(move || tx.send(open(path, "second", 1).err()).unwrap());
            let early = rx.recv_timeout(std::time::Duration::from_millis(300));
            assert!(
                early.is_err(),
                "the second run started while the first was running"
            );
            first.record(); // 49.1 spent: no room left for another $1 run
            let refused = rx.recv().unwrap().expect("the second run is refused");
            // Not 49.5 (the first's reserve row) nor 48.5: it read the ledger after the first's row.
            assert!(refused.contains("49.100000"), "{refused}");
        });
    }

    #[test]
    fn parallel_runs_each_write_one_whole_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = ledger_file(dir.path(), &format!("{HEADER}\n"));
        std::thread::scope(|s| {
            for i in 0..8 {
                let path = &path;
                s.spawn(move || {
                    let run = open(path, &format!("run_{i}"), 1).unwrap();
                    captured(&run, 1, &result_line(0.25));
                    run.record();
                });
            }
        });
        let text = read(&path);
        assert_eq!(spent(&text), Ok(Usd::dollars(2)), "{text}");
        assert_eq!(text.lines().count(), 9, "{text}");
        for i in 0..8 {
            assert_eq!(
                text.matches(&format!(",run_{i},haiku,0.250000\n")).count(),
                1,
                "{text}"
            );
        }
    }
}
