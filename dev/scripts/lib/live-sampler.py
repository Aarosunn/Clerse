#!/usr/bin/env python3
"""Sampler and process counter for dev/scripts/lib/live.sh (functional passes of the real window).

  live-sampler.py run <out-dir> <work-dir> [interval-s]
      every <interval-s> (default 10) appends a row to <out-dir>/samples.csv:
        time (unix s), ui_rss_kb, daemon_rss_kb, ui_cpu_pct, claude_procs, state
      (claude_procs: as `count` below)
      reads the pids from <work-dir>/ui.pid and <work-dir>/daemon.pid (the files live.sh keeps current;
      a pid file that is missing or empty means "not started yet" or "stopped on purpose": no check).
      Every sample also captures the screen to <work-dir>/last.png (the one before it stays as
      last-good.png). A pid that was alive and is gone (or a zombie) is a crash: the sampler copies the
      two shots and the logs to <out-dir>/crash/, writes <out-dir>/FAILED with what died and when, keeps
      sampling (so soak.md still has numbers) and does not report the same death twice.
      Stops when <work-dir>/sampler.stop exists, after a last look at both.
  live-sampler.py count <work-dir>
      prints how many processes the session's daemon has started that run now: its CLIs and what those
      started. Not the daemon's guard.
  live-sampler.py left <work-dir>
      the same and the guard, one pid per line with its command line (for the leftover report).
  live-sampler.py note <work-dir>
      keeps in <work-dir>/tree what stands under the daemon now, for `left` once the daemon is gone.

What belongs to a session: live.sh starts the daemon and the app with LIVE_SESSION=<work-dir>, and whatever they start
inherits it. (Not CLERSE_SOCKET: the daemon takes every CLERSE_ variable from its CLIs.) The daemon's guard gets an empty
environment, so it is found below the daemon, by `note`.
"""
import os
import shutil
import subprocess
import sys
import time

from proc_cpu import CLK, cpu_ticks


def read_pid(path):
    try:
        with open(path) as f:
            return int(f.read().strip())
    except (OSError, ValueError):
        return None


def proc_status(pid):
    """(state letter, VmRSS kB) or None when the process is gone."""
    try:
        with open(f"/proc/{pid}/status") as f:
            text = f.read()
    except OSError:
        return None
    state, rss = "?", 0
    for line in text.splitlines():
        if line.startswith("State:"):
            state = line.split()[1]
        elif line.startswith("VmRSS:"):
            rss = int(line.split()[1])
    return state, rss


def parent_and_start(pid):
    """(parent, start time in ticks) or None when the process is gone or dead."""
    try:
        with open(f"/proc/{pid}/stat") as f:
            fields = f.read().rsplit(") ", 1)[1].split()
    except OSError:
        return None
    return None if fields[0] in "ZX" else (int(fields[1]), int(fields[19]))


def below(root):
    """{pid: start} of what stands under a process, at any depth."""
    procs = {int(n): p for n in os.listdir("/proc") if n.isdigit() and (p := parent_and_start(n))}
    found, last = {}, {root}
    while last:
        last = {pid for pid, (parent, _) in procs.items() if parent in last and pid not in found}
        found |= {pid: procs[pid][1] for pid in last}
    return found


def noted(work):
    """{pid: start} of what `note` kept."""
    try:
        with open(f"{work}/tree") as f:
            return {int(pid): int(start) for pid, start in map(str.split, f)}
    except OSError:
        return {}


def note(work):
    root = read_pid(f"{work}/daemon.pid")
    with open(f"{work}/tree", "a") as f:
        f.writelines(f"{pid} {start}\n" for pid, start in (below(root) if root else {}).items())


def session_processes(work):
    """[(pid, cmdline, is it the guard)] of what the session's daemon started and is alive."""
    mark = f"LIVE_SESSION={work}".encode()
    root = read_pid(f"{work}/daemon.pid")
    tree = noted(work) | (below(root) if root else {})
    found = []
    for name in filter(str.isdigit, os.listdir("/proc")):
        pid = int(name)
        at = parent_and_start(pid)
        try:
            with open(f"/proc/{pid}/environ", "rb") as f:
                marked = mark in f.read().split(b"\0")
            if not at or not (marked or tree.get(pid) == at[1]):
                continue
            with open(f"/proc/{pid}/cmdline", "rb") as f:
                cmd = f.read().split(b"\0")
            exe = os.path.basename(os.readlink(f"/proc/{pid}/exe").removesuffix(" (deleted)"))
        except OSError:
            continue
        guard = exe == "clerse-daemon" and cmd[1:2] == [b"guard"]
        if exe == "clerse" or exe == "clerse-daemon" and not guard:
            continue
        found.append((pid, b" ".join(cmd).decode(errors="replace").strip(), guard))
    return found


