"""Daemon socket client and harness shared by real/checks.py and real/cost.py.

Drives `clerse-daemon` over its Unix socket (docs/spec/PROTOCOL.md). The harness starts the daemon on a
private socket and data dir with CLERSE_CLAUDE_BIN = the run's capped wrapper (lib/realrun.py), refuses to
go on if a `global/claude_bin` setting would run claude without that wrapper, and never lets a script set it.
Account 1 gets the login the script was started with (realrun.own_login).
Import with the lib dir on sys.path.
"""

from __future__ import annotations

import json
import os
import select
import shutil
import socket
import subprocess
import time
from pathlib import Path
from typing import Any, Callable

from realrun import own_login

REPO_ROOT = Path(__file__).resolve().parents[3]
TURN_TIMEOUT_SECS = 120.0


def find_binaries(need_app: bool = False) -> tuple[Path, Path | None]:
    """clerse-daemon (and clerse, when need_app) in $CARGO_TARGET_DIR/debug, else <repo>/.target/debug."""
    dirs = []
    if os.environ.get("CARGO_TARGET_DIR"):
        dirs.append(Path(os.environ["CARGO_TARGET_DIR"]) / "debug")
    dirs.append(REPO_ROOT / ".target/debug")
    for d in dirs:
        if (d / "clerse-daemon").exists() and (not need_app or (d / "clerse").exists()):
            return d / "clerse-daemon", (d / "clerse") if need_app else None
    raise FileNotFoundError(f"clerse-daemon{' and clerse' if need_app else ''} not found in {dirs} (cargo build)")


class RpcError(Exception):
    def __init__(self, method: str, code: str, message: str):
        super().__init__(f"{method} failed: {code}: {message}")
        self.method = method
        self.code = code
        self.message = message


class UsageLimitError(Exception):
    pass


def check_usage_limit_text(text: str | None) -> bool:
    if not text:
        return False
    low = text.lower()
    needles = (
        "usage limit",
        "hit your limit",
        "rate_limited",
        "rate limit reached",
        "out of extra usage",
        "5-hour limit",
        "weekly limit",
    )
    return any(n in low for n in needles)


def raise_on_usage_limit(node: dict[str, Any]) -> None:
    """Raises UsageLimitError when `node` ended because the account's limit is reached."""
    content = node.get("content", {})
    if node.get("status") == "error" and (
        content.get("end") == "rate_limited"
        or content.get("api_status") == 429
        or check_usage_limit_text(content.get("error"))
    ):
        raise UsageLimitError(f"Rate/usage limit hit: {content.get('error')}")


