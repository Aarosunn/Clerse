#!/usr/bin/env python3
"""Helpers for dev/scripts/tools/perf.sh: stream fixture generator, run packaging, and median aggregation."""

from __future__ import annotations

import datetime as dt
import json
import os
import statistics
import sys
from pathlib import Path


def gen_stream(out_path: Path) -> None:
    """Write a deterministic ~4000-token Claude stream-json fixture for clerse-fake-claude."""
    sid = "perf-stream-4000"
    msg_id = "msg_perf_stream_4000"
    chunks: list[str] = []

    # 800 chunks * ~5 tokens/chunk = ~4000 tokens of realistic markdown + Rust code blocks.
    for i in range(800):
        mod = i % 20
        if mod == 0:
            text = f"\n## Section {i // 20 + 1}: Canvas Pipeline\n\n"
        elif mod == 1:
            text = "The layout pass resolves each section frame before painting child tiles. "
        elif mod == 2:
            text = "Every frame reuses cached glyph runs when the zoom level is unchanged.\n"
        elif mod == 3:
            text = "- Keep allocations out of the steady-state render path.\n"
        elif mod == 4:
            text = "- Derive scene diffs at most once per animation frame.\n"
        elif mod == 5:
            text = "- Batch incoming socket deltas before invalidating the view.\n\n"
        elif mod == 6:
            text = "```rust\n"
        elif mod == 7:
            text = f"pub fn frame_step_{i // 20}(dt_ms: f64, tiles: usize) -> f64 {{\n"
        elif mod == 8:
            text = "    let budget = 16.667;\n"
        elif mod == 9:
            text = "    let work = (tiles as f64) * 0.12 + dt_ms * 0.25;\n"
        elif mod == 10:
            text = "    (budget - work).max(0.0)\n"
        elif mod == 11:
            text = "}\n```\n\n"
        else:
            text = f"Token batch {i:03d} updates `Scene::windows` and checks bounds stability. "
        chunks.append(text)

    full_text = "".join(chunks)
    lines: list[dict] = [
        {
            "type": "system",
            "subtype": "init",
            "session_id": sid,
            "model": "claude-sonnet-5-5",
            "tools": ["Read", "Edit", "Bash"],
            "slash_commands": ["clear", "plan", "model"],
            "skills": [],
            "terminal_slash_commands": [],
            "cwd": "/tmp/clerse-perf-proj",
            "permissionMode": "default",
            "uuid": "perf-init-0",
        },
        {
            "type": "stream_event",
            "session_id": sid,
            "parent_tool_use_id": None,
            "uuid": "perf-start-0",
            "event": {
                "type": "message_start",
                "message": {
                    "id": msg_id,
                    "type": "message",
                    "role": "assistant",
                    "model": "claude-sonnet-5-5",
                    "content": [],
                    "stop_reason": None,
                    "usage": {"input_tokens": 120, "output_tokens": 0},
                },
            },
        },
        {
            "type": "stream_event",
            "session_id": sid,
            "parent_tool_use_id": None,
            "uuid": "perf-cb-start-0",
            "event": {
                "type": "content_block_start",
                "index": 0,
                "content_block": {"type": "text", "text": ""},
            },
        },
    ]

    for idx, chunk in enumerate(chunks):
        lines.append(
            {
                "type": "stream_event",
                "session_id": sid,
                "parent_tool_use_id": None,
                "uuid": f"perf-delta-{idx}",
                "event": {
                    "type": "content_block_delta",
                    "index": 0,
                    "delta": {"type": "text_delta", "text": chunk},
                },
            }
        )

    lines.extend(
        [
            {
                "type": "stream_event",
                "session_id": sid,
                "parent_tool_use_id": None,
                "uuid": "perf-cb-stop-0",
                "event": {"type": "content_block_stop", "index": 0},
            },
            {
                "type": "assistant",
                "session_id": sid,
                "parent_tool_use_id": None,
                "uuid": "perf-asst-0",
                "message": {
                    "id": msg_id,
                    "type": "message",
                    "role": "assistant",
                    "model": "claude-sonnet-5-5",
                    "content": [{"type": "text", "text": full_text}],
                    "stop_reason": "end_turn",
                    "usage": {"input_tokens": 120, "output_tokens": 4000},
                },
            },
            {
                "type": "stream_event",
                "session_id": sid,
                "parent_tool_use_id": None,
                "uuid": "perf-msg-stop-0",
                "event": {"type": "message_stop"},
            },
            {
                "type": "result",
                "subtype": "success",
                "is_error": False,
                "session_id": sid,
                "num_turns": 1,
                "duration_ms": 8000,
                "duration_api_ms": 7900,
                "total_cost_usd": 0.0,
                "result": full_text,
                "usage": {"input_tokens": 120, "output_tokens": 4000},
                "uuid": "perf-result-0",
            },
        ]
    )

    out_path.parent.mkdir(parents=True, exist_ok=True)
    with out_path.open("w", encoding="utf-8") as fh:
        for obj in lines:
            fh.write(json.dumps(obj, separators=(",", ":")) + "\n")


