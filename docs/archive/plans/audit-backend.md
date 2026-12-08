# Backend design audit — protocol, daemon, tape

Date: 2026-11-29 · Report only: no code changed, nothing committed.
Scope: `crates/clerse-protocol`, `crates/clerse-daemon` (bins `clerse-daemon`, `clerse-fake-claude`), `crates/clerse-tape`.
Read against: `CLAUDE.md`, `docs/SPEC.md` §2 §5 §10, `docs/PROTOCOL.md`, ADRs 0001 and 0003.

## How this was checked

- Every source file in scope was read in full (4 930 lines including tests).
- `cargo test -p clerse-protocol -p clerse-daemon -p clerse-tape`: 53 tests pass (daemon 11 unit + 25 end-to-end, protocol 6, tape 5 + 1 + 5).
- `cargo clippy -p ... --all-targets -- -D warnings`: clean.
- Two findings were reproduced against the debug daemon with `clerse-fake-claude`, in a temp dir, through the socket only (I1 and I2 below). The numbers in I2 are from a debug build.
- `claude --help` (2.1.332) was checked for the `--permission-mode` choices. No turn was run against the real CLI.

Each finding is marked **confirmed** (traced through the code, or reproduced where it says so) or **plausible** (follows from the code, not exercised).

## Hard rules (CLAUDE.md): all hold

No critical finding. Each rule was checked in code.

| Rule | Result | Evidence |
|---|---|---|
| Scrub `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN`, `CLAUDE_CODE_USE_*` | holds, confirmed | `claude.rs:26-32` `SCRUBBED_ENV` + `SCRUBBED_ENV_PREFIXES`, applied in `scrub_env` for every spawn (`command`, the only place a `claude` process is built). `CLERSE_*` is scrubbed too (ADR 0003). Unit test `command_scrubs_credentials_and_forks_on_resume` covers names and prefixes. |
| Never pass `--dangerously-skip-permissions` | holds, confirmed | Not present anywhere in the three crates or `scripts/`. `command` passes `--permission-prompt-tool stdio --permission-mode manual`; `manual` is a valid choice in 2.1.332 and a test asserts it. |
| Never read, copy, log or reuse credentials | holds, confirmed | No code opens a credential or `~/.claude` file. The only env reads are `CLERSE_SOCKET`, `CLERSE_DATA_DIR`, `CLERSE_CLAUDE_BIN`, and the `FAKE_CLAUDE_*` variables of the fake. |
| Every approval goes through the bridge; no auto-allow the user didn't approve | holds, with one design caveat | The only auto-allow is `allow_always` (ADR 0001 #8). See I3: it is keyed by tool name only. |
| Always spawn the official `claude` binary | holds, with one caveat | See I4: the `global/claude_bin` setting can repoint the binary over the socket. |
| Tests never burn quota | holds, confirmed | All daemon tests go through a wrapper script around `clerse-fake-claude`. |

Notes that are not violations:
- The scrub list is exactly the rule's list. Other variables that change which account or endpoint `claude` uses (`ANTHROPIC_BASE_URL`, `CLAUDE_CONFIG_DIR`, and `CLAUDECODE*` when the daemon is started from inside a Claude Code session) are inherited. Plausible source of confusing dev behaviour; worth a decision, not a fix.
- The last 2 KB of `claude` stderr is stored in `content.error`, sent to clients and printed (`Turn::run`). If the CLI ever printed a token there, it would land in SQLite. Plausible, low.

## Findings, ranked

Effort: S under an hour, M a sitting, L more than one sitting. "Behaviour-preserving" means the wire protocol and stored data stay the same.

### Important

**I1. A stale permission timer denies a later request that has the same `request_id`** — confirmed, reproduced
- Where: `permissions.rs: on_request` (timer, lines 133-146) and `resolve` (line 182).
- Problem: the timer is never cancelled when the request is answered, and when it fires it resolves whatever is pending under that `request_id`. `clerse-fake-claude` replays fixtures verbatim, so every turn reuses the same id.
- Reproduction: timeout 3 s, turn 1 answered at once; timeout set to 60 s, turn 2 asks with the same id and `deadline_ms` 60 s away; it is denied with reason "timed out" 3.0 s after turn 1's request.
- Why it matters: it only bites in fake/replay mode, which is the mode used for development, demos and tape recording. The symptom (an early "timed out" that contradicts `deadline_ms`) is very hard to debug. With the real CLI the ids are UUIDs, so it does not occur. A duplicate id also silently overwrites a pending entry in `on_request`.
- Refactor: the timer captures `deadline_ms`; on firing it resolves only if the pending entry still has that deadline. One extra comparison in the timeout path, plus a regression test with two turns on one fixture.
- Effort S. Behaviour-preserving except for the bug.