class DaemonClient:
    def __init__(self, sock_path: Path):
        self.sock_path = sock_path
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(str(sock_path))
        self.sock.setblocking(False)
        self.buf = b""
        self.next_id = 1
        self.events: list[dict[str, Any]] = []

    def close(self) -> None:
        try:
            self.sock.close()
        except OSError:
            pass

    def _read_line(self, timeout: float) -> dict[str, Any] | None:
        deadline = time.monotonic() + timeout
        while True:
            nl = self.buf.find(b"\n")
            if nl != -1:
                raw = self.buf[:nl]
                self.buf = self.buf[nl + 1 :]
                return json.loads(raw.decode("utf-8"))
            rem = deadline - time.monotonic()
            if rem <= 0:
                return None
            r, _, _ = select.select([self.sock], [], [], min(rem, 0.25))
            if not r:
                continue
            chunk = self.sock.recv(65536)
            if not chunk:
                raise ConnectionError("daemon closed socket")
            self.buf += chunk

    def call(self, method: str, params: dict[str, Any] | None = None, timeout: float = 30.0) -> Any:
        if method == "settings.set" and (params or {}).get("key") == "claude_bin":
            raise RuntimeError("Refusing to override claude_bin")
        req_id = self.next_id
        self.next_id += 1
        payload = json.dumps({"id": req_id, "method": method, "params": params or {}}) + "\n"
        self.sock.setblocking(True)
        try:
            self.sock.sendall(payload.encode("utf-8"))
        finally:
            self.sock.setblocking(False)
        deadline = time.monotonic() + timeout
        while True:
            rem = deadline - time.monotonic()
            if rem <= 0:
                raise TimeoutError(f"RPC {method} timed out after {timeout}s")
            msg = self._read_line(rem)
            if msg is None:
                raise TimeoutError(f"RPC {method} timed out after {timeout}s")
            if "event" in msg:
                self.events.append(msg)
                continue
            if msg.get("id") == req_id:
                if "error" in msg:
                    err = msg["error"]
                    raise RpcError(method, str(err.get("code")), str(err.get("message")))
                return msg.get("result")
            raise RuntimeError(f"Unexpected response id {msg.get('id')} waiting for {req_id}")

    def drain_events(self, timeout: float = 0.05) -> list[dict[str, Any]]:
        out = list(self.events)
        self.events.clear()
        deadline = time.monotonic() + timeout
        while True:
            rem = deadline - time.monotonic()
            if rem <= 0:
                break
            msg = self._read_line(rem)
            if msg is None:
                break
            if "event" in msg:
                out.append(msg)
        return out

    def next_event(self, timeout: float) -> dict[str, Any] | None:
        if self.events:
            return self.events.pop(0)
        deadline = time.monotonic() + timeout
        while True:
            rem = deadline - time.monotonic()
            if rem <= 0:
                return None
            msg = self._read_line(rem)
            if msg is None:
                return None
            if "event" in msg:
                return msg

    def wait_turn(
        self,
        assistant_node_id: int,
        timeout: float = TURN_TIMEOUT_SECS,
        on_control_request: Callable[[dict[str, Any]], None] | None = None,
        on_event: Callable[[dict[str, Any]], None] | None = None,
    ) -> tuple[dict[str, Any], list[dict[str, Any]]]:
        """Wait until `assistant_node_id` leaves `streaming`. Returns (final_node, events_seen)."""
        seen: list[dict[str, Any]] = []
        deadline = time.monotonic() + timeout
        while True:
            rem = deadline - time.monotonic()
            if rem <= 0:
                raise TimeoutError(f"Turn {assistant_node_id} timed out after {timeout}s")
            ev = self.next_event(min(rem, 1.0))
            if ev is None:
                continue
            seen.append(ev)
            if on_event is not None:
                on_event(ev)
            etype = ev.get("event")
            if etype == "control_request":
                if on_control_request is not None:
                    on_control_request(ev)
                else:
                    # Default backstop: deny so nothing hangs or writes unexpectedly.
                    self.call(
                        "permission.respond",
                        {"request_id": ev["request_id"], "decision": "deny", "message": "default deny"},
                    )
            elif etype == "node_updated":
                node = ev.get("node", {})
                if node.get("id") == assistant_node_id and node.get("status") != "streaming":
                    raise_on_usage_limit(node)
                    return node, seen

    def wait_aside(
        self,
        aside_id: int,
        timeout: float = TURN_TIMEOUT_SECS,
    ) -> tuple[dict[str, Any], list[dict[str, Any]]]:
        seen: list[dict[str, Any]] = []
        deadline = time.monotonic() + timeout
        while True:
            rem = deadline - time.monotonic()
            if rem <= 0:
                raise TimeoutError(f"Aside {aside_id} timed out after {timeout}s")
            ev = self.next_event(min(rem, 1.0))
            if ev is None:
                continue
            seen.append(ev)
            if ev.get("event") == "aside_updated":
                aside = ev.get("aside", {})
                if aside.get("id") == aside_id and aside.get("status") != "streaming":
                    content = aside.get("content", {})
                    if aside.get("status") == "error" and (
                        content.get("end") == "rate_limited"
                        or check_usage_limit_text(content.get("error"))
                    ):
                        raise UsageLimitError(f"Aside rate/usage limit hit: {content.get('error')}")
                    return aside, seen



