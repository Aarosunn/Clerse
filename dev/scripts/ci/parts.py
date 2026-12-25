#!/usr/bin/env python3
"""parts.py <branch>: the parts of part.sh that a push to it needs, as a JSON list."""
import json
import subprocess
import sys

UI = ["ui-1", "ui-2", "ui-3"]
ALL = ["lint", "small", "daemon", *UI, "gpui"]
EVERYTHING = ("Cargo.toml", "Cargo.lock", ".cargo/", ".config/", ".github/", "dev/scripts/ci/", "crates/clerse-protocol/", "crates/vendor/")


def parts(branch, files):
    if branch == "ci/night" or any(f.startswith(EVERYTHING) for f in files):
        return ALL
    found = set()
    for f in files:
        if f.startswith(("crates/", "dev/")):
            found |= {"lint", "small"}
        if f.startswith(("crates/clerse-daemon/", "dev/fixtures/")):
            found |= {"daemon", *UI}
        if f.startswith(("crates/clerse-ui/", "dev/clerse-tape/", "dev/genui/")):
            found |= set(UI)
        if f.startswith(("docs/artifact/", "docs/spec/")):
            found |= {"small", *UI}
    return [p for p in ALL if p in found]


def main():
    diff = subprocess.run(["git", "diff", "--name-only", "origin/cruise...HEAD"], capture_output=True, text=True)
    print(json.dumps(parts(sys.argv[1], diff.stdout.split("\n")) if diff.returncode == 0 else ALL))


if __name__ == "__main__":
    main()
