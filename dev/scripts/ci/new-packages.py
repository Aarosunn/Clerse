#!/usr/bin/env python3
"""Checks the packages from outside: what a job brings is stopped, what was there before it is told.

  dev/scripts/ci/new-packages.py        (needs cargo-deny in the PATH, and the network)

It compares the commit at HEAD with the newest commit of `dock` under it. The rules, and what to do when one
stops you, are in docs/DEVELOPING.md, "Packages from outside". Exits with 1 when something is not as it should
be, and also when it cannot find out.

Only the owner adds to OWNER_SAID_YES: {"clerse-daemon some-package": "date: why"} for a new package in a core crate,
{"some-package@1.2.3": "date: why"} for a version that is too young or has a known fault.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import tomllib
from datetime import datetime, timedelta, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
GITHUB = "GITHUB_ACTIONS" in os.environ
BEFORE_A_RELEASE = os.environ.get("GITHUB_REF_NAME", "").startswith("ci/ready-")
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
AGE = timedelta(days=14)

OWNER_SAID_YES = {}
NOT_CORE = {"clerse-genui", "clerse-math", "clerse-shells", "clerse-tape", "clerse-term", "genui"}
VENDORED = "crates/vendor/"

FAULTS = {"vulnerability", "unsound", "notice", "yanked", "yanked-ignored"}


def run(*command, folder=ROOT, limit=120):
    try:
        return subprocess.run(command, cwd=folder, capture_output=True, text=True, timeout=limit)
    except FileNotFoundError:
        sys.exit(f"{command[0]} is not installed (docs/DEVELOPING.md, \"Packages from outside\")")
    except subprocess.TimeoutExpired:
        return subprocess.CompletedProcess(command, 124, "", f"no answer in {limit} seconds")


def git(*args):
    done = run("git", *args)
    if done.returncode:
        sys.exit(f"git {' '.join(args)}: {done.stderr.strip()[-1000:]}")
    return done.stdout


def until(works, tries=3):
    """What the first try that works gives, else the last one."""
    for n in range(1, tries + 1):
        done, good = works()
        if good or n == tries:
            return done, good
        time.sleep(n)


def base():
    """The commit to compare with. On GitHub the first parent of a run is what Dock merged the job into: `dock`, or a
    run of the job before it, whose changes then count too. At home it is where the branch left `origin/dock`."""
    if not GITHUB:
        return git("merge-base", "origin/dock", "HEAD").strip()
    here = "refs/packages/dock"
    shallow = ["--unshallow"] * (git("rev-parse", "--is-shallow-repository").strip() == "true")

    def fetch():
        done = run("git", "fetch", "-q", "--no-tags", "--filter=blob:none", *shallow, "origin", f"+refs/heads/dock:{here}")
        return done, done.returncode == 0

    done, good = until(fetch)
    if not good:
        sys.exit(f"cannot load `dock` to compare with: {done.stderr.strip()[-1000:]}")
    on_dock = set(git("rev-list", here).split())
    for commit in git("rev-list", "--first-parent", "HEAD").split()[1:]:
        if commit in on_dock:
            return commit
    sys.exit("no commit under this one is on `dock`: nothing to compare with")


def packages(commit):
    """{(name, version): source} of each package in Cargo.lock that is not ours."""
    lock = tomllib.loads(git("show", f"{commit}:Cargo.lock"))
    return {(p["name"], p["version"]): p["source"] for p in lock["package"] if "source" in p}


def uses(commit):
    """{(crate, package): (crate is not core, why, kinds)} of all that our crates name in their Cargo.toml, the names of
    all crates, and what the top one says of young versions. A kind is "", "dev" or "build"."""
    paths = [p for p in git("ls-tree", "-r", "-z", "--name-only", commit).split("\0") if Path(p).name == "Cargo.toml"]
    files = {path: tomllib.loads(git("show", f"{commit}:{path}")) for path in paths}
    top = files["Cargo.toml"].get("workspace", {})
    ours = {f["package"]["name"] for path, f in files.items() if "package" in f and not path.startswith(VENDORED)}
    found = {}
    for path, file in files.items():
        if "package" not in file:
            continue
        crate, why = file["package"]["name"], file["package"].get("metadata", {}).get("why", {})
        for table in [file, *file.get("target", {}).values()]:
            for key in ("dependencies", "dev-dependencies", "build-dependencies", "dev_dependencies", "build_dependencies"):
                for name, said in table.get(key, {}).items():
                    if isinstance(said, dict) and said.get("workspace"):
                        said = top.get("dependencies", {}).get(name, {})
                    if isinstance(said, dict):
                        name = said.get("package", name)
                    if name not in ours:
                        elsewhere = path.startswith(VENDORED) or crate in NOT_CORE
                        _, _, kinds = found.setdefault((crate, name), (elsewhere, str(why.get(name, "")).strip(), set()))
                        kinds.add(key[:-len("dependencies")].strip("-_"))
    return found, {f["package"]["name"] for f in files.values() if "package" in f}, top.get("metadata", {}).get("young", {})


def taken_over(begun, used, crates):
    """{crate: packages} that a crate takes over which did not exist before: a core crate used them already, and not only
    in its tests when the new one ships them."""
    core = {}
    for (_, name), (elsewhere, _, kinds) in used.items():
        if not elsewhere:
            core.setdefault(name, set()).update(kinds)
    found = {}
    for (crate, name), (_, _, kinds) in sorted(begun.items()):
        if crate not in crates and name in core and kinds - {"dev"} <= core[name]:
            found.setdefault(crate, []).append(name)
    return found


def published(name, version):
    """When crates.io took this version in, or why that is not known."""
    small = name.lower()
    folder = {1: "1", 2: "2", 3: f"3/{small[:1]}"}.get(len(small), f"{small[:2]}/{small[2:4]}")
    done = run("curl", "-LsSf", "-A", "package-check", "--retry", "2", "--retry-all-errors", "--retry-max-time", "60",
               "--max-time", "20", f"https://index.crates.io/{folder}/{small}")
    if done.returncode:
        return None, f"crates.io does not say how old it is: {done.stderr.strip()[-300:]}"
    for entry in map(json.loads, done.stdout.splitlines()):
        if entry["vers"] == version and entry.get("pubtime"):
            return datetime.fromisoformat(entry["pubtime"]), ""
    return None, "crates.io gives no date for it"


def deny(folder):
    """What cargo-deny finds there: [(code, severity, [(name, version)], text)]."""
    def check():
        done = run("cargo-deny", "-L", "info", "--format", "json", "--locked", "--all-features", "--config", str(ROOT / "deny.toml"),
                   "check", "advisories", "licenses", "sources", folder=folder, limit=300)
        rows = [json.loads(line) for line in done.stderr.splitlines() if line.startswith("{")]
        return (done, rows), any(row["type"] == "summary" for row in rows)

    (done, rows), good = until(check)
    if not good:
        sys.exit(f"cargo-deny gave no answer: {done.stderr.strip()[-2000:]}")
    found = []
    for row in rows:
        if row["type"] != "diagnostic":
            continue
        about = row["fields"]
        those = [(g["Krate"]["name"], g["Krate"]["version"]) for g in about.get("graphs", [])]
        code = about.get("code") or "error"
        text = " ".join(filter(None, [" and ".join(f"{n} {v}" for n, v in those), f"({code})", (about.get("advisory") or {}).get("id"), about["message"]]))
        found.append((code, about["severity"], those, text))
    if done.returncode and not any(severity == "error" for _, severity, _, _ in found):
        sys.exit(f"cargo-deny ended with code {done.returncode} and named no error: {done.stderr.strip()[-2000:]}")
    return found


def mended(commit, now):
    """The ids of the faults of packages that were there at `commit` and are gone now."""
    with tempfile.TemporaryDirectory() as folder:
        before = f"{folder}/before"
        git("worktree", "add", "-q", "--detach", before, commit)
        try:
            found = deny(before)
        finally:
            git("worktree", "remove", "--force", before)
    return {id for code, _, those, text in found if code in FAULTS and not now.keys() & set(those) for id in re.findall(r"RUSTSEC-\d{4}-\d{4}", text)}


def main():
    if dirty := git("status", "--porcelain", "--", "Cargo.lock", "deny.toml", ":(glob)**/Cargo.toml").strip():
        sys.exit(f"commit these first, for commits are compared:\n{dirty}")
    stops, tells = [], []
    old = base()
    before, now = packages(old), packages("HEAD")
    (used, crates, _), (using, _, young) = uses(old), uses("HEAD")
    new = {package: source for package, source in now.items() if before.get(package) != source}
    begun = {pair: about for pair, about in using.items() if pair not in used}
    moved = taken_over(begun, used, crates)
    count = sum(map(len, moved.values()))
    print(f"compared with {old[:12]}: {len(new)} new versions, {len(begun) - count} new packages in our crates, {count} taken over by new crates")
    for crate, names in moved.items():
        tells.append(f"{crate} is a new crate and takes over what core used before: {', '.join(names)}")

    fixed = None
    for (name, version), source in sorted(new.items()):
        what, key = f"{name} {version}", f"{name}@{version}"
        if source != CRATES_IO:
            stops.append(f"{what} does not come from crates.io but from {source}")
            continue
        day, problem = published(name, version)
        if day and datetime.now(timezone.utc) - day >= AGE:
            continue
        if not day:
            stops.append(f"{what}: {problem}")
            continue
        problem = f"it is from {day:%Y-%m-%d}, less than {AGE.days} days old"
        given = re.fullmatch(r"(RUSTSEC-\d{4}-\d{4}): *(\S.*)", str(young.get(key, "")))
        if key in OWNER_SAID_YES:
            tells.append(f"{what}: {problem}. The owner said yes: {OWNER_SAID_YES[key]}")
            continue
        if given and fixed is None:
            fixed = mended(old, now)
        if not given:
            stops.append(f"{what}: {problem}")
        elif given[1] in fixed:
            tells.append(f"{what}: {problem}. Taken as a fix: {given[0]}")
        else:
            stops.append(f"{what}: {problem}, and this job does not mend {given[1]}")

    for (crate, name), (elsewhere, why, _) in sorted(begun.items()):
        what = f"{crate} {name}"
        if name in moved.get(crate, []):
            continue
        if what in OWNER_SAID_YES:
            tells.append(f"{what}: a new package. The owner said yes: {OWNER_SAID_YES[what]}")
        elif not elsewhere:
            stops.append(f"{what}: a new package in a core crate needs the owner's yes")
        elif why:
            tells.append(f"{what}: a new package: {why}")
        else:
            stops.append(f"{what}: a new package needs a line that says why, [package.metadata.why] in the Cargo.toml of {crate}")

    brought = {name for _, name in begun}
    for code, severity, those, text in deny(ROOT):
        if code in FAULTS:
            own = [p for p in those if p in new or p[0] in brought]
            if own and all("@".join(p) in OWNER_SAID_YES for p in own):
                tells.append(f"{text}. The owner said yes: {OWNER_SAID_YES['@'.join(own[0])]}")
            elif own or not those:
                stops.append(f"{text}: this job brings it")
            elif severity == "error":
                (stops if BEFORE_A_RELEASE else tells).append(f"{text}: it was there before, and deny.toml does not name it")
        elif code == "unmaintained":
            if severity == "error":
                tells.append(text)
        elif severity == "error" or code.startswith("index-"):
            stops.append(text)

    for line in tells:
        print("::warning title=packages::" if GITHUB else "told: ", " ".join(line.split()), sep="")
    for line in stops:
        print("STOPS:", " ".join(line.split()))
    return bool(stops)


if __name__ == "__main__":
    sys.exit(main())
