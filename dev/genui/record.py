#!/usr/bin/env python3
"""REAL QUOTA: record real Claude replies to genui prompts, with the time each piece of text arrived.

  CLERSE_REAL=1 python3 dev/genui/record.py --model haiku --out DIR [--only NAME,…] [--jobs 4] [--each USD]
      [--cases FILE] [--prompt FILE]

Runs every prompt of cases.json with prompt.md (--prompt: another text, such as the app's own
crates/clerse-daemon/src/features/figures.md) appended to Claude Code's system prompt (as Clerse
would), without tools, through the real tier's guard (dev/scripts/lib/realrun.py: ledger, per-process
cap). On top of the project's $50 it keeps genui's own $10: ledger rows named "genui …" plus this
run's reserve may not pass it. Writes DIR/<case>.json for the player and prints a table.
"""
import argparse, json, os, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "scripts/lib"))
import realrun  # noqa: E402

GENUI_CAP = 10.0


def genui_spent() -> float:
    rows = [r.split(",") for r in realrun.ledger_path().read_text().splitlines()[1:]]
    return sum(float(r[3]) for r in rows if len(r) == 4 and r[1].startswith("genui") and "reserve charged" not in r[1])


def one(claude: str, model: str, effort: str, told: str, name: str, prompt: str, out: Path) -> dict:
    env = {k: v for k, v in os.environ.items()
           if k not in ("ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN")
           and not k.startswith(("CLAUDE_CODE_USE_", "CLERSE_"))}
    env["CLAUDE_CODE_ENTRYPOINT"] = "clerse"
    with tempfile.TemporaryDirectory(prefix="genui-") as cwd:
        start = time.monotonic()
        p = subprocess.Popen(
            [claude, "-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
             "--model", model, *(["--effort", effort] if effort else []), "--tools", "", "--strict-mcp-config", "--no-session-persistence",
             "--append-system-prompt", told, prompt],
            cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        deltas, result, used = [], {}, model
        for line in p.stdout:
            try:
                m = json.loads(line)
            except ValueError:
                continue
            if m.get("type") == "stream_event":
                d = m["event"].get("delta", {})
                if d.get("type") == "text_delta":
                    deltas.append([round((time.monotonic() - start) * 1000), d["text"]])
            elif m.get("type") == "assistant":
                used = m["message"].get("model", used)
            elif m.get("type") == "result":
                result = m
        p.wait()
    if not deltas:
        print(f"{name}: no text ({result.get('subtype')}): {p.stderr.read()[-300:]}", file=sys.stderr)
        return {"name": name, "failed": True}
    u = result.get("usage", {})
    rec = {"prompt": prompt, "model": used, "output_tokens": u.get("output_tokens"),
           "cost_usd": result.get("total_cost_usd"), "deltas": deltas}
    (out / f"{name}.json").write_text(json.dumps(rec, ensure_ascii=False, indent=0) + "\n")
    text = "".join(d[1] for d in deltas)
    ui = text.find("```ui")
    n, first = 0, None
    for t, d in deltas:
        n += len(d)
        if first is None and ui >= 0 and n > ui + 6:
            first = t
    return {"name": name, "first_text": deltas[0][0], "first_ui": first, "end": deltas[-1][0],
            "tokens": u.get("output_tokens"), "cost": result.get("total_cost_usd")}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", default="haiku")
    ap.add_argument("--effort", default="")
    ap.add_argument("--out", required=True)
    ap.add_argument("--cases", default="cases.json")
    ap.add_argument("--prompt", type=Path, default=HERE / "prompt.md")
    ap.add_argument("--only", default="")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--each", type=float, default=0.10, help="cap per reply, USD")
    a = ap.parse_args()
    cases = json.loads((HERE / a.cases).read_text())
    if a.only:
        cases = {k: v for k, v in cases.items() if any(k.startswith(o) for o in a.only.split(","))}
    out, told = Path(a.out).resolve(), a.prompt.read_text()
    if not os.environ.get("CLERSE_REAL_RUN_DIR"):
        spent, reserve = genui_spent(), a.each * len(cases)
        if spent + reserve > GENUI_CAP:
            sys.exit(f"genui: ${spent:.2f} spent, this run may add ${reserve:.2f}: past its ${GENUI_CAP:.0f}")
        os.environ["CLERSE_REAL_MODEL"] = a.model
    run_dir = realrun.runs_dir() / "tmp" / f"genui-{int(time.time())}"
    g = realrun.ensure_guarded(f"genui replies ({a.model})", a.each, len(cases), run_dir)
    out.mkdir(parents=True, exist_ok=True)
    with ThreadPoolExecutor(a.jobs) as ex:
        rows = list(ex.map(lambda c: one(g["claude_bin"], a.model, a.effort, told, c[0], c[1], out), cases.items()))
    print(f"{'case':<22}{'text ms':>8}{'ui ms':>8}{'end ms':>8}{'tokens':>8}{'usd':>9}")
    for r in rows:
        if r.get("failed"):
            print(f"{r['name']:<22}  FAILED")
        else:
            print(f"{r['name']:<22}{r['first_text']:>8}{r['first_ui'] or '-':>8}{r['end']:>8}{r['tokens'] or 0:>8}{r['cost'] or 0:>9.4f}")


if __name__ == "__main__":
    main()
