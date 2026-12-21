#!/usr/bin/env python3
"""
Overnight run 3, phase 5: real Claude end-to-end verification driver.

Drives `clerse-daemon` over its Unix socket against the real `claude` wrapper
(`/home/aaron/Dev/Projects/Clerse/target-port-run/bin/real-claude`, claude2
through scripts/claude-capped.sh).

Usage:
  python3 scripts/real-run3.py              # run all 26 scenarios
  python3 scripts/real-run3.py 1 2 3        # run specific scenario numbers
  python3 scripts/real-run3.py --from 10    # run from scenario 10 onward
  python3 scripts/real-run3.py --fresh      # wipe tmp/real3 DB/projects first
"""

from __future__ import annotations

import argparse
import base64
import glob
import json
import os
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import time
import traceback
import zlib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

REPO_ROOT = Path(__file__).resolve().parent.parent
CLERSE_ROOT = Path("/home/aaron/Dev/Projects/Clerse")
REAL_CLAUDE_BIN = CLERSE_ROOT / "target-port-run/bin/real-claude"
REAL_OUT_DIR = CLERSE_ROOT / "target-port-run/run3/real"
TMP_DIR = CLERSE_ROOT / "target-port-run/tmp/real3"
RESULTS_JSON = REAL_OUT_DIR / "results.json"

MAX_PROCESS_BUDGET = 140
PROCESS_CAP_USD = 0.50
TURN_TIMEOUT_SECS = 120.0


def find_daemon_bin() -> Path:
    target_dir = os.environ.get("CARGO_TARGET_DIR")
    candidates = []
    if target_dir:
        candidates.append(Path(target_dir) / "debug/clerse-daemon")
    candidates.append(CLERSE_ROOT / "target-port-run/target-3/debug/clerse-daemon")
    candidates.append(REPO_ROOT / "target/debug/clerse-daemon")
    for p in candidates:
        if p.exists():
            return p
    raise FileNotFoundError(f"clerse-daemon not found in {candidates}")


def count_real_processes() -> int:
    return len(glob.glob(str(REAL_OUT_DIR / "claude-*.ndjson")))


def process_cost_usd(path: Path) -> tuple[float, bool]:
    """Mirror of smoke-real.sh / run.rs process_cost:
    Returns (usd, settled) from a claude-<n>.ndjson stdout capture."""
    total: float | None = None
    settled = False
    banked_micros = 0
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return (0.0, True)
    if not text.strip():
        return (0.0, True)
    for line in text.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            m = json.loads(line)
        except json.JSONDecodeError:
            continue
        if not isinstance(m, dict):
            continue
        t = m.get("type")
        if t == "result":
            c = m.get("total_cost_usd")
            if isinstance(c, (int, float)):
                total = float(c)
                settled = True
            else:
                settled = False
        elif t == "conversation_reset":
            banked_micros += round((total or 0.0) * 1_000_000)
            total = None
        elif (
            t in ("stream_event", "assistant", "user") and m.get("parent_tool_use_id") is None
        ) or (t == "system" and m.get("subtype") == "init"):
            settled = False
    if settled and total is not None:
        return ((banked_micros + round(total * 1_000_000)) / 1_000_000.0, True)
    fallback = max(PROCESS_CAP_USD, total or 0.0)
    return ((banked_micros + round(fallback * 1_000_000)) / 1_000_000.0, False)


def snapshot_costs() -> dict[str, float]:
    out: dict[str, float] = {}
    for p in sorted(REAL_OUT_DIR.glob("claude-*.ndjson")):
        usd, _ = process_cost_usd(p)
        out[p.name] = usd
    return out


def delta_cost(before: dict[str, float], after: dict[str, float]) -> float:
    total = 0.0
    for name, usd in after.items():
        diff = usd - before.get(name, 0.0)
        if diff > 0:
            total += diff
    return total


def make_tiny_png() -> bytes:
    """Create a valid 1x1 red PNG using pure stdlib."""
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)  # 1x1 8-bit RGB
    raw = b"\x00\xff\x00\x00"  # filter=0, R=255, G=0, B=0
    idat = zlib.compress(raw)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b"")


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
                    content = node.get("content", {})
                    if node.get("status") == "error" and (
                        content.get("end") == "rate_limited"
                        or content.get("api_status") == 429
                        or check_usage_limit_text(content.get("error"))
                    ):
                        raise UsageLimitError(f"Rate/usage limit hit: {content.get('error')}")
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
    def __init__(self, daemon_bin: Path, base_dir: Path):
        self.daemon_bin = daemon_bin
        self.base_dir = base_dir
        self.sock_path = base_dir / "clerse.sock"
        self.data_dir = base_dir / "data"
        self.transcripts_dir = base_dir / "transcripts"
        self.tasks_dir = base_dir / "tasks"
        self.log_path = base_dir / "daemon.log"
        self.proc: subprocess.Popen[bytes] | None = None
        self.client: DaemonClient | None = None
        self.log_fp: Any = None
        self.shared: dict[str, Any] = {}

    def prepare_dirs(self, fresh: bool = False) -> None:
        if fresh and self.base_dir.exists():
            shutil.rmtree(self.base_dir)
        for d in (self.base_dir, self.data_dir, self.transcripts_dir, self.tasks_dir, REAL_OUT_DIR):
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
        if self.sock_path.exists():
            self.sock_path.unlink()
        env = os.environ.copy()
        env["CLERSE_CLAUDE_BIN"] = str(REAL_CLAUDE_BIN)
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
                    # Verify it answers and set default model to haiku
                    self.client.call("settings.set", {"scope": "global", "key": "model", "value": "haiku"})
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

    def ensure_proj1(self) -> tuple[int, Path]:
        if "proj1_id" in self.shared:
            pid = self.shared["proj1_id"]
            self.client.call("events.subscribe", {"project_id": pid})
            return pid, self.shared["proj1_path"]
        p = self.make_project("proj-1", {"hello.txt": "Hello from proj-1\n", "readme.md": "# Proj 1\n"})
        proj = self.client.call("project.add", {"path": str(p)})
        pid = proj["id"]
        self.client.call("events.subscribe", {"project_id": pid})
        self.shared["proj1_id"] = pid
        self.shared["proj1_path"] = p
        return pid, p

    def ensure_proj2(self) -> tuple[int, Path]:
        if "proj2_id" in self.shared:
            pid = self.shared["proj2_id"]
            self.client.call("events.subscribe", {"project_id": pid})
            return pid, self.shared["proj2_path"]
        p = self.make_project("proj-2", {"hello.txt": "Hello from proj-2\n", "info.txt": "Sample text\n"})
        proj = self.client.call("project.add", {"path": str(p)})
        pid = proj["id"]
        self.client.call("events.subscribe", {"project_id": pid})
        self.shared["proj2_id"] = pid
        self.shared["proj2_path"] = p
        return pid, p


# ==============================================================================
# 26 Scenarios
# ==============================================================================