**I2. Each text delta rewrites the whole node and inserts an event row, on the async worker, under the store lock** — confirmed, measured
- Where: `claude.rs: Turn::push_text` → `Turn::save` → `store.rs: save_node`; `lib.rs: App::emit` → `insert_event`.
- Problem: `save_node` serialises and writes the full `content_json` (all text so far plus every tool result, up to 4 KB each) on every delta. Cost per turn grows with (deltas × node size). Both writes are synchronous SQLite calls made from the turn task while holding the one `Mutex<Connection>`, so `node.list` and every other request wait behind them.
- Measured (debug build, fake CLI with no delay): 3 000 deltas, no tools: 12.9 s (4.3 ms per delta). The same 3 000 deltas after 60 tool results (292 KB node): 69.3 s (23 ms per delta). 60 tools and no deltas: 1.3 s.
- Why it matters: at 23 ms per delta the daemon falls behind a real stream on a long agentic turn, and the UI stalls with it. The two `ponytail:` comments already name this ceiling; the numbers say a debug build is at it.
- Refactor, smallest first:
  1. Save on every non-delta event (tool use, tool result, permission request, result, failure) and at most every ~100 ms for deltas. The existing tests that read text mid-turn do so after a permission request, so they still hold. `PROTOCOL.md` says "saved per delta"; reword to "within 100 ms".
  2. Use `prepare_cached` for `save_node` and `insert_event`.
  3. Stop persisting `assistant_delta` rows (see M1).
- Effort S. Not strictly behaviour-preserving: `node.list` mid-block can be up to 100 ms stale. Needs the doc line changed and your review.

