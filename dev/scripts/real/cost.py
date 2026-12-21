#!/usr/bin/env python3
"""
Cost check: end-to-end verification of the Cost, Context and Usage numbers, from the real Claude CLI's
stdout through SQLite and the protocol to the Settings UI.

Spends real quota (a handful of Haiku turns, one on Sonnet), so the real turns run under lib/realrun.py:
CLERSE_REAL=1 required; ledger lock, $50 check, provisional reserve row replaced by the real spend at exit;
the daemon's `claude` is the capped wrapper ($0.50 per process, at most 6 processes). Drives `clerse-daemon`
over its Unix socket, then (unless --no-ui) the app in a headless sway with the fake claude (no quota) and
reads the Usage and Cost pages back by OCR (magick, tesseract). Outputs under <.runs>/real/cost/:
work/ (daemon data, expected.json), shots/ (the UI screenshots), runs/<time>/ (the run's wrapper and each
process's stdout).

Usage:
  CLERSE_REAL=1 python3 dev/scripts/real/cost.py            # real turns + assertions + headless UI check
  CLERSE_REAL=1 python3 dev/scripts/real/cost.py --no-ui    # real turns + protocol assertions only
  python3 dev/scripts/real/cost.py --ui-only                # reuse work/ from an earlier run for the UI check (no quota)
"""

from __future__ import annotations

import argparse
import datetime
import json
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "lib"))
from daemon_client import DaemonClient, DaemonHarness, find_binaries  # noqa: E402
from realrun import ensure_guarded, micros, run_spend, runs_dir  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[3]
OUT_BASE = runs_dir() / "real/cost"
SHOTS_DIR = OUT_BASE / "shots"
TMP_DIR = OUT_BASE / "work"

PROCESS_CAP_USD = 0.50
MAX_NEW_PROCESSES = 6  # also the guard's process limit: the run's `claude` cannot start a seventh

# Set in main() from the guard (the real run's capture dir, wrapper and model).
REAL_OUT_DIR = Path()
REAL_CLAUDE_BIN = Path()
REAL_MODEL = "haiku"


def snapshot_ndjson_lines() -> dict[str, int]:
    """Map each claude-*.ndjson filename to its current line count."""
    out: dict[str, int] = {}
    if not REAL_OUT_DIR.exists():
        return out
    for p in sorted(REAL_OUT_DIR.glob("claude-*.ndjson")):
        try:
            with p.open("r", encoding="utf-8", errors="replace") as f:
                out[p.name] = sum(1 for _ in f)
        except OSError:
            pass
    return out


def read_new_ndjson_lines(before: dict[str, int]) -> list[tuple[str, dict[str, Any]]]:
    """Return all newly appended JSON objects across claude-*.ndjson since `before`."""
    out: list[tuple[str, dict[str, Any]]] = []
    if not REAL_OUT_DIR.exists():
        return out
    for p in sorted(REAL_OUT_DIR.glob("claude-*.ndjson")):
        start = before.get(p.name, 0)
        try:
            with p.open("r", encoding="utf-8", errors="replace") as f:
                for idx, raw in enumerate(f):
                    if idx < start:
                        continue
                    raw = raw.strip()
                    if not raw:
                        continue
                    try:
                        m = json.loads(raw)
                    except json.JSONDecodeError:
                        continue
                    if isinstance(m, dict):
                        out.append((p.name, m))
        except OSError:
            pass
    return out


def cli_turn_cost(result_msg: dict[str, Any]) -> float:
    """CLI's own cost for one turn: sum of model_usage_since_last_result[*].costUSD,
    falling back to total_cost_usd."""
    muslr = result_msg.get("model_usage_since_last_result")
    if isinstance(muslr, dict) and muslr:
        vals = [entry.get("costUSD") for entry in muslr.values() if isinstance(entry, dict)]
        if vals and all(isinstance(v, (int, float)) for v in vals):
            return float(sum(vals))
    tc = result_msg.get("total_cost_usd")
    if isinstance(tc, (int, float)):
        return float(tc)
    return 0.0