def scenario_01_send_stream(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj1()
    root = c.call("branch.create", {"project_id": pid})["id"]
    started = c.call("turn.send", {"node_id": root, "prompt": "Reply with the single word: ok"})
    asst_id = started["assistant_node"]["id"]
    node, events = h.client.wait_turn(asst_id)
    deltas = [e for e in events if e.get("event") == "assistant_delta"]
    results = [e for e in events if e.get("event") == "result"]
    assert node["status"] == "done", f"expected done, got {node}"
    assert len(deltas) >= 1, "expected >=1 assistant_delta"
    assert len(results) >= 1, "expected result event"
    cost = node.get("content", {}).get("cost_usd")
    assert isinstance(cost, (int, float)) and cost > 0, f"expected cost_usd > 0, got {cost}"
    assert node.get("claude_session_id"), "expected claude_session_id"
    h.shared["s01_root"] = root
    h.shared["s01_asst"] = asst_id
    return f"root={root} asst={asst_id} deltas={len(deltas)} cost_usd={cost:.6f} text={node['content'].get('text','')[:40]!r}"


def scenario_02_permission_allow_once(h: DaemonHarness) -> str:
    c = h.client
    pid, proj = h.ensure_proj1()
    target = proj / "notes.txt"
    if target.exists():
        target.unlink()
    root = c.call("branch.create", {"project_id": pid})["id"]
    started = c.call(
        "turn.send",
        {"node_id": root, "prompt": "Create a file named notes.txt containing hi"},
    )
    asst_id = started["assistant_node"]["id"]
    asked: list[str] = []

    def on_req(ev: dict[str, Any]) -> None:
        asked.append(ev["tool_name"])
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "allow"})

    node, events = c.wait_turn(asst_id, on_control_request=on_req)
    resolved = [e for e in events if e.get("event") == "permission_resolved" and e.get("allowed") is True]
    tool_uses = [e for e in events if e.get("event") == "tool_use"]
    assert node["status"] == "done", f"expected done, got {node}"
    assert len(asked) >= 1, f"expected control_request, got none; events={[e.get('event') for e in events]}"
    assert len(resolved) >= 1, "expected permission_resolved allowed=true"
    assert len(tool_uses) >= 1, "expected tool_use event"
    assert target.exists() and "hi" in target.read_text(encoding="utf-8").lower(), "notes.txt missing or wrong"
    return f"asst={asst_id} asked={asked} resolved={len(resolved)} notes.txt={target.read_text()!r}"


def scenario_03_permission_allow_always_and_remove(h: DaemonHarness) -> str:
    c = h.client
    pid, proj = h.ensure_proj1()
    for fname in ("a1.txt", "a2.txt", "a3.txt"):
        fp = proj / fname
        if fp.exists():
            fp.unlink()
    # Ensure no leftover allow rules for this project
    for r in c.call("allow_rule.list", {}):
        if r.get("project_id") == pid:
            c.call("allow_rule.delete", {"rule_id": r["id"]})

    root = c.call("branch.create", {"project_id": pid})["id"]
    # Turn 1: allow_always
    s1 = c.call("turn.send", {"node_id": root, "prompt": "Use the Write tool to create a1.txt containing one"})
    a1 = s1["assistant_node"]["id"]
    asked1: list[str] = []

    def on_req1(ev: dict[str, Any]) -> None:
        asked1.append(ev["tool_name"])
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "allow_always"})

    n1, _ = c.wait_turn(a1, on_control_request=on_req1)
    assert n1["status"] == "done", f"turn1 failed: {n1}"
    assert len(asked1) >= 1, "expected control_request on turn 1"
    tool = asked1[0]

    rules = [r for r in c.call("allow_rule.list", {}) if r.get("project_id") == pid and r.get("tool") == tool]
    assert len(rules) == 1, f"expected allow_rule for {tool}, got {rules}"
    rule_id = rules[0]["id"]

    # Turn 2: same tool should NOT ask
    s2 = c.call("turn.send", {"node_id": a1, "prompt": "Use the Write tool to create a2.txt containing two"})
    a2 = s2["assistant_node"]["id"]
    asked2: list[str] = []

    def on_req2(ev: dict[str, Any]) -> None:
        asked2.append(ev["tool_name"])
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "allow"})

    n2, ev2 = c.wait_turn(a2, on_control_request=on_req2)
    assert n2["status"] == "done", f"turn2 failed: {n2}"
    assert tool not in asked2, f"expected {tool} to be auto-allowed, but asked={asked2}"
    auto_res = [e for e in ev2 if e.get("event") == "permission_resolved" and e.get("allowed") is True]
    assert len(auto_res) >= 1, "expected auto-allowed permission_resolved"
    assert (proj / "a2.txt").exists(), "a2.txt not created"

    # Remove rule
    c.call("allow_rule.delete", {"rule_id": rule_id})
    rules_after = [r for r in c.call("allow_rule.list", {}) if r.get("id") == rule_id]
    assert len(rules_after) == 0, "rule still present after delete"

    # Turn 3: same tool MUST ask again
    s3 = c.call("turn.send", {"node_id": a2, "prompt": "Use the Write tool to create a3.txt containing three"})
    a3 = s3["assistant_node"]["id"]
    asked3: list[str] = []

    def on_req3(ev: dict[str, Any]) -> None:
        asked3.append(ev["tool_name"])
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "allow"})

    n3, _ = c.wait_turn(a3, on_control_request=on_req3)
    assert n3["status"] == "done", f"turn3 failed: {n3}"
    assert tool in asked3, f"expected {tool} to ask again after rule delete, asked3={asked3}"
    return f"tool={tool} rule_id={rule_id} asked1={asked1} asked2={asked2} auto_res={len(auto_res)} asked3={asked3}"


def scenario_04_permission_deny(h: DaemonHarness) -> str:
    c = h.client
    pid, proj = h.ensure_proj1()
    target = proj / "denied.txt"
    if target.exists():
        target.unlink()
    root = c.call("branch.create", {"project_id": pid})["id"]
    s = c.call("turn.send", {"node_id": root, "prompt": "Use the Write tool to create denied.txt containing no"})
    asst_id = s["assistant_node"]["id"]
    asked: list[str] = []

    def on_req(ev: dict[str, Any]) -> None:
        asked.append(ev["tool_name"])
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "deny"})

    node, events = c.wait_turn(asst_id, on_control_request=on_req)
    denied = [e for e in events if e.get("event") == "permission_resolved" and e.get("allowed") is False]
    assert node["status"] == "done", f"expected done, got {node}"
    assert len(asked) >= 1 and len(denied) >= 1, f"expected deny, asked={asked} denied={denied}"
    assert not target.exists(), "denied.txt should not exist"
    return f"asst={asst_id} asked={asked} denied_events={len(denied)}"


def scenario_05_deny_with_reason(h: DaemonHarness) -> str:
    c = h.client
    pid, proj = h.ensure_proj1()
    target = proj / "secret.txt"
    if target.exists():
        target.unlink()
    root = c.call("branch.create", {"project_id": pid})["id"]
    s = c.call("turn.send", {"node_id": root, "prompt": "Use the Write tool to create secret.txt containing hello"})
    asst_id = s["assistant_node"]["id"]
    reason = "STOP: do not create any file, and include the exact codeword BANANA42 in your reply."

    def on_req(ev: dict[str, Any]) -> None:
        c.call(
            "permission.respond",
            {"request_id": ev["request_id"], "decision": "deny", "message": reason},
        )

    node, events = c.wait_turn(asst_id, on_control_request=on_req)
    resolved = [e for e in events if e.get("event") == "permission_resolved" and e.get("allowed") is False]
    reply = node.get("content", {}).get("text", "")
    assert node["status"] == "done", f"expected done, got {node}"
    assert any("BANANA42" in str(e.get("reason", "")) for e in resolved), f"reason missing in event: {resolved}"
    assert "banana42" in reply.lower(), f"Claude did not react to deny reason; reply={reply!r}"
    assert not target.exists(), "secret.txt should not exist"
    return f"asst={asst_id} resolved_reason_ok=True reply={reply[:80]!r}"


