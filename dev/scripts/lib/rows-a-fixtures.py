#!/usr/bin/env python3
"""Replays for dev/scripts/test/rows.d/A.sh, derived at run time from the committed real captures.

    rows-a-fixtures.py <dev/fixtures/claude dir> <out dir>

dev/fixtures/claude/ is never edited (CLAUDE.md): the files written here live in the session's scratch directory.
Each is a stream-json replay for clerse-fake-claude, built from lines of a real capture (the `system:init` line,
a tool_use line, a tool_result line, a text line, the `result` line) with the tools and texts a row needs:

  tools     a reply with Read, Read, Grep, Edit, Edit (one file), Edit (a second file), Write, Bash, a failing
            Bash and a closing text, none of it asked (permission mode auto's capture has no control_request)
  slow      one Bash tool call, then the answer; run with a long FAKE_CLAUDE_DELAY_MS the tool row stays running
  bigdiff   deny.ndjson with a 20-line Write behind its permission card
  bashcard  deny.ndjson with a Bash command behind its permission card
"""
import copy
import json
import sys
import uuid

src, out = sys.argv[1], sys.argv[2]


def lines(name):
    with open(f"{src}/{name}.ndjson") as f:
        return [json.loads(x) for x in f if x.strip()]


def write(name, objs):
    with open(f"{out}/{name}.ndjson", "w") as f:
        for o in objs:
            f.write(json.dumps(o, separators=(",", ":")) + "\n")


auto = lines("mode_auto")
init = next(o for o in auto if o.get("type") == "system" and o.get("subtype") == "init")
result = next(o for o in auto if o.get("type") == "result")
tool_msg = next(o for o in auto if o.get("type") == "assistant" and o["message"]["content"][0].get("type") == "tool_use")
text_msg = next(o for o in auto if o.get("type") == "assistant" and o["message"]["content"][0].get("type") == "text")
res_msg = next(o for o in auto if o.get("type") == "user")
n = [0]


def fresh(o):
    o = copy.deepcopy(o)
    o["uuid"] = str(uuid.uuid4())
    if isinstance(o.get("message"), dict):
        o["message"]["id"] = "msg_rowsa%04d" % n[0]
    n[0] += 1
    return o


def text(t):
    o = fresh(text_msg)
    o["message"]["content"] = [{"type": "text", "text": t}]
    return o


def tool(name, inp):
    tid = "toolu_rowsa%04d" % n[0]
    o = fresh(tool_msg)
    o["message"]["content"] = [{"type": "tool_use", "id": tid, "name": name, "input": inp, "caller": {"type": "direct"}}]
    return o, tid


def tool_result(tid, content, patch=None, error=False, stdout=None, path=None):
    o = fresh(res_msg)
    block = {"type": "tool_result", "tool_use_id": tid, "content": content}
    if error:
        block["is_error"] = True
    o["message"]["content"] = [block]
    o["tool_result_meta"] = [{"id": tid}]
    if patch is not None:
        o["tool_use_result"] = {"filePath": path, "structuredPatch": patch}  # the daemon takes the edited file from here
    elif stdout is not None:
        o["tool_use_result"] = {"stdout": stdout, "stderr": "", "interrupted": False}
    else:
        o["tool_use_result"] = {"content": content}
    return o


def step(name, inp, content, **kw):
    t, tid = tool(name, inp)
    return [t, tool_result(tid, content, path=inp.get("file_path"), **kw)]


proj = "/tmp/clerse-fixture-proj"


def hunk(old, new, at):
    return [{"oldStart": at, "oldLines": 1, "newStart": at, "newLines": 1, "lines": ["-" + old, "+" + new]}]


tools = [init, text("Checking the project.")]
tools += step("Read", {"file_path": f"{proj}/hello.txt"}, "hello from the live project")
tools += step("Read", {"file_path": f"{proj}/README.md"}, "# Live project")
tools += step("Grep", {"pattern": "hello", "path": proj}, "hello.txt")
tools += step("Edit", {"file_path": f"{proj}/hello.txt", "old_string": "hello", "new_string": "hi"}, "edited", patch=hunk("hello", "hi", 1))
tools += step("Edit", {"file_path": f"{proj}/hello.txt", "old_string": "live", "new_string": "real"}, "edited", patch=hunk("live", "real", 3))
tools += step("Edit", {"file_path": f"{proj}/README.md", "old_string": "Live", "new_string": "Real"}, "edited", patch=hunk("# Live project", "# Real project", 1))
tools += step("Write", {"file_path": f"{proj}/notes.md", "content": "one\ntwo\n"}, "created", patch=[])
tools += step("Bash", {"command": "cat hello.txt", "description": "Print hello.txt"}, "hi from the live project", stdout="hi from the live project")
tools += step("Bash", {"command": "false", "description": "Fail on purpose"}, "Exit code 1\nboom: it failed", error=True, stdout="boom: it failed")
tools += [text("All done."), result]
write("tools", tools)

t, tid = tool("Bash", {"command": "sleep 5", "description": "Wait five seconds"})
write("slow", [init, t, tool_result(tid, "", stdout=""), text("Slept."), result])

body = "\n".join(f"line {i} of the new file" for i in range(1, 21))
big = copy.deepcopy(lines("deny"))
for o in big:
    stack = [o]
    while stack:
        x = stack.pop()
        if isinstance(x, dict):
            if x.get("content") == "hello" and "file_path" in x:
                x["content"] = body
            stack.extend(x.values())
        elif isinstance(x, list):
            stack.extend(x)
write("bigdiff", big)

cmd = {"command": "rm -rf build", "description": "Remove the build folder"}
bash = copy.deepcopy(lines("deny"))
for o in bash:
    stack = [o]
    while stack:
        x = stack.pop()
        if isinstance(x, dict):
            if x.get("name") == "Write" and "input" in x:
                x["name"], x["input"] = "Bash", cmd
            if x.get("tool_name") == "Write":
                x["tool_name"], x["display_name"], x["input"], x["description"] = "Bash", "Bash", cmd, cmd["description"]
                x.pop("permission_suggestions", None)
            stack.extend(x.values())
        elif isinstance(x, list):
            stack.extend(x)
write("bashcard", bash)