def cli_turn_usage(result_msg: dict[str, Any]) -> dict[str, int] | None:
    """Extract the four TurnUsage token fields from a CLI result.usage object."""
    u = result_msg.get("usage")
    if not isinstance(u, dict):
        return None
    fields = {
        "input_tokens": int(u.get("input_tokens") or 0),
        "cache_creation_input_tokens": int(u.get("cache_creation_input_tokens") or 0),
        "cache_read_input_tokens": int(u.get("cache_read_input_tokens") or 0),
        "output_tokens": int(u.get("output_tokens") or 0),
    }
    return fields if sum(fields.values()) > 0 else None


def cli_rate_limit_windows(msg: dict[str, Any]) -> dict[str, dict[str, Any]]:
    """Mirror of daemon parser.rs parse_rate_limit."""
    info = msg.get("rate_limit_info")
    if not isinstance(info, dict):
        return {}

    def parse_entry(entry: Any) -> dict[str, Any] | None:
        if not isinstance(entry, dict):
            return None
        util = entry.get("utilization")
        resets = entry.get("resetsAt")
        if not isinstance(util, (int, float)) or not isinstance(resets, (int, float)):
            return None
        return {
            "utilization": float(util),
            "resets_at": int(resets) * 1000,
            "status": str(entry.get("status") or ""),
        }

    out: dict[str, dict[str, Any]] = {}
    uw = info.get("unifiedWindows")
    if isinstance(uw, dict):
        for k, entry in uw.items():
            parsed = parse_entry(entry)
            if parsed is not None:
                out[str(k)] = parsed
    if not out and isinstance(info.get("rateLimitType"), str):
        parsed = parse_entry(info)
        if parsed is not None:
            out[info["rateLimitType"]] = parsed
    return out


class CostHarness(DaemonHarness):
    def __init__(self, daemon_bin: Path, base_dir: Path):
        super().__init__(daemon_bin, base_dir, REAL_CLAUDE_BIN, REAL_MODEL,
                         extra_dirs=(base_dir / "cost-proj", REAL_OUT_DIR, SHOTS_DIR))
        self.project_dir = base_dir / "cost-proj"

    def prepare_fresh(self) -> None:
        self.prepare_dirs(fresh=True)
        (self.project_dir / "hello.txt").write_text("Hello from costcheck project\n", encoding="utf-8")


def format_cents(v: float) -> str:
    v = v if (v == v and v > 0.0) else 0.0
    total_cents = round(v * 100.0)
    dollars, cents = divmod(total_cents, 100)
    return f"${dollars:,}.{cents:02d}"


def format_money(v: float) -> str:
    if not (v == v and v > 0.0):
        return "$0"
    if v >= 1000.0:
        return f"${v / 1000.0:.1f}k"
    if v >= 1.0:
        return f"${round(v)}"
    return format_cents(v)


def format_tokens(v: int) -> str:
    if v >= 1_000_000_000:
        return f"{v / 1e9:.1f}B"
    if v >= 1_000_000:
        return f"{v / 1e6:.1f}M"
    if v >= 1_000:
        return f"{round(v / 1e3)}k"
    return str(v)