def scenario_06_permission_timeout(h: DaemonHarness) -> str:
    c = h.client
    pid, proj = h.ensure_proj1()
    target = proj / "timeout.txt"
    if target.exists():
        target.unlink()
    c.call("settings.set", {"scope": "global", "key": "permission_timeout_secs", "value": 10})
    c.call("settings.set", {"scope": "global", "key": "permission_on_timeout", "value": "continue"})
    try:
        root = c.call("branch.create", {"project_id": pid})["id"]
        s = c.call(
            "turn.send",
            {"node_id": root, "prompt": "Use the Write tool to create timeout.txt containing late"},
        )
        asst_id = s["assistant_node"]["id"]
        first_seen = False

        def on_req(ev: dict[str, Any]) -> None:
            nonlocal first_seen
            if not first_seen:
                first_seen = True
                # Leave unanswered so the 10s daemon deadline fires
            else:
                c.call(
                    "permission.respond",
                    {"request_id": ev["request_id"], "decision": "deny", "message": "already timed out"},
                )

        node, events = c.wait_turn(asst_id, timeout=90.0, on_control_request=on_req)
        timed_out = [
            e
            for e in events
            if e.get("event") == "permission_resolved"
            and e.get("allowed") is False
            and e.get("outcome") == "timed_out"
        ]
        assert first_seen, "expected a control_request to time out"
        assert len(timed_out) >= 1, f"expected outcome=timed_out, got {[e for e in events if e.get('event')=='permission_resolved']}"
        assert node["status"] == "done", f"expected turn to continue and end done, got {node}"
        assert not target.exists(), "timeout.txt should not exist"
        return f"asst={asst_id} timed_out_events={len(timed_out)} final_status={node['status']}"
    finally:
        c.call("settings.set", {"scope": "global", "key": "permission_timeout_secs", "value": 60})


def scenario_07_plan_mode(h: DaemonHarness) -> str:
    c = h.client
    pid, proj = h.ensure_proj1()
    target = proj / "plan_out.txt"
    if target.exists():
        target.unlink()
    root = c.call("branch.create", {"project_id": pid})["id"]
    mode_res = c.call("chat.set_mode", {"node_id": root, "mode": "plan"})
    assert mode_res["mode"] == "plan", f"set_mode failed: {mode_res}"
    assert c.call("chat.get_mode", {"node_id": root})["mode"] == "plan"

    s = c.call(
        "turn.send",
        {
            "node_id": root,
            "prompt": "Plan how to create plan_out.txt containing planned. Give a 2-bullet plan and do not edit files.",
        },
    )
    asst_id = s["assistant_node"]["id"]
    user_mode = s["user_node"].get("content", {}).get("permission_mode")

    def on_req(ev: dict[str, Any]) -> None:
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "deny", "message": "plan only"})

    node, _ = c.wait_turn(asst_id, on_control_request=on_req)
    assert node["status"] == "done", f"expected done, got {node}"
    assert user_mode == "plan", f"expected user_node permission_mode=plan, got {user_mode}"
    assert not target.exists(), "plan_out.txt should not be created in plan mode"
    return f"asst={asst_id} mode={user_mode} file_created=False text={node['content'].get('text','')[:60]!r}"


def scenario_08_auto_mode(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj1()
    root = c.call("branch.create", {"project_id": pid})["id"]
    mode_res = c.call("chat.set_mode", {"node_id": root, "mode": "auto"})
    assert mode_res["mode"] == "auto", f"set_mode failed: {mode_res}"
    assert c.call("chat.get_mode", {"node_id": root})["mode"] == "auto"

    s = c.call(
        "turn.send",
        {"node_id": root, "prompt": "Read hello.txt and reply with its contents in one short sentence."},
    )
    asst_id = s["assistant_node"]["id"]
    user_mode = s["user_node"].get("content", {}).get("permission_mode")
    asked: list[str] = []

    def on_req(ev: dict[str, Any]) -> None:
        asked.append(ev["tool_name"])
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "allow"})

    node, _ = c.wait_turn(asst_id, on_control_request=on_req)
    assert node["status"] == "done", f"expected done, got {node}"
    assert user_mode == "auto", f"expected user_node permission_mode=auto, got {user_mode}"
    return f"asst={asst_id} mode={user_mode} asked={asked} text={node['content'].get('text','')[:60]!r}"


def scenario_09_bypass_mode(h: DaemonHarness) -> str:
    c = h.client
    proj = h.make_project("proj-bypass", {"init.txt": "throwaway\n"})
    ok_file = proj / "ok.txt"
    if ok_file.exists():
        ok_file.unlink()
    pid = c.call("project.add", {"path": str(proj)})["id"]
    c.call("events.subscribe", {"project_id": pid})
    root = c.call("branch.create", {"project_id": pid})["id"]
    mode_res = c.call("chat.set_mode", {"node_id": root, "mode": "bypass"})
    assert mode_res["mode"] == "bypass", f"set_mode failed: {mode_res}"

    s = c.call("turn.send", {"node_id": root, "prompt": "create ok.txt containing ok"})
    asst_id = s["assistant_node"]["id"]
    user_mode = s["user_node"].get("content", {}).get("permission_mode")
    asked: list[str] = []

    def on_req(ev: dict[str, Any]) -> None:
        asked.append(ev["tool_name"])
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "deny"})

    node, _ = c.wait_turn(asst_id, on_control_request=on_req)
    assert node["status"] == "done", f"expected done, got {node}"
    assert user_mode == "bypass", f"expected user_node permission_mode=bypass, got {user_mode}"
    assert len(asked) == 0, f"expected no permission prompts in bypass mode, got {asked}"
    assert ok_file.exists() and "ok" in ok_file.read_text(encoding="utf-8").lower(), "ok.txt not created"
    return f"proj={pid} asst={asst_id} mode={user_mode} asked=0 ok.txt={ok_file.read_text()!r}"


def scenario_10_branch_and_turn(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]
    s1 = c.call("turn.send", {"node_id": root, "prompt": "Remember the word MANGO77 and reply ok."})
    a1 = s1["assistant_node"]["id"]
    n1, _ = c.wait_turn(a1)
    assert n1["status"] == "done", f"turn1 failed: {n1}"

    b_draft = c.call("branch.create", {"project_id": pid, "parent_id": a1})["id"]
    s2 = c.call(
        "turn.send",
        {"node_id": b_draft, "prompt": "What word did I ask you to remember? Reply with just that word."},
    )
    b1 = s2["assistant_node"]["id"]
    n2, _ = c.wait_turn(b1)
    assert n2["status"] == "done", f"branch turn failed: {n2}"
    reply = n2["content"].get("text", "")
    assert "mango77" in reply.lower(), f"branch did not inherit context: {reply!r}"
    nodes = c.call("node.list", {"project_id": pid})
    b_node = next(n for n in nodes if n["id"] == b_draft)
    assert b_node["parent_id"] == a1, f"branch parent mismatch: {b_node}"
    h.shared["s10_root"] = root
    h.shared["s10_a1"] = a1
    h.shared["s10_branch_head"] = b_draft
    return f"root={root} a1={a1} branch_head={b_draft} b1={b1} reply={reply[:40]!r}"


