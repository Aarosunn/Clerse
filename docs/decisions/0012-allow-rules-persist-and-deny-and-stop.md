# ADR 0012 — Always-allowed tools persist; a timeout can deny and stop
Date: 2026-12-08 · Status: accepted for the port run (H7b, coordinator decision) · Supersedes: ADR 0001 item 8 · Spec: Settings > Permissions (artifact `menu.js` `makePerms`)

ADR 0001 item 8 kept "allow always" in the daemon's memory per (project, tool) until it restarted. The Settings sheet's
Permissions page lists those tools, removes them and puts them back (`u`), and lets the user say what an unanswered
request does when its timeout passes. A list that empties on every restart, with a caption saying so, was the
preview's stopgap; the coordinator chose to persist it.

## Decision
- **Rules persist.** `permission.respond` with `allow_always` writes an `AllowRule` `{id, project_id, tool,
  created_at}` (migration 0019, table `allow_rules`). The bridge reads the table for each request, so the rules
  survive a restart and the in-memory set is gone. The skips are unchanged: never in a plan turn, never for
  `AskUserQuestion` or any request the CLI flags as needing the user. Answering `allow_always` in a plan turn allows
  that request once and does not persist a rule.
- **Removable and undoable.** `allow_rule.list`, `allow_rule.delete` (soft: the row keeps its id) and
  `allow_rule.restore` (by id, so the Hub's undo and redo entries stay valid; a no-op when the tool was allowed
  again meanwhile). Every change emits `allow_rules_updated` with the whole list to every connection, like
  `collections_updated`.
- **What a timeout does.** `global/permission_on_timeout` = `continue` (default: deny, Claude carries on) or `stop`
  (deny and stop the turn: the bridge does not answer the CLI, it records the request as timed out and cancels the
  turn through the existing turn-cancel path, so the reply ends `error` with `end = "cancelled"`). The setting is
  read when the timer fires. Neither choice ever approves anything.

## Why this stays inside the bridge (SPEC §4.4, CLAUDE.md hard rules)
A rule exists only because the user pressed "Always allow" on a request the bridge showed; the auto-allow is the
bridge answering on the user's standing word, as before, and it is reported (`permission_resolved`, outcome
`allowed`). Nothing is passed to the CLI (no `--allowedTools`, no permission mode), and removing a rule makes the tool
ask again at its next request. No SPEC §4 decision changes.

## Costs and risks
- A rule now outlives the session the user granted it in. The Permissions page shows every rule with its canvas and
  time, and `d d` / `x` removes it.
- One more one-way migration.
- "Deny and stop" cancels the turn rather than ending it with a new reason; a client sees `cancelled` and the tool row
  `timed_out`.