def wait_context_settled(client: DaemonClient, node_id: int, timeout: float = 5.0) -> dict[str, Any] | None:
    """Wait briefly for context.usage to be populated after result (daemon waits up to 3s)."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        ctx = client.call("context.usage", {"node_id": node_id})
        if ctx is not None:
            return ctx
        time.sleep(0.25)
    return client.call("context.usage", {"node_id": node_id})


def run_protocol_checks(daemon_bin: Path) -> tuple[bool, dict[str, Any]]:
    h = CostHarness(daemon_bin, TMP_DIR)
    h.prepare_fresh()

    before_all = snapshot_ndjson_lines()
    checks: list[dict[str, Any]] = []

    def record(name: str, expected: str, actual: str, ok: bool, detail: str = "") -> None:
        checks.append(
            {
                "check": name,
                "expected": expected,
                "actual": actual,
                "pass": ok,
                "detail": detail,
            }
        )
        status = "PASS" if ok else "FAIL"
        print(f"[{status}] {name}: expected={expected} actual={actual}" + (f" ({detail})" if detail else ""), flush=True)

    c = h.start()
    try:
        proj = c.call("project.add", {"path": str(h.project_dir)})
        pid = proj["id"]
        proj_name = proj["name"]
        c.call("events.subscribe", {"project_id": pid})

        # Two chats (two sections)
        chat1_root = c.call("branch.create", {"project_id": pid})["id"]
        c.call("chat.update", {"node_id": chat1_root, "title": "Section Alpha", "by": "owner"})
        chat2_root = c.call("branch.create", {"project_id": pid})["id"]
        c.call("chat.update", {"node_id": chat2_root, "title": "Section Beta", "by": "owner"})

        turn_records: list[dict[str, Any]] = []

        # --- Turn 1 (Chat 1): plain turn (haiku) ---
        snap1 = snapshot_ndjson_lines()
        s1 = c.call(
            "turn.send",
            {"node_id": chat1_root, "prompt": "Remember the codeword CEDAR12 and reply with the single word: ok"},
        )
        a1 = s1["assistant_node"]["id"]
        n1, _ = c.wait_turn(a1)
        ctx1 = wait_context_settled(c, a1)
        lines1 = read_new_ndjson_lines(snap1)
        turn_records.append(
            {"label": "T1 plain (haiku)", "chat_root": chat1_root, "node": n1, "ctx": ctx1, "cli_lines": lines1}
        )
        assert n1["status"] == "done", f"T1 failed: {n1}"

        # --- Turn 2 (Chat 1): resumed turn in same chat (haiku, live process reuse) ---
        snap2 = snapshot_ndjson_lines()
        s2 = c.call(
            "turn.send",
            {"node_id": a1, "prompt": "What codeword did I ask you to remember? Reply with just that word."},
        )
        a2 = s2["assistant_node"]["id"]
        n2, _ = c.wait_turn(a2)
        ctx2 = wait_context_settled(c, a2)
        lines2 = read_new_ndjson_lines(snap2)
        turn_records.append(
            {"label": "T2 resumed (haiku)", "chat_root": chat1_root, "node": n2, "ctx": ctx2, "cli_lines": lines2}
        )
        assert n2["status"] == "done", f"T2 failed: {n2}"

        # --- Turn 3 (Chat 1): model switch to sonnet (spawns --resume --fork-session) ---
        snap3 = snapshot_ndjson_lines()
        s3 = c.call(
            "turn.send",
            {"node_id": a2, "prompt": "Reply with the single word: two", "model": "sonnet", "effort": "low"},
        )
        a3 = s3["assistant_node"]["id"]
        n3, _ = c.wait_turn(a3)
        ctx3 = wait_context_settled(c, a3)
        lines3 = read_new_ndjson_lines(snap3)
        turn_records.append(
            {"label": "T3 model-switch (sonnet)", "chat_root": chat1_root, "node": n3, "ctx": ctx3, "cli_lines": lines3}
        )
        assert n3["status"] == "done", f"T3 failed: {n3}"

        # --- Turn 4 (Chat 2): tool call in ask mode, approve via socket (haiku) ---
        c.call("chat.set_mode", {"node_id": chat2_root, "mode": "ask"})
        snap4 = snapshot_ndjson_lines()
        s4 = c.call(
            "turn.send",
            {"node_id": chat2_root, "prompt": "Use the Write tool to create note.txt containing hi, then reply done."},
        )
        a4 = s4["assistant_node"]["id"]
        asked_tools: list[str] = []

        def on_req4(ev: dict[str, Any]) -> None:
            asked_tools.append(ev["tool_name"])
            c.call("permission.respond", {"request_id": ev["request_id"], "decision": "allow"})

        n4, _ = c.wait_turn(a4, on_control_request=on_req4)
        ctx4 = wait_context_settled(c, a4)
        lines4 = read_new_ndjson_lines(snap4)
        turn_records.append(
            {
                "label": "T4 tool-call (haiku)",
                "chat_root": chat2_root,
                "node": n4,
                "ctx": ctx4,
                "cli_lines": lines4,
                "asked_tools": asked_tools,
            }
        )
        assert n4["status"] == "done", f"T4 failed: {n4}"
        assert len(asked_tools) >= 1, "T4 did not trigger permission request in ask mode"

        # --- Turn 5 (Chat 2): stopped mid-stream ---
        snap5 = snapshot_ndjson_lines()
        s5 = c.call(
            "turn.send",
            {
                "node_id": a4,
                "prompt": "Count slowly from 1 to 200, writing each number on its own line with a short word.",
            },
        )
        a5 = s5["assistant_node"]["id"]
        cancelled_sent = False
        n5 = None
        deadline = time.monotonic() + 30.0
        while time.monotonic() < deadline:
            ev = c.next_event(1.0)
            if ev is None:
                if not cancelled_sent:
                    cancelled_sent = True
                    c.call("turn.cancel", {"node_id": chat2_root})
                continue
            if not cancelled_sent and ev.get("event") == "assistant_delta" and ev.get("node_id") == a5:
                cancelled_sent = True
                c.call("turn.cancel", {"node_id": chat2_root})
            if ev.get("event") == "node_updated":
                node = ev["node"]
                if node["id"] == a5 and node["status"] != "streaming":
                    n5 = node
                    break
        assert n5 is not None and n5["status"] == "error" and n5["content"].get("end") == "cancelled", f"T5 unexpected: {n5}"
        time.sleep(0.5)
        lines5 = read_new_ndjson_lines(snap5)
        turn_records.append(
            {"label": "T5 stopped mid-stream", "chat_root": chat2_root, "node": n5, "ctx": None, "cli_lines": lines5}
        )

        # Check process count cap
        after_all = snapshot_ndjson_lines()
        new_files = sorted(
            REAL_OUT_DIR / name for name in after_all.keys() if name not in before_all
        )
        record(
            "process_budget",
            f"<= {MAX_NEW_PROCESSES}",
            str(len(new_files)),
            len(new_files) <= MAX_NEW_PROCESSES,
            ", ".join(p.name for p in new_files),
        )

        # --- (a) Per-turn stored cost & tokens vs CLI stdout ---
        turn_sums_usd = 0.0
        by_chat_expected: dict[int, dict[str, Any]] = {
            chat1_root: {"usd": 0.0, "tokens": 0, "name": "Section Alpha"},
            chat2_root: {"usd": 0.0, "tokens": 0, "name": "Section Beta"},
        }
        by_model_expected: dict[str, dict[str, Any]] = {}
        tot_uncached = 0
        tot_cached = 0
        tot_output = 0

        for tr in turn_records:
            label = tr["label"]
            node = tr["node"]
            content = node.get("content", {})
            results = [m for _, m in tr["cli_lines"] if m.get("type") == "result"]
            if tr["label"].startswith("T5"):
                cli_cost = sum(cli_turn_cost(r) for r in results) if results else None
                stored_cost = content.get("cost_usd")
                ok = (cli_cost is None and stored_cost is None) or (
                    cli_cost is not None and stored_cost is not None and abs(cli_cost - stored_cost) < 1e-6
                )
                record(
                    f"(a) {label} cost",
                    str(cli_cost),
                    str(stored_cost),
                    ok,
                    f"cli_results={len(results)}",
                )
                continue

            assert len(results) == 1, f"{label}: expected 1 CLI result, got {len(results)}"
            res = results[0]
            expected_cost = cli_turn_cost(res)
            stored_cost = content.get("cost_usd")
            ok_cost = isinstance(stored_cost, (int, float)) and abs(stored_cost - expected_cost) < 1e-6
            record(
                f"(a) {label} cost",
                f"${expected_cost:.6f}",
                f"${stored_cost:.6f}" if isinstance(stored_cost, (int, float)) else str(stored_cost),
                ok_cost,
            )

            expected_usage = cli_turn_usage(res)
            stored_usage = content.get("usage")
            ok_usage = stored_usage == expected_usage
            record(
                f"(a) {label} tokens",
                json.dumps(expected_usage, sort_keys=True),
                json.dumps(stored_usage, sort_keys=True),
                ok_usage,
            )

            turn_sums_usd += expected_cost
            t_total = sum(expected_usage.values()) if expected_usage else 0
            if expected_usage:
                tot_uncached += expected_usage["input_tokens"] + expected_usage["cache_creation_input_tokens"]
                tot_cached += expected_usage["cache_read_input_tokens"]
                tot_output += expected_usage["output_tokens"]

            by_chat_expected[tr["chat_root"]]["usd"] += expected_cost
            by_chat_expected[tr["chat_root"]]["tokens"] += t_total

            model_name = content.get("model") or "unknown"
            me = by_model_expected.setdefault(model_name, {"usd": 0.0, "tokens": 0})
            me["usd"] += expected_cost
            me["tokens"] += t_total

        # --- (b) Protocol usage.cost vs sums of (a) ---
        tz_offset_min = int(datetime.datetime.now().astimezone().utcoffset().total_seconds() // 60)
        cost_rep = c.call("usage.cost", {"days": 30, "tz_offset_min": tz_offset_min})

        record(
            "(b) usage.cost 30d total",
            f"${turn_sums_usd:.6f}",
            f"${cost_rep['total_usd']:.6f}",
            abs(cost_rep["total_usd"] - turn_sums_usd) < 1e-6,
        )
        today_bar = cost_rep["days"][-1]
        record(
            "(b) usage.cost today bar",
            f"${turn_sums_usd:.6f}",
            f"${today_bar['usd']:.6f}",
            abs(today_bar["usd"] - turn_sums_usd) < 1e-6,
            f"day={today_bar['day']}",
        )
        # Tokens rollup
        toks = cost_rep.get("tokens") or {}
        record(
            "(b) usage.cost tokens",
            f"uncached={tot_uncached} cached={tot_cached} out={tot_output}",
            f"uncached={toks.get('input_uncached')} cached={toks.get('input_cached')} out={toks.get('output')}",
            toks.get("input_uncached") == tot_uncached
            and toks.get("input_cached") == tot_cached
            and toks.get("output") == tot_output,
        )
        # Per canvas
        by_canvas = cost_rep.get("by_canvas", [])
        tot_all_tokens = tot_uncached + tot_cached + tot_output
        ok_canvas = (
            len(by_canvas) == 1
            and abs(by_canvas[0]["usd"] - turn_sums_usd) < 1e-6
            and by_canvas[0]["tokens"] == tot_all_tokens
        )
        record(
            "(b) usage.cost by_canvas",
            f"1 canvas ${turn_sums_usd:.6f} {tot_all_tokens}tok",
            f"{len(by_canvas)} canvas " + (f"${by_canvas[0]['usd']:.6f} {by_canvas[0]['tokens']}tok" if by_canvas else "none"),
            ok_canvas,
        )
        # Per section (by_chat)
        got_chats = {row["root_node"]: row for row in cost_rep.get("by_chat", [])}
        for root_id, exp in by_chat_expected.items():
            got = got_chats.get(root_id)
            ok_chat = (
                got is not None
                and abs(got["usd"] - exp["usd"]) < 1e-6
                and got["tokens"] == exp["tokens"]
            )
            record(
                f"(b) usage.cost by_chat ({exp['name']})",
                f"${exp['usd']:.6f} {exp['tokens']}tok",
                f"${got['usd']:.6f} {got['tokens']}tok" if got else "missing",
                ok_chat,
            )
        # Per model
        got_models = {row["model"]: row for row in cost_rep.get("by_model", [])}
        ok_models_len = len(got_models) == len(by_model_expected)
        for mname, exp in by_model_expected.items():
            got = got_models.get(mname)
            ok_m = (
                ok_models_len
                and got is not None
                and abs(got["usd"] - exp["usd"]) < 1e-6
                and got["tokens"] == exp["tokens"]
            )
            record(
                f"(b) usage.cost by_model ({mname})",
                f"${exp['usd']:.6f} {exp['tokens']}tok",
                f"${got['usd']:.6f} {got['tokens']}tok" if got else "missing",
                ok_m,
            )

        # --- (c) Context meter numbers for the last completed turn (T4) vs CLI ---
        last_completed = turn_records[3]  # T4
        ctx_resps = [
            m.get("response", {}).get("response")
            for _, m in last_completed["cli_lines"]
            if m.get("type") == "control_response"
            and isinstance(m.get("response", {}).get("response"), dict)
            and "totalTokens" in m.get("response", {}).get("response", {})
        ]
        cli_ctx = ctx_resps[-1] if ctx_resps else None
        got_ctx = last_completed["ctx"]
        if cli_ctx is not None and got_ctx is not None:
            ok_ctx = (
                got_ctx["total_tokens"] == cli_ctx["totalTokens"]
                and got_ctx["max_tokens"] == cli_ctx["maxTokens"]
                and got_ctx.get("auto_compact_threshold") == cli_ctx.get("autoCompactThreshold")
            )
            record(
                "(c) context.usage (T4 last completed)",
                f"{cli_ctx['totalTokens']}/{cli_ctx['maxTokens']} (compact={cli_ctx.get('autoCompactThreshold')})",
                f"{got_ctx['total_tokens']}/{got_ctx['max_tokens']} (compact={got_ctx.get('auto_compact_threshold')})",
                ok_ctx,
            )
        else:
            record(
                "(c) context.usage (T4 last completed)",
                f"cli_ctx={'present' if cli_ctx else 'none'}",
                f"daemon_ctx={'present' if got_ctx else 'none'}",
                cli_ctx is None and got_ctx is None,
            )

        # --- (d) Usage report (global/usage.claude) vs CLI rate_limit_event ---
        all_new_lines = read_new_ndjson_lines(before_all)
        expected_windows: dict[str, dict[str, Any]] = {}
        for _, m in all_new_lines:
            if m.get("type") == "rate_limit_event":
                for k, w in cli_rate_limit_windows(m).items():
                    expected_windows[k] = w

        daemon_usage = c.call("settings.get", {"scope": "global", "key": "usage.claude"})
        if not expected_windows:
            record("(d) usage.claude", "None", str(daemon_usage), daemon_usage is None)
        else:
            got_windows = (daemon_usage or {}).get("windows", {})
            ok_u = True
            diffs: list[str] = []
            for k, ew in expected_windows.items():
                gw = got_windows.get(k)
                if not gw:
                    ok_u = False
                    diffs.append(f"missing {k}")
                else:
                    if abs(gw["utilization"] - ew["utilization"]) > 1e-9 or gw["resets_at"] != ew["resets_at"]:
                        ok_u = False
                        diffs.append(f"{k}: exp={ew} got={gw}")
            exp_summary = ", ".join(
                f"{k}={round(w['utilization']*100)}%@{w['resets_at']}" for k, w in sorted(expected_windows.items())
            )
            got_summary = ", ".join(
                f"{k}={round(w['utilization']*100)}%@{w['resets_at']}" for k, w in sorted(got_windows.items())
            )
            record("(d) usage.claude", exp_summary, got_summary, ok_u, "; ".join(diffs))

        # The ledger row is written by the guard (lib/realrun.py) when this run ends; this is the sum it will charge.
        ledger_usd = run_spend(REAL_OUT_DIR, micros(PROCESS_CAP_USD)).usd / 1_000_000.0
        print(f"Real spend charged to the ledger at exit: ${ledger_usd:.6f} across {len(new_files)} processes", flush=True)

        summary = {
            "project_name": proj_name,
            "cost_report": cost_rep,
            "daemon_usage": daemon_usage,
            "ledger_usd": ledger_usd,
            "new_files": [p.name for p in new_files],
            "checks": checks,
            "ui_expected": {
                "total": format_money(cost_rep["total_usd"]),
                "today_cents": format_cents(cost_rep["days"][-1]["usd"]),
                "avg_cents": format_cents(cost_rep["total_usd"] / len(cost_rep["days"])),
                "by_canvas": [
                    {
                        "name": r["name"],
                        "cost": format_cents(r["usd"]),
                        "share": f"{(r['usd'] / cost_rep['total_usd'] * 100.0):.1f}%",
                        "tokens": format_tokens(r["tokens"]),
                    }
                    for r in cost_rep["by_canvas"]
                ],
                "by_chat": [
                    {
                        "name": r["name"],
                        "cost": format_cents(r["usd"]),
                        "share": f"{(r['usd'] / cost_rep['total_usd'] * 100.0):.1f}%",
                        "tokens": format_tokens(r["tokens"]),
                    }
                    for r in cost_rep["by_chat"]
                ],
                "by_model": [
                    {
                        "name": r["model"],
                        "cost": format_cents(r["usd"]),
                        "share": f"{(r['usd'] / cost_rep['total_usd'] * 100.0):.1f}%",
                        "tokens": format_tokens(r["tokens"]),
                    }
                    for r in cost_rep["by_model"]
                ],
                "usage_pcts": {
                    k: f"{round(max(0.0, min(1.0, w['utilization'])) * 100.0)}%"
                    for k, w in sorted(((daemon_usage or {}).get("windows") or {}).items())
                },
            },
        }
        (TMP_DIR / "expected.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
        all_ok = all(ch["pass"] for ch in checks)
        return all_ok, summary
    finally:
        h.stop()


def ocr_crop(png_path: Path, crop: str | None = None) -> str:
    tmp = TMP_DIR / "ocr-tmp.png"
    cmd = ["magick", str(png_path)]
    if crop:
        cmd += ["-crop", crop, "+repage", "-resize", "300%"]
    else:
        cmd += ["-resize", "200%"]
    cmd += ["-colorspace", "Gray", "-negate", "-normalize", str(tmp)]
    subprocess.run(cmd, check=True)
    res = subprocess.run(["tesseract", str(tmp), "-", "--psm", "6"], capture_output=True, text=True, check=True)
    return " ".join(res.stdout.split())


def run_ui_checks(daemon_bin: Path, summary: dict[str, Any]) -> tuple[bool, list[dict[str, Any]]]:
    """Start headless sway + daemon + app (fake claude) on TMP_DIR/data via dev/scripts/lib/live.sh,
    capture Usage and Cost (Canvas / Section / Model + today's bar tooltip), and OCR-verify."""
    target_dir = daemon_bin.parent.parent
    SHOTS_DIR.mkdir(parents=True, exist_ok=True)
    live_out = TMP_DIR / "live-out"
    live_out.mkdir(parents=True, exist_ok=True)

    driver_sh = TMP_DIR / "ui-driver.sh"
    driver_sh.write_text(
        f"""#!/usr/bin/env bash
set -euo pipefail
export CARGO_TARGET_DIR="{target_dir}"
source "{REPO_ROOT}/dev/scripts/lib/live.sh"
live_init "{live_out}"
cp -a "{TMP_DIR}/data/." "$live_work/data/"
trap live_stop EXIT
live_start
live_still || true

# Open Settings (gear icon at 1566,32)
pointer_click 1566 32
sleep 1.2
live_still || true

# Navigate to Usage (index 2: ctrl+h then j j)
keys -M ctrl h -m ctrl -s 250 j -s 250 j -s 400
sleep 1.0
live_still || true
capture "{SHOTS_DIR}/usage.png"

# Navigate to Cost (one more j)
keys j -s 400
sleep 1.2
live_still || true
capture "{SHOTS_DIR}/canvas.png"

# Hover today's bar (rightmost column of the 30-day chart inside the settings sheet)
# Do NOT call live_still here: live_still moves the pointer to (720,700), dismissing the tooltip.
pointer_hover 1292 560
sleep 0.5
pointer_move 1294 560
sleep 0.8
capture "{SHOTS_DIR}/tooltip.png"

# Move pointer off chart so tooltip hides
pointer_move 900 750
sleep 0.3

# Cycle Where it went -> Section, then scroll down so all rows are visible
keys c -s 400
sleep 0.6
pointer_hover 900 750
sleep 0.3
pointer_wheel -120 12
sleep 0.3
pointer_move 902 750
sleep 0.6
capture "{SHOTS_DIR}/section.png"

# Cycle Where it went -> Model, ensure scrolled down
keys c -s 400
sleep 0.6
pointer_hover 900 750
sleep 0.3
pointer_wheel -120 12
sleep 0.3
pointer_move 902 750
sleep 0.6
capture "{SHOTS_DIR}/model.png"
""",
        encoding="utf-8",
    )

    subprocess.run(["bash", str(driver_sh)], check=True)

    ui_exp = summary["ui_expected"]
    ui_checks: list[dict[str, Any]] = []

    def rec(name: str, expected: str, actual: str, ok: bool) -> None:
        ui_checks.append({"check": name, "expected": expected, "actual": actual, "pass": ok})
        print(f"[{'PASS' if ok else 'FAIL'}] {name}: expected={expected} | ocr={actual[:180]}", flush=True)

    # 1. Usage page (isolate right-hand percentage column so horizontal bars don't confuse OCR)
    usage_png = SHOTS_DIR / "usage.png"
    if ui_exp["usage_pcts"]:
        usage_pct_txt = ocr_crop(usage_png, "60x100+1255+210")
        for k, pct in ui_exp["usage_pcts"].items():
            rec(f"UI Usage ({k})", pct, usage_pct_txt, pct in usage_pct_txt)
    else:
        usage_txt = ocr_crop(usage_png, "880x700+478+120")
        rec("UI Usage (empty)", "No report yet", usage_txt, "No report yet" in usage_txt)

    # 2. Cost page total & Canvas table
    canvas_png = SHOTS_DIR / "canvas.png"
    cost_top_txt = ocr_crop(canvas_png, "880x260+478+110")
    rec("UI Cost 30d total", ui_exp["total"], cost_top_txt, ui_exp["total"] in cost_top_txt)

    canvas_tbl_txt = ocr_crop(canvas_png, "800x65+520+815")
    for row in ui_exp["by_canvas"]:
        need = [row["name"], row["cost"], row["share"], row["tokens"]]
        ok = all(x.lower() in canvas_tbl_txt.lower() for x in need)
        rec(f"UI Cost Canvas ({row['name']})", " ".join(need), canvas_tbl_txt, ok)

    # 3. Today's bar tooltip
    tip_png = SHOTS_DIR / "tooltip.png"
    tip_txt = ocr_crop(tip_png, "270x130+1010+475")
    need_tip = [ui_exp["today_cents"], ui_exp["avg_cents"]]
    rec("UI Cost today tooltip", " ".join(need_tip), tip_txt, all(x in tip_txt for x in need_tip))

    # 4. Section table (scrolled into view)
    sec_png = SHOTS_DIR / "section.png"
    sec_tbl_txt = ocr_crop(sec_png, "800x160+520+725")
    for row in ui_exp["by_chat"]:
        need = [row["name"], row["cost"], row["share"], row["tokens"]]
        ok = all(x.lower() in sec_tbl_txt.lower() for x in need)
        rec(f"UI Cost Section ({row['name']})", " ".join(need), sec_tbl_txt, ok)

    # 5. Model table (scrolled into view)
    mod_png = SHOTS_DIR / "model.png"
    mod_tbl_txt = ocr_crop(mod_png, "800x160+520+725")
    for row in ui_exp["by_model"]:
        need = [row["name"], row["cost"], row["share"], row["tokens"]]
        ok = all(x.lower() in mod_tbl_txt.lower() for x in need)
        rec(f"UI Cost Model ({row['name']})", " ".join(need), mod_tbl_txt, ok)

    return all(c["pass"] for c in ui_checks), ui_checks


def main() -> int:
    global REAL_OUT_DIR, REAL_CLAUDE_BIN, REAL_MODEL
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-ui", action="store_true", help="Skip headless UI screenshot/OCR checks")
    ap.add_argument("--ui-only", action="store_true", help="Reuse the work dir of an earlier run and run the UI checks only")
    args = ap.parse_args()

    if not args.ui_only:
        # Re-runs this script under lib/realrun.py unless it already is (this call then does not return).
        guard = ensure_guarded(
            "real/cost.py", PROCESS_CAP_USD, MAX_NEW_PROCESSES,
            OUT_BASE / "runs" / time.strftime("%Y%m%d-%H%M%S"),
        )
        REAL_OUT_DIR = Path(guard["run_dir"])
        REAL_CLAUDE_BIN = Path(guard["claude_bin"])
        REAL_MODEL = guard["model"]

    daemon_bin, app_bin = find_binaries(need_app=True)
    print(f"Using daemon: {daemon_bin}", flush=True)
    print(f"Using app:    {app_bin}", flush=True)

    if args.ui_only:
        summary = json.loads((TMP_DIR / "expected.json").read_text(encoding="utf-8"))
        proto_ok = all(c["pass"] for c in summary.get("checks", []))
    else:
        proto_ok, summary = run_protocol_checks(daemon_bin)

    ui_ok = True
    if not args.no_ui:
        ui_ok, ui_checks = run_ui_checks(daemon_bin, summary)
        summary["ui_checks"] = ui_checks
        (TMP_DIR / "expected.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")

    return 0 if (proto_ok and ui_ok) else 1


if __name__ == "__main__":
    sys.exit(main())
