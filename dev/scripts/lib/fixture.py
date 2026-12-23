#!/usr/bin/env python3
"""The stream-json turns the fake claude plays (FAKE_CLAUDE_FIXTURE), for the scripts that make their own.

  fixture.py reply OUT [--words N]     one streamed text reply: by default 800 pieces (~4000 tokens) of a markdown answer
                                       with headings, lists and code; with --words, N short words
  fixture.py shells OUT TASKS NAME...  one turn that leaves a background Bash command per NAME running; each says
                                       "said by NAME" in TASKS/NAME.output (FAKE_CLAUDE_SHELLS=TASKS ends them)
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

SID = "s"
MODEL = "claude-sonnet-5-5"


def answer_pieces() -> list[str]:
    pieces = []
    for i in range(800):
        mod = i % 20
        pieces.append({
            0: f"\n## Section {i // 20 + 1}: Canvas Pipeline\n\n",
            1: "The layout pass resolves each section frame before painting child tiles. ",
            2: "Every frame reuses cached glyph runs when the zoom level is unchanged.\n",
            3: "- Keep allocations out of the steady-state render path.\n",
            4: "- Derive scene diffs at most once per animation frame.\n",
            5: "- Batch incoming socket deltas before invalidating the view.\n\n",
            6: "```rust\n",
            7: f"pub fn frame_step_{i // 20}(dt_ms: f64, tiles: usize) -> f64 {{\n",
            8: "    let budget = 16.667;\n",
            9: "    let work = (tiles as f64) * 0.12 + dt_ms * 0.25;\n",
            10: "    (budget - work).max(0.0)\n",
            11: "}\n```\n\n",
        }.get(mod, f"Token batch {i:03d} updates `Scene::windows` and checks bounds stability. "))
    return pieces


def word_pieces(n: int) -> list[str]:
    return [f"word {k} of a reply that says nothing. " for k in range(n)]


def init() -> dict:
    return {"type": "system", "subtype": "init", "session_id": SID, "model": MODEL, "tools": ["Read", "Edit", "Bash"],
            "slash_commands": ["clear", "plan", "model"], "skills": [], "terminal_slash_commands": [],
            "cwd": "/tmp/clerse-fixture", "permissionMode": "default", "uuid": "init-0"}


def event(uuid: str, ev: dict) -> dict:
    return {"type": "stream_event", "session_id": SID, "parent_tool_use_id": None, "uuid": uuid, "event": ev}


def reply(pieces: list[str]) -> list[dict]:
    text = "".join(pieces)
    usage = {"input_tokens": 120, "output_tokens": 5 * len(pieces)}
    message = {"id": "msg_fixture", "type": "message", "role": "assistant", "model": MODEL}
    return [
        init(),
        event("start-0", {"type": "message_start", "message": {
            **message, "content": [], "stop_reason": None, "usage": {"input_tokens": 120, "output_tokens": 0}}}),
        event("cb-start-0", {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        *(event(f"delta-{i}", {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": p}})
          for i, p in enumerate(pieces)),
        event("cb-stop-0", {"type": "content_block_stop", "index": 0}),
        {"type": "assistant", "session_id": SID, "parent_tool_use_id": None, "uuid": "asst-0",
         "message": {**message, "content": [{"type": "text", "text": text}], "stop_reason": "end_turn", "usage": usage}},
        event("msg-stop-0", {"type": "message_stop"}),
        {"type": "result", "subtype": "success", "is_error": False, "session_id": SID, "num_turns": 1,
         "duration_ms": 10 * len(pieces), "duration_api_ms": 10 * len(pieces), "total_cost_usd": 0.0, "result": text,
         "usage": usage, "uuid": "result-0"},
    ]


def shells(tasks: Path, names: list[str]) -> list[dict]:
    lines = [init()]
    for t in names:
        out = tasks / f"{t}.output"
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(f"said by {t}\n")
        lines += [
            {"type": "assistant", "parent_tool_use_id": None, "session_id": SID, "message": {"content": [
                {"type": "tool_use", "id": f"toolu_{t}", "name": "Bash",
                 "input": {"command": f"run {t}", "run_in_background": True}}]}},
            {"type": "system", "subtype": "task_started", "task_id": t, "tool_use_id": f"toolu_{t}",
             "description": "Wait", "is_backgrounded": True, "task_type": "local_bash"},
            {"type": "user", "parent_tool_use_id": None, "session_id": SID, "message": {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": f"toolu_{t}", "is_error": False,
                 "content": "Command running in background"}]},
             "tool_use_result": {"backgroundTaskId": t, "backgroundOutputPath": str(out)}},
        ]
    lines.append({"type": "result", "subtype": "success", "is_error": False, "result": "started", "session_id": SID,
                  "total_cost_usd": 0.01})
    return lines


def write(path: Path, lines: list[dict]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines), encoding="utf-8")


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="fixture.py")
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("reply")
    r.add_argument("out", type=Path)
    r.add_argument("--words", type=int)
    s = sub.add_parser("shells")
    s.add_argument("out", type=Path)
    s.add_argument("tasks", type=Path)
    s.add_argument("names", nargs="+")
    args = ap.parse_args(argv)
    if args.cmd == "reply":
        write(args.out, reply(word_pieces(args.words) if args.words else answer_pieces()))
    else:
        write(args.out, shells(args.tasks, args.names))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
