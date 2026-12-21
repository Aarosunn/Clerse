# ADR 0008 — One turn per chat, several chats at once (amends ADR 0001 #5)
Date: 2026-11-30 · Status: accepted for `v0.1` (owner reviews the branch) · Plan: `backend-run5-ports.md` item 3, in git history before 2026-12-20 (tag `pre-cleanup-2026-12-20`, `docs/archive/plans/`)

ADR 0001 #5 said: one turn at a time across the whole daemon (`App.busy`). That blocks the multi-chat design.
No other SPEC §4 decision changes.

## Decision
- The unit of exclusion is the **chat = a root chain** (the root node the turn's chain starts from; a root that is a
  re-ask of another root, `content.resend_of`, belongs to the chat of the root it re-asks: `claude::root_of`, used by
  `turn.send`, `turn.resend` and `turn.cancel`, review-6 #1). A second
  `turn.send` / `turn.resend` into a chat that already has a turn running gets `busy`. Branches of one chat share its
  root, so two branches of one chat still cannot run at once (they share one working-tree story and one view).
- Across chats the daemon runs at most `global/max_concurrent_turns` turns (setting, integer 1-8, default **2**; the
  quota guard). Over the cap: `busy`.
- `turn.cancel {node_id?}`: with `node_id` (any node of the chat) it stops that chat's turn only; without it, every
  running turn (the old `{}` meaning, kept for old clients and tapes).
- Side questions (ADR 0007) stay separate: their own cap of 2, never counted against turns.
- Permission bridge with several live turns: a process's `request_id`s are only unique within it (the real CLI sends UUIDs;
  the fake-claude replays numbered ones), so two turns could send the same id. The daemon now publishes `request_id = "<node_id>:<cli id>"` (opaque to clients) and keeps the CLI's own id
  to answer on that process's stdin. Everything else was already per turn (the `Pending` entry carries its turn's
  stdin and update channel; turn end drops only its own node's requests).

## Costs and risks
- Two `claude` processes may edit one working directory (two chats in one workspace). Already true across workspaces
  sharing a path and for forks (SPEC §4.3). Listed in `docs/status/HUMAN.md` "Known gaps".
- "Allow always" is remembered per (project, tool) (ADR 0001 #8), so an "always" given in chat A also approves that
  tool in chat B of the same workspace, unseen. Not changed here.
- Rate limits and quota are shared by all running turns.