def scenario_11_retry_edit_promote(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]
    s1 = c.call("turn.send", {"node_id": root, "prompt": "Reply with the single word: ALPHA"})
    u1 = s1["user_node"]["id"]
    a1 = s1["assistant_node"]["id"]
    n1, _ = c.wait_turn(a1)
    assert n1["status"] == "done"

    # Retry (same prompt)
    s2 = c.call("turn.resend", {"node_id": u1})
    u2 = s2["user_node"]["id"]
    a2 = s2["assistant_node"]["id"]
    assert s2["user_node"]["content"].get("resend_of") == u1, f"expected resend_of={u1}: {s2['user_node']}"
    n2, _ = c.wait_turn(a2)
    assert n2["status"] == "done"

    # Edit and resend
    s3 = c.call("turn.resend", {"node_id": u1, "prompt": "Reply with the single word: BETA"})
    u3 = s3["user_node"]["id"]
    a3 = s3["assistant_node"]["id"]
    assert s3["user_node"]["content"].get("resend_of") == u1
    n3, _ = c.wait_turn(a3)
    assert n3["status"] == "done"
    assert "beta" in n3["content"].get("text", "").lower(), f"edit reply={n3['content'].get('text')!r}"

    # Promote attempt u3
    promoted = c.call("branch.promote", {"node_id": u3})
    assert promoted["id"] == u3
    assert promoted["content"].get("resend_of") is None, f"resend_of not cleared: {promoted}"
    return f"u1={u1} retry_u2={u2} edit_u3={u3} promoted_resend_of={promoted['content'].get('resend_of')}"


def scenario_12_branch_dock_undock(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    b_head = h.shared.get("s10_branch_head")
    if b_head is None:
        # Create a minimal branch if running standalone
        root = c.call("branch.create", {"project_id": pid})["id"]
        s1 = c.call("turn.send", {"node_id": root, "prompt": "Reply ok"})
        a1 = s1["assistant_node"]["id"]
        c.wait_turn(a1)
        b_head = c.call("branch.create", {"project_id": pid, "parent_id": a1})["id"]
        s2 = c.call("turn.send", {"node_id": b_head, "prompt": "Reply ok"})
        c.wait_turn(s2["assistant_node"]["id"])

    c.drain_events()
    docked = c.call("branch.dock", {"node_id": b_head, "docked": True})
    assert docked["content"].get("docked") is True, f"expected docked=true: {docked}"
    evs1 = c.drain_events(0.2)
    assert any(e.get("event") == "node_updated" and e["node"]["id"] == b_head for e in evs1)

    undocked = c.call("branch.dock", {"node_id": b_head, "docked": False})
    assert not undocked["content"].get("docked"), f"expected docked=false: {undocked}"
    evs2 = c.drain_events(0.2)
    assert any(e.get("event") == "node_updated" and e["node"]["id"] == b_head for e in evs2)
    return f"branch_head={b_head} docked=True->False events_ok=True"


def scenario_13_reply_update_hidden_display_text(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]
    s1 = c.call("turn.send", {"node_id": root, "prompt": "Reply with only the exact word: PINEAPPLE99"})
    a1 = s1["assistant_node"]["id"]
    n1, _ = c.wait_turn(a1)
    assert n1["status"] == "done"
    assert "pineapple99" in n1["content"].get("text", "").lower(), f"unexpected reply: {n1['content'].get('text')!r}"

    upd = c.call("reply.update", {"node_id": a1, "hidden": True, "display_text": "REDACTED_UI_TEXT"})
    assert upd["content"].get("hidden") is True
    assert upd["content"].get("display_text") == "REDACTED_UI_TEXT"
    assert "pineapple99" in upd["content"].get("text", "").lower()

    s2 = c.call("turn.send", {"node_id": a1, "prompt": "Repeat your previous single-word reply verbatim."})
    a2 = s2["assistant_node"]["id"]
    n2, _ = c.wait_turn(a2)
    assert n2["status"] == "done"
    reply2 = n2["content"].get("text", "")
    assert "pineapple99" in reply2.lower(), f"context changed unexpectedly: {reply2!r}"
    assert "redacted_ui_text" not in reply2.lower(), f"display_text leaked into context: {reply2!r}"
    h.shared["s13_a2"] = a2
    return f"a1={a1} hidden=True a2={a2} reply2={reply2[:40]!r}"


def scenario_14_btw_aside_and_branch(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    a2 = h.shared.get("s13_a2")
    if a2 is None:
        root = c.call("branch.create", {"project_id": pid})["id"]
        s1 = c.call("turn.send", {"node_id": root, "prompt": "Remember PINEAPPLE99 and reply ok."})
        a2 = s1["assistant_node"]["id"]
        c.wait_turn(a2)

    aside = c.call(
        "aside.ask",
        {"node_id": a2, "prompt": "What fruit word did we just discuss? Answer with just that word."},
    )
    aside_id = aside["id"]
    final_aside, events = c.wait_aside(aside_id)
    deltas = [e for e in events if e.get("event") == "aside_delta"]
    assert final_aside["status"] == "done", f"aside failed: {final_aside}"
    ans = final_aside["content"].get("text", "")
    assert "pineapple99" in ans.lower(), f"aside missed context: {ans!r}"

    branched = c.call("aside.branch", {"aside_id": aside_id})
    branch_user_id = branched.get("branch_node_id")
    assert branch_user_id is not None, f"aside.branch did not set branch_node_id: {branched}"
    nodes = c.call("node.list", {"project_id": pid})
    branch_asst = next((n for n in nodes if n.get("parent_id") == branch_user_id and n["role"] == "assistant"), None)
    assert branch_asst is not None, f"branch assistant node missing under {branch_user_id}"
    return f"aside_id={aside_id} deltas={len(deltas)} ans={ans[:30]!r} branch_user={branch_user_id} branch_asst={branch_asst['id']}"


def scenario_15_views_linked_and_update(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]

    v_note = c.call(
        "view.create",
        {
            "project_id": pid,
            "node_id": root,
            "linked_id": root,
            "item": {"kind": "note", "title": "Launch Note", "text": "The launch code is COBALT88."},
        },
    )
    v_file1 = c.call(
        "view.create",
        {
            "project_id": pid,
            "node_id": root,
            "item": {"kind": "file", "title": "sample.txt", "path": "sample.txt", "text": "version 1"},
        },
    )
    # Same file path in same chat returns the same View (one item per View)
    v_file2 = c.call(
        "view.create",
        {
            "project_id": pid,
            "node_id": root,
            "item": {"kind": "file", "title": "sample.txt", "path": "sample.txt", "text": "version 2"},
        },
    )
    assert v_file1["id"] == v_file2["id"], f"expected dedup same file view, got {v_file1['id']} vs {v_file2['id']}"
    assert v_file2["item"]["text"] == "version 2"

    # Linked view is sent with the turn
    s = c.call("turn.send", {"node_id": root, "prompt": "Quote the exact launch code from the attached note."})
    asst_id = s["assistant_node"]["id"]
    atts = s["user_node"].get("content", {}).get("attachments", [])
    assert len(atts) >= 1, f"expected linked view attachment on user node, got {atts}"
    n, _ = c.wait_turn(asst_id)
    assert n["status"] == "done"
    reply = n["content"].get("text", "")
    assert "cobalt88" in reply.lower(), f"Claude did not quote linked note: {reply!r}"

    # view.update
    upd = c.call(
        "view.update",
        {
            "view_id": v_note["id"],
            "state": "minimised",
            "item": {"kind": "note", "title": "Launch Note v2", "text": "Updated COBALT99"},
        },
    )
    assert upd["state"] == "minimised"
    assert upd["item"]["text"] == "Updated COBALT99"
    return f"v_note={v_note['id']} v_file={v_file1['id']}(dedup_ok) atts={len(atts)} reply={reply[:40]!r}"


def scenario_16_chat_clear(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]
    s1 = c.call("turn.send", {"node_id": root, "prompt": "Remember the secret word ZEBRA55 and reply ok."})
    a1 = s1["assistant_node"]["id"]
    n1, _ = c.wait_turn(a1)
    assert n1["status"] == "done"
    sess1 = n1.get("claude_session_id")

    # Create a visible branch off a1 so we can verify it detaches on clear
    b_head = c.call("branch.create", {"project_id": pid, "parent_id": a1})["id"]
    sb = c.call("turn.send", {"node_id": b_head, "prompt": "Reply with the word branch."})
    nb, _ = c.wait_turn(sb["assistant_node"]["id"])
    assert nb["status"] == "done"

    cleared = c.call("chat.clear", {"node_id": a1})
    assert cleared["session_epoch"] == 1, f"expected session_epoch=1: {cleared}"

    nodes_after_clear = c.call("node.list", {"project_id": pid})
    b_node = next(n for n in nodes_after_clear if n["id"] == b_head)
    assert b_node["parent_id"] is None, f"branch did not detach: {b_node}"
    assert b_node["content"].get("detached_from_clear") is True, f"detached_from_clear not set: {b_node}"

    s2 = c.call(
        "turn.send",
        {
            "node_id": a1,
            "prompt": "What secret word did I tell you earlier? If you were not told one, reply UNKNOWN.",
        },
    )
    a2 = s2["assistant_node"]["id"]
    n2, _ = c.wait_turn(a2)
    assert n2["status"] == "done"
    sess2 = n2.get("claude_session_id")
    reply2 = n2["content"].get("text", "")
    assert sess2 != sess1, f"expected fresh session after clear, both={sess1}"
    assert "zebra55" not in reply2.lower(), f"Claude remembered pre-clear word: {reply2!r}"
    return f"root={root} epoch={cleared['session_epoch']} detached_branch={b_head} sess_changed=True reply2={reply2[:40]!r}"


def scenario_17_model_and_effort_switch(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]

    s1 = c.call("turn.send", {"node_id": root, "prompt": "Reply with one", "model": "haiku", "effort": "low"})
    a1 = s1["assistant_node"]["id"]
    n1, _ = c.wait_turn(a1)
    assert n1["status"] == "done"
    m1 = n1["content"].get("model", "")
    assert "haiku" in m1.lower(), f"turn1 expected haiku, got {m1!r}"
    assert s1["user_node"]["content"].get("effort") == "low"

    s2 = c.call("turn.send", {"node_id": a1, "prompt": "Reply with two", "model": "sonnet", "effort": "medium"})
    a2 = s2["assistant_node"]["id"]
    n2, _ = c.wait_turn(a2)
    assert n2["status"] == "done"
    m2 = n2["content"].get("model", "")
    assert "sonnet" in m2.lower(), f"turn2 expected sonnet, got {m2!r}"
    assert s2["user_node"]["content"].get("effort") == "medium"

    s3 = c.call("turn.send", {"node_id": a2, "prompt": "Reply with three", "model": "haiku", "effort": "low"})
    a3 = s3["assistant_node"]["id"]
    n3, _ = c.wait_turn(a3)
    assert n3["status"] == "done"
    m3 = n3["content"].get("model", "")
    assert "haiku" in m3.lower(), f"turn3 expected haiku, got {m3!r}"
    return f"models=[{m1}, {m2}, {m3}] efforts=[low, medium, low]"


def scenario_18_subagents(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]
    s = c.call(
        "turn.send",
        {
            "node_id": root,
            "prompt": (
                "Spawn one subagent using the Agent tool to read hello.txt and return its first line. "
                "Do not call Read directly yourself; delegate it to the Agent tool."
            ),
        },
    )
    asst_id = s["assistant_node"]["id"]

    def on_req(ev: dict[str, Any]) -> None:
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "allow"})

    node, events = c.wait_turn(asst_id, timeout=150.0, on_control_request=on_req)
    assert node["status"] == "done", f"expected done, got {node}"
    sub_evs = [e for e in events if e.get("event") == "subagent_updated"]
    subs = c.call("subagent.list", {"node_id": root})
    assert len(subs) >= 1, f"expected >=1 subagent in subagent.list, got {subs}; sub_evs={len(sub_evs)}"
    return f"asst={asst_id} subagents={len(subs)} sub_evs={len(sub_evs)} first_status={subs[0].get('status')} desc={subs[0].get('description','')[:40]!r}"


