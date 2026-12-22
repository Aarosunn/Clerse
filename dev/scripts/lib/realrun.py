#!/usr/bin/env python3
"""The one script-side guard for every run that spends real Claude quota.

Same rules, same ledger format and same cost calculation as the Rust real tier
(crates/clerse-daemon/tests/real/run.rs, the reference; CLAUDE.md "Hard rules"):
  - CLERSE_REAL=1 must be set, or nothing starts;
  - the run holds a flock on docs/status/cost-ledger.csv from start to end (real runs go one at a time);
  - a missing, empty, malformed or not newline-terminated ledger refuses the run (never read as $0);
  - the run is refused when spent + its reserve (per-process cap x max processes) could pass $50;
  - a provisional row charging the whole reserve goes in first, so a run killed outright (SIGKILL, OOM)
    still counts; at exit it is replaced by the real spend, summed from each process's kept stdout
    (`process_cost`); a run that started no process leaves no row;
  - the run's `claude` is a wrapper (<run-dir>/claude) through dev/scripts/real/claude-capped.sh:
    --max-budget-usd per process, at most <max> processes, each one's stdout kept in <run-dir>.

Usage (scripts call it; see test/rows.sh, test/break.sh, real/e2e.sh, real/checks.py, real/cost.py):
  python3 realrun.py run --test NAME [--model M] [--cap USD] --max N --dir RUN_DIR [--claude PATH] -- CMD...
      runs CMD with CLERSE_REAL_RUN_DIR, CLERSE_REAL_CLAUDE_BIN (the wrapper), CLERSE_REAL_MODEL,
      CLERSE_REAL_CAP_USD and CLERSE_REAL_MAX_PROCESSES in its env, then records the spend.
  python3 realrun.py cost [--cap USD] FILE...    "<usd> <1 if settled, else 0>" per claude-<n>.ndjson
  python3 realrun.py spent [LEDGER]              dollars spent so far, or why the ledger is refused
  python3 realrun.py login                       the `account.update` params that keep the daemon of a real run
                                                 on this shell's login (CLAUDE_CONFIG_DIR); nothing if it is unset
`run --ledger PATH` points at another ledger (for testing the guard only; no script passes it).
Python scripts import this module: process_cost, runs_dir, ensure_guarded, own_login.
"""

from __future__ import annotations

import argparse
import fcntl
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[3]
HEADER = "date,test,model,total_cost_usd"
CAP_MICROS = 50_000_000  # total real-tier spend ever allowed (CLAUDE.md)
DEFAULT_PROCESS_CAP = 1.0
DEFAULT_MODEL = "haiku"
LEDGER_REL = "docs/status/cost-ledger.csv"


class RefusedError(Exception):
    """A real run that must not start (or a ledger that cannot be trusted)."""


def micros(usd: float) -> int:
    """Dollars to whole micro-dollars, rounded half away from zero (Rust `f64::round`)."""
    return int(usd * 1e6 + 0.5)


def fmt(m: int) -> str:
    return f"{m // 1_000_000}.{m % 1_000_000:06d}"


def ledger_path() -> Path:
    return REPO_ROOT / LEDGER_REL


