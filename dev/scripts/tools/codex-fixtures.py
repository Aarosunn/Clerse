#!/usr/bin/env python3
"""Turns raw recordings of `codex app-server` into dev/fixtures/codex/*.jsonl.

  python3 dev/scripts/tools/codex-fixtures.py <raw-dir>   write the fixtures it has recordings for
  python3 dev/scripts/tools/codex-fixtures.py --check     only check the committed ones

A raw recording has one JSON object per line: {"dir": "send"|"recv"|"note", "msg": ...}, without the
account's name and email. Or it is what a tee between the daemon and Codex kept: {"d": ">"|"<", "id",
"m", "p"} for a message, "re", "rid", "r", "e" for a reply, "answer", "r" for the answer to a request.
The tee shortens the messages before the first `turn/start`, so the fixture begins there. Ids that the recorder left as they were get numbers here, after the highest
one of the other fixtures. This script drops what the driver never reads and what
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
    "background-terminals": "background-terminals",
    "question": "question",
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
RAW_PROJECT = re.compile(r"/home/[\w.-]+/[\w./-]*?/tmp/(?:CAP\b|CX/work/[\w-]+)")
PROBE_FOLDER = re.compile(r"/tmp/clerse-probe-\w+")
PROBE_TAG = re.compile(r"(?<=: )(ends|stop|left|gone)[0-9a-f]{8}\b")  # by it the recorder found its commands
HOME = re.compile(r"/(?:home|Users)/[\w.-]+")
UUID = r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"
RAW_ID = re.compile(rf"(?!0{{8}}-0000-)\b{UUID}\b|(?<=\bmsg_)(?!0{{6}})[0-9a-f]{{16,}}\b")
NUMBER = re.compile(r"\b0{8}-0000-0000-0000-(\d{12})\b|\b[a-z]+_(0{6}\d{6})\b")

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
        value = PROBE_FOLDER.sub(f"{PROJECT}/repo", value)
        value = HOME.sub("/home/user", PROBE_TAG.sub(r"\1", value))
        return re.sub(r"index [0-9a-f]{40}\.\.[0-9a-f]{40}", "index 0000000..0000000", value)
    return value


def number_ids(raw, last):
    """`raw` with a number for each real id, from `last` + 1 on: the same id is the same number."""
    numbers = {}

    def number(m):
        n = numbers.setdefault(m.group(0), last + 1 + len(numbers))
        return f"00000000-0000-0000-0000-{n:012}" if "-" in m.group(0) else f"{n:012}"

    return RAW_ID.sub(number, raw)


def last_number(but):
    """The highest one in the fixtures that are not named in `but`."""
    texts = [p.read_text() for p in OUT.glob("*.jsonl") if p.name not in but]
    return max((int(a or b) for t in texts for a, b in NUMBER.findall(t)), default=0)


def untee(raw):
    """The entries of a tee's file as a recorder writes them, without those it left empty."""
    out = []
    for entry in map(json.loads, raw.splitlines()):
        if entry["d"] not in "<>" or not (out or entry.get("m") == "turn/start"):
            continue
        result = {"error": entry["e"]} if entry.get("e") else {"result": entry.get("r")}
        if "answer" in entry:
            msg = {"id": entry["answer"], **result}
        elif "re" in entry:
            msg = {"id": entry["rid"], **result}
        elif "p" in entry:
            own = {k: v for k, v in entry["p"].items() if k != "_delta_len"}  # a note of the tee
            msg = {"method": entry["m"], "params": own}
            if entry.get("id") is not None:
                msg["id"] = entry["id"]
        else:
            continue
        out.append({"dir": "send" if entry["d"] == ">" else "recv", "msg": msg})
    return out


def convert(raw):
    dropped, out = set(), []
    is_tee = "d" in json.loads(raw.split("\n", 1)[0])
    for entry in untee(raw) if is_tee else map(json.loads, raw.splitlines()):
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
        if not texts:
            sys.exit(f"no files in {OUT}")
    else:
        raw = pathlib.Path(sys.argv[1])
        raws = {f"{new}.jsonl": raw / f"{old}.jsonl" for old, new in NAMES.items()}
        raws = {name: path.read_text() for name, path in raws.items() if path.is_file()}
        if not raws:
            sys.exit(f"no recording in {raw}: {', '.join(NAMES)}")
        last, texts = last_number(raws), {}
        for name, text in raws.items():
            text = number_ids(text, last)
            last = max([last] + [int(a or b) for a, b in NUMBER.findall(text)])
            texts[name] = convert(text)
    bad = [f"{name}: {f}" for name, text in texts.items() for f in findings(text)]
    if bad:
        sys.exit("\n".join(bad))
    if sys.argv[1] != "--check":
        for name, text in texts.items():
            (OUT / name).write_text(text)
    print(f"{len(texts)} files clean")


main()