class DaemonHarness:
    """A daemon on a private socket and data dir under base_dir, running `claude_bin` (the run's capped
    wrapper). `shared` is a scratch dict for scenarios that build on each other."""

    def __init__(self, daemon_bin: Path, base_dir: Path, claude_bin: Path, model: str = "haiku",
                 extra_dirs: tuple[Path, ...] = ()):
        self.daemon_bin = daemon_bin
        self.base_dir = base_dir
        self.claude_bin = claude_bin
        self.model = model
        self.sock_path = base_dir / "clerse.sock"
        self.data_dir = base_dir / "data"
        self.transcripts_dir = base_dir / "transcripts"
        self.tasks_dir = base_dir / "tasks"
        self.log_path = base_dir / "daemon.log"
        self.extra_dirs = extra_dirs
        self.proc: subprocess.Popen[bytes] | None = None
        self.client: DaemonClient | None = None
        self.log_fp: Any = None
        self.shared: dict[str, Any] = {}

    def prepare_dirs(self, fresh: bool = False) -> None:
        if fresh and self.base_dir.exists():
            shutil.rmtree(self.base_dir)
        for d in (self.base_dir, self.data_dir, self.transcripts_dir, self.tasks_dir, *self.extra_dirs):
            d.mkdir(parents=True, exist_ok=True)

    def make_project(self, name: str, files: dict[str, str]) -> Path:
        p = self.base_dir / name
        p.mkdir(parents=True, exist_ok=True)
        for fname, body in files.items():
            fp = p / fname
            fp.parent.mkdir(parents=True, exist_ok=True)
            fp.write_text(body, encoding="utf-8")
        return p

    def start(self) -> DaemonClient:
        try:
            return self._start()
        except BaseException:
            self.stop()
            raise

    def _start(self) -> DaemonClient:
        if self.sock_path.exists():
            self.sock_path.unlink()
        env = os.environ.copy()
        env["CLERSE_CLAUDE_BIN"] = str(self.claude_bin)
        env["CLERSE_CODEX_BIN"] = "none"  # or the daemon gives the one on this computer an account
        env["CLERSE_AGY_BIN"] = "none"
        env["CLERSE_SOCKET"] = str(self.sock_path)
        env["CLERSE_DATA_DIR"] = str(self.data_dir)
        env["CLERSE_TRANSCRIPTS_DIR"] = str(self.transcripts_dir)
        env["CLERSE_TASKS_DIR"] = str(self.tasks_dir)
        env["RUST_LOG"] = env.get("RUST_LOG", "clerse_daemon=info")
        self.log_fp = open(self.log_path, "ab")
        self.proc = subprocess.Popen(
            [str(self.daemon_bin)],
            env=env,
            stdout=self.log_fp,
            stderr=subprocess.STDOUT,
        )
        deadline = time.monotonic() + 15.0
        while time.monotonic() < deadline:
            if self.proc.poll() is not None:
                raise RuntimeError(f"clerse-daemon exited early with code {self.proc.returncode}")
            if self.sock_path.exists():
                try:
                    self.client = DaemonClient(self.sock_path)
                    # A global/claude_bin setting would run claude without the wrapper's cap.
                    bin_set = self.client.call("settings.get", {"scope": "global", "key": "claude_bin"})
                    if bin_set is not None:
                        raise RuntimeError(
                            f"global/claude_bin is {bin_set!r}: it would run claude without the run's cap")
                    if login := own_login():
                        self.client.call("account.update", login)
                    self.client.call("settings.set", {"scope": "global", "key": "model", "value": self.model})
                    return self.client
                except OSError:
                    pass
            time.sleep(0.1)
        raise TimeoutError("Timed out waiting for clerse-daemon socket")

    def stop(self) -> None:
        if self.client is not None:
            self.client.close()
            self.client = None
        if self.proc is not None:
            if self.proc.poll() is None:
                self.proc.terminate()
                try:
                    self.proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
                    self.proc.wait(timeout=5)
            self.proc = None
        if self.log_fp is not None:
            self.log_fp.close()
            self.log_fp = None

    def restart(self) -> DaemonClient:
        self.stop()
        time.sleep(0.3)
        return self.start()
