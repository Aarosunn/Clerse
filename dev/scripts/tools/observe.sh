#!/usr/bin/env bash
# Observe a live Clerse desktop session (Hyprland/Wayland) and turn "feels janky" into data.
#
# Usage:
#   dev/scripts/tools/observe.sh [out-dir] [--video] [--sandbox]   Start app, sampler, and optional video.
#   dev/scripts/tools/observe.sh mark [-d <out-dir>] "note"        Capture app window screenshot + mark.
#   dev/scripts/tools/observe.sh report <out-dir>                  Regenerate <out-dir>/report.md.
#
# Options:
#   --video    Record app window region with wf-recorder (if installed).
#   --sandbox  Run with private CLERSE_DATA_DIR/CLERSE_SOCKET and fake claude under <out-dir>.
#   Env: CARGO_TARGET_DIR / OBSERVE_BIN_DIR override binary dir; OBSERVE_STATE_FILE overrides mark pointer.

set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
state_file=${OBSERVE_STATE_FILE:-${XDG_RUNTIME_DIR:-/tmp}/clerse-observe.current}

# Global session state read by the EXIT trap (cannot be local to cmd_run under set -u).
_obs_cleaned=0
_obs_out_dir=""
_obs_ui_pid=""
_obs_daemon_pid=""
_obs_sampler_pid=""
_obs_video_pid=""
_obs_sandbox=0

