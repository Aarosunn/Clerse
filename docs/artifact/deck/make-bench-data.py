#!/usr/bin/env python3
"""Regenerates bench-data.js (window.BENCH) for the deck. Run: python3 make-bench-data.py

Reads bench/bench.json (benchmarks A, B1, B2) and, if it exists, bench/b3/bench-b3.json.
bench/ holds only the summary JSONs these read; the benchmark scripts and raw runs are in the
2026-12-07 run-notes backup (~/Backups/clerse/run-notes-2026-12-07.tar.zst, presentation/bench/).
The deck shows "pending" for every null, so a missing number never breaks a slide.

b3: the file is copied in under BENCH.b3 as it is (all of it, also the fields the deck does not show).
Slide 9 reads these fields; each one is optional and a missing or null one shows "pending".
The shape bench/b3/report.py writes:
  model                                  which model ran
  cost.full / cost.trim                  one object per arm:
      measured                           false = the cost part did not run for this arm
      miss.real_usd                      cost of the miss turn
      next5.real_usd                     cost of the next 5 messages
      computed_miss.real_usd             used for the miss turn, marked "computed", when measured is false
  quality.overall.full.pct / .trim.pct   quality percent per arm (0 to 100)
  quality.runs.full / .trim              quality runs per arm
  gate.passed, gate.full_chat_pct        gate verdict (shown once full_chat_pct is a number)
  haiku_price_note                       shown as a footnote
A short hand-written shape works too:
  {"model": "haiku", "n": 20, "gate": "passed",
   "full":    {"miss_usd": 0.0, "next5_usd": 0.0, "quality_pct": 0.0},
   "trimmed": {"miss_usd": 0.0, "next5_usd": 0.0, "quality_pct": 0.0}}

c: stays null until benchmark C exists. Slide 10 reads, if present:
  {"n_checks": 20, "claude": {"tokens_per_check": 0, "correct": 0}, "bridge": {"tokens_per_check": 0, "correct": 0}}
"""
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
BENCH = HERE / "bench"
C_FILE = BENCH / "c" / "bench-c.json"   # written by hand from bench-c's summary.json (see RESULTS-C.md)
ARMS = ["arm1", "arm2", "arm3", "arm4"]   # new chat plain, new chat forked, next message cold, next message kept alive
B3_EMPTY = {"model": None, "n": None, "gate": None,
            "full": {"miss_usd": None, "next5_usd": None, "quality_pct": None},
            "trimmed": {"miss_usd": None, "next5_usd": None, "quality_pct": None}}


def b4_tier(path):
    """One tier of benchmark B4 from a report.py JSON: per scenario and arm, runs, tokens at the miss, score with its 95% range."""
    if not path.exists():
        return None
    src = json.loads(path.read_text())
    out = {}
    for sc in ("s1", "s2"):
        arms = src["scenarios"].get(sc, {}).get("arms", {})
        out[sc] = {k: {"n": a["n"], "m": a["M_median"], "score": a["score_mean"], "lo": a["score_mean_lo"], "hi": a["score_mean_hi"],
                       "usd": a["list_usd_median"], "ratio": a.get("N_miss"), "usdx": a.get("usd_ratio"), "d": a.get("d"), "d_lo": a.get("d_lo"), "d_hi": a.get("d_hi")}
                   for k, a in arms.items() if a.get("status") == "run"}
    return out


def build(src, b3=None):
    a = {}
    for model, setups in src["A"].items():
        for setup, d in setups.items():
            pair = d["arm3_vs_arm4"]
            a.setdefault(model, {})[setup] = {
                "arms": [{"n": d[k]["n"], "s": d[k]["median_s"]} for k in ARMS],
                "saved_s": pair["saved_s"],
                "prompt_token_diff": pair["max_prompt_token_diff"],
                "fork_written": round(d["arm2"]["median_tokens"]["cache_write"]),
            }
    b1 = {setup: {"n": d["forked"]["n"],
                  "reexplained_usd": d["reexplained"]["median_cost_usd"],
                  "forked_usd": d["forked"]["median_cost_usd"],
                  "fraction": d["forked_costs_fraction"],
                  "setup_usd": d["pinned_setup_cost_usd"]}
          for setup, d in src["B1"].items()}
    b2 = {setup: {"read": d["read"], "written": [w + i for w, i in zip(d["written"], d["input"])], "total_usd": d["priced_total"]}
          for setup, d in src["B2"].items()}
    later = next((r for r in src.get("B2F", []) if r["call"] == "later fork"), None)
    b2["fable_check"] = later and {"written": later["cache_write"], "usd": later["real_usd"]}
    names = ["input", "read", "write", "output"]
    return {"generated": src["generated"], "claude_version": src["claude_version"],
            "prices": {m: dict(zip(names, p)) for m, p in src["prices_per_mtok"].items()},
            "a": a, "b1": b1, "b2": b2, "b3": b3 if b3 is not None else B3_EMPTY,
            "b4": {"sonnet": b4_tier(BENCH / "b4" / "bench-b4.json"), "haiku": b4_tier(BENCH / "b4" / "bench-b4-dev.json"),
                   "rebuilt": b4_tier(BENCH / "b4" / "bench-b4-final1.json")},
            "c": json.loads(C_FILE.read_text()) if C_FILE.exists() else None}


def main():
    src = json.loads((BENCH / "bench.json").read_text())
    b3_file = BENCH / "b3" / "bench-b3.json"
    out = build(src, json.loads(b3_file.read_text()) if b3_file.exists() else None)
    assert len(out["a"]["haiku"]["clean"]["arms"]) == 4 and len(out["b2"]["clean"]["read"]) == 20, "bench.json changed shape"
    (HERE / "bench-data.js").write_text(
        "/* Every benchmark number in the deck. Generated by make-bench-data.py; null shows as \"pending\". */\n"
        "window.BENCH = " + json.dumps(out, indent=1).replace(str(Path.home()), "~") + ";\n")   # no home path in a published file
    print("wrote bench-data.js", "(with b3)" if b3_file.exists() else "(b3 pending)")


if __name__ == "__main__":
    main()