def count(work):
    return sum(not guard for _, _, guard in session_processes(work))


def capture(work):
    """grim inside the session's sway, to last.png (the previous one becomes last-good.png)."""
    last, good = f"{work}/last.png", f"{work}/last-good.png"
    tmp = f"{work}/sampler-shot.png"
    done = f"{work}/sampler-shot.done"
    for p in (tmp, done):
        try:
            os.unlink(p)
        except OSError:
            pass
    r = subprocess.run(
        ["swaymsg", "-q", "exec", f"grim {tmp} && touch {done}"],
        capture_output=True, timeout=10,
    )
    if r.returncode != 0:
        return
    for _ in range(50):
        if os.path.exists(done):
            break
        time.sleep(0.1)
    else:
        return
    if os.path.exists(last):
        os.replace(last, good)
    os.replace(tmp, last)


def run(out, work, interval):
    os.makedirs(out, exist_ok=True)
    csv = f"{out}/samples.csv"
    if not os.path.exists(csv):
        with open(csv, "w") as f:
            f.write("time,ui_rss_kb,daemon_rss_kb,ui_cpu_pct,claude_procs,state\n")
    reported = set()
    prev = {}  # pid -> (ticks, wall)
    last = False
    while not last:
        last = os.path.exists(f"{work}/sampler.stop")
        now = time.time()
        row = {}
        state = "ok"
        for who in ("ui", "daemon"):
            pid = read_pid(f"{work}/{who}.pid")
            st = proc_status(pid) if pid else None
            if pid and st and st[0] != "Z":
                row[who] = st[1]
                if who == "ui":
                    t = cpu_ticks(pid)
                    p = prev.get(pid)
                    row["cpu"] = round((t - p[0]) / CLK / (now - p[1]) * 100, 1) if p and t is not None else 0.0
                    if t is not None:
                        prev[pid] = (t, now)
            else:
                row[who] = ""
                # The file still names it: nobody stopped it meanwhile.
                if pid and (who, pid) not in reported and read_pid(f"{work}/{who}.pid") == pid:
                    reported.add((who, pid))
                    state = f"crashed:{who}"
                    crash(out, work, who, pid, now)
        with open(csv, "a") as f:
            f.write(f"{int(now)},{row.get('ui', '')},{row.get('daemon', '')},{row.get('cpu', '')},{count(work)},{state}\n")
        if last:
            return
        try:
            capture(work)
        except Exception:
            pass
        for _ in range(int(interval * 10)):
            if os.path.exists(f"{work}/sampler.stop"):
                break
            time.sleep(0.1)


def crash(out, work, who, pid, now):
    d = f"{out}/crash"
    os.makedirs(d, exist_ok=True)
    for name in ("last.png", "last-good.png", "ui.log", "daemon.log", "sway.log"):
        src = f"{work}/{name}"
        if os.path.exists(src):
            shutil.copy(src, f"{d}/{who}-{int(now)}-{name}")
    with open(f"{out}/FAILED", "a") as f:
        f.write(f"{time.strftime('%H:%M:%S', time.localtime(now))} {who} (pid {pid}) died; shots and logs in crash/\n")


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "run" and len(sys.argv) >= 4:
        run(sys.argv[2], sys.argv[3], float(sys.argv[4]) if len(sys.argv) > 4 else 10.0)
    elif cmd == "count" and len(sys.argv) == 3:
        print(count(sys.argv[2]))
    elif cmd == "left" and len(sys.argv) == 3:
        for pid, c, _ in session_processes(sys.argv[2]):
            print(pid, c)
    elif cmd == "note" and len(sys.argv) == 3:
        note(sys.argv[2])
    else:
        print(__doc__, file=sys.stderr)
        sys.exit(2)


if __name__ == "__main__":
    main()
