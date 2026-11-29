# Post-v0 ideas

Notes from design discussions (2026-11). Nothing here is decided or scheduled; changing a SPEC decision needs an ADR.

## Homogeneous workspace
Goal: run commands, dev servers and an editor without leaving Clerse. Each step is useful alone.
1. "Open my terminal here" key (small, could be v0).
2. Run panel: saved commands per project, start/stop/restart, live logs, send a crash log to a chat.
3. Real terminal as a canvas window (e.g. alacritty_terminal).
4. Neovim inside that terminal.
5. Native Neovim view (`nvim --embed`), only if 4 feels poor.

Open: focus switching between two modal apps; daemon running commands means revisiting socket trust (ADR 0003).
SPEC currently says Clerse is not a terminal multiplexer.

Project picker: yazi-style folder-only picker (proposed for v0, not confirmed).

## Window edges
- Left (hover radial): notes (editable, persistent: key info, progress lists) and side chats (list, organise, start).
- Right (hover radial): branch (to be discussed) and artifacts. Artifacts opens a "space" holding the session's
  context (diffs, output, generated files, terminal below the current chat), tiled like Hyprland; resizing later.
- Top: subagent directory with tabs to view and queue messages; expands upward with eye sprite and progress.
- Overlaps the preview's Viewer window; reconcile before building.
- Unknown: no known way to message a running subagent in `claude -p`.

## Subagent progress
- Subagent lists milestones and reports "progress 2/5: ..." (rule added via `--agents` or a start hook).
- Daemon reads it with `--forward-subagent-text` (today these lines are dropped in `claude.rs`). Needs a live test.
- Show steps, not percent. Fallback: working sprite plus tool call count.
- Calibrate from local history. Later: small supervised model (average baseline, then gradient-boosted trees),
  kept only if it beats the baseline. Reinforcement learning does not fit progress prediction.
- Cheap now: keep timestamps and counts so the data exists.

## Self-improving Clerse
An ordinary Clerse project on Clerse's own code with read access to local usage data:
log, report, propose on a branch, scheduled report. Owner approves every change; it never edits permission rules,
the permission bridge or CLAUDE.md on its own. Log counts and timings only. Test against `clerse-fake-claude`
and a separate data folder.

## Side questions (btw)
- Every btw is saved automatically when answered; closing only hides it. Nothing from a btw goes into the chat.
- Footer is one button, "Pin to viewer" (editable note tab).
- Later: left-radial history of past btw's: re-view, delete, and branch from one (turn a btw into a branch).

## Preview not touched yet
- Different chats do not work in the preview: Add > Chat opens an empty copy of the main window (Lorem reply only);
  switching, per-chat history and per-chat Viewers/links are not built. Revisit with branching.

## Scope update (2026-11-29, owner)
- "v0" now means the **UI preview**. Porting to the Rust app and the backend changes that support it come after.
- MOVED INTO v0 (preview): window edges (left radial: notes + side chats; right radial: branch + artifacts space;
  top: subagent directory; btw history) and multiple chats (switching, per-chat history, per-chat Viewers/links).
- Context breakdown UI is already built in the preview. Subagent progress shown with fake data in the preview.
- Still post-v0: run panel, real terminal, Neovim, meta Clerse.
- SPEC section 6 still describes v0 as the app; reconcile it when the port starts.

## Deferred from v0 (2026-11-29, owner)
Add as soon as real use runs into them.
- Fallback tool row (plain row for tools without their own design, e.g. web or MCP tools).
- Long or still-running command output (tail, "N more lines", exit code, live lines).
- Plan approval card for plan mode.
- Plan auto-update (read Claude's todo list, then per-item checks, then a cheap model judge).
