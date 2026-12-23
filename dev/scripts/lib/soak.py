#!/usr/bin/env python3
"""The work and the samples of test/soak.sh (its header says what comes out).

  soak.py <work-dir> <out-dir> <daemon-pid> <app-pid> <seconds per phase> [--until=HH:MM] [--chats=N] [phase...]
  soak.py seed <work-dir> <chats>      that many chats of 20 replies, before the app starts

Phases: text (turns of 40 pieces), asks (a permission request each), shells (a background command each, stopped),
agents (a recorded turn with an agent in the background), views (made, edited five times, closed, deleted),
branches (made, one turn, deleted, back, deleted), clears (a turn, /clear), deaf (as text, beside a client that
never reads).
"""
import json
import os
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

from proc_cpu import CLK, cpu_ticks

FIXTURES = Path(__file__).resolve().parents[2] / "fixtures/claude"
PACE = 0.4  # seconds between two rounds, at least: a debug build of the app has to keep up
GONE = 120  # an app that is as many seconds behind counts as one that hangs
FLAT = ("files", "threads", "children", "queued")
# kB per 100 rounds: over the most that 34 phases of 140 to 716 rounds grew by on 22 and 23 Dec 2026 (3578, 4969, 699, 34).
# A shorter phase says nothing of it: the allocator's steps are larger than what the rounds keep.
MOST = {"daemon_kb": 4000, "app_kb": 6000, "db_kb": 900, "wal_kb": 200}
JUDGED = 140


class Client:
    def __init__(self, path):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.connect(path)
        self.sock.settimeout(60)
        self.rest = b""
        self.events = []
        self.n = 0
        self.failed = 0  # turns that ended in an error

    def line(self):
        while b"\n" not in self.rest:
            part = self.sock.recv(1 << 20)
            if not part:
                raise ConnectionError("the daemon closed the connection")
            self.rest += part
        line, self.rest = self.rest.split(b"\n", 1)
        return json.loads(line)

    def call(self, method, **params):
        self.n += 1
        self.sock.sendall(json.dumps({"id": self.n, "method": method, "params": params}).encode() + b"\n")
        while True:
            said = self.line()
            if said.get("id") == self.n:
                if "error" in said:
                    raise RuntimeError(f"{method}: {said['error']}")
                return said["result"]
            self.events.append(said)

    def event(self):
        return self.events.pop(0) if self.events else self.line()

    def turn(self, node, prompt):
        """The reply, once it has ended; whatever it asks is denied."""
        self.events.clear()
        reply = self.call("turn.send", node_id=node, prompt=prompt)["assistant_node"]["id"]
        while True:
            e = self.event()
            kind = e.get("event") or e.get("type")
            data = e.get("data", e)
            if kind == "control_request":
                self.call("permission.respond", request_id=data["request_id"], decision="deny")
            elif kind in ("result", "error") and data.get("node_id") == reply:
                self.failed += kind == "error" or bool(data.get("is_error"))
                return reply


