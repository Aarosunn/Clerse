//! One real run, against the $50 cap (CLAUDE.md "Hard rules").
//! - The ledger stays locked for the whole run, so no other run passes the same check.
//! - A row that charges the whole reserve is written first: a run that is killed is counted too.
//!   [`RealRun::record`], or `Drop`, puts the real spend in its place.
//! - The spend comes from each process's kept stdout ([`process_cost`]).
//!
//! `dev/scripts/lib/realrun.py` follows the same rules.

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
/// `--max-budget-usd` of each process.
pub const PROCESS_CAP: Usd = Usd::dollars(1);
/// Model for real runs unless `CLERSE_REAL_MODEL` names another.
pub const DEFAULT_MODEL: &str = "haiku";
const HEADER: &str = "date,test,model,total_cost_usd";

/// Whole micro-dollars: ten f64 rows of 0.1 add up to 0.9999999999999999.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Usd(u64);

impl Usd {
    pub const fn dollars(d: u64) -> Usd {
        Usd(d * 1_000_000)
    }

    pub fn from_f64(usd: f64) -> Result<Usd, String> {
        if usd.is_finite() && usd >= 0.0 {
            Ok(Usd((usd * 1e6).round() as u64))
        } else {
            Err(format!("`{usd}` is not a cost"))
        }
    }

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

pub fn reserve(max_processes: u32) -> Usd {
    Usd(PROCESS_CAP.0.saturating_mul(u64::from(max_processes)))
}

fn ledger_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/status/cost-ledger.csv")
}

fn capped_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dev/scripts/real/claude-capped.sh")
}

/// An error, never a silent $0, for a ledger that is empty, malformed or without its last newline.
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

pub fn check_budget(spent: Usd, reserve: Usd, cap: Usd) -> Result<(), String> {
    if spent.saturating_add(reserve) <= cap {
        return Ok(());
    }
    Err(format!(
        "real tier refused: the ledger shows ${spent} spent and this run may cost up to ${reserve}, \
         which could pass the ${cap} cap (docs/status/cost-ledger.csv)"
    ))
}

pub fn format_row(date: &str, test: &str, model: &str, cost: Usd) -> Result<String, String> {
    plain_field("date", date)?;
    plain_field("test", test)?;
    plain_field("model", model)?;
    Ok(format!("{date},{test},{model},{cost}\n"))
}

/// Refused, not escaped: `awk -F,` and `realrun.py` read the ledger too.
fn plain_field(name: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.contains([',', '"', '\n', '\r']) {
        return Err(format!(
            "ledger {name} {value:?} is empty or has a comma, quote or line break"
        ));
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
pub struct ProcessCost {
    pub usd: Usd,
    /// Its last turn ended with a `result` carrying `total_cost_usd`, and no turn started after.
    pub settled: bool,
}

/// The last `result`'s `total_cost_usd`, which counts up over a session. With a turn in flight or no result:
/// `cap`, or the last total if that is higher. `/clear` (`conversation_reset`) starts a session whose totals
/// begin at 0 (`session_clear.ndjson`), so the one before it is added.
pub fn process_cost(stdout: &str, cap: Usd) -> ProcessCost {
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

/// As `date +%FT%T`, which `realrun.py` writes too.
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

fn enabled(clerse_real: Option<&str>) -> bool {
    clerse_real == Some("1")
}

fn model_from(clerse_real_model: Option<String>) -> String {
    clerse_real_model
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| DEFAULT_MODEL.to_owned())
}

fn find_on_path(name: &str, path: Option<OsString>) -> Option<PathBuf> {
    std::env::split_paths(&path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

fn wrapper_script(capped: &str, claude: &str, cap: Usd, max_processes: u32, dir: &str) -> String {
    format!(
        "#!/bin/sh\n# Real tier run wrapper (crates/clerse-daemon/tests/real/run.rs).\n\
         exec bash {} {} {cap} {max_processes} {} \"$@\"\n",
        sh_quote(capped),
        sh_quote(claude),
        sh_quote(dir)
    )
}

/// Locked with `flock(2)` until dropped; `realrun.py` takes the same lock.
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

    fn append(&mut self, row: &str) -> Result<(), String> {
        self.file
            .write_all(row.as_bytes())
            .map_err(|e| format!("cannot write the ledger: {e}"))
    }

    fn truncate(&mut self, len: u64) -> Result<(), String> {
        self.file
            .set_len(len)
            .map_err(|e| format!("cannot truncate the ledger: {e}"))
    }
}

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
    /// `None` unless `CLERSE_REAL=1`. `max_processes`: a spawn, a fork and a btw start one each; a turn that
    /// continues a live process does not.
    pub fn start(test: &str, max_processes: u32) -> Option<RealRun> {
        let model = model_from(std::env::var("CLERSE_REAL_MODEL").ok());
        RealRun::start_with(test, max_processes, &model)
    }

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

    /// Past the gate. What can fail without spending is checked before the ledger is touched.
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

    pub fn model(&self) -> &str {
        &self.model
    }

    /// Deleted when the run is dropped.
    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    pub fn claude_bin(&self) -> &Path {
        &self.claude_bin
    }

    /// Stop the daemon first, so that no process still spends, and call it before asserting.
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