usage() {
  sed -n '2,12p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

die() {
  echo "observe: $*" >&2
  exit 1
}

warn() {
  echo "observe: warning: $*" >&2
}

require_python() {
  command -v python3 >/dev/null 2>&1 || die "python3 is required for sampling and report generation"
}

# Locate the app's own window geometry ("X,Y WxH" in logical coordinates).
# Never returns a full-screen fallback; returns non-zero if the app window cannot be found.
window_geom() {
  local pid=${1:-0} geom=""
  [[ "$pid" =~ ^[0-9]+$ ]] || pid=0
  if [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ] && command -v hyprctl >/dev/null 2>&1 && command -v jq >/dev/null 2>&1; then
    geom=$(hyprctl clients -j 2>/dev/null | jq -r --argjson pid "$pid" '
      (map(select($pid > 0 and .pid == $pid and .mapped == true and .hidden == false)) | first)
      // (map(select($pid > 0 and .pid == $pid)) | first)
      // (map(select(.class == "clerse" and .mapped == true and .hidden == false)) | if length == 1 then .[0] else empty end)
      | select((.size[0] // 0) > 0 and (.size[1] // 0) > 0)
      | "\(.at[0]),\(.at[1]) \(.size[0])x\(.size[1])"
    ' 2>/dev/null || true)
  fi
  if [ -z "$geom" ] && [ -n "${SWAYSOCK:-}" ] && [ -S "${SWAYSOCK:-}" ] && command -v swaymsg >/dev/null 2>&1 && command -v jq >/dev/null 2>&1; then
    geom=$(swaymsg -t get_tree 2>/dev/null | jq -r --argjson pid "$pid" '
      [.. | objects | select($pid > 0 and .pid? == $pid and (.rect.width // 0) > 0 and (.rect.height // 0) > 0)]
      | (if length > 0 then .[0] else
          [.. | objects | select(.app_id? == "clerse" and (.rect.width // 0) > 0 and (.rect.height // 0) > 0)]
          | if length == 1 then .[0] else empty end
        end)
      | "\(.rect.x),\(.rect.y) \(.rect.width)x\(.rect.height)"
    ' 2>/dev/null || true)
  fi
  [ -n "$geom" ] || return 1
  printf '%s\n' "$geom"
}

detect_compositor() {
  if [ -n "${SWAYSOCK:-}" ] && [ -S "${SWAYSOCK:-}" ]; then
    echo "sway"
  elif [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]; then
    echo "hyprland"
  elif [ -n "${WAYLAND_DISPLAY:-}" ]; then
    echo "wayland"
  else
    echo "unknown"
  fi
}

preflight_tools() {
  local want_video=$1 comp
  comp=$(detect_compositor)
  if [ "$comp" = "hyprland" ]; then
    command -v hyprctl >/dev/null 2>&1 || warn "'hyprctl' not found — window geometry lookup disabled (no screenshots/video)"
  elif [ "$comp" = "sway" ]; then
    command -v swaymsg >/dev/null 2>&1 || warn "'swaymsg' not found — window geometry lookup disabled (no screenshots/video)"
  else
    command -v hyprctl >/dev/null 2>&1 || warn "'hyprctl' not found and no Hyprland/Sway IPC detected — window screenshots/video unavailable"
  fi
  command -v jq >/dev/null 2>&1 || warn "'jq' not found — window geometry lookup disabled (no screenshots/video)"
  command -v grim >/dev/null 2>&1 || warn "'grim' not found — marks will be logged without screenshots"
  if [ "$want_video" = "1" ] && ! command -v wf-recorder >/dev/null 2>&1; then
    warn "'wf-recorder' not found — --video disabled; continuing without video"
    return 1
  fi
  return 0
}

run_sampler() {
  local out_dir=$1 ui_pid=$2 daemon_pid=$3 started_at=$4
  python3 - "$out_dir" "$ui_pid" "$daemon_pid" "$started_at" <<'PY'
import json
import os
import sys
import time

out_dir = sys.argv[1]
ui_pid = int(sys.argv[2])
fixed_daemon_pid = int(sys.argv[3]) if sys.argv[3] else None
started_at = float(sys.argv[4])

CLK = os.sysconf("SC_CLK_TCK")
MY_UID = os.getuid()
INTERVAL = 2.0

csv_path = os.path.join(out_dir, "samples.csv")
frames_path = os.path.join(out_dir, "frames.log")
timeline_path = os.path.join(out_dir, "frames-timeline.jsonl")
stop_path = os.path.join(out_dir, ".sampler.stop")


def proc_rss_kb(pid):
    try:
        with open(f"/proc/{pid}/status") as f:
            state = "?"
            rss = None
            for line in f:
                if line.startswith("State:"):
                    state = line.split()[1]
                elif line.startswith("VmRSS:"):
                    rss = int(line.split()[1])
            if state == "Z":
                return None
            return rss
    except OSError:
        return None


def proc_cpu_ticks(pid):
    try:
        with open(f"/proc/{pid}/stat") as f:
            rest = f.read().rsplit(")", 1)[1].split()
        return int(rest[11]) + int(rest[12])
    except (OSError, IndexError, ValueError):
        return None


def find_user_daemon_pid():
    for name in os.listdir("/proc"):
        if not name.isdigit():
            continue
        pid = int(name)
        try:
            with open(f"/proc/{pid}/comm") as f:
                if f.read().strip() != "clerse-daemon":
                    continue
            st = os.stat(f"/proc/{pid}")
            if st.st_uid == MY_UID:
                return pid
        except OSError:
            continue
    return None


def read_frames_snapshot():
    try:
        with open(frames_path) as f:
            data = json.load(f)
        if isinstance(data, dict):
            return data
    except (OSError, ValueError):
        pass
    return None


if not os.path.exists(csv_path):
    with open(csv_path, "w") as f:
        f.write("unix_ts,iso_time,elapsed_s,app_rss_kb,app_cpu_pct,daemon_rss_kb,daemon_cpu_pct\n")

prev_cpu = {}
last_frame_sig = None

while not os.path.exists(stop_path):
    now = time.time()
    iso = time.strftime("%Y-%m-%dT%H:%M:%S", time.localtime(now))
    elapsed = round(now - started_at, 2)

    app_rss = proc_rss_kb(ui_pid)
    app_cpu = ""
    if app_rss is not None:
        ticks = proc_cpu_ticks(ui_pid)
        prev = prev_cpu.get(("app", ui_pid))
        if ticks is not None and prev is not None and now > prev[1]:
            app_cpu = f"{(ticks - prev[0]) / CLK / (now - prev[1]) * 100.0:.1f}"
        elif ticks is not None:
            app_cpu = "0.0"
        if ticks is not None:
            prev_cpu[("app", ui_pid)] = (ticks, now)

    dpid = fixed_daemon_pid if fixed_daemon_pid is not None else find_user_daemon_pid()
    daemon_rss = proc_rss_kb(dpid) if dpid is not None else None
    daemon_cpu = ""
    if dpid is not None and daemon_rss is not None:
        ticks = proc_cpu_ticks(dpid)
        prev = prev_cpu.get(("daemon", dpid))
        if ticks is not None and prev is not None and now > prev[1]:
            daemon_cpu = f"{(ticks - prev[0]) / CLK / (now - prev[1]) * 100.0:.1f}"
        elif ticks is not None:
            daemon_cpu = "0.0"
        if ticks is not None:
            prev_cpu[("daemon", dpid)] = (ticks, now)

    with open(csv_path, "a") as f:
        f.write(
            f"{now:.3f},{iso},{elapsed:.2f},"
            f"{'' if app_rss is None else app_rss},{app_cpu},"
            f"{'' if daemon_rss is None else daemon_rss},{daemon_cpu}\n"
        )

    snap = read_frames_snapshot()
    if snap is not None:
        gap = snap.get("gap_ms") or {}
        ren = snap.get("render_ms") or {}
        sig = (snap.get("frames"), gap.get("max"), ren.get("max"), gap.get("p95"), ren.get("p95"))
        if sig != last_frame_sig:
            last_frame_sig = sig
            entry = {
                "unix_ts": round(now, 3),
                "iso_time": iso,
                "elapsed_s": elapsed,
                "frames": snap.get("frames", 0),
                "gap_ms": snap.get("gap_ms"),
                "render_ms": snap.get("render_ms"),
                "derive_ms": snap.get("derive_ms"),
                "cpu_ms_per_frame": snap.get("cpu_ms_per_frame"),
            }
            with open(timeline_path, "a") as f:
                f.write(json.dumps(entry) + "\n")

    for _ in range(int(INTERVAL * 5)):
        if os.path.exists(stop_path):
            break
        time.sleep(0.2)
PY
}

generate_report() {
  local out_dir=$1
  require_python
  [ -d "$out_dir" ] || die "report: directory not found: $out_dir"
  python3 - "$out_dir" <<'PY'
import csv
import json
import math
import os
import re
import sys
import time

out_dir = sys.argv[1]
report_path = os.path.join(out_dir, "report.md")


def load_env(path):
    env = {}
    if not os.path.exists(path):
        return env
    with open(path) as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            k, v = line.split("=", 1)
            v = v.strip()
            if len(v) >= 2 and v[0] == v[-1] and v[0] in ("'", '"'):
                v = v[1:-1]
            env[k.strip()] = v
    return env


def percentile(sorted_vals, q):
    if not sorted_vals:
        return None
    idx = round((len(sorted_vals) - 1) * q)
    idx = max(0, min(len(sorted_vals) - 1, idx))
    return sorted_vals[idx]


def fmt_dur(sec):
    if sec is None or sec < 0:
        return "n/a"
    if sec < 60:
        return f"{sec:.1f} s"
    m = int(sec // 60)
    s = sec - m * 60
    return f"{m}m {s:.1f}s ({sec:.1f} s)"


def fmt_mb(kb):
    if kb is None:
        return "n/a"
    return f"{kb / 1024.0:.1f} MB ({kb} kB)"


def fmt_ts(ts, started_at=None):
    if ts is None:
        return "n/a"
    if ts > 1_000_000_000:
        clock = time.strftime("%H:%M:%S", time.localtime(ts))
        if started_at is not None:
            return f"{clock} (+{ts - started_at:.1f}s)"
        return clock
    return f"+{ts:.2f}s"


def load_marks():
    marks = []
    jsonl = os.path.join(out_dir, "marks.jsonl")
    if os.path.exists(jsonl):
        with open(jsonl) as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                try:
                    m = json.loads(line)
                    marks.append(m)
                except ValueError:
                    continue
        return marks

    md = os.path.join(out_dir, "marks.md")
    if os.path.exists(md):
        pat = re.compile(r"^-\s+\[([^\]]+)\]\s+\(\+([0-9.]+)s\)\s+(.*)$")
        with open(md) as f:
            for line in f:
                m = pat.match(line.strip())
                if m:
                    marks.append({
                        "iso_time": m.group(1),
                        "elapsed_s": float(m.group(2)),
                        "note": m.group(3),
                        "shot": "",
                    })
    return marks


def nearest_mark(ts, elapsed_s, marks):
    if not marks:
        return "none"
    best = None
    best_dt = None
    for m in marks:
        dt = None
        if ts is not None and ts > 1_000_000_000 and m.get("unix_ts") is not None:
            dt = ts - float(m["unix_ts"])
        elif elapsed_s is not None and m.get("elapsed_s") is not None:
            dt = elapsed_s - float(m["elapsed_s"])
        if dt is None:
            continue
        if best_dt is None or abs(dt) < abs(best_dt):
            best_dt = dt
            best = m
    if best is None:
        return "none"
    sign = "+" if best_dt >= 0 else "-"
    note = best.get("note", "").strip()
    if len(note) > 48:
        note = note[:45] + "..."
    return f'{sign}{abs(best_dt):.1f}s from "{note}"'


def parse_frames_log(path):
    """Return ('summary', dict) or ('per_frame', list[(ts, elapsed_s, ms, detail)]) or ('empty', None)."""
    if not os.path.exists(path) or os.path.getsize(path) == 0:
        return "empty", None
    with open(path, errors="replace") as f:
        raw = f.read().strip()
    if not raw:
        return "empty", None

    # 1. Try single JSON summary object (CLERSE_FRAME_STATS format from crates/clerse-ui/src/app/stats.rs).
    try:
        obj = json.loads(raw)
        if isinstance(obj, dict) and ("frames" in obj or "render_ms" in obj or "gap_ms" in obj):
            return "summary", obj
    except ValueError:
        pass

    # 2. Try per-frame lines: NDJSON or CSV/whitespace (`<ts> <ms>` or `<ms>`).
    rows = []
    for idx, line in enumerate(raw.splitlines()):
        s = line.strip()
        if not s or s.startswith("#"):
            continue
        if s.startswith("{"):
            try:
                rec = json.loads(s)
            except ValueError:
                continue
            if not isinstance(rec, dict):
                continue
            ms = None
            detail = ""
            for key in ("gap_ms", "frame_ms", "render_ms", "ms", "duration_ms"):
                val = rec.get(key)
                if isinstance(val, (int, float)):
                    ms = float(val)
                    detail = key
                    break
            if ms is None:
                continue
            ts = rec.get("unix_ts") or rec.get("ts") or rec.get("timestamp")
            ts = float(ts) if isinstance(ts, (int, float)) else None
            el = rec.get("elapsed_s")
            el = float(el) if isinstance(el, (int, float)) else (ts if (ts is not None and ts < 1_000_000_000) else None)
            rows.append((ts, el, ms, detail))
            continue

        parts = re.split(r"[,\s]+", s)
        nums = []
        for p in parts:
            try:
                nums.append(float(p))
            except ValueError:
                pass
        if len(nums) >= 2:
            t0, ms = nums[0], nums[1]
            ts = t0 if t0 > 1_000_000_000 else None
            el = t0 if t0 <= 1_000_000_000 else None
            rows.append((ts, el, ms, "frame_ms"))
        elif len(nums) == 1:
            rows.append((None, float(idx), nums[0], "frame_ms"))

    if rows:
        return "per_frame", rows
    return "empty", None


def parse_samples(path):
    rows = []
    if not os.path.exists(path):
        return rows
    with open(path, newline="") as f:
        reader = csv.DictReader(f)
        for r in reader:
            rows.append(r)
    return rows


def load_timeline(path):
    out = []
    if not os.path.exists(path):
        return out
    with open(path) as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                out.append(json.loads(line))
            except ValueError:
                continue
    return out


env = load_env(os.path.join(out_dir, ".session.env"))
started_at = float(env["STARTED_AT"]) if env.get("STARTED_AT") else None
ended_at = float(env["ENDED_AT"]) if env.get("ENDED_AT") else None
samples = parse_samples(os.path.join(out_dir, "samples.csv"))
marks = load_marks()
frames_kind, frames_data = parse_frames_log(os.path.join(out_dir, "frames.log"))
timeline = load_timeline(os.path.join(out_dir, "frames-timeline.jsonl"))

if started_at is None and samples:
    try:
        started_at = float(samples[0]["unix_ts"])
    except (KeyError, ValueError):
        pass
if ended_at is None and samples:
    try:
        ended_at = float(samples[-1]["unix_ts"])
    except (KeyError, ValueError):
        pass

duration_s = (ended_at - started_at) if (started_at is not None and ended_at is not None) else None

lines = []
lines.append(f"# Observe report: {os.path.basename(os.path.abspath(out_dir))}")
lines.append("")
lines.append("## Session")
lines.append(f"- Length: {fmt_dur(duration_s)}")
if started_at is not None:
    lines.append(f"- Started: {time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(started_at))}")
if ended_at is not None:
    lines.append(f"- Ended: {time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(ended_at))}")
if env.get("MODE"):
    lines.append(f"- Mode: {env['MODE']}")
if env.get("COMPOSITOR"):
    lines.append(f"- Compositor: {env['COMPOSITOR']}")
if env.get("VIDEO_FILE") and os.path.exists(os.path.join(out_dir, env["VIDEO_FILE"])):
    lines.append(f"- Video: [{env['VIDEO_FILE']}]({env['VIDEO_FILE']})")
lines.append("")

lines.append("## Frame timing")
if frames_kind == "per_frame":
    vals = sorted(r[2] for r in frames_data)
    n = len(vals)
    p50 = percentile(vals, 0.50)
    p95 = percentile(vals, 0.95)
    p99 = percentile(vals, 0.99)
    vmax = vals[-1]
    over_16 = sum(1 for v in vals if v > 16.7)
    over_50 = sum(1 for v in vals if v > 50.0)
    lines.append(f"- Samples: {n} frames")
    lines.append(f"- Percentiles: p50 {p50:.2f} ms · p95 {p95:.2f} ms · p99 {p99:.2f} ms · max {vmax:.2f} ms")
    lines.append(f"- Over 16.7 ms (60 Hz budget): {over_16} ({over_16 / n * 100.0:.1f}%)")
    lines.append(f"- Over 50.0 ms (severe stall): {over_50} ({over_50 / n * 100.0:.1f}%)")
    lines.append("")

    buckets = [
        ("< 8 ms", 0.0, 8.0),
        ("8 - 16.7 ms", 8.0, 16.7),
        ("16.7 - 33.3 ms", 16.7, 33.3),
        ("33.3 - 50 ms", 33.3, 50.0),
        ("50 - 100 ms", 50.0, 100.0),
        ("> 100 ms", 100.0, math.inf),
    ]
    lines.append("### Histogram")
    lines.append("| Bucket | Frames | Share |")
    lines.append("|---|---:|---:|")
    for label, lo, hi in buckets:
        c = sum(1 for v in vals if (v >= lo and v < hi) or (hi == math.inf and v >= lo))
        lines.append(f"| {label} | {c} | {c / n * 100.0:.1f}% |")
    lines.append("")

    worst = sorted(frames_data, key=lambda r: r[2], reverse=True)[:10]
    lines.append("### 10 worst stalls")
    lines.append("| # | Frame time | Time | Nearest mark |")
    lines.append("|---:|---:|---|---|")
    for i, (ts, el, ms, _det) in enumerate(worst, 1):
        when = fmt_ts(ts if ts is not None else el, started_at)
        nm = nearest_mark(ts, el if el is not None else (ts - started_at if (ts and started_at) else None), marks)
        lines.append(f"| {i} | {ms:.2f} ms | {when} | {nm} |")
    lines.append("")

elif frames_kind == "summary":
    d = frames_data
    lines.append(
        f"- Totals: {d.get('frames', 0)} frames · {d.get('derives', 0)} derives · "
        f"{d.get('events', 0)} events · {d.get('deltas', 0)} deltas"
    )
    if d.get("startup_ms") is not None:
        lines.append(f"- Startup to first frame: {d['startup_ms']:.1f} ms")
    if d.get("cpu_ms_per_frame") is not None:
        lines.append(f"- Process CPU per frame: {d['cpu_ms_per_frame']:.2f} ms")
    if d.get("handle_ms_total") is not None:
        lines.append(f"- Daemon message handle total: {d['handle_ms_total']:.2f} ms")
    lines.append("")
    lines.append("| Metric | p50 (median) | p95 | p99 | max |")
    lines.append("|---|---:|---:|---:|---:|")
    for key, label in (("gap_ms", "Frame gap (active <250ms)"), ("render_ms", "Render time"), ("derive_ms", "Derive time")):
        sp = d.get(key)
        if isinstance(sp, dict):
            lines.append(
                f"| {label} | {sp.get('median', 0):.2f} ms | {sp.get('p95', 0):.2f} ms | n/a | {sp.get('max', 0):.2f} ms |"
            )
        else:
            lines.append(f"| {label} | n/a | n/a | n/a | n/a |")
    lines.append("")
    lines.append(
        "> Note: `CLERSE_FRAME_STATS` emits aggregate `median`/`p95`/`max` per session rather than "
        "per-frame samples, so `p99` and exact `>16.7 ms` / `>50 ms` frame counts are not available from summary mode."
    )
    if isinstance(d.get("stream"), dict):
        st = d["stream"]
        lines.append(
            f"- Streaming span: {st.get('span_ms', 0):.0f} ms · {st.get('frames', 0)} frames · "
            f"{st.get('cpu_ms_per_frame', 0):.2f} ms CPU/frame · max {st.get('max_events_in_a_frame', 0)} events/frame"
        )
    lines.append("")

    # Extract timestamped stall jumps from the 2s snapshot timeline.
    stalls = []
    prev_gap_max = 0.0
    prev_ren_max = 0.0
    for snap in timeline:
        gmax = ((snap.get("gap_ms") or {}).get("max")) or 0.0
        rmax = ((snap.get("render_ms") or {}).get("max")) or 0.0
        if gmax > prev_gap_max and gmax > 16.7:
            stalls.append((gmax, "gap_ms.max jump", snap.get("unix_ts"), snap.get("elapsed_s")))
        if rmax > prev_ren_max and rmax > 16.7:
            stalls.append((rmax, "render_ms.max jump", snap.get("unix_ts"), snap.get("elapsed_s")))
        prev_gap_max = max(prev_gap_max, gmax)
        prev_ren_max = max(prev_ren_max, rmax)

    lines.append("### 10 worst stalls (observed peak jumps)")
    if stalls:
        stalls.sort(key=lambda x: x[0], reverse=True)
        lines.append("| # | Peak | Kind | Time | Nearest mark |")
        lines.append("|---:|---:|---|---|---|")
        for i, (ms, kind, ts, el) in enumerate(stalls[:10], 1):
            when = fmt_ts(ts, started_at)
            nm = nearest_mark(ts, el, marks)
            lines.append(f"| {i} | {ms:.2f} ms | {kind} | {when} | {nm} |")
    else:
        lines.append("- No stalls over 16.7 ms observed in timeline snapshots.")
    lines.append("")
else:
    lines.append("- No frame timing data recorded (`frames.log` missing or empty).")
    lines.append("")

lines.append("## Memory & CPU")
if samples:
    app_rss = [int(r["app_rss_kb"]) for r in samples if r.get("app_rss_kb")]
    app_cpu = [float(r["app_cpu_pct"]) for r in samples if r.get("app_cpu_pct")]
    d_rss = [int(r["daemon_rss_kb"]) for r in samples if r.get("daemon_rss_kb")]
    d_cpu = [float(r["daemon_cpu_pct"]) for r in samples if r.get("daemon_cpu_pct")]
    lines.append(f"- Samples: {len(samples)} (every 2 s)")
    if app_rss:
        lines.append(
            f"- App RSS: start {fmt_mb(app_rss[0])} · peak {fmt_mb(max(app_rss))} · end {fmt_mb(app_rss[-1])}"
        )
    else:
        lines.append("- App RSS: n/a")
    if app_cpu:
        lines.append(f"- App CPU: mean {sum(app_cpu) / len(app_cpu):.1f}% · peak {max(app_cpu):.1f}%")
    if d_rss:
        lines.append(
            f"- Daemon RSS: start {fmt_mb(d_rss[0])} · peak {fmt_mb(max(d_rss))} · end {fmt_mb(d_rss[-1])}"
        )
    else:
        lines.append("- Daemon RSS: n/a (daemon not found)")
    if d_cpu:
        lines.append(f"- Daemon CPU: mean {sum(d_cpu) / len(d_cpu):.1f}% · peak {max(d_cpu):.1f}%")
else:
    lines.append("- No samples recorded (`samples.csv` missing or empty).")
lines.append("")

lines.append("## Marks")
if marks:
    for i, m in enumerate(marks, 1):
        when = m.get("iso_time") or fmt_ts(m.get("unix_ts"), started_at)
        el = m.get("elapsed_s")
        el_str = f" (+{float(el):.1f}s)" if el is not None else ""
        note = m.get("note", "").strip()
        shot = m.get("shot", "").strip()
        if shot:
            lines.append(f"{i}. `{when}`{el_str} — {note} — [{os.path.basename(shot)}]({shot})")
            lines.append("")
            lines.append(f"   ![mark {i}: {note}]({shot})")
        else:
            reason = m.get("shot_error", "no screenshot")
            lines.append(f"{i}. `{when}`{el_str} — {note} _({reason})_")
else:
    lines.append("- No marks recorded during this session.")
lines.append("")

with open(report_path, "w") as f:
    f.write("\n".join(lines))
print(f"observe: wrote {report_path}")
PY
}

cmd_mark() {
  local out_dir=""
  while [ $# -gt 0 ]; do
    case "$1" in
      -d|--dir)
        [ $# -ge 2 ] || die "mark: $1 requires a directory"
        out_dir=$2
        shift 2
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      --)
        shift
        break
        ;;
      -*)
        die "mark: unknown option: $1"
        ;;
      *)
        break
        ;;
    esac
  done

  local note=${*:-"(no note)"}
  if [ -z "$out_dir" ]; then
    [ -s "$state_file" ] || die "no active observe session (start one with 'dev/scripts/tools/observe.sh' or pass '-d <out-dir>')"
    out_dir=$(<"$state_file")
  fi
  [ -d "$out_dir" ] || die "session directory not found: $out_dir"

  local ui_pid="" started_at=""
  if [ -f "$out_dir/.session.env" ]; then
    # shellcheck disable=SC1091
    source "$out_dir/.session.env"
    ui_pid=${UI_PID:-}
    started_at=${STARTED_AT:-}
  fi

  local now iso elapsed
  now=$(python3 -c 'import time; print(f"{time.time():.3f}")')
  iso=$(date +%Y-%m-%dT%H:%M:%S)
  elapsed=$(python3 -c "s=float('${started_at:-0}'); n=float('$now'); print(f'{max(0.0, n - s):.1f}' if s > 0 else '0.0')")

  mkdir -p "$out_dir/shots"
  local idx=1
  if [ -f "$out_dir/marks.jsonl" ]; then
    idx=$(( $(wc -l <"$out_dir/marks.jsonl") + 1 ))
  fi
  local shot_rel shot_abs shot_err="" geom=""
  shot_rel=$(printf 'shots/mark-%03d.png' "$idx")
  shot_abs="$out_dir/$shot_rel"

  if ! command -v grim >/dev/null 2>&1; then
    shot_err="grim not installed"
    warn "$shot_err; logging mark without screenshot"
  elif ! command -v jq >/dev/null 2>&1; then
    shot_err="jq not installed"
    warn "$shot_err; logging mark without screenshot"
  elif ! geom=$(window_geom "$ui_pid"); then
    shot_err="app window geometry unavailable (hyprctl/swaymsg)"
    warn "$shot_err; logging mark without screenshot"
  else
    if ! grim -g "$geom" "$shot_abs" 2>/dev/null; then
      shot_err="grim failed for region $geom"
      warn "$shot_err; logging mark without screenshot"
      shot_rel=""
    fi
  fi
  [ -z "$shot_err" ] || shot_rel=""

  if [ -n "$shot_rel" ]; then
    printf -- '- [%s] (+%ss) %s — [%s](%s) (geom: %s)\n' \
      "$iso" "$elapsed" "$note" "$(basename "$shot_rel")" "$shot_rel" "$geom" >>"$out_dir/marks.md"
  else
    printf -- '- [%s] (+%ss) %s (%s)\n' \
      "$iso" "$elapsed" "$note" "$shot_err" >>"$out_dir/marks.md"
  fi

  python3 - "$out_dir/marks.jsonl" "$now" "$iso" "$elapsed" "$note" "$shot_rel" "$shot_err" "$geom" <<'PY'
import json, sys
path, now, iso, elapsed, note, shot, shot_err, geom = sys.argv[1:9]
rec = {
    "unix_ts": float(now),
    "iso_time": iso,
    "elapsed_s": float(elapsed),
    "note": note,
    "shot": shot,
    "shot_error": shot_err,
    "geom": geom,
}
with open(path, "a") as f:
    f.write(json.dumps(rec) + "\n")
PY

  if [ -n "$shot_rel" ]; then
    echo "observe: mark #$idx saved ($shot_rel): $note"
  else
    echo "observe: mark #$idx saved (no screenshot: $shot_err): $note"
  fi
}

cmd_run() {
  local out_dir="" want_video=0 sandbox=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --video)
        want_video=1
        shift
        ;;
      --sandbox)
        sandbox=1
        shift
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      -*)
        die "unknown option: $1"
        ;;
      *)
        [ -z "$out_dir" ] || die "unexpected extra argument: $1"
        out_dir=$1
        shift
        ;;
    esac
  done

  require_python

  if [ -z "$out_dir" ]; then
    out_dir="$repo_root/.runs/observe-$(date +%Y%m%d-%H%M%S)"
  fi
  out_dir=$(realpath -m "$out_dir")
  mkdir -p "$out_dir"

  local bin_dir=${OBSERVE_BIN_DIR:-${CARGO_TARGET_DIR:-$repo_root/.target}/release}
  local app_bin="$bin_dir/clerse"
  [ -x "$app_bin" ] || die "release binary not found at $app_bin (build with: cargo build --release -p clerse-ui -p clerse-daemon)"

  local daemon_bin="$bin_dir/clerse-daemon"
  local fake_bin="$bin_dir/clerse-fake-claude"
  if [ "$sandbox" = "1" ]; then
    [ -x "$daemon_bin" ] || die "--sandbox requires $daemon_bin (build with: cargo build --release -p clerse-daemon)"
    [ -x "$fake_bin" ] || die "--sandbox requires $fake_bin (build with: cargo build --release -p clerse-daemon)"
  fi

  local can_video=0
  if preflight_tools "$want_video"; then
    [ "$want_video" = "1" ] && can_video=1
  fi

  _obs_out_dir=$out_dir
  _obs_sandbox=$sandbox
  _obs_daemon_pid=""
  _obs_ui_pid=""
  _obs_sampler_pid=""
  _obs_video_pid=""
  _obs_cleaned=0

  local video_file="" started_at mode comp
  started_at=$(python3 -c 'import time; print(f"{time.time():.3f}")')
  mode=$([ "$_obs_sandbox" = "1" ] && echo "sandbox" || echo "normal")
  comp=$(detect_compositor)

  cleanup() {
    [ "$_obs_cleaned" = "0" ] || return 0
    _obs_cleaned=1

    # Stop app first if still alive (e.g. Ctrl-C) so FrameStats::drop flushes frames.log.
    if [ -n "$_obs_ui_pid" ] && kill -0 "$_obs_ui_pid" 2>/dev/null; then
      kill -TERM "$_obs_ui_pid" 2>/dev/null || true
      local i
      for i in $(seq 50); do
        kill -0 "$_obs_ui_pid" 2>/dev/null || break
        sleep 0.1
      done
    fi

    if [ -n "$_obs_video_pid" ] && kill -0 "$_obs_video_pid" 2>/dev/null; then
      kill -INT "$_obs_video_pid" 2>/dev/null || true
      wait "$_obs_video_pid" 2>/dev/null || true
    fi

    if [ -n "$_obs_sampler_pid" ]; then
      : >"$_obs_out_dir/.sampler.stop"
      wait "$_obs_sampler_pid" 2>/dev/null || true
    fi

    if [ "$_obs_sandbox" = "1" ] && [ -n "$_obs_daemon_pid" ] && kill -0 "$_obs_daemon_pid" 2>/dev/null; then
      kill -TERM "$_obs_daemon_pid" 2>/dev/null || true
      wait "$_obs_daemon_pid" 2>/dev/null || true
    fi

    local ended_at
    ended_at=$(python3 -c 'import time; print(f"{time.time():.3f}")')
    printf 'ENDED_AT=%s\n' "$ended_at" >>"$_obs_out_dir/.session.env"

    if [ -f "$state_file" ] && [ "$(<"$state_file")" = "$_obs_out_dir" ]; then
      : >"$state_file"
    fi

    generate_report "$_obs_out_dir"
  }
  trap cleanup EXIT INT TERM

  if [ "$_obs_sandbox" = "1" ]; then
    local sb="$out_dir/sandbox"
    mkdir -p "$sb/data" "$sb/transcripts" "$sb/tasks"
    export CLERSE_DATA_DIR="$sb/data"
    export CLERSE_SOCKET="$sb/clerse.sock"
    export CLERSE_TRANSCRIPTS_DIR="$sb/transcripts"
    export CLERSE_TASKS_DIR="$sb/tasks"
    export CLERSE_CLAUDE_BIN="$fake_bin"
    # No Codex: the daemon would give the one on this computer an account.
    export CLERSE_CODEX_BIN=none
    export FAKE_CLAUDE_DELAY_MS=${FAKE_CLAUDE_DELAY_MS:-40}

    "$daemon_bin" >"$out_dir/daemon.log" 2>&1 &
    _obs_daemon_pid=$!
    local i
    for i in $(seq 100); do
      [ -S "$CLERSE_SOCKET" ] && break
      kill -0 "$_obs_daemon_pid" 2>/dev/null || die "sandbox daemon exited early (see $out_dir/daemon.log)"
      sleep 0.1
    done
    [ -S "$CLERSE_SOCKET" ] || die "sandbox daemon did not open $CLERSE_SOCKET (see $out_dir/daemon.log)"
  fi

  export CLERSE_FRAME_STATS="$out_dir/frames.log"
  "$app_bin" >"$out_dir/app.log" 2>&1 &
  _obs_ui_pid=$!

  cat >"$out_dir/.session.env" <<EOF
OUT_DIR='$out_dir'
UI_PID='$_obs_ui_pid'
DAEMON_PID='$_obs_daemon_pid'
STARTED_AT='$started_at'
MODE='$mode'
COMPOSITOR='$comp'
EOF
  printf '%s\n' "$out_dir" >"$state_file"

  run_sampler "$out_dir" "$_obs_ui_pid" "$_obs_daemon_pid" "$started_at" &
  _obs_sampler_pid=$!

  if [ "$can_video" = "1" ]; then
    local geom="" i
    for i in $(seq 50); do
      kill -0 "$_obs_ui_pid" 2>/dev/null || break
      if geom=$(window_geom "$_obs_ui_pid"); then
        break
      fi
      sleep 0.2
    done
    if [ -n "$geom" ]; then
      video_file="session.mp4"
      wf-recorder -g "$geom" -f "$out_dir/$video_file" >"$out_dir/wf-recorder.log" 2>&1 &
      _obs_video_pid=$!
      printf "VIDEO_FILE='%s'\n" "$video_file" >>"$out_dir/.session.env"
      echo "observe: recording app window ($geom) to $out_dir/$video_file"
    else
      warn "--video: could not locate app window geometry; continuing without video"
    fi
  fi

  echo "observe: session active ($mode) -> $out_dir"
  echo "observe: app pid=$_obs_ui_pid; run 'dev/scripts/tools/observe.sh mark \"note\"' in another terminal to mark issues."

  wait "$_obs_ui_pid" || true
}

case "${1:-}" in
  -h|--help)
    usage
    exit 0
    ;;
  mark)
    shift
    cmd_mark "$@"
    ;;
  report)
    shift
    [ $# -eq 1 ] || die "usage: dev/scripts/tools/observe.sh report <out-dir>"
    generate_report "$1"
    ;;
  *)
    cmd_run "$@"
    ;;
esac
