# ADR 0015 — `/clear` (Fresh Session, Epoch Boundary, 7-Day Retention Sweep)
Date: 2026-12-08 · Status: accepted (owner ruling, C21d)

## Context
Users want `/clear` to start a fresh Claude session inside the same chat or branch window without losing visibility of earlier messages in the canvas history. Batch B4 recorded a real CLI 2.1.339 capture of sending a literal `/clear` message in `-p` stream-json mode (`dev/fixtures/claude/session_clear.ndjson`, `dev/fixtures/claude/README.md` §(c)): the CLI performs an in-process `conversation_reset`, emits a new `system:init` with a new `session_id`, resets `total_cost_usd` to `0`, and leaves the old `<S1>.jsonl` transcript file on disk alongside the new `<S2>.jsonl`.

The owner ruled (2026-12-08) that Clerse must NOT send a literal `/clear` to the CLI; instead the daemon manages the clear boundary directly via process eviction, a per-window `session_epoch`, and a retention-gated transcript sweep.

## Decision

### 1. Evict live process and start next turn fresh (`chat.clear`)
- New RPC: `chat.clear {node_id}` → `ChatCleared {node_id, session_epoch}` (where `node_id` follows `chat.set_mode`'s window-resolution convention and returns the window head).
- **Refused while busy:** if a turn is running in that window, `chat.clear` refuses with typed `ErrorCode::Busy` rather than cancelling the turn. Concurrency between `chat.clear` and `turn.send` is serialized via `App::clear_changes` and per-window tracking on `App::turns`.
- **Eviction:** `chat.clear` immediately evicts any idle pooled process for that window (`execution/pool.rs`). A turn settling after `result` (waiting for `get_context_usage`) checks that its window's epoch has not changed before parking and drops the process otherwise.
- **Fresh next turn:** the window's next turn spawns a new `claude -p` process **without** `--resume`, `--resume-session-at`, or `--fork-session`, records the new `claude_session_id`, and never re-injects pre-clear messages (even on a later resume-miss fallback).
- **Idempotency:** clearing a window whose current epoch has no non-draft messages (an empty draft or an already-cleared window) is a no-op returning the current `session_epoch` with no event.

### 2. Per-window `session_epoch` (migration 0021)
Migration `0021_session_clear.sql` adds:
- `nodes.session_epoch INTEGER NOT NULL DEFAULT 0` — the epoch in which each node was created.
- `window_epochs (window_head INTEGER PRIMARY KEY REFERENCES nodes(id), session_epoch INTEGER NOT NULL DEFAULT 0, cleared_at INTEGER NOT NULL)` — current epoch for each window that has been cleared at least once.
- `replaced_sessions (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL UNIQUE, cwd TEXT NOT NULL, replaced_at INTEGER NOT NULL)` — sessions replaced by `chat.clear`, awaiting the 7-day retention sweep.

Protocol exposure (for C21u's "cleared" divider without extra RPCs on load):
- `NodeContent.session_epoch: u32` (omitted when 0): the epoch each node belongs to.
- `NodeContent.window_session_epoch: Option<u32>` (omitted when unset): populated from `window_epochs` on cleared window heads so a client knows a trailing divider exists immediately after `chat.clear` and across reconnects/restarts before a post-clear message is sent.
- `Event::ChatCleared {node_id, session_epoch}` emitted on each non-noop clear.

Epoch scoping across DAG operations:
- **Older messages stay visible** in `node.list` above the divider; nothing in the daemon re-injects pre-clear nodes into post-clear prompts or resume-miss replays (`epoch_suffix`).
- **Branches, forks, and btws** inherit the epoch of the node they branch/ask from:
  - From a **post-clear node** (epoch N): resumes the new session and never sees pre-clear history.
  - From a **pre-clear node** (epoch < N): resumes the old session as before (still on disk for 7 days; once deleted, uses the daemon's existing `gone` / `gone_uuid` resume-miss text replay of the pre-clear chain).
- **Retries / edits (`turn.resend`)** keep the original user node's epoch (retrying the first post-clear turn still starts fresh without `--resume`).
- **Linked Views** stay linked to the chat root across `/clear`, while their sent-history check is scoped to `epoch_chain` so the fresh session receives currently linked Views once.
- **Plans (`plan.get`, `CLAUDE_CODE_TASK_LIST_ID`)** and **`chat.describe`** are scoped to the current epoch so pre-clear plans or messages do not leak across a clear boundary.

### 3. 7-day retention window and deletion safety rules
The daemon sweeps `replaced_sessions` once at startup (`start()`) and hourly thereafter (`SWEEP_INTERVAL = 3600s`).
- **Root:** `CLERSE_TRANSCRIPTS_DIR` environment override; default is Claude Code's own projects directory (`<home>/.claude/projects`, resolved via `directories::BaseDirs`, never a hard-coded separator). `CLERSE_TRANSCRIPTS_DIR` is scrubbed from child `claude` processes by the existing `CLERSE_*` prefix rule.
- **Project `cwd` key:** every character not in ASCII alphanumeric (`[A-Za-z0-9]`) is replaced with `'-'`. Verified against real CLI 2.1.339 fixtures (`dev/fixtures/claude/session_clear.ndjson`, `session_fresh.ndjson`: `"/tmp/clerse-fixture-proj"` → `"-tmp-clerse-fixture-proj"`).
- **Strict deletion gate** (ALL must hold before `remove_file`; anything else is logged to stderr and kept):
  1. `session_id` parses as a 128-bit canonical lowercase hyphenated RFC 4122 UUID, re-formats identically to `session_id`, and the file name is strictly `<uuid>.jsonl` (no globbing, no path separators).
  2. `cwd_key` is a single normal path component (`Component::Normal`, rejecting empty, `.`, `..`, `/`, `\`).
  3. `symlink_metadata` confirms `<root>` and `<root>/<cwd_key>` are regular directories (never symlinks) and `canonicalize(<root>/<cwd_key>) == canonicalize(<root>).join(<cwd_key>)`.
  4. `symlink_metadata` confirms `<root>/<cwd_key>/<uuid>.jsonl` is a regular file (never a symlink, never a directory).
  5. Retention elapsed: `replaced_at + 7 days <= now` (`RETENTION_MS = 604_800_000`).
  6. Store cross-check: `session_id` is NOT the current session of any visible window across all projects (including unsent Draft branches waiting to resume their parent's session).
- Handled rows (file deleted or already gone) are removed from `replaced_sessions`.
- Every `/clear` and sweep test sets `CLERSE_TRANSCRIPTS_DIR` to a temp dir through a test guard that refuses to run if unset, outside `temp_dir()`, or under `.claude`.

## Rejected alternatives
- **Sending literal `/clear` to the live CLI process:** recorded in B4 (`session_clear.ndjson`), in-process `/clear` resets `total_cost_usd` inside a still-running process, complicating per-turn cost accounting (`per_turn_cost`) and coupling Clerse to CLI-internal `conversation_reset` semantics. Evicting the live process and starting the next turn without `--resume` is simpler, matches `chat.set_mode` / model changes (ADR 0009), and keeps cost accounting exact.
- **Deleting transcripts immediately on `chat.clear`:** breaks branching or asking a `btw` from a pre-clear node right after clearing. The 7-day retention window preserves fast `--resume` for recent pre-clear branches while bounding disk growth, with existing resume-miss replay (`gone.ndjson`) covering anything older.
- **Cancelling a running turn automatically on `chat.clear`:** surprising and potentially destructive while tools are executing; refusing with `busy` is safer and lets the user cancel explicitly first.

## Costs and risks
- The first turn after `/clear` pays a fresh CLI spawn (no idle process reuse, no prompt cache from before the clear — which is the intended effect of `/clear`).
- If Claude Code ever changes its `~/.claude/projects/<cwd_key>/<uuid>.jsonl` layout, the safety gate refuses or treats missing files as already gone without deleting unrelated files; only stale JSONL cleanup degrades until the key rule is updated.

## Amendment 2026-12-10 (FIX2): a window is in the epoch of its last message, unless cleared since
A restore can split a line off into a window of its own (rule 4, `store/clear.rs`): restoring a
deleted continuation after a newer one was sent, the window cleared, and a message sent at the new
epoch. The split-off window's head was made before the clear, so its epoch fell back to 0 and its
next turn went out with no context at all (review finding BR5).
- **Rule** (`line_epoch` in `store/clear.rs`): a window's epoch is the largest of its
  `window_epochs` row, its head's own `session_epoch`, and the `session_epoch` of the last node on
  its line. Nodes are stored at their window's epoch, so for a window that was never split the
  last node never beats the other two.
- `Store::window_epoch` (send, turn end, `chat.clear`, `chat.describe`) and the sweep's
  `current_window_sessions` both use it, so the sweep keeps exactly the session a line resumes.
- Effects: the split-off line keeps its post-clear context and task list; a restored line that
  rejoins a window cleared while it was hidden starts fresh (the clear covers the whole window,
  owner 2026-12-10). Modes are unchanged (the split-off line is Ask, the restored line keeps the
  window's mode). Data written by the bug (a message already sent at epoch 0 after the restore)
  ends at epoch 0 and keeps resuming its own session.
- Not covered: a restore after a clear but before any message at the new epoch leaves the
  split-off line at epoch 0, so it resumes the cleared session again (the sweep keeps that session
  while a visible line resumes it). Fixing that needs more than this rule.
- No protocol change, no migration: computed when read.
