#!/usr/bin/env python3
"""Turns raw recordings of `codex app-server` into dev/fixtures/codex/*.jsonl.

  python3 dev/scripts/tools/codex-fixtures.py <raw-dir>   write the fixtures
  python3 dev/scripts/tools/codex-fixtures.py --check     only check the committed ones

A raw recording has one JSON object per line: {"dir": "send"|"recv"|"note", "msg": ...}, already
without the account's name, email and ids. This script drops what the driver never reads and what
says something about the recording machine or account, then refuses to write if anything that looks
personal is left. What is dropped is listed in dev/fixtures/codex/README.md.
"""
import json, os, pathlib, re, socket, sys

OUT = pathlib.Path(__file__).resolve().parents[2] / "fixtures" / "codex"
NAMES = {  # raw name -> fixture
    "t1": "models-limits",
    "turns": "approvals-edit",
    "t4-t6": "subagent-question",
    "t6-fork": "fork",
    "interrupt-steer": "interrupt-steer",
    "resume-badmodel": "resume-badmodel",
}
DROP = {  # methods the driver ignores and that echo the account, its config or moderation data
    "account/updated", "config/read", "mcpServer/startupStatus/updated", "remoteControl/status/changed",
    "skills/changed", "thread/readState/changed", "turn/moderationMetadata",
}
DROP_KEYS = {  # inside messages we keep: account state, content hashes, OpenAI's own prompt text
    "accountId", "availableAccessPrograms", "developer_instructions", "itemsRevision",
    "credits", "daybreakEnabled", "daybreakProgramPropagationEnrolled", "gitInfo", "individualLimit", "ordinaryUsageAllowed", "planType",
    "rateLimitReachedType", "rateLimitResetCredits", "rateLimitUpsell", "spendControlReached",
}
PROJECT = "/tmp/clerse-fixture"
RAW_PROJECT = re.compile(r"/home/user/[\w./-]*?/tmp/CAP\b")

BAD = {
    "email": re.compile(r"[\w.+-]+@[\w-]+\.\w+"),
    "home folder": re.compile(r"/(?:home|Users)/(?!user\b)[\w.-]+"),
    "real uuid": re.compile(r"\b(?!00000000-0000-0000-0000-)[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b"),
    "real id": re.compile(r"\b(?:msg|call|resp|rs|fc|ws|req|org|user|acct|proj|sess)[_-](?=\w*\d)(?!0{9})\w{8,}"),
    "token": re.compile(r"\bsk-\w|\beyJ\w{10}|gAAAA\w|\bBearer\b"),
    "long hex": re.compile(r"\b(?!0+\b)[0-9a-fA-F]{32,}\b"),
}


def clean(value):
    if isinstance(value, dict):
        return {clean(k): clean(v) for k, v in value.items() if k not in DROP_KEYS}
    if isinstance(value, list):
        return [clean(v) for v in value]
    if isinstance(value, str):
        value = RAW_PROJECT.sub(PROJECT, value)
        return re.sub(r"index [0-9a-f]{40}\.\.[0-9a-f]{40}", "index 0000000..0000000", value)
    return value


def convert(raw):
    dropped, out = set(), []
    for line in raw.splitlines():
        entry = json.loads(line)
        msg = entry["msg"]
        if entry["dir"] not in ("send", "recv") or not isinstance(msg, dict):
            continue
        if msg.get("method") in DROP:
            if entry["dir"] == "send":
                dropped.add(msg["id"])
            continue
        if entry["dir"] == "recv" and "method" not in msg and msg.get("id") in dropped:
            continue
        out.append(json.dumps({"dir": entry["dir"], "msg": clean(msg)}, ensure_ascii=False))
    return "\n".join(out) + "\n"


def findings(text):
    found = [f"{what}: {m.group(0)[:60]}" for what, rule in BAD.items() for m in rule.finditer(text)]
    names = {os.environ.get("USER", ""), socket.gethostname()} - {"", "user", "localhost"}
    found += [f"name of this machine or user: {n}" for n in names if re.search(rf"\b{re.escape(n)}\b", text, re.I)]
    return sorted(set(found))


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    if sys.argv[1] == "--check":
        texts = {p.name: p.read_text() for p in sorted(OUT.rglob("*")) if p.is_file()}
    else:
        raw = pathlib.Path(sys.argv[1])
        texts = {f"{new}.jsonl": convert((raw / f"{old}.jsonl").read_text()) for old, new in NAMES.items()}
    bad = [f"{name}: {f}" for name, text in texts.items() for f in findings(text)]
    if bad:
        sys.exit("\n".join(bad))
    if sys.argv[1] != "--check":
        for name, text in texts.items():
            (OUT / name).write_text(text)
    print(f"{len(texts)} files clean")


main()