def runs_dir() -> Path:
    """`.runs/` (gitignored: wrappers and outputs) exists only in the main checkout, so a linked worktree
    finds it through the git common dir. CLERSE_RUNS_DIR overrides."""
    env = os.environ.get("CLERSE_RUNS_DIR")
    if env:
        return Path(env)
    try:
        common = subprocess.run(
            ["git", "-C", str(REPO_ROOT), "rev-parse", "--path-format=absolute", "--git-common-dir"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        if common:
            return Path(common).parent / ".runs"
    except (OSError, subprocess.CalledProcessError):
        pass
    return REPO_ROOT / ".runs"


def find_claude(explicit: str | None) -> Path:
    """The official binary the wrapper runs: --claude, CLERSE_REAL_CLAUDE, the second account's wrapper
    (.runs/bin/c2-claude) when it exists, else `claude` on PATH. Always absolute."""
    cands: list[str | None] = [explicit, os.environ.get("CLERSE_REAL_CLAUDE")]
    c2 = runs_dir() / "bin/c2-claude"
    if c2.is_file() and os.access(c2, os.X_OK):
        cands.append(str(c2))
    cands.append(shutil.which("claude"))
    for c in cands:
        if c:
            p = Path(c)
            if p.is_absolute() and p.is_file() and os.access(p, os.X_OK):
                return p
            raise RefusedError(f"claude must be an absolute path to an executable file, got '{c}'")
    raise RefusedError("no claude: pass --claude, set CLERSE_REAL_CLAUDE, or put claude on PATH")


def own_login() -> dict[str, object] | None:
    """The `account.update` that keeps a real run on the login of the shell that started it (`own_login` in
    client.rs). The daemon ignores an inherited CLAUDE_CONFIG_DIR (ADR 0025), so without this the run would
    spend on the CLI's default login. Only the path is handed on; nothing in the folder is read."""
    config_dir = os.environ.get("CLAUDE_CONFIG_DIR")
    return {"account_id": 1, "config_dir": config_dir} if config_dir else None


# ---- ledger text (the rules of `spent` in run.rs)

def _plain_field(name: str, value: str) -> None:
    if not value or any(c in value for c in ',"\n\r'):
        raise RefusedError(f"ledger {name} {value!r} is empty or has a comma, quote or line break")


def _cost_field(field: str) -> int:
    whole, dot, fraction = field.partition(".")
    plain = re.fullmatch(r"[0-9]+", whole) and (not dot or re.fullmatch(r"[0-9]+", fraction))
    if not plain:
        raise RefusedError(f"cost `{field}` is not a plain decimal like 0.012346")
    return micros(float(field))


def spent(text: str) -> int:
    """Micro-dollars the ledger says were spent. An error, never a silent $0, for an empty ledger, a last
    line without its newline, a wrong first line or a malformed row (named by its line number)."""
    if not text:
        raise RefusedError(f"the ledger is empty; its first line must be `{HEADER}`")
    if not text.endswith("\n"):
        raise RefusedError("the ledger's last line has no newline; a row appended now would join it")
    lines = [ln[:-1] if ln.endswith("\r") else ln for ln in text.split("\n")[:-1]]
    if lines[0] != HEADER:
        raise RefusedError(f"the ledger starts with `{lines[0]}`, not `{HEADER}`")
    total = 0
    for i, line in enumerate(lines[1:]):
        if not line:
            continue
        try:
            fields = line.split(",")
            if len(fields) != 4:
                raise RefusedError(f"{len(fields)} fields, expected 4")
            if "" in fields[:3]:
                raise RefusedError("an empty field")
            total += _cost_field(fields[3])
        except RefusedError as e:
            raise RefusedError(f"ledger line {i + 2}: {e}: `{line}`") from None
    return total


def check_budget(spent_m: int, reserve_m: int, cap_m: int = CAP_MICROS) -> None:
    if spent_m + reserve_m > cap_m:
        raise RefusedError(
            f"real tier refused: the ledger shows ${fmt(spent_m)} spent and this run may cost up to "
            f"${fmt(reserve_m)}, which could pass the ${fmt(cap_m)} cap ({LEDGER_REL})"
        )


def format_row(date: str, test: str, model: str, cost_m: int) -> str:
    for name, v in (("date", date), ("test", test), ("model", model)):
        _plain_field(name, v)
    return f"{date},{test},{model},{fmt(cost_m)}\n"


def local_now() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%S")


# ---- what a process spent (the rules of `process_cost` in run.rs)

def _reject_constant(name: str):
    raise ValueError(name)  # NaN / Infinity are not JSON (serde_json skips such a line too)


def process_cost(stdout: str, cap_m: int) -> tuple[int, bool]:
    """One process's spend in micro-dollars from its kept stdout (claude-<n>.ndjson), and whether it settled.
    The last `result`'s total_cost_usd (cumulative for the process's session) when no turn started after it.
    Otherwise (a turn in flight, a kill, no result at all) the cap, or the last reported total if higher.
    A turn starts with `system:init` and streams `stream_event`/`assistant`/`user` lines; control answers
    and other notices after a `result` are not a turn. A `conversation_reset` (/clear) starts a new session
    in the same process whose totals start again from 0: the last total before it is banked and added.
    Lines that are not JSON (cut off by a kill) are skipped. Each total is rounded to the micro-dollar
    before it is added."""
    banked = 0
    last_total: int | None = None
    settled = False
    for line in stdout.split("\n"):
        try:
            m = json.loads(line, parse_constant=_reject_constant)
        except ValueError:
            continue
        if not isinstance(m, dict):
            continue
        t = m.get("type")
        if t == "result":
            c = m.get("total_cost_usd")
            try:
                ok = isinstance(c, (int, float)) and not isinstance(c, bool) and 0 <= c < float("inf")
                total = micros(float(c)) if ok else 0
            except OverflowError:
                ok = False
            if ok:
                last_total = total
                settled = True
            else:
                settled = False
        elif t == "conversation_reset":
            banked += last_total or 0
            last_total = None
        elif t in ("stream_event", "assistant", "user") or (t == "system" and m.get("subtype") == "init"):
            settled = False
    if last_total is not None and settled:
        return banked + last_total, True
    return banked + max(cap_m, last_total or 0), False


@dataclass
class RunSpend:
    usd: int = 0
    processes: int = 0
    unsettled: int = 0


def run_spend(run_dir: Path, cap_m: int) -> RunSpend:
    """What a whole run spent: every claude-<n>.ndjson in its dir."""
    spend = RunSpend()
    for p in sorted(run_dir.iterdir()):
        if not (p.name.startswith("claude-") and p.name.endswith(".ndjson")):
            continue
        cost, ok = process_cost(p.read_bytes().decode("utf-8", errors="replace"), cap_m)
        spend.usd += cost
        spend.processes += 1
        spend.unsettled += 0 if ok else 1
    return spend


# ---- the run

def _sh_quote(s: str) -> str:
    return "'" + s.replace("'", "'\\''") + "'"


class RealRun:
    """One real run: holds the ledger lock and its provisional row from `open` until `finish`."""

    def __init__(self, test: str, model: str, cap_m: int, max_processes: int, run_dir: Path,
                 fd: int, start_len: int) -> None:
        self.test, self.model, self.cap_m, self.max_processes = test, model, cap_m, max_processes
        self.run_dir, self.fd, self.start_len = run_dir, fd, start_len
        self.claude_bin = run_dir / "claude"
        self.finished = False

    @classmethod
    def open(cls, test: str, model: str, cap_usd: float, max_processes: int, run_dir: Path,
             claude: Path, ledger: Path) -> "RealRun":
        """Everything that can fail without spending is checked before the ledger is touched."""
        _plain_field("test", test)
        _plain_field("model", model)
        cap_m = micros(cap_usd)
        if cap_m <= 0:
            raise RefusedError("the per-process cap must be positive")
        if max_processes < 1:
            raise RefusedError("a real run starts at least one process")
        run_dir = run_dir.resolve()
        if run_dir.exists() and any(run_dir.iterdir()):
            raise RefusedError(
                f"run dir {run_dir} is not empty: a run needs a new one (its spend would be counted again)")
        created = not run_dir.exists()
        run_dir.mkdir(parents=True, exist_ok=True)
        try:
            return cls._open(test, model, cap_m, max_processes, run_dir, claude, ledger)
        except BaseException:
            if created:
                shutil.rmtree(run_dir, ignore_errors=True)  # a refused run leaves nothing behind
            raise

    @classmethod
    def _open(cls, test: str, model: str, cap_m: int, max_processes: int, run_dir: Path,
              claude: Path, ledger: Path) -> "RealRun":
        capped = Path(__file__).resolve().parent.parent / "real/claude-capped.sh"
        wrapper = run_dir / "claude"
        wrapper.write_text(
            "#!/bin/sh\n# Real run wrapper (dev/scripts/lib/realrun.py).\n"
            f"exec bash {_sh_quote(str(capped))} {_sh_quote(str(claude))} {fmt(cap_m)} {max_processes} "
            f"{_sh_quote(str(run_dir))} \"$@\"\n")
        wrapper.chmod(0o755)

        try:
            fd = os.open(ledger, os.O_RDWR | os.O_APPEND)  # never creates: a missing ledger is not $0
        except OSError as e:
            raise RefusedError(f"cannot open the ledger {ledger}: {e}") from None
        try:
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                print("real tier: waiting for another real run to finish (ledger lock)", file=sys.stderr)
                fcntl.flock(fd, fcntl.LOCK_EX)
            raw = b""
            os.lseek(fd, 0, os.SEEK_SET)
            while chunk := os.read(fd, 1 << 16):
                raw += chunk
            try:
                text = raw.decode("utf-8")
            except UnicodeDecodeError as e:
                raise RefusedError(f"cannot read the ledger: {e}") from None
            spent_m = spent(text)
            reserve_m = cap_m * max_processes
            check_budget(spent_m, reserve_m)
            os.write(fd, format_row(local_now(), f"{test} (running or killed; reserve charged)",
                                    model, reserve_m).encode())
        except BaseException:
            os.close(fd)
            raise
        print(f"real tier: {test} on {model}, at most {max_processes} process(es) of ${fmt(cap_m)}; "
              f"${fmt(spent_m)} of ${fmt(CAP_MICROS)} spent before it, ${fmt(reserve_m)} reserved",
              file=sys.stderr)
        return cls(test, model, cap_m, max_processes, run_dir, fd, len(raw))

    def finish(self) -> None:
        """Replace the provisional row with what the run's processes spent, release the ledger.
        Nothing that can fail runs after the provisional row goes."""
        if self.finished:
            return
        self.finished = True
        try:
            spend = run_spend(self.run_dir, self.cap_m)
            row = None
            if spend.processes > 0:
                test = self.test if spend.unsettled == 0 else (
                    f"{self.test} ({spend.unsettled} of {spend.processes} processes without a final "
                    "result; cap charged)")
                row = format_row(local_now(), test, self.model, spend.usd)
            os.ftruncate(self.fd, self.start_len)
            if row is None:
                print(f"real tier: {self.test} started no claude process, no row", file=sys.stderr)
            else:
                os.write(self.fd, row.encode())
                print(f"real tier: ledger row {row.rstrip()}", file=sys.stderr)
        except (OSError, RefusedError) as e:
            print(f"real tier: could not record the run ({e}); its provisional reserve row stays",
                  file=sys.stderr)
        finally:
            os.close(self.fd)


def _run(args: argparse.Namespace) -> int:
    if os.environ.get("CLERSE_REAL") != "1":
        raise RefusedError(f"{args.test}: spends real quota; run it with CLERSE_REAL=1")
    if os.environ.get("CLERSE_REAL_RUN_DIR"):
        raise RefusedError("already inside a real run (nested runs would wait on their own ledger lock)")
    if not args.cmd:
        raise RefusedError("no command to run (put it after --)")
    model = args.model or os.environ.get("CLERSE_REAL_MODEL") or DEFAULT_MODEL
    claude = find_claude(args.claude)
    run = RealRun.open(args.test, model, args.cap, args.max, Path(args.dir), claude,
                       Path(args.ledger) if args.ledger else ledger_path())
    print(f"real tier: claude is {claude}", file=sys.stderr)
    env = dict(os.environ,
               CLERSE_REAL_RUN_DIR=str(run.run_dir), CLERSE_REAL_CLAUDE_BIN=str(run.claude_bin),
               CLERSE_REAL_MODEL=model, CLERSE_REAL_CAP_USD=f"{args.cap:.6f}",
               CLERSE_REAL_MAX_PROCESSES=str(args.max))
    proc = None
    try:
        proc = subprocess.Popen(args.cmd, env=env)  # close_fds: the child holds no ledger fd
        for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP, signal.SIGQUIT):
            signal.signal(sig, lambda n, _f: proc.send_signal(n))
        rc = proc.wait()
    except OSError as e:
        print(f"real tier: cannot run the command: {e}", file=sys.stderr)
        rc = 127
    finally:
        run.finish()
    return 128 - rc if rc < 0 else rc


def ensure_guarded(test: str, cap_usd: float, max_processes: int, run_dir: Path) -> dict[str, str]:
    """For a script that spends quota itself (real/checks.py, real/cost.py). Inside a guarded run, returns
    the guard's settings (run_dir, claude_bin, model, cap_usd, max_processes). Otherwise re-runs the script
    under the guard (this call does not return) with a new run dir."""
    if os.environ.get("CLERSE_REAL_RUN_DIR") and os.environ.get("CLERSE_REAL_CLAUDE_BIN"):
        e = os.environ
        return {"run_dir": e["CLERSE_REAL_RUN_DIR"], "claude_bin": e["CLERSE_REAL_CLAUDE_BIN"],
                "model": e.get("CLERSE_REAL_MODEL", DEFAULT_MODEL), "cap_usd": e["CLERSE_REAL_CAP_USD"],
                "max_processes": e["CLERSE_REAL_MAX_PROCESSES"]}
    os.execv(sys.executable, [sys.executable, str(Path(__file__).resolve()), "run", "--test", test,
                              "--cap", str(cap_usd), "--max", str(max_processes), "--dir", str(run_dir),
                              "--", sys.executable, *sys.argv])


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="cmd_name", required=True)
    r = sub.add_parser("run")
    r.add_argument("--test", required=True)
    r.add_argument("--model")
    r.add_argument("--cap", type=float, default=DEFAULT_PROCESS_CAP)
    r.add_argument("--max", type=int, required=True)
    r.add_argument("--dir", required=True)
    r.add_argument("--claude")
    r.add_argument("--ledger")
    r.add_argument("cmd", nargs=argparse.REMAINDER)
    c = sub.add_parser("cost")
    c.add_argument("--cap", type=float, default=DEFAULT_PROCESS_CAP)
    c.add_argument("files", nargs="+")
    sub.add_parser("login")
    s = sub.add_parser("spent")
    s.add_argument("ledger", nargs="?")
    args = ap.parse_args()
    if args.cmd_name == "login":
        if login := own_login():
            print(json.dumps(login))
        return 0
    if args.cmd_name == "cost":
        for f in args.files:
            usd, ok = process_cost(Path(f).read_bytes().decode("utf-8", errors="replace"), micros(args.cap))
            print(f"{fmt(usd)} {int(ok)}")
        return 0
    try:
        if args.cmd_name == "spent":
            p = Path(args.ledger) if args.ledger else ledger_path()
            print(fmt(spent(p.read_bytes().decode("utf-8"))))
            return 0
        if args.cmd and args.cmd[0] == "--":
            args.cmd = args.cmd[1:]
        return _run(args)
    except RefusedError as e:
        print(f"realrun: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
