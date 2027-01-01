#!/usr/bin/env python3
"""Locks the database changes of a release: writes the sum of each migration, and the version, into store/shape.rs.

  dev/packaging/freeze.py            after the version in Cargo.toml is raised; the daemon's tests fail until it ran
  dev/packaging/freeze.py --first N  only the first N migrations

A migration that is locked already and was edited since is refused, and nothing is written."""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
STORE = ROOT / "crates/clerse-daemon/src/data/store"
LIST = re.compile(r"(const RELEASED: [^\n]* = \[\n)(.*?)(\n    \];)", re.S)
LOCKED = re.compile(r'(const LOCKED_FOR: &str = ")[^"]*(";)')


def checksum(data: bytes) -> int:
    total = 0xCBF29CE484222325
    for byte in data:
        total = ((total ^ byte) * 0x100000001B3) % 2**64
    return total


def rust(total: int) -> str:
    digits = f"{total:016x}"
    return "Some(0x" + "_".join(digits[i : i + 4] for i in range(0, 16, 4)) + ")"


def one(pattern, text: str, what: str):
    found = list(re.finditer(pattern, text))
    if len(found) != 1:
        sys.exit(f"freeze: {what} found {len(found)} times, not once")
    return found[0]


def main() -> None:
    args = sys.argv[1:]
    if args and not (len(args) == 2 and args[0] == "--first" and args[1].isdecimal()):
        sys.exit(__doc__)
    version = one(r'(?m)^version = "([^"]+)"$', (ROOT / "Cargo.toml").read_text(), "the version")[1]
    names = re.findall(r'include_str!\("\.\./\.\./\.\./migrations/([^"]+)"\)', (STORE / "schema.rs").read_text())
    path = STORE / "shape.rs"
    text = path.read_text()
    one(LOCKED, text, "LOCKED_FOR")
    old = [line.strip().rstrip(",") for line in one(LIST, text, "RELEASED")[2].split("\n")]
    if not names or len(old) != len(names):
        sys.exit(f"freeze: RELEASED has {len(old)} entries for {len(names)} migrations")
    first = int(args[1]) if args else len(names)
    new = list(old)
    for i, name in enumerate(names):
        total = rust(checksum((ROOT / "crates/clerse-daemon/migrations" / name).read_bytes()))
        if old[i] not in ("None", total):
            sys.exit(f"freeze: {name} was released and has changed: put it back and add another migration")
        if i < first:
            new[i] = total
    rows = "\n".join(f"        {entry}," for entry in new)
    text = LIST.sub(lambda m: m[1] + rows + m[3], text)
    text = LOCKED.sub(lambda m: m[1] + version + m[2], text)
    path.write_text(text)
    locked = sum(entry != "None" for entry in new)
    print(f"{locked} of {len(new)} migrations are locked, {locked - sum(e != 'None' for e in old)} of them new, for {version}")


main()
