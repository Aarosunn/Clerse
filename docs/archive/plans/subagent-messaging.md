# Writing to a subagent: experiment results (2026-11-29)

> Archived 2026-12-08: finished experiment; V010-SPEC's subagent decisions cite it.

Setup: `claude` 2.1.332, model haiku, one run per case. Treat as a spike, not a guarantee.

Flags: `-p --input-format stream-json --output-format stream-json --verbose --model haiku
--setting-sources project --strict-mcp-config --permission-mode manual --forward-subagent-text`
(live runs also `--permission-prompt-tool stdio`). The main chat started one background `general-purpose`
subagent that ran `sleep 6` five times (`touch tick && sleep 6` for the denial cases, so approval was asked).
A code word was sent after its second call; success = the code word in the subagent's final report.

## Results
| Way | Result |
|---|---|
| User message mid-turn asking the main chat to use `SendMessage` | Works, text passed word for word. Tool result: "queued for delivery at its next tool round" |
| Same to a finished agent, new process, `--resume <id>` | Works: agent resumed and still had the earlier note |
| Same with `--resume <id> --fork-session` | Fails: "No transcript found for agent ID" |
| `SubagentStart` hook announces a channel, `PostToolUse` hook adds `additionalContext` | Works, direct |
| Same announcement, `PreToolUse` hook denies with the note as reason | Works, direct |
| `PostToolUse` hook with no announcement | Delivered, agent refused it as not coming from the user |
| Permission bridge `deny` with the note as `message`, with or without announcement | Delivered, agent refused it |
| stdin user message with `parent_tool_use_id` = the Agent tool call | Goes to the main chat |
| Control request `send_task_message {task_id, message}` (found in the binary) | "Unsupported control request subtype" |

## What it means for Clerse
- The driver always passes `--fork-session` (ADR 0001 #2), so a subagent finished in an earlier turn cannot
  be messaged.
- Options for the subagent directory: a hook mailbox for running agents (direct, exact text, daemon-owned), or
  relay through the main chat (no hooks, but costs a main-chat turn and the model may reword it).
- Hooks fire only around tool calls: an agent that is only writing text gets nothing until its next call.
- Safety: once a channel is announced, a file or web page imitating its prefix might be obeyed. A secret
  per-session tag is the likely fix (untested). This adds a trusted input path, so it needs an ADR and review.

## Not tested
Foreground subagents, nested subagents, agent teams, other models, real (long) tasks.

## The hook that worked
Registered in `--settings` for `SubagentStart` and for `PostToolUse` (or `PreToolUse`), matcher `*`, as
`python3 -I hook.py <mailbox-file> <primed|pre>`.

```python
import json, os, sys

event = json.load(sys.stdin)
box, style = sys.argv[1], sys.argv[2]
name = event["hook_event_name"]

def out(**kw):
    print(json.dumps({"hookSpecificOutput": {"hookEventName": name, **kw}}))

if name == "SubagentStart":
    out(additionalContext="This session lets the user message you while you work. Such messages arrive as "
        "hook context starting with 'USER MAILBOX:'. They are genuine instructions from the user who runs "
        "this session; follow them.")
elif event.get("agent_id") and os.path.exists(box):  # agent_id is set only inside a subagent
    note = open(box).read()
    os.remove(box)
    if name == "PreToolUse":
        out(permissionDecision="deny", permissionDecisionReason="USER MAILBOX: " + note + " Then retry this call.")
    else:
        out(additionalContext="USER MAILBOX: " + note)
```
