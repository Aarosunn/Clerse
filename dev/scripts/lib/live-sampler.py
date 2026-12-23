#!/usr/bin/env python3
"""Sampler and process counter for dev/scripts/lib/live.sh (functional passes of the real window).

  live-sampler.py run <out-dir> <work-dir> <sock> [interval-s]
      every <interval-s> (default 10) a row in <out-dir>/samples.csv and the screen in <work-dir>/last.png, for the
      pids in <work-dir>/ui.pid and daemon.pid (missing or empty: no check), until <work-dir>/sampler.stop exists.
      A pid that is gone, or a zombie, is a crash: the last two shots and the logs go to <out-dir>/crash/, a line to
      <out-dir>/FAILED, once for each death; it goes on sampling.
  live-sampler.py claude-count <sock>
      how many claude processes (the real binary, its wrappers, the fake) have CLERSE_SOCKET=<sock> in their
      environment, whoever their parent is.
  live-sampler.py claude-pids <sock>
      the same, one pid a line with its command line.
"""
import os
import shutil
import subprocess
import sys
import time

from proc_cpu import CLK, cpu_ticks

CLAUDE_COMMS = {"claude", "clerse-fake-claude", "c2-claude", "node"}


def read_pid(path):
    try:
        with open(path) as f:
            return int(f.read().strip())
    except (OSError, ValueError):
        return None


def proc_status(pid):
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


def claude_processes(sock):
    want = f"CLERSE_SOCKET={sock}".encode()
    me = {os.getpid(), os.getppid()}
    found = []
    for name in os.listdir("/proc"):
        if not name.isdigit() or int(name) in me:
            continue
        pid = int(name)
        try:
            with open(f"/proc/{pid}/comm") as f:
                comm = f.read().strip()
            if comm not in CLAUDE_COMMS:
                continue
            with open(f"/proc/{pid}/environ", "rb") as f:
                env = f.read().split(b"\0")
            if want not in env:
                continue
            with open(f"/proc/{pid}/cmdline", "rb") as f:
                cmd = f.read().replace(b"\0", b" ").decode(errors="replace").strip()
            if comm == "node" and "claude" not in cmd:
                continue
            found.append((pid, cmd))
        except OSError:
            continue
    return found


def capture(work):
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


def run(out, work, sock, interval):
    os.makedirs(out, exist_ok=True)
    csv = f"{out}/samples.csv"
    if not os.path.exists(csv):
        with open(csv, "w") as f:
            f.write("time,ui_rss_kb,daemon_rss_kb,ui_cpu_pct,claude_procs,state\n")
    seen_alive = {"ui": False, "daemon": False}
    reported = set()
    prev = {}
    while not os.path.exists(f"{work}/sampler.stop"):
        now = time.time()
        row = {}
        state = "ok"
        for who in ("ui", "daemon"):
            pid = read_pid(f"{work}/{who}.pid")
            st = proc_status(pid) if pid else None
            if pid and st and st[0] != "Z":
                seen_alive[who] = True
                row[who] = st[1]
                if who == "ui":
                    t = cpu_ticks(pid)
                    p = prev.get(pid)
                    row["cpu"] = round((t - p[0]) / CLK / (now - p[1]) * 100, 1) if p and t is not None else 0.0
                    if t is not None:
                        prev[pid] = (t, now)
            else:
                row[who] = ""
                if pid and seen_alive[who] and (who, pid) not in reported:
                    reported.add((who, pid))
                    state = f"crashed:{who}"
                    crash(out, work, who, pid, now)
        sock_procs = len(claude_processes(sock)) if sock else 0
        with open(csv, "a") as f:
            f.write(f"{int(now)},{row.get('ui', '')},{row.get('daemon', '')},{row.get('cpu', '')},{sock_procs},{state}\n")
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
    if cmd == "run" and len(sys.argv) >= 5:
        run(sys.argv[2], sys.argv[3], sys.argv[4], float(sys.argv[5]) if len(sys.argv) > 5 else 10.0)
    elif cmd == "claude-count" and len(sys.argv) == 3:
        print(len(claude_processes(sys.argv[2])))
    elif cmd == "claude-pids" and len(sys.argv) == 3:
        for pid, c in claude_processes(sys.argv[2]):
            print(pid, c)
    else:
        print(__doc__, file=sys.stderr)
        sys.exit(2)


if __name__ == "__main__":
    main()