**I3. `allow_always` is remembered per (project, tool name) only** — confirmed
- Where: `permissions.rs: resolve` (insert into `always`) and `on_request` (`remembered`).
- Problem: answering "always" to one `Bash` request auto-allows every later `Bash` command in that project until the daemon restarts, with no prompt. The CLI's request carries `permission_suggestions` and `tool_use_id` (seen in `fixtures/claude/deny.ndjson`); the parser drops both.
- Why it matters: it is the one place the daemon approves a tool call without asking. It is by design (ADR 0001 #8) and not a hard-rule violation, but "approve `ls` always" becoming "approve `rm -rf` silently" is the widest possible reading of what the user approved.
- Refactor options, for your decision: (a) never remember `Bash` (smallest); (b) key the memory by tool plus the first word of `command` for `Bash`; (c) forward the CLI's `permission_suggestions` to the client and answer with them. Record the choice in an ADR.
- Effort S for (a) or (b), M for (c). Not behaviour-preserving. Hands-on (permission bridge).

**I4. Settings are an unvalidated, undocumented control surface, and one key selects the binary to spawn** — confirmed
- Where: `ipc.rs: dispatch` (`SettingsSet`), `claude.rs: start_turn` + `setting_str`, `permissions.rs: on_request`.
- Problem: the daemon reads `global/claude_bin`, `global/model` and `global/permission_timeout_secs`, but `settings.set` accepts any scope, key and value, and `docs/PROTOCOL.md` names none of the three. `global/claude_bin` makes the daemon execute any path a socket client stores, persistently, on the next turn.
- Why it matters: the "always spawn the official binary" rule depends on a row any same-user process can write. ADR 0003 accepts that the socket is trusted, so this is not an escalation, but it is a persistent one. The UI never shows or writes the key (`state.rs:339`), and `CLERSE_CLAUDE_BIN` already covers dev and tests.
- Refactor: delete the `claude_bin` setting and keep the env override only (one test, `spawn_failure_errors_node_and_next_turn_replays_history`, uses it and would need another way to make the spawn fail). Document the remaining daemon-read keys and their value types in `PROTOCOL.md`; reject a wrong type for those keys with `bad_request`.
- Effort S. Not behaviour-preserving (a setting disappears). Hands-on (safety).

**I5. If the daemon dies without running its shutdown, `claude` keeps running** — plausible
- Where: `lib.rs: run` (handles SIGINT and SIGTERM only); `claude.rs: command` (`process_group(0)`, `kill_on_drop`), `KillGroup`.
- Problem: the child is in its own process group, so it does not receive the terminal's SIGHUP or SIGINT. Cleanup relies on destructors, which do not run on SIGHUP (closing the terminal), SIGKILL, or an abort. An approved tool that is already running continues with no daemon to cancel it.
- Why it matters: an orphaned agent process is the failure the process-group work was meant to prevent, and it happens in the ordinary "closed the terminal running `cargo run -p clerse-daemon`" case.
- Refactor: add a `SignalKind::hangup()` arm to the `select!` in `run` (three lines). Optional, Linux only: `PR_SET_PDEATHSIG` on the child, which needs a second `unsafe` block; skip unless SIGKILL orphans are seen.
- Effort S. Behaviour-preserving.

**I6. A subscriber that falls 4 096 events behind loses events with no signal** — plausible (the code path is confirmed, the effect on the UI is not)
- Where: `ipc.rs: next_event` (`RecvError::Lagged`), `lib.rs: start` (`broadcast::channel(4096)`).
- Problem: skipped events are logged on the daemon and nothing is sent to the client. If the skipped range holds a `result` or `node_updated`, the client shows that node as streaming for ever. Events carry no sequence number, so a client cannot detect the gap itself.
- Why it matters: with one event per delta, 4 096 is a few minutes of one stalled client. The `ponytail:` comment names the gap; the fix is small.
- Refactor: on `Lagged`, close that connection. The client reconnects, subscribes and runs `node.list`, which is the documented reconnect path. No new protocol message.
- Effort S. Not behaviour-preserving (a lagging client is disconnected). Check that the UI reconnects before doing it.

**I7. `claude.rs` holds four responsibilities in 1 009 lines, and `Turn::run` is the hardest function in the backend** — confirmed
- Where: `claude.rs`: command and env scrub (36-113), stdout parser (115-283), `start_turn` + resume planning (285-498), turn runner (500-790).
- Problem: the safety-critical env scrub sits in the same file as DAG mutation and stream handling. `Turn::run` (100 lines) combines two nested async blocks, `join!`, `select!`, an `Arc<Mutex<Vec<u8>>>`, two drop guards and a pair of bools `(finished, cancelled)`.
- Why it matters: this is the file you would open to debug a stuck turn, and the file a hard-rule review has to read.
- Refactor, each a move with no logic change:
  1. `claude/command.rs`: `command`, `scrub_env`, `KillGroup` (about 80 lines; the whole hard-rule surface).
  2. `claude/parse.rs`: `CliEvent`, `parse_line`, `tool_result_text`, `truncate` and their tests (pure, no tokio).
  3. `turn.rs`: `start_turn`, `plan_resume`, `supervise`, `Turn`.
  4. Inside `Turn::run`: return an enum `End { Finished, Cancelled, Eof }` from the read loop instead of two bools; have the stderr task return its tail (`JoinHandle<Vec<u8>>`) instead of sharing a mutex.
- Effort M. Behaviour-preserving.

**I8. No version or identity call, so a stale daemon is indistinguishable from a fresh one** — plausible
- Where: `clerse-protocol: Call` (no such method).
- Problem: the UI uses whatever answers the socket and only starts a daemon if nothing does. After a rebuild, an old daemon keeps serving the old code and the old protocol.
- Why it matters: "my daemon change has no effect" is a likely and confusing dev failure. The SPEC also promises other clients (§9.7), which need a way to check what they are talking to.
- Refactor: one method `daemon.info` → `{version, pid}` (`CARGO_PKG_VERSION`). Protocol type → test → `PROTOCOL.md` → review.
- Effort S. Additive protocol change.

**I9. Three parts of the contract are free-text strings that clients compare** — confirmed
- Where: `clerse-protocol: RpcError.code`, `Event::Error.message`, `Event::PermissionResolved.reason`; producers in `claude.rs`, `ipc.rs`, `permissions.rs`.
- Problem: (a) `code` is a `String` with four legal values, built five different ways (`bad_request()`, `internal()`, `err()`, and struct literals in `claude.rs` and `permissions.rs`). (b) A cancelled turn is signalled by `content.error == "cancelled"`, which the UI matches in `derive.rs:714` and `state.rs:856`. (c) `reason` is prose ("timed out", "turn ended", "X is always allowed for this project").
- Why it matters: a wording change in the daemon silently breaks a client, and the compiler cannot help.
- Refactor: (a) `enum ErrorCode` with `snake_case` serde and constructors `RpcError::not_found(msg)` etc. in the protocol crate; same bytes on the wire. (b) and (c) need a protocol decision: a `Cancelled` node status or a `cancelled: bool`, and a small `reason` enum.
- Effort S for (a), behaviour-preserving. M for (b) and (c), not behaviour-preserving, UI changes with it.

**I10. A stored node loses the order of text and tool calls, and `usage` is not stored at all** — confirmed (a design limit, not a bug)
- Where: `clerse-protocol: NodeContent` (`text` + `tools`), `claude.rs: Turn::handle`.
- Problem: text blocks are joined with blank lines into one string and tools go into a separate list, so "text, tool, text" cannot be rebuilt after `node.list`. `usage` exists only on the live `result` event. Both survive only in the `events` table, which nothing reads (M1).
- Why it matters: a client sees a richer turn live than after a reload.
- Refactor: `content.blocks: [Text | Tool]`, with `usage` on the node. This changes the stored JSON and the protocol.
- Effort L. Not behaviour-preserving. Recommend an ADR and deferring it; listed so the limit is a decision.

### Minor

**M1. The `events` table is write-only and its `node_id` column is half empty** — confirmed, reproduced
- Where: `lib.rs: App::emit`, `store.rs: insert_event`, `0001_init.sql`.
- Problem: no code selects from `events`. `emit` reads `v["node_id"]`, which is absent for `node_created` and `node_updated` (the id is at `node.id`) and for `permission_resolved`; a probe run stored all of those with `NULL`. There is no `project_id`, no index, and no pruning.
- Refactor: take the id from `node.id` as a fallback; stop storing `assistant_delta` rows (the node text has them). Add an index only when something reads the table.
- Effort S. Behaviour-preserving for clients.

**M2. `AskLine` and `Ask` are the same six fields, copied one by one** — confirmed
- Where: `claude.rs:153` and `handle` lines 691-700; `permissions.rs:55`.
- Refactor: delete `AskLine`; the parser builds `permissions::Ask`. Effort S. Behaviour-preserving.

**M3. The poisoned-lock idiom is written out nine times** — confirmed
- Where: `lock().unwrap_or_else(|e| e.into_inner())` in `lib.rs` (×5), `store.rs`, `permissions.rs`, `claude.rs` (×2).
- Refactor: one `fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T>` in `lib.rs` with the comment that explains why. Effort S. Behaviour-preserving.

**M4. `#[cfg(unix)]` guards protect a crate that cannot build off Unix** — confirmed
- Where: `claude.rs:63,94`, `lib.rs:142,179` ("No-op off unix").
- Problem: `ipc.rs` and `lib.rs: run` use `std::os::unix` and `tokio::signal::unix` unconditionally, so the guards are dead flexibility.
- Refactor: remove the guards and the `let _ = (path, mode)` line. Effort S. Behaviour-preserving.

**M5. Parser defaults and line reading are slightly too forgiving, and in one case not forgiving enough** — plausible
- Where: `claude.rs: parse_line`, `Turn::run` read loop.
- Problems: a control request without `request_id` becomes a pending entry keyed `""` that nobody can answer; a tool use without `id` is stored with `""`. A stdout line that is not valid UTF-8 makes `next_line` return `Err`, which the loop treats as end of stream and fails the turn. `control_cancel_request` from the CLI is ignored, so its permission entry lingers until the deadline. Line length is unbounded on both the CLI pipe and the client socket.
- Refactor: skip events whose id is missing instead of defaulting; read bytes and decode with `from_utf8_lossy`. Effort S. Behaviour-preserving for well-formed input.

**M6. `start_turn` writes two or three rows without a transaction and emits events between them** — confirmed
- Where: `claude.rs: start_turn` lines 362-402.
- Problem: if the assistant insert fails, the user node is already saved and announced. A local SQLite insert rarely fails, so the risk is low.
- Refactor: one `Store::begin_turn(...)` that does the writes in a transaction and returns both nodes; emit afterwards. Effort S to M. Behaviour-preserving.

**M7. Small SQLite items** — confirmed
- `store.rs: ancestors` runs one query per ancestor and is called on every `turn.send`; the common case only needs the parent. Build the chain from `list_nodes` (one query) or a recursive CTE.
- `store.rs: Store::open` accepts a database whose `user_version` is higher than the number of migrations it knows. Refuse to open it.
- `store.rs: fail_streaming_nodes` loads, clones and saves each node; one `UPDATE ... json_set(...)` does it.
- Abandoned drafts from `branch.create` are never removed and there is no delete method.
- Each effort S. All behaviour-preserving except the version check.

**M8. Shutdown aborts the turn task but does not wait for it** — plausible
- Where: `claude.rs: start_turn` (`AbortOnDrop(tokio::spawn(turn.run))` inside `supervise`), `lib.rs: Handle::shutdown`.
- Problem: the turn runs in a second task that the `JoinSet` does not own. `shutdown` returns when `supervise` is gone; the turn task is dropped a moment later. An in-process restart (tests only) could see one late `save_node` after recovery ran.
- Refactor: leave as is unless a test flakes. If it is touched, `supervise` should await the aborted handle before returning. Effort S.

**M9. Protocol naming and shape nits** — confirmed
- The `control_request` event pairs with `permission_resolved` and `permission.respond`; the CLI's name leaked into our contract.
- `turn.cancel {}` names no node. Harmless with one turn at a time, wrong the day two can run.
- `Event::Error.node_id` is optional but the daemon always sets it.
- `tool_use.id` versus `tool_result.tool_use_id`. `PermissionRequest` lacks the CLI's `tool_use_id`, so a client cannot tie a prompt to its tool card.
- Unknown fields in `params` are ignored, so a misspelled optional (`parentId`) silently creates a root. An unparseable line is answered with `id: 0`, which a client may also use.
- All are breaking renames or additions; batch them into one protocol revision if I9 is done. Effort S each.

**M10. Two rare ways a turn can hang or duplicate text** — plausible
- `Turn::run` waits on stdout only. If `claude` exits without a result while a grandchild holds the pipe open, the turn stays busy until `turn.cancel`.
- `Turn::handle` drops a full `assistant` text block only if it is an exact substring of the streamed deltas. Any difference appends the block again.
- Refactor: none now; noted so the symptoms are recognisable.

**M11. `clerse-tape` items** — confirmed unless marked
- `main.rs` (`play`) and `record.rs: record` unlink whatever is at `--listen` before binding. Pointed at the live daemon socket, they delete it; the daemon keeps its lock, so a new one refuses to start. Reuse the daemon's "only remove a dead socket" check or refuse an existing path.
- `record` and `drive` have no tests. `record` serves one client at a time (documented).
- `play.rs: Progress` is `Arc<(Mutex<(usize, bool)>, Condvar)>`; a struct with named fields reads better.
- `synth.rs: SENTENCES` is filler text, but several lines state things about the daemon that are false (bounded per-subscriber queues, deltas flushed only at turn end, an MCP permission tool, node writes in one transaction). Misleading if read as documentation.
- `tests/synth.rs` picks `tape.entries[5]` by position.
- Each effort S.

**M12. Smaller layout items** — confirmed
- `lib.rs: open_store` (file modes plus crash recovery) belongs with `store.rs`.
- The type `Option<(ProjectId, broadcast::Receiver<(ProjectId, Event)>)>` is spelled out four times in `ipc.rs`; a `Subscription` alias fixes it.
- `clerse-protocol: project_dirs` panics when there is no home directory. The message is actionable; returning an `io::Error` would be cleaner.
- `tests/daemon.rs` is 1 022 lines, 275 of them harness; move the harness to `tests/common/mod.rs`.

### Test quality

What is strong: the daemon suite runs a real socket, real SQLite and a real child process per test, and covers the turn lifecycle, resume and fork arguments, restart recovery, deny, ask, timeout, allow-always, busy, cancel, socket election, and file modes.

Not tested:
- Cancel actually killing a grandchild (the reason for the process group).
- The lagged-subscriber path (I6).
- A `result` with `is_error: true`; a non-`can_use_tool` control request end to end; subagent lines end to end; `defer`.
- A turn task panic (`supervise`); the 10 s kill after a result; stderr tail truncation.
- A second migration, and a database newer than the binary.
- Two turns reusing a `request_id` (I1).
- The wire form of the protocol against recorded data. The round-trip tests and `tests/synth.rs` produce and parse with the same types, so a renamed field passes. Cheap fix: one test that parses every line of the recorded `fixtures/tapes/{ask,deny,fork,stream-allow}.ndjson` as `Request` or `ServerMsg`.

Brittle or weak:
- `clerse-fake-claude` replays the recorded outcome whatever the answer was. `allow_always_auto_allows_next_request` answers "allow" on the deny fixture and can only count log lines; the tool is still shown as denied.
- Timing-based assertions: `unanswered_request_is_denied_after_timeout` (1 s real timer, `<= 1100` ms), `events_wait_for_their_request` (300 ms of silence as proof), and the 200 × 10 ms lock retry in `Env::start`.
- `Client::wait_event` discards everything that does not match, so an unexpected `error` event goes unnoticed.

### Worth leaving alone

- Socket election (`ipc.rs: bind`): lock file, refusal to remove a non-socket, private modes. Careful and tested.
- Slow clients cannot block a turn: each connection has its own task and the turn only does a non-blocking broadcast send.
- `Busy` as a drop guard, released before the final events so a client reacting to `result` is not told `busy`.
- `parse_line` working on `serde_json::Value`: unknown types fall through, which is the guardrail.
- `clerse-tape` using plain threads and no tokio.
- The three near-identical NDJSON test clients (daemon tests, `drive.rs`, tape tests). Sharing them would cost a crate; not worth it.

## Proposed refactor sequence

Small commits, one concern each. Steps marked *hands-on* touch the permission bridge, the driver's safety surface or the protocol, and should go through your review one at a time. The others are mechanical.

| # | Commit | Finding | Effort | Mode |
|---|---|---|---|---|
| 1 | `fix(daemon): permission timer only resolves its own request` + regression test | I1 | S | hands-on |
| 2 | `fix(daemon): handle SIGHUP like SIGTERM` | I5 | S | mechanical |
| 3 | `refactor(daemon): one Ask type for the parser and the bridge` | M2 | S | mechanical |
| 4 | `refactor(daemon): lock() helper; drop dead cfg(unix)` | M3, M4 | S | mechanical |
| 5 | `refactor(daemon): move command + env scrub to claude/command.rs` | I7.1 | S | mechanical (pure move; you review that the scrub is unchanged) |
| 6 | `refactor(daemon): move the stdout parser to claude/parse.rs` | I7.2 | S | mechanical |
| 7 | `refactor(daemon): move start_turn and Turn to turn.rs` | I7.3 | S | mechanical |
| 8 | `refactor(daemon): Turn::run returns End; stderr task returns its tail` | I7.4 | M | hands-on |
| 9 | `perf(daemon): save on block boundaries, throttle delta saves; prepare_cached` + `PROTOCOL.md` wording | I2 | S | hands-on |
| 10 | `fix(daemon): events.node_id from node.id; stop storing delta rows` | M1 | S | mechanical |
| 11 | `refactor(protocol): ErrorCode enum and RpcError constructors` (same wire bytes) | I9a | S | hands-on (protocol type) |
| 12 | `test(protocol): recorded tapes parse as protocol messages` | tests | S | mechanical |
| 13 | `feat(protocol): daemon.info` | I8 | S | hands-on |
| 14 | `docs(protocol): document daemon-read settings keys`; decide on removing `global/claude_bin` | I4 | S | hands-on, decision |
| 15 | ADR + change: `allow_always` scope | I3 | S to M | hands-on, decision |
| 16 | `fix(daemon): disconnect a lagged subscriber` (after checking the UI reconnects) | I6 | S | hands-on |
| 17 | `fix(daemon): skip CLI events with missing ids; lossy UTF-8 line reads` | M5 | S | mechanical |
| 18 | `refactor(store): begin_turn transaction; ancestors in one query; reject newer DB` | M6, M7 | M | mechanical |
| 19 | `fix(tape): never unlink a live socket` | M11 | S | mechanical |
| 20 | Protocol revision: cancelled status, `reason` enum, naming nits | I9b/c, M9 | M | hands-on, decision |
| 21 | ADR: ordered content blocks and stored `usage` | I10 | L | decision; defer |

Steps 1 to 8 change no protocol and no stored data, and could land before anything else is decided. Steps 14, 15, 20 and 21 need a decision from you first.