def text_fixture():
    def piece(event):
        return {"type": "stream_event", "event": event, "parent_tool_use_id": None}

    words = [f"word {n} of a reply that says nothing. " for n in range(40)]
    yield {"type": "system", "subtype": "init", "session_id": "s", "model": "m"}
    yield piece({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
    for w in words:
        yield piece({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": w}})
    yield {"type": "assistant", "parent_tool_use_id": None,
           "message": {"model": "m", "content": [{"type": "text", "text": "".join(words)}]}}
    yield {"type": "result", "subtype": "success", "is_error": False, "result": "ok", "session_id": "s"}


def shell_fixture(output):
    yield {"type": "system", "subtype": "init", "session_id": "s", "model": "m"}
    yield {"type": "assistant", "parent_tool_use_id": None, "session_id": "s", "message": {"content": [
        {"type": "tool_use", "id": "toolu_b", "name": "Bash", "input": {"command": "run b", "run_in_background": True}}]}}
    yield {"type": "system", "subtype": "task_started", "task_id": "b", "tool_use_id": "toolu_b", "description": "Wait",
           "is_backgrounded": True, "task_type": "local_bash"}
    yield {"type": "user", "parent_tool_use_id": None, "session_id": "s", "message": {"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "toolu_b", "is_error": False, "content": "Command running in background"}]},
        "tool_use_result": {"backgroundTaskId": "b", "backgroundOutputPath": output}}
    yield {"type": "result", "subtype": "success", "is_error": False, "result": "started", "session_id": "s"}


def seed(work, chats):
    """Chats of 20 replies in workspace 1, eight at a time."""
    Path(work, "text.ndjson").write_text("".join(json.dumps(line) + "\n" for line in text_fixture()))
    Path(work, "play.sh").write_text(f"export FAKE_CLAUDE_FIXTURE='{work}/text.ndjson'\n")
    first = Client(f"{work}/clerse.sock")
    first.call("project.add", path=f"{work}/project")
    # 64 MB: a few idle processes, not one per chat.
    for key, most in (("live_memory_mb", 64), ("max_concurrent_turns", 12)):
        first.call("settings.set", scope="global", key=key, value=most)
    left = iter(range(chats))  # shared: each chat goes to one of them
    failed = []

    def fill():
        c = Client(f"{work}/clerse.sock")
        c.call("events.subscribe", project_id=1)
        try:
            for n in left:
                at = c.call("branch.create", project_id=1)["id"]
                for reply in range(20):
                    at = c.turn(at, f"chat {n}, message {reply}")
        except (RuntimeError, OSError) as e:
            failed.append(e)

    workers = [threading.Thread(target=fill) for _ in range(8)]
    for w in workers:
        w.start()
    for w in workers:
        w.join()
    if failed:
        sys.exit(f"soak: the seed failed: {failed[0]}")
    # A new connection: the daemon has let go of the first, which read nothing meanwhile.
    Client(f"{work}/clerse.sock").call("settings.set", scope="global", key="max_concurrent_turns", value=None)


class Soak:
    def __init__(self, work, out, daemon, app, secs):
        self.work, self.out, self.secs = Path(work), Path(out), secs
        self.pids = {"daemon": daemon, "app": app}
        self.path = f"{work}/clerse.sock"
        self.c = Client(self.path)
        self.c.call("events.subscribe", project_id=1)
        self.rows = []
        self.t0 = time.time()
        self.ignored = None  # a client that does not read
        self.took = 0  # seconds the last round needed
        self.hung = False
        self.titles, self.shown = [], -1  # when each was given to the first chat, and the last one the app drew
        self.write("text", text_fixture())
        output = self.work / "tasks/b.output"
        output.write_text("said by b\n")
        self.write("shells", shell_fixture(str(output)))
        self.plays("text", True)
        self.first = self.last
        self.c.turn(self.first, "the first chat")

    def write(self, name, lines):
        (self.work / f"{name}.ndjson").write_text("".join(json.dumps(line) + "\n" for line in lines))

    def plays(self, fixture, keep):
        """From now on new processes play `fixture`; `keep`: they stay after their turn."""
        path = self.work / f"{fixture}.ndjson"
        if not path.exists():
            path = FIXTURES / f"{fixture}.ndjson"
        (self.work / "play.sh").write_text(
            f"export FAKE_CLAUDE_FIXTURE='{path}' FAKE_CLAUDE_SHELLS='{self.work}/tasks'\n")
        for mb in (0, None if keep else 0):
            self.c.call("settings.set", scope="global", key="live_memory_mb", value=mb)
        self.last = self.c.call("branch.create", project_id=1)["id"]

    # ---- one round of each phase
    def text(self, n):
        if n == 0:
            self.plays("text", True)
        self.last = self.c.turn(self.last, f"say something, {n}")

    def deaf(self, n):
        if n == 0:
            self.ignored = Client(self.path)
            self.ignored.sock.sendall(b'{"id":1,"method":"events.subscribe","params":{"project_id":1}}\n')
        self.text(n)

    def asks(self, n):
        if n == 0:
            self.plays("deny", True)
        self.last = self.c.turn(self.last, f"write something, {n}")

    def shells(self, n):
        if n == 0:
            self.plays("shells", False)
        self.last = self.c.turn(self.last, f"start something, {n}")
        for shell in self.c.call("shell.running"):
            self.c.call("shell.stop", shell_id=shell["id"])

    def agents(self, n):
        if n == 0:
            self.plays("agent_background", False)
        self.last = self.c.turn(self.last, f"ask somebody, {n}")

    def views(self, n):
        if n == 0:
            self.plays("text", True)
            self.last = self.c.turn(self.last, "something to look at")
        note = {"kind": "note", "title": f"note {n}", "text": "a line\n" * 20}
        view = self.c.call("view.create", project_id=1, node_id=self.last, item=note)["id"]
        for i in range(5):
            self.c.call("view.update", view_id=view, item=note | {"text": f"line {i}\n" * 20})
        self.c.call("view.update", view_id=view, state="closed")
        self.c.call("view.delete", view_id=view)

    def branches(self, n):
        if n == 0:
            self.plays("text", True)
            self.last = self.c.turn(self.last, "something to branch from")
        branch = self.c.call("branch.create", project_id=1, parent_id=self.last)["id"]
        self.c.turn(branch, f"instead, {n}")
        for method in ("node.delete", "node.restore", "node.delete"):
            self.c.call(method, node_id=branch)

    def clears(self, n):
        if n == 0:
            self.plays("text", True)
        self.last = self.c.turn(self.last, f"say something, {n}")
        self.c.call("chat.clear", node_id=self.last)

    # ---- samples
    def queued(self):
        """Bytes that wait in the socket, for either side to read them."""
        said = subprocess.run(["ss", "-xnH", "src", f"unix:{self.path}"], capture_output=True, text=True).stdout
        return sum(int(f[2]) + int(f[3]) for f in map(str.split, said.splitlines()) if len(f) > 3 and f[1] == "ESTAB")

    def sample(self, phase, rounds):
        row = {"phase": phase, "s": round(time.time() - self.t0, 1), "rounds": rounds}
        for who, pid in self.pids.items():
            status = dict(line.split(":", 1) for line in Path(f"/proc/{pid}/status").read_text().splitlines())
            row[f"{who}_kb"] = int(status["RssAnon"].split()[0])
            row[f"{who}_threads"] = int(status["Threads"])
            row[f"{who}_files"] = len(os.listdir(f"/proc/{pid}/fd"))
            row[f"{who}_cpu_ms"] = cpu_ticks(pid) * 1000 // CLK
        me = str(self.pids["daemon"])
        row["daemon_children"] = 0
        for p in Path("/proc").glob("[0-9]*/stat"):
            try:
                row["daemon_children"] += p.read_text().rsplit(") ", 1)[1].split()[1] == me
            except OSError:
                pass
        for name, suffix in (("db_kb", ""), ("wal_kb", "-wal")):
            f = self.work / f"data/canvas.db{suffix}"
            row[name] = f.stat().st_size // 1024 if f.exists() else 0
        row["queued"] = self.queued()
        row["round_ms"] = round(self.took * 1000)
        row["app_behind_s"] = round(self.look(), 1)
        self.give_title()
        self.rows.append(row)
        with open(self.out / "soak.csv", "a") as f:
            if len(self.rows) == 1:
                f.write(",".join(row) + "\n")
            f.write(",".join(map(str, row.values())) + "\n")

    def look(self):
        """Seconds the app is behind: the age of the oldest title it has not shown."""
        try:
            drawn = json.loads(Path(os.environ["CLERSE_UI_MAP"]).read_text())
        except (OSError, ValueError):
            drawn = {}
        titles = [s["title"] for s in drawn.get("sections") or []]
        shown = max((n for n in range(len(self.titles)) if f"title {n}" in titles), default=-1)
        self.shown = max(self.shown, shown)
        waits = self.titles[self.shown + 1:]
        return time.time() - waits[0] if waits else 0

    def give_title(self):
        self.c.call("chat.update", node_id=self.first, title=f"title {len(self.titles)}", by="owner")
        self.titles.append(time.time())

    def catches_up(self):
        """Seconds until the app shows a title given now."""
        self.give_title()
        began = time.time()
        limit = 5 if self.hung else GONE  # once it was gone for so long, it is only looked at again
        while self.look() and time.time() < began + limit:
            time.sleep(0.05)
        self.hung = self.look() > 0
        return self.look() or time.time() - began

    def run_until(self, phases, until):
        """All phases, again and again. Each time has the same new chats, so what one time leaves behind shows."""
        times, bad = [], []
        while time.time() + len(phases) * (self.secs + 5) < until or len(self.rows) == 0:
            start = len(self.rows)
            self.run(phases)
            times.append({c: self.rows[-1][c] for c in self.columns()} | {"rounds": sum(self.rounds)})
            bad += [f"time {len(times)}: {b}" for b in self.growth(phases, self.rows[start:], f"growth-{len(times)}.md")]
        return times, bad

    def columns(self):
        return [c for c in self.rows[0] if c not in ("phase", "s", "rounds")]

    def run(self, phases):
        self.behind, self.failed = {}, {}
        self.rounds = []
        for phase in phases:
            end, n, due = time.time() + self.secs, 0, 0
            self.c.failed = 0
            while time.time() < end:
                began = time.time()
                getattr(self, phase)(n)
                self.took = time.time() - began
                time.sleep(max(0, began + PACE - time.time()))
                n += 1
                if time.time() > due:
                    self.sample(phase, n)
                    due = time.time() + 3
            self.rounds.append(n)
            self.failed[phase] = self.c.failed
            if self.ignored:  # or what the daemon keeps for it counts as the next phases'
                self.ignored.sock.close()
                self.ignored = None
            late = [r["app_behind_s"] for r in self.rows if r["phase"] == phase]
            self.behind[phase] = max(self.catches_up(), *late[-n:])
            print(f"soak: {phase}: {n} rounds, the app was up to {self.behind[phase]:.1f} s behind", flush=True)

    def growth(self, phases, samples, name="growth.md"):
        """The file `name`, of one time through the phases. Returns what is not as it has to be."""
        columns = self.columns()
        out = ["# Growth per 100 rounds, over the second half of each phase", "",
               "| phase | rounds | " + " | ".join(columns) + " |", "|---" * (len(columns) + 2) + "|"]
        bad = []
        for phase in phases:
            if self.failed[phase]:
                bad.append(f"{phase}: {self.failed[phase]} turns ended in an error")
            rows = [r for r in samples if r["phase"] == phase]
            half = rows[len(rows) // 2:]
            if len(half) < 4:
                bad.append(f"{phase}: too few samples")
                continue
            cells = []
            for c in columns:
                slope = 100 * line_slope([(r["rounds"], r[c]) for r in half])
                cells.append(f"{slope:.1f} (at {half[-1][c]})")
                if rows[-1]["rounds"] >= JUDGED and slope > MOST.get(c, slope):
                    bad.append(f"{phase}: {c} grew by {slope:.0f} per 100 rounds, the most is {MOST[c]}")
                # Flat: the second half never needs more than the first did, one aside for what comes and goes.
                first = max(r[c] for r in rows[:len(rows) // 2])
                least = min(r[c] for r in half[len(half) // 2:])
                if phase == "deaf" and c == "queued":
                    continue  # nobody reads them: the kernel's limit holds, and the daemon's memory shows the rest
                if c.split("_")[-1] in FLAT and least > first + (65536 if c == "queued" else 1):
                    bad.append(f"{phase}: {c} went from {first} to {least}")
            out.append(f"| {phase} | {rows[-1]['rounds']} | " + " | ".join(cells) + " |")
            if self.behind[phase] > 10:
                bad.append(f"{phase}: the app was {self.behind[phase]:.0f} s behind")
        out += ["", "The app was at most so far behind the events: "
                + ", ".join(f"{p} {s:.1f} s" for p, s in self.behind.items())]
        short = [p for p in phases if any(r["phase"] == p for r in samples)
                 and max(r["rounds"] for r in samples if r["phase"] == p) < JUDGED]
        if short:
            out += ["", f"Memory and database not judged, under {JUDGED} rounds: " + ", ".join(short)]
        out += ["", "Not as it has to be: " + ("; ".join(bad) if bad else "nothing.")]
        (self.out / name).write_text("\n".join(out) + "\n")
        print("\n".join(out))
        return bad


def line_slope(points):
    """Of the straight line that fits best."""
    mx = sum(x for x, _ in points) / len(points)
    my = sum(y for _, y in points) / len(points)
    over = sum((x - mx) ** 2 for x, _ in points)
    return sum((x - mx) * (y - my) for x, y in points) / over if over else 0


ALL = ["text", "asks", "shells", "agents", "views", "branches", "clears", "deaf"]
if __name__ == "__main__" and sys.argv[1] == "seed":
    seed(sys.argv[2], int(sys.argv[3]))
elif __name__ == "__main__":
    work, out, daemon, app, secs, *phases = sys.argv[1:]
    until = [p.removeprefix("--until=") for p in phases if p.startswith("--until=")]
    phases = [p for p in phases if not p.startswith("--")] or ALL
    soak = Soak(work, out, int(daemon), int(app), float(secs))
    if until:
        times, bad = soak.run_until(phases, time.mktime(time.strptime(time.strftime("%Y-%m-%d ") + until[0], "%Y-%m-%d %H:%M")))
        with open(Path(out) / "times.csv", "w") as f:
            f.write(",".join(times[0]) + "\n" + "".join(",".join(map(str, t.values())) + "\n" for t in times))
        if bad:
            print("soak: " + "\nsoak: ".join(bad))
        sys.exit(1 if bad else 0)
    soak.run(phases)
    sys.exit(1 if soak.growth(phases, soak.rows) else 0)