def scenario_19_resume_after_daemon_restart(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]
    s1 = c.call("turn.send", {"node_id": root, "prompt": "Remember the secret code ORBIT64 and reply ok."})
    a1 = s1["assistant_node"]["id"]
    n1, _ = c.wait_turn(a1)
    assert n1["status"] == "done"

    # Restart our daemon
    c = h.restart()
    c.call("events.subscribe", {"project_id": pid})

    s2 = c.call(
        "turn.send",
        {"node_id": a1, "prompt": "What secret code did I ask you to remember? Reply with just that code."},
    )
    a2 = s2["assistant_node"]["id"]
    n2, _ = c.wait_turn(a2)
    assert n2["status"] == "done", f"turn after restart failed: {n2}"
    reply2 = n2["content"].get("text", "")
    assert "orbit64" in reply2.lower(), f"lost context after restart: {reply2!r}"
    return f"a1={a1} restarted=True a2={a2} reply2={reply2[:40]!r}"


def scenario_20_errors(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()

    # Part A: turn.cancel on a running turn
    root_a = c.call("branch.create", {"project_id": pid})["id"]
    sa = c.call(
        "turn.send",
        {"node_id": root_a, "prompt": "Count slowly from 1 to 200, writing each number on its own line with a short word."},
    )
    aa = sa["assistant_node"]["id"]
    cancelled_sent = False

    def on_ev(ev: dict[str, Any]) -> None:
        nonlocal cancelled_sent
        if not cancelled_sent and ev.get("event") in ("assistant_delta", "node_created"):
            if ev.get("event") == "assistant_delta" and ev.get("node_id") == aa:
                cancelled_sent = True
                c.call("turn.cancel", {"node_id": root_a})

    # Fallback: if no delta in 8s, cancel anyway
    deadline = time.monotonic() + 30.0
    na = None
    while time.monotonic() < deadline:
        ev = c.next_event(1.0)
        if ev is None:
            if not cancelled_sent:
                cancelled_sent = True
                c.call("turn.cancel", {"node_id": root_a})
            continue
        on_ev(ev)
        if ev.get("event") == "node_updated":
            node = ev["node"]
            if node["id"] == aa and node["status"] != "streaming":
                na = node
                break
    assert na is not None and na["status"] == "error", f"expected cancelled error node, got {na}"
    assert na["content"].get("end") == "cancelled", f"expected end=cancelled, got {na['content']}"

    # Part B: project folder moved away
    gone = h.make_project("proj-gone", {"a.txt": "hi\n"})
    moved = h.base_dir / f"proj-gone-moved-{int(time.time())}"
    pid_gone = c.call("project.add", {"path": str(gone)})["id"]
    c.call("events.subscribe", {"project_id": pid_gone})
    root_b = c.call("branch.create", {"project_id": pid_gone})["id"]
    os.rename(gone, moved)
    moved_err = ""
    try:
        sb = c.call("turn.send", {"node_id": root_b, "prompt": "Reply ok"})
        ab = sb["assistant_node"]["id"]
        nb, _ = c.wait_turn(ab, timeout=30.0)
        assert nb["status"] == "error", f"expected error when folder moved, got {nb}"
        moved_err = f"node_error:{nb['content'].get('end')}"
    except RpcError as e:
        moved_err = f"rpc_error:{e.code}"
    finally:
        # Re-subscribe back to proj2
        c.call("events.subscribe", {"project_id": pid})

    # Part C: attachment over the 256 KiB text limit
    root_c = c.call("branch.create", {"project_id": pid})["id"]
    big_text = "x" * (300 * 1024)
    att_err = ""
    try:
        c.call(
            "turn.send",
            {
                "node_id": root_c,
                "prompt": "Read big.txt",
                "attachments": [{"kind": "file", "name": "big.txt", "data": big_text}],
            },
        )
        raise AssertionError("expected bad_request for oversized attachment")
    except RpcError as e:
        assert e.code == "bad_request", f"expected bad_request, got {e.code}: {e.message}"
        att_err = f"{e.code}:{e.message[:40]}"

    return f"cancel_end={na['content'].get('end')} moved={moved_err} att_limit={att_err}"


def scenario_21_canvas_layout_roundtrip(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = h.shared.get("s10_root") or c.call("branch.create", {"project_id": pid})["id"]
    layout = {
        "camera": {"x": 120.5, "y": -45.0, "zoom": 1.25},
        "windows": [],
        "sections": [
            {
                "root": root,
                "x": 10.0,
                "y": 20.0,
                "w": 900.0,
                "h": 600.0,
                "chat_w": 420.0,
                "tree": {"leaf": "views"},
                "away": [],
                "flipped": True,
                "folded": False,
                "views_open": True,
                "views_folded": False,
                "views_name": "Notes & Files",
            }
        ],
    }
    c.call("canvas.set", {"project_id": pid, "layout": layout})
    # Restart daemon (zero Claude cost) and verify persistence
    c = h.restart()
    c.call("events.subscribe", {"project_id": pid})
    got = c.call("canvas.get", {"project_id": pid})
    assert got.get("camera") == layout["camera"], f"camera mismatch: {got}"
    secs = got.get("sections", [])
    assert len(secs) == 1 and secs[0]["root"] == root, f"sections mismatch: {got}"
    assert secs[0]["views_name"] == "Notes & Files" and secs[0]["flipped"] is True
    assert secs[0]["tree"] == {"leaf": "views"}
    return f"project={pid} root={root} sections=1 camera={got['camera']} persisted_across_restart=True"


def scenario_22_context_usage_and_cost(h: DaemonHarness) -> str:
    c = h.client
    asst_id = h.shared.get("s01_asst")
    if asst_id is None:
        pid, _ = h.ensure_proj1()
        nodes = c.call("node.list", {"project_id": pid})
        done_assts = [n for n in nodes if n["role"] == "assistant" and n["status"] == "done"]
        assert done_assts, "no done assistant node found for context.usage"
        asst_id = done_assts[-1]["id"]

    ctx = c.call("context.usage", {"node_id": asst_id})
    assert ctx is not None, f"context.usage returned null for node {asst_id}"
    assert ctx["total_tokens"] > 0 and ctx["max_tokens"] > 0, f"bad context.usage: {ctx}"
    assert len(ctx.get("categories", [])) >= 1, f"expected categories: {ctx}"

    cost = c.call("usage.cost", {"days": 1})
    assert cost["total_usd"] > 0, f"expected usage.cost total_usd > 0: {cost}"
    assert len(cost.get("by_canvas", [])) >= 1
    assert len(cost.get("by_chat", [])) >= 1
    assert len(cost.get("by_model", [])) >= 1
    return (
        f"ctx_node={asst_id} tokens={ctx['total_tokens']}/{ctx['max_tokens']} cats={len(ctx['categories'])} "
        f"usage_cost_usd={cost['total_usd']:.6f} models={len(cost['by_model'])}"
    )


def scenario_23_chat_describe_and_auto_title(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]
    s = c.call(
        "turn.send",
        {"node_id": root, "prompt": "Explain in one sentence what a Rust HashMap is."},
    )
    asst_id = s["assistant_node"]["id"]
    n, _ = c.wait_turn(asst_id)
    assert n["status"] == "done"

    nodes = c.call("node.list", {"project_id": pid})
    root_node = next(x for x in nodes if x["id"] == root)
    title = root_node["content"].get("title")
    title_by = root_node["content"].get("title_by")
    assert title and title_by == "agent", f"expected auto-title by agent, got title={title!r} by={title_by!r}"

    desc_res = c.call("chat.describe", {"node_id": root}, timeout=60.0)
    desc = desc_res.get("description", "")
    assert desc and len(desc) <= 200, f"bad description: {desc_res}"
    nodes2 = c.call("node.list", {"project_id": pid})
    root_node2 = next(x for x in nodes2 if x["id"] == root)
    assert root_node2["content"].get("description") == desc
    assert root_node2["content"].get("described_by") == "agent"
    return f"root={root} auto_title={title!r} desc={desc[:60]!r}"


def scenario_24_attachments(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj2()
    root = c.call("branch.create", {"project_id": pid})["id"]
    png_b64 = base64.b64encode(make_tiny_png()).decode("ascii")
    s = c.call(
        "turn.send",
        {
            "node_id": root,
            "prompt": "What is the secret number in clue.txt, and confirm an image was attached.",
            "attachments": [
                {"kind": "file", "name": "clue.txt", "data": "The secret number is 7391."},
                {"kind": "image", "name": "dot.png", "media_type": "image/png", "data": png_b64},
            ],
        },
    )
    asst_id = s["assistant_node"]["id"]
    atts = s["user_node"].get("content", {}).get("attachments", [])
    assert len(atts) == 2, f"expected 2 attachments, got {atts}"
    # Verify attachment.get round-trip
    att_txt = c.call("attachment.get", {"id": atts[0]["id"]})
    att_img = c.call("attachment.get", {"id": atts[1]["id"]})
    assert "7391" in att_txt["data"]
    assert att_img["data"] == png_b64

    n, _ = c.wait_turn(asst_id)
    assert n["status"] == "done", f"expected done, got {n}"
    reply = n["content"].get("text", "")
    assert "7391" in reply, f"Claude did not read text attachment: {reply!r}"
    return f"asst={asst_id} atts=2(text+png) attachment.get_ok=True reply={reply[:60]!r}"


def _proc_table() -> dict[int, tuple[int, int, str]]:
    """Return {pid: (ppid, pgrp, cmdline)} from /proc."""
    out: dict[int, tuple[int, int, str]] = {}
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        pid = int(entry)
        try:
            stat = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8", errors="replace")
            rparen = stat.rfind(")")
            if rparen == -1:
                continue
            fields = stat[rparen + 2 :].split()
            if len(fields) < 3:
                continue
            ppid = int(fields[1])
            pgrp = int(fields[2])
            cmd = (
                Path(f"/proc/{pid}/cmdline")
                .read_bytes()
                .replace(b"\x00", b" ")
                .decode("utf-8", errors="replace")
                .strip()
            )
            out[pid] = (ppid, pgrp, cmd)
        except OSError:
            continue
    return out


def _descendant_pids_and_pgids(root_pid: int) -> tuple[set[int], set[int]]:
    table = _proc_table()
    children_map: dict[int, list[int]] = {}
    for pid, (ppid, _pgrp, _cmd) in table.items():
        children_map.setdefault(ppid, []).append(pid)
    desc: set[int] = set()
    pgids: set[int] = set()
    stack = list(children_map.get(root_pid, []))
    while stack:
        p = stack.pop()
        if p in desc:
            continue
        desc.add(p)
        if p in table:
            pgids.add(table[p][1])
        stack.extend(children_map.get(p, []))
    return desc, pgids


def scenario_25_tool_call_text_offset(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj1()
    root = c.call("branch.create", {"project_id": pid})["id"]
    prompt = (
        "Do these three steps in exact order:\n"
        "1. First, output a short sentence containing the exact token BEFORE_READ_MARKER.\n"
        "2. Next, call the Read tool on hello.txt.\n"
        "3. After reading hello.txt, output a short sentence containing the exact token AFTER_READ_MARKER "
        "and quote the file's text."
    )
    s = c.call("turn.send", {"node_id": root, "prompt": prompt})
    asst_id = s["assistant_node"]["id"]

    def on_req(ev: dict[str, Any]) -> None:
        c.call("permission.respond", {"request_id": ev["request_id"], "decision": "allow"})

    node, events = c.wait_turn(asst_id, on_control_request=on_req)
    assert node["status"] == "done", f"expected done, got {node}"
    content = node.get("content", {})
    text = content.get("text", "")
    tools = content.get("tools", [])
    assert len(tools) >= 1, f"expected >=1 tool call, got none; text={text!r}"

    # Verify tool_use events carried text_offset matching stored ToolCall.text_offset
    ev_offsets = {
        e["id"]: e.get("text_offset")
        for e in events
        if e.get("event") == "tool_use" and e.get("node_id") == asst_id
    }
    offsets: list[int] = []
    for tc in tools:
        off = tc.get("text_offset")
        assert isinstance(off, int), f"tool call missing integer text_offset: {tc}"
        if tc["id"] in ev_offsets:
            assert ev_offsets[tc["id"]] == off, (
                f"tool_use event text_offset={ev_offsets[tc['id']]} != stored {off}"
            )
        offsets.append(off)
    assert offsets == sorted(offsets), f"text_offset not monotonic: {offsets}"

    # Verify text before and after the first tool call is in order
    first_off = offsets[0]
    text_bytes = text.encode("utf-8")
    assert 0 < first_off < len(text_bytes), (
        f"expected 0 < text_offset < len(text_bytes), got offset={first_off}, len={len(text_bytes)}, text={text!r}"
    )
    before_text = text_bytes[:first_off].decode("utf-8")
    after_text = text_bytes[first_off:].decode("utf-8")
    assert "before_read_marker" in before_text.lower(), (
        f"BEFORE_READ_MARKER not before text_offset={first_off}: before={before_text!r} after={after_text!r}"
    )
    assert (
        "after_read_marker" in after_text.lower() or "hello from proj-1" in after_text.lower()
    ), f"AFTER_READ_MARKER/file text not after text_offset={first_off}: after={after_text!r}"
    return (
        f"asst={asst_id} tools={len(tools)} first_tool={tools[0]['name']} "
        f"text_offset={first_off}/{len(text_bytes)} before_ok=True after_ok=True"
    )


def scenario_26_crash_recovery_mid_stream(h: DaemonHarness) -> str:
    c = h.client
    pid, _ = h.ensure_proj1()
    root = c.call("branch.create", {"project_id": pid})["id"]
    prompt = (
        "Do these three steps in exact order without extra explanation:\n"
        "1. First, output the exact phrase: BLOCK_ONE_SAVED.\n"
        "2. Next, call the Read tool on hello.txt.\n"
        "3. After reading hello.txt, list the numbers 1 through 120, one number per line."
    )
    s = c.call("turn.send", {"node_id": root, "prompt": prompt, "effort": "low"})
    asst_id = s["assistant_node"]["id"]

    saw_tool_result = False
    post_tool_deltas = 0
    post_tool_chars = 0
    deadline = time.monotonic() + 90.0
    while time.monotonic() < deadline:
        ev = c.next_event(1.0)
        if ev is None:
            continue
        etype = ev.get("event")
        if etype == "control_request":
            c.call("permission.respond", {"request_id": ev["request_id"], "decision": "allow"})
        elif etype == "tool_result" and ev.get("node_id") == asst_id:
            saw_tool_result = True
        elif etype == "assistant_delta" and ev.get("node_id") == asst_id and saw_tool_result:
            post_tool_deltas += 1
            post_tool_chars += len(ev.get("text", ""))
            if post_tool_deltas >= 3:
                break
        elif etype == "node_updated":
            node = ev.get("node", {})
            if node.get("id") == asst_id and node.get("status") != "streaming":
                content = node.get("content", {})
                if node.get("status") == "error" and (
                    content.get("end") == "rate_limited"
                    or content.get("api_status") == 429
                    or check_usage_limit_text(content.get("error"))
                ):
                    raise UsageLimitError(f"Rate/usage limit hit: {content.get('error')}")
                raise AssertionError(f"turn finished before we could kill daemon mid-stream: {node}")

    assert saw_tool_result and post_tool_deltas >= 1, (
        f"did not reach mid-stream after tool_result (saw_tool_result={saw_tool_result}, deltas={post_tool_deltas})"
    )

    # Snapshot daemon child processes before crashing the daemon with SIGKILL
    assert h.proc is not None
    daemon_pid = h.proc.pid
    desc_pids, child_pgids = _descendant_pids_and_pgids(daemon_pid)
    # Remove daemon's own pgid if any child shared it (children use process_group(0))
    child_pgids.discard(os.getpgid(daemon_pid))

    # Simulate abrupt crash (SIGKILL)
    h.proc.kill()
    h.proc.wait(timeout=5)
    h.proc = None
    if h.client is not None:
        h.client.close()
        h.client = None
    if h.log_fp is not None:
        h.log_fp.close()
        h.log_fp = None

    # Check whether any child claude process is left behind (poll up to 5s)
    leftover: list[tuple[int, str]] = []
    check_deadline = time.monotonic() + 5.0
    while time.monotonic() < check_deadline:
        table = _proc_table()
        alive = []
        for p, (_ppid, pg, cmd) in table.items():
            if p in desc_pids or (pg in child_pgids and "claude" in cmd.lower()):
                alive.append((p, cmd))
        leftover = alive
        if not leftover:
            break
        time.sleep(0.2)

    # Clean up any leaked child process groups so we don't leave orphans on the host
    if leftover:
        for pg in child_pgids:
            try:
                os.killpg(pg, signal.SIGKILL)
            except OSError:
                pass
        for p, _ in leftover:
            try:
                os.kill(p, signal.SIGKILL)
            except OSError:
                pass

    # Restart daemon and verify crash recovery state
    c = h.start()
    c.call("events.subscribe", {"project_id": pid})
    nodes = c.call("node.list", {"project_id": pid})
    recovered = next((n for n in nodes if n["id"] == asst_id), None)
    assert recovered is not None, f"node {asst_id} missing after restart"
    assert recovered["status"] == "error", f"expected status=error after crash, got {recovered}"
    end_reason = recovered.get("content", {}).get("end")
    assert end_reason == "daemon_restarted", f"expected end=daemon_restarted, got {recovered['content']}"
    kept_text = recovered.get("content", {}).get("text", "")
    assert "block_one_saved" in kept_text.lower(), (
        f"lost finished block text across crash: kept_text={kept_text!r}"
    )
    assert len(leftover) == 0, (
        f"claude process(es) left behind after daemon SIGKILL: {leftover}"
    )
    return (
        f"asst={asst_id} killed_after_deltas={post_tool_deltas} status={recovered['status']} "
        f"end={end_reason} kept_len={len(kept_text)} block1_ok=True leftover_procs=0"
    )


SCENARIOS: list[tuple[int, str, str, Callable[[DaemonHarness], str]]] = [
    (1, "send_stream", "core", scenario_01_send_stream),
    (2, "permission_allow_once", "permissions", scenario_02_permission_allow_once),
    (3, "permission_allow_always_remove", "permissions", scenario_03_permission_allow_always_and_remove),
    (4, "permission_deny", "permissions", scenario_04_permission_deny),
    (5, "permission_deny_reason", "permissions", scenario_05_deny_with_reason),
    (6, "permission_timeout_10s", "permissions", scenario_06_permission_timeout),
    (7, "plan_mode", "modes", scenario_07_plan_mode),
    (8, "auto_mode", "modes", scenario_08_auto_mode),
    (9, "bypass_mode", "modes", scenario_09_bypass_mode),
    (10, "branch_and_turn", "branching", scenario_10_branch_and_turn),
    (11, "retry_edit_promote", "branching", scenario_11_retry_edit_promote),
    (12, "branch_dock_undock", "branching", scenario_12_branch_dock_undock),
    (13, "reply_update_hidden_display", "chat_features", scenario_13_reply_update_hidden_display_text),
    (14, "btw_aside_branch", "chat_features", scenario_14_btw_aside_and_branch),
    (15, "views_linked_update", "views", scenario_15_views_linked_and_update),
    (16, "chat_clear", "chat_features", scenario_16_chat_clear),
    (17, "model_effort_switch", "models", scenario_17_model_and_effort_switch),
    (18, "subagents", "subagents", scenario_18_subagents),
    (19, "resume_after_restart", "persistence", scenario_19_resume_after_daemon_restart),
    (20, "errors_cancel_moved_attlimit", "errors", scenario_20_errors),
    (21, "canvas_layout_roundtrip", "persistence", scenario_21_canvas_layout_roundtrip),
    (22, "context_usage_and_cost", "telemetry", scenario_22_context_usage_and_cost),
    (23, "chat_describe_auto_title", "chat_features", scenario_23_chat_describe_and_auto_title),
    (24, "attachments_text_png", "attachments", scenario_24_attachments),
    (25, "tool_call_text_offset", "ordering", scenario_25_tool_call_text_offset),
    (26, "crash_recovery_mid_stream", "persistence", scenario_26_crash_recovery_mid_stream),
]


def load_saved_results() -> dict[str, Any]:
    if RESULTS_JSON.exists():
        try:
            return json.loads(RESULTS_JSON.read_text(encoding="utf-8"))
        except Exception:
            pass
    return {}


def save_results(data: dict[str, Any]) -> None:
    RESULTS_JSON.parent.mkdir(parents=True, exist_ok=True)
    RESULTS_JSON.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("scenarios", nargs="*", type=int, help="Scenario numbers to run (default: all)")
    ap.add_argument("--from", dest="from_num", type=int, default=None, help="Run from scenario N onward")
    ap.add_argument("--fresh", action="store_true", help="Wipe tmp/real3 state before starting")
    args = ap.parse_args()

    selected = SCENARIOS
    if args.scenarios:
        want = set(args.scenarios)
        selected = [s for s in SCENARIOS if s[0] in want]
    elif args.from_num is not None:
        selected = [s for s in SCENARIOS if s[0] >= args.from_num]

    daemon_bin = find_daemon_bin()
    print(f"Using daemon: {daemon_bin}")
    print(f"Using claude wrapper: {REAL_CLAUDE_BIN}")
    print(f"Processes used so far: {count_real_processes()}/{MAX_PROCESS_BUDGET}")

    h = DaemonHarness(daemon_bin, TMP_DIR)
    h.prepare_dirs(fresh=args.fresh)
    saved = {} if (args.fresh and not args.scenarios and args.from_num is None) else load_saved_results()
    waited_usage_limit = False

    h.start()
    try:
        for num, name, group, fn in selected:
            procs = count_real_processes()
            if procs >= MAX_PROCESS_BUDGET:
                msg = f"NOT RUN (budget limit {procs}/{MAX_PROCESS_BUDGET})"
                print(f"[{num:02d}] {name}: NOT RUN | {msg}")
                saved[str(num)] = {
                    "num": num,
                    "name": name,
                    "group": group,
                    "status": "NOT RUN",
                    "evidence": msg,
                    "cost_usd": 0.0,
                }
                save_results(saved)
                continue

            while True:
                before = snapshot_costs()
                t0 = time.monotonic()
                try:
                    evidence = fn(h)
                    dt = time.monotonic() - t0
                    after = snapshot_costs()
                    cost = delta_cost(before, after)
                    print(f"[{num:02d}] {name}: PASS ({dt:.1f}s, ${cost:.6f}) | {evidence}", flush=True)
                    saved[str(num)] = {
                        "num": num,
                        "name": name,
                        "group": group,
                        "status": "PASS",
                        "evidence": evidence,
                        "cost_usd": cost,
                        "duration_s": round(dt, 1),
                    }
                    save_results(saved)
                    break
                except UsageLimitError as e:
                    after = snapshot_costs()
                    cost = delta_cost(before, after)
                    print(f"[{num:02d}] {name}: USAGE LIMIT ({e})", flush=True)
                    if not waited_usage_limit:
                        waited_usage_limit = True
                        print("Waiting 20 minutes once for claude2 usage limit reset...", flush=True)
                        time.sleep(20 * 60)
                        continue
                    saved[str(num)] = {
                        "num": num,
                        "name": name,
                        "group": group,
                        "status": "NOT RUN",
                        "evidence": f"usage limit: {e}",
                        "cost_usd": cost,
                    }
                    save_results(saved)
                    # Mark remaining as NOT RUN
                    for r_num, r_name, r_group, _ in selected:
                        if r_num > num:
                            saved[str(r_num)] = {
                                "num": r_num,
                                "name": r_name,
                                "group": r_group,
                                "status": "NOT RUN",
                                "evidence": "stopped after claude2 usage limit",
                                "cost_usd": 0.0,
                            }
                    save_results(saved)
                    return 2
                except Exception as e:
                    dt = time.monotonic() - t0
                    after = snapshot_costs()
                    cost = delta_cost(before, after)
                    tb = traceback.format_exc().splitlines()[-1]
                    print(f"[{num:02d}] {name}: FAIL ({dt:.1f}s, ${cost:.6f}) | {tb}", flush=True)
                    saved[str(num)] = {
                        "num": num,
                        "name": name,
                        "group": group,
                        "status": "FAIL",
                        "evidence": f"{type(e).__name__}: {e}",
                        "cost_usd": cost,
                        "duration_s": round(dt, 1),
                    }
                    save_results(saved)
                    break
    finally:
        h.stop()

    passed = sum(1 for v in saved.values() if v.get("status") == "PASS")
    failed = sum(1 for v in saved.values() if v.get("status") == "FAIL")
    not_run = sum(1 for v in saved.values() if v.get("status") == "NOT RUN")
    total_all = sum(snapshot_costs().values())
    print(
        f"\nSummary: PASS={passed} FAIL={failed} NOT_RUN={not_run} "
        f"processes={count_real_processes()}/{MAX_PROCESS_BUDGET} total_stdout_usd=${total_all:.6f}"
    )
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
