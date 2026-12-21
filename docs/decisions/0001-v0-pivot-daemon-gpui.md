# ADR 0001 — v0 pivot: Rust daemon + GPUI client, replacing Tauri/React

Date: 2026-11-26 · Status: accepted (pending owner review)

## Context
The previous plan (`docs/PRD.md` v0.2, now in git history at `c9ba729`) was a Tauri 2 shell + React UI
over a `clerse-core` crate, multi-harness from day one. The owner replaced it with `docs/spec/SPEC.md`:
a local daemon that owns a conversation DAG in SQLite and drives `claude -p`, plus a GPUI canvas client.

## Decision
- Workspace = three crates: `clerse-protocol` (the client API, pure serde), `clerse-daemon`
  (store, claude driver, permission bridge, IPC server), `clerse-ui` (GPUI client). The daemon has
  no UI deps; the UI never links the daemon and talks only over the socket.
- Old Tauri/React scaffold, `ui/`, `AGENTS.md` and `docs/PRD.md` removed.

## Deviations from SPEC.md, each verified against `claude` 2.1.332 (fixtures in `dev/fixtures/claude/`)
1. **AskUserQuestion** arrives as an ordinary `can_use_tool` control request; answering
   `allow` with `updatedInput.answers = {question: label}` works. No PreToolUse hook needed (old SPEC §5.2, `git show 338b7a0f:docs/spec/SPEC.md`).
2. **Resume always adds `--fork-session`.** Two branches resuming the same session id would append
   to one transcript and see each other's turns. Forking gives every assistant node its own session id. (Amended by ADR 0009: a turn that continues a live process shares that process's session id; every spawned process still forks.)
3. **Node `status` column** (`draft|streaming|done|error`) added to `nodes`, so a crash mid-turn
   is visible after restart (streaming → error on startup).
4. **Integer ids, unix-ms UTC timestamps** (SPEC schema) replace the old UUIDv7 guardrail.
5. **One turn at a time** is enforced by rejecting a second `turn.send` with `busy`, not by queuing. (Amended by ADR 0008: one turn per chat, a few chats at once; still `busy`, never queued.)
6. **GPUI flavour:** if `bezel-canvas` is used it brings its own GPUI fork (`bezel-gpui`), so the
   UI depends on that instead of upstream `gpui`. See ADR 0002 if the UI agent swaps libraries.
7. **Platforms:** Unix socket ⇒ Linux + macOS in v0. Windows (named pipe) deferred.
8. `"a"` (allow always) is remembered by the daemon per (project, tool) until it restarts, because
   v0 spawns one `claude` per turn and CLI session-scoped rules would die with the process.
   (Superseded by ADR 0012: the rules are stored in the database and kept until removed.)
