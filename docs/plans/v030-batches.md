# Batches for v0.3.0, being discussed

Notes of the side chat with the owner, started 2026-12-23. A batch goes to main only when the owner says "queue": **batch A was
queued on 2026-12-23, without Bash rows; batch B is not.**
"Open" = the owner has not decided. "Proposal" = the side chat's, not confirmed.

## Batch A: artifact (design page only, no protocol or backend work)

**Done in v3 on 2026-12-23, except Bash rows. The owner has not judged the looks yet.**

**Views: display and edit**
- Display (markdown rendered) is the default. Double-click edits at the spot clicked; Esc or a toggle button in the window's head goes back.
  No vim keys (proposal, after the owner asked whether they are needed).
- Live on the actual file, no versions to pick from (owner). Claude's changes appear at once, typing is saved as it goes.
- Proposal: ticking a checkbox works in display mode. Open: notes and `.md` files first, code files later?

**`/resume` and `/remote-control`**
- Owner: both show up as working commands; the page emulates what they do and how they look. Today `resume` is in the page's list of
  terminal-only commands (`SH_NA` in `versions/v3/index.html`) and `remote-control` is not there at all.
- `/resume` (proposal): a list of the folder's sessions above the text box, in the style of the `/` menu: title, last used, number of
  messages; typing filters. One opens as a new chat with its history, with a line "Resumed from Claude Code".
- `/remote-control` (owner: maybe a QR code, or an alert that it is connected; the rest is a proposal): a panel on the chat with a QR code,
  "Copy link" and "Turn off"; first "Connecting", then "Ready to scan". Once connected it closes, a short "Phone connected" shows, and a
  phone icon stays lit in the chat's head and opens the panel again. Then a message comes from the phone, with a small phone mark, and Claude
  answers. No note that the QR code is a fake one (owner).

**Dragging a View card to free space**
- Owner: remove the orange box that marks the landing place in free space. It distracts, and it glitches on landing.
- Proposal: the box stays where a card would dock into a place.

**Bash rows** (put off by the owner on 2026-12-23, to be discussed in more depth)
- The full idea, wider than "Bash rows" in `ideas.md`: deterministic parsing with `tree-sitter-bash`; our own rules on top (read, write,
  delete, network, install; heredocs and repeats collapsed; risks marked; "can't summarize" for `sh -c` and `eval`); a compact view; Claude's
  own description as the headline; a summary by the AI on demand.
- Open: is the AI summary only on a click, the same view on permission cards, how a closed row looks, when the full output is stored.

## Batch B: backend, for the dev app (its own discussion, later)

**One chat in Clerse and in Claude Code**
- Owner: a message sent in Claude Code should show in Clerse, and Clerse should be able to start a chat on an existing session.
- Today neither works. Clerse's sessions appear in Claude Code's list, but Clerse never reads a session back, and it goes on from its own
  last message. Every process started for an existing chat copies the session under a new id (`resume_args` in
  `crates/clerse-daemon/src/drivers/claude/command.rs`), so Claude Code can show an old copy.
- Proposal, in this order: (1) a list of the folder's sessions, one opens as a chat with its history; (2) "Copy resume command" on a chat;
  (3) watch the session's file and add what was said elsewhere. For this the main line of a chat keeps one session; only branches copy.
- Risks: two writers on one session can lose messages (Claude's docs), so look for news before sending, and make a branch if both sides went
  on. The file format is internal and can change with any release. Changes "our SQLite DAG is the source of truth" (SPEC §4.2): needs an ADR.
- Open: taking turns between Clerse and the terminal, or both open at once?

**Remote control in the app** (put off by the owner on 2026-12-23)
- The Agent SDK's code (0.3.357) turns it on with a control request `{"subtype":"remote_control","enabled":true}` over stream-json, the
  protocol the daemon speaks. Not documented, not tried by us.
- To solve: the daemon interrupts turns that it did not start, and one typed on the phone is such a turn; idle processes end after an hour,
  a connected one must not; a card answered on the phone has to go away in Clerse.
- Limits: one chat for each process, Claude only; while connected the transcript is stored on Anthropic's servers.
- First step: one small real test (does it connect, is there a link for the QR code, what arrives from the phone). Needs the owner's yes.
- Without building it: resume the chat in a terminal and use `/remote-control` there, once the sync above works.

**Subagents** (put off by the owner on 2026-12-23, come back to it)
- Owner: probably keep them native, since Anthropic has likely optimized that already. Claude's own agents are native today; `spawn_agent`
  (ADR 0031) starts separate CLI processes.
- Proposal: `spawn_agent` only for other accounts and CLIs (cost: no exact effort for an agent on the chat's own account); one real test of a
  fork subagent through `claude -p` (does it run, does the agents window show it, does it reuse the cache); if it does, drop "Warm base
  session" in `ideas.md` for subagents.

**Not discussed yet:** a separate working copy for each branch; search across chats.