# Work per frame, counted by the app (`app::stats::Counts`): unlike time, the same under any load.
COUNTS = ("views", "layouts", "shapes", "glyphs", "primitives", "allocs")


def _counts_per_frame(counts: dict | None) -> dict | None:
    """Mean of each count per drawn frame."""
    if not counts or not counts["draws"]["total"]:
        return None
    draws = counts["draws"]["total"]
    return {k: round(counts[k]["total"] / draws, 2) for k in COUNTS}


def _med(values: list[float | int | None], *, as_int: bool = False):
    clean = [v for v in values if v is not None]
    if not clean:
        return None
    m = statistics.median(clean)
    return int(round(m)) if as_int else round(float(m), 3)


def _fmt_rss(entry: dict | None) -> str:
    if not entry or entry.get("end") is None:
        return "-"
    return f"{entry['end']} ({entry['peak']})"


def _fmt_frame(entry: dict | None) -> str:
    if not entry or entry.get("p50") is None:
        return "-"
    return f"{entry['p50']:.2f} / {entry['p95']:.2f} / {entry['max']:.2f} ({entry['count']})"


def aggregate(out_path: Path, specs: list[str]) -> None:
    """Aggregate per-run JSON files into median-per-scenario JSON and print summary table."""
    scenarios: dict[str, dict] = {}
    order: list[str] = []

    for spec in specs:
        name, paths_csv = spec.split(":", 1)
        run_paths = [Path(p) for p in paths_csv.split(",") if p]
        runs = [json.loads(p.read_text(encoding="utf-8")) for p in run_paths]
        order.append(name)

        has_daemon = any(r.get("daemon_rss_kb") is not None for r in runs)
        ui_rss = {
            "end": _med([r["ui_rss_kb"]["end"] for r in runs], as_int=True),
            "peak": _med([r["ui_rss_kb"]["peak"] for r in runs], as_int=True),
        }
        daemon_rss = (
            {
                "end": _med(
                    [r["daemon_rss_kb"]["end"] for r in runs if r.get("daemon_rss_kb")],
                    as_int=True,
                ),
                "peak": _med(
                    [r["daemon_rss_kb"]["peak"] for r in runs if r.get("daemon_rss_kb")],
                    as_int=True,
                ),
            }
            if has_daemon
            else None
        )

        frame_ms = {
            "p50": _med([r["frame_ms"]["p50"] for r in runs]),
            "p95": _med([r["frame_ms"]["p95"] for r in runs]),
            "max": _med([r["frame_ms"]["max"] for r in runs]),
            "count": _med([r["frame_ms"]["count"] for r in runs], as_int=True),
        }

        has_gap = any(r.get("gap_ms") is not None for r in runs)
        gap_ms = (
            {
                "p50": _med([r["gap_ms"]["p50"] for r in runs if r.get("gap_ms")]),
                "p95": _med([r["gap_ms"]["p95"] for r in runs if r.get("gap_ms")]),
                "max": _med([r["gap_ms"]["max"] for r in runs if r.get("gap_ms")]),
            }
            if has_gap
            else None
        )

        scenarios[name] = {
            "runs": len(runs),
            "ui_rss_kb": ui_rss,
            "daemon_rss_kb": daemon_rss,
            "frame_ms": frame_ms,
            "startup_ms": _med([r.get("startup_ms") for r in runs]),
            "gap_ms": gap_ms,
            "cpu_ms_per_frame": _med([r.get("cpu_ms_per_frame") for r in runs]),
            "counts_per_frame": {
                k: _med([(r.get("counts_per_frame") or {}).get(k) for r in runs]) for k in COUNTS
            },
            "elapsed_s": _med([r.get("elapsed_s") for r in runs]),
        }

    result = {
        "schema_version": 1,
        "generated_at": dt.datetime.now(dt.timezone.utc).isoformat(),
        "runs_per_scenario": max((s["runs"] for s in scenarios.values()), default=0),
        "scenarios": scenarios,
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    tmp = out_path.with_suffix(out_path.suffix + ".tmp")
    tmp.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    os.replace(tmp, out_path)

    header = (
        f"{'scenario':<10}  {'ui_rss_kb (peak)':<18}  {'daemon_rss_kb (peak)':<20}  "
        f"{'frame_ms p50/p95/max (n)':<28}  {'startup_ms':>10}"
    )
    print(header)
    print("-" * len(header))
    for name in order:
        s = scenarios[name]
        startup = f"{s['startup_ms']:.1f}" if s["startup_ms"] is not None else "-"
        print(
            f"{name:<10}  {_fmt_rss(s['ui_rss_kb']):<18}  {_fmt_rss(s['daemon_rss_kb']):<20}  "
            f"{_fmt_frame(s['frame_ms']):<28}  {startup:>10}"
        )
    header = f"{'scenario':<10}  {'cpu_ms/frame':>12}  {'gap p50/p95':>14}  " + "  ".join(
        f"{k + '/frame':>16}" for k in COUNTS
    )
    print(f"\n{header}\n{'-' * len(header)}")
    for name in order:
        s = scenarios[name]
        gap = s["gap_ms"]
        gaps = f"{gap['p50']:.1f} / {gap['p95']:.1f}" if gap else "-"
        cpu = s["cpu_ms_per_frame"]
        counts = "  ".join(f"{v if v is not None else '-':>16}" for v in s["counts_per_frame"].values())
        print(f"{name:<10}  {'-' if cpu is None else format(cpu, '.2f'):>12}  {gaps:>14}  {counts}")


def pack_run(
    out_path: Path,
    stats_path: Path,
    ui_rss: int,
    ui_hwm: int,
    daemon_rss: str,
    daemon_hwm: str,
    elapsed_s: float,
) -> None:
    """Combine one run's RSS/HWM readings and CLERSE_FRAME_STATS JSON into one run JSON."""
    stats = json.loads(stats_path.read_text(encoding="utf-8"))
    render = stats.get("render_ms") or {}
    gap = stats.get("gap_ms")
    daemon = (
        {"end": int(daemon_rss), "peak": int(daemon_hwm)}
        if daemon_rss not in ("", "none", "null") and daemon_hwm not in ("", "none", "null")
        else None
    )
    payload = {
        "ui_rss_kb": {"end": int(ui_rss), "peak": int(ui_hwm)},
        "daemon_rss_kb": daemon,
        "frame_ms": {
            "p50": render.get("median"),
            "p95": render.get("p95"),
            "max": render.get("max"),
            "count": stats.get("frames", 0),
        },
        "startup_ms": stats.get("startup_ms"),
        "gap_ms": (
            {"p50": gap.get("median"), "p95": gap.get("p95"), "max": gap.get("max")}
            if isinstance(gap, dict)
            else None
        ),
        "cpu_ms_per_frame": stats.get("cpu_ms_per_frame"),
        "counts_per_frame": _counts_per_frame(stats.get("counts")),
        "deltas": stats.get("deltas", 0),
        "elapsed_s": round(elapsed_s, 3),
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print("usage: perf.py <gen-stream|pack-run|aggregate> ...", file=sys.stderr)
        return 2
    cmd = argv[1]
    if cmd == "gen-stream" and len(argv) == 3:
        gen_stream(Path(argv[2]))
        return 0
    if cmd == "pack-run" and len(argv) == 9:
        pack_run(
            Path(argv[2]),
            Path(argv[3]),
            int(argv[4]),
            int(argv[5]),
            argv[6],
            argv[7],
            float(argv[8]),
        )
        return 0
    if cmd == "aggregate" and len(argv) >= 4:
        aggregate(Path(argv[2]), argv[3:])
        return 0
    print(f"perf.py: bad arguments: {argv[1:]}", file=sys.stderr)
    return 2


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
