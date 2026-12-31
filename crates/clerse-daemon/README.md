# clerse-daemon

Owns the conversation tree (SQLite), runs `claude -p` one turn at a time, bridges permission
prompts, and serves the `clerse-protocol` API as NDJSON on a Unix socket.

## Module map (`src/`)
| file | owns |
|---|---|
| `lib.rs` | `Config`, `start`/`run`/`Handle::shutdown`, shared `App` state, `emit` (persist + broadcast), `emit_to_all` (events about no one project) |
| `communication/socket.rs` | socket bind (`<socket>.lock` flock, stale-socket check), one task per connection, request → handler dispatch |
| `communication/door.rs`, `drivers/process/peer.rs` | the way in for a window (ADR 0040): the key file, how long and how many may wait without the key, and whether a process descends from the daemon |
| `communication/agent_socket.rs`, `features/agent_tools.rs` | the tools a chat's CLI gets to start agents (ADR 0031): a second socket (`clerse-agents.sock`), a key per CLI session, `clerse-daemon agent-tools` (the relay a CLI starts), and the MCP messages themselves |
| `features/actions.rs` | what agents may do here, with the setting that switches each action off |
| `features/spawned.rs` | the agents those tools start: which call may start one (only one the running reply was seen to make), what `agent_result` answers, and the record that follows the agent's reply. Their turns are ordinary ones (`start_agent_turn` in `execution/start/own.rs`) in slots of their own (`App::claim_agent`) |
| `execution/pool.rs` | persistent `claude` processes (ADR 0009): `Live` (child + stdin/stdout tasks), `Pool` (idle, LRU cap, idle timer, settle wait) |
| `drivers/claude/` | `command.rs` (command builder + env scrub), `parser.rs` (`parse_line`: stdout → `CliEvent`), `turn.rs` (`start_turn`, `Turn` runner) |
| `control/permissions.rs` | pending approvals, deadline timer (and what a timeout does: deny, or deny and stop the turn), always-allowed tools (stored, ADR 0012), control_response lines |
| `execution/history.rs` | a chat as text, for a CLI that cannot resume its session (another account, a lost session, after an error) |
| `data/store.rs` | rusqlite: the handle and opening; `store/schema.rs`: migrations (`migrations/*.sql`, `PRAGMA user_version`; run with foreign keys off, each checks them before it commits); one file per table (`store/{projects,nodes,asides,views,attachments,plans,events,settings}.rs`); `store/path.rs`: the walks up the DAG; `store/purge.rs`: hard delete, built for tests only; `store/old_words.rs`: the one `VACUUM` that clears what versions up to 0.2.1 deleted; `store/live.rs`: what is newer in memory than in its row; `store/collections.rs`: the ordered collections (Inbox first, soft delete); `store/allow_rules.rs`: the always-allowed tools (soft delete, restore by id); `store/cost.rs`: `usage.cost` SQL aggregation over per-turn `cost_usd` and recorded `usage`; `store/backup.rs`: the copy made before a migration; `store/clear.rs`: `/clear` window epochs, replaced sessions, and active window session cross-check (migration 0021); `store/clear/window.rs`: the window rule; `store/repos.rs`: the list of repos of a chat and who gets a copy of it |
| `features/` | `btw.rs` (side questions), `chat.rs`, `clear.rs` (`chat.clear` epoch clear, deletion safety checks, startup + hourly 7-day transcript retention sweep under `CLERSE_TRANSCRIPTS_DIR`), `clerse_folder.rs` (a project's own folder, made before its row), `collections.rs`, `commands.rs` (per-chat CLI slash commands from `init` / `commands_changed`), `files.rs` (`project.files` workspace file walker and matcher for `@file` completion), `mode.rs` (per-window permission modes), `plan.rs`, `repos.rs` (a chat's list of repos, and which of them are there), `copies.rs` (which chat works in which git worktree, read from the stored replies and git), `subagents.rs` (in-memory per-chat subagent tracking from `Agent` spawns, `task_*`, and `parent_tool_use_id` lines), `context.rs`, `usage.rs` (Claude plan limits from `rate_limit_event`), `views.rs`, `wipe.rs` (a window wipes a chat and takes it back): request handlers per feature |
| `bin/clerse-fake-claude.rs` | replays `dev/fixtures/claude/*.ndjson` in place of `claude`; tests + dev |

## Turn data flow
1. `turn.send` → `claude::start_turn`: validate prompt, claim the chat's turn slot (`App::claim_turn`), reject a
   non-draft user node, run `Replay::plan_resume` (`execution/history.rs`, before any DB write), fill the draft user node (or add a
   user child), insert the assistant node (`streaming`), return `TurnStarted`.
2. `plan_resume`: parent assistant `done` with a session id → `--resume SID [--resume-session-at UUID] --fork-session`,
   unless an idle process that produced the parent exists with the same model/effort/mode (ADR 0009): then the prompt is written to it, no spawn;
   no assistant ancestor → fresh; otherwise fresh with the ancestor chain replayed as text (`Replay::before`: one line per tool call, at most
   300,000 bytes, the first user message and the newest ones stay).
3. `Turn::run` (background task, supervised so a panic marks the node `error`): spawn `claude` in its
   own process group (`KillGroup` SIGKILLs the whole group on turn end/cancel/shutdown/panic), write the prompt line, keep stdin open via an mpsc channel.
   Each stdout line → `parse_line` → `Turn::handle` → `App::emit` (row in `events` + broadcast).
4. `can_use_tool` → `permissions::on_request`: an always-allowed tool (a row in `allow_rules`) → answer at once; else park it,
   emit `control_request`, arm a timer. `permission.respond` / the timer → `resolve` writes the
   control_response to that turn's stdin and emits `permission_resolved`. With
   `global/permission_on_timeout` = `stop` the timer writes nothing and cancels the turn instead.
   A question has no timer while `global/questions_wait` is on (ADR 0037).
   The node is saved to the DB on every delta, tool event and result, so `node.list` is live.
5. `result` → node `done`/`error` with text, cost, model, session id, resume point (last assistant uuid); turn slot released;
   a `done` turn's process is parked in the pool after the context answer (ADR 0009), anything else is killed.
6. `turn.cancel` → `App::cancel_turns` notifies the turn's reader: kill the group, pending permissions
   resolve ("turn cancelled"), node `error` "cancelled", turn slot released before the events go out.
7. Each connection listens from the moment it has shown the key (`communication/door.rs`), and gets nothing before: events tagged `NO_PROJECT` (`App::emit_to_all`: `collections_updated`, `allow_rules_updated`, `usage_updated`, and `project_activity`, which `App::emit` sends after a node event when the workspace's oldest streaming node changed) always; once subscribed, also the events of its project plus all `control_request`/`permission_deadline`/`permission_resolved`/`project_updated` events (any project) — `communication::socket::forwards`. Workspace and collection changes emit under `App::workspace_changes`, so their events go out in store order.

## Failure modes (and where to look)
- **`claude` won't start** (bad path, `global/claude_bin` setting): node `error`, `error` event with
  "failed to start ..." — `Turn::run`. Not on `PATH` nor in the usual folders: the message says how to
  install it — `claude_bin`, `spawn_error` in `drivers/claude/command.rs`.
- **Second daemon**: claims the socket (flock on `<socket>.lock`) before touching the DB, so it
  exits without "recovering" a running daemon's `streaming` nodes.
- **The data can't be used** (a newer Clerse upgraded it, or it is not ours): the daemon exits with the
  reason before it listens, and leaves the file as it is - `refuse_newer`, `refuse_foreign` in
  `data/store.rs`. The app shows it: it passes a file in `CLERSE_START_NOTE` (`log::tell_starter`).
- **`claude` exits without `result`**: node `error` with exit status + last 2 KB of stderr.
- **Daemon killed mid-turn**: child dies with us (`kill_on_drop`); on next start every `streaming`
  node becomes `error` "daemon restarted mid-turn" — `Store::fail_streaming_nodes`.
- **Nobody answers a permission**: denied after `global/permission_timeout_secs` (default 60, clamped to 1..86400 s).
- **Nobody answers a question**: it waits; with `global/questions_wait` = `false` the CLI is told after that time that the
  user is away (ADR 0037).
- **`busy`**: one turn per window (a chat, or a branch of it), at most `global/max_concurrent_turns`
  (1-12, default 10) in all (ADR 0008) - `App::claim_turn`. The slot is released at `result`.
- **"another clerse daemon is already listening"**: something answers on the socket. A dead
  socket file is removed automatically. "path must be shorter than SUN_LEN": socket path > 108 bytes.
- **Slow client**: once it has missed an event (more than 4096 behind) it is disconnected, also in the
  middle of a write it does not read; stderr says how many it missed. It connects again and reads anew.
- Unknown CLI line types are ignored; a CLI wire change shows up as missing events, not crashes.
  Compare raw output to `parse_line` tests in `drivers/claude/parser.rs`.

## Debugging
- Daemon logs go to stderr; a daemon the app started writes them to `<data_dir>/daemon.log` (cut
  to its newest half at 1 MB, `log.rs`). No line quotes a chat: it has ids, kinds, our own sentences
  and errors of the system. The DB is plain SQLite: `sqlite3 <data_dir>/canvas.db 'select kind,
  payload_json from events order by id desc limit 20'`.
- Drive it by hand: `env -u CLERSE_HOME CLERSE_SOCKET=/tmp/c.sock CLERSE_DATA_DIR=/tmp/cd
  CLERSE_CLAUDE_BIN=.target/debug/clerse-fake-claude cargo run -p clerse-daemon`, then
  `socat - UNIX-CONNECT:/tmp/c.sock`, type `{"id":1,"method":"daemon.version","params":{"key":"…"}}`
  with the text of `/tmp/c.sock.key`, then `{"id":2,"method":"project.list","params":{}}`.
- Transcript retention root override: `CLERSE_TRANSCRIPTS_DIR` (defaults to `<home>/.claude/projects`
  via `directories::BaseDirs`; every `/clear` and sweep test sets it to a temp dir).
- Fake CLI env: `FAKE_CLAUDE_FIXTURE`, `FAKE_CLAUDE_DELAY_MS`, `FAKE_CLAUDE_LOG` (argv + stdin).
- Tests: `cargo test -p clerse-daemon` (never spawns real `claude`).

## Real tier (opt-in, spends quota)
- `tests/real/` is one test target: `#[ignore]` tests that drive the official `claude` through the
  daemon. Run with `CLERSE_REAL=1 cargo test -p clerse-daemon --test real -- --ignored --nocapture`
  (`CLERSE_REAL_MODEL` to leave Haiku). Without `CLERSE_REAL=1` they print a skip line and return.
  New real tests and captures go in this target; copy `real_one_turn_replies_ok`.
- `run.rs` (`RealRun::start(test, max_processes)`): locks `docs/status/cost-ledger.csv` for the
  whole run (real runs go one at a time). Refuses the run if the ledger is malformed or spent +
  reserve ($1 × max_processes) could pass $50. Writes a provisional reserve row first, so a killed
  run still counts, and `record` (or `Drop`) replaces it with the real spend.
- The run's `claude` goes through `dev/scripts/real/claude-capped.sh` (spawned by the daemon, so
  env-scrubbed): `--max-budget-usd 1` per process, at most `max_processes`, each process's stdout
  kept in the run's dir. The spend is summed from that stdout: per process, the last `result`'s
  `total_cost_usd`, or $1 if a turn was still running, plus the last total before each
  `conversation_reset` (a literal `/clear` restarts the session's totals).
- `client.rs`: `run_daemon(&run)` refuses a `global/claude_bin` setting (it would bypass the
  wrapper); `Client::ended` / `aside_ended` wait without panicking (denying every permission
  request), so the run is recorded before any assert.
  `dev/scripts/lib/realrun.py` follows the same rules for the scripts that spend quota (`dev/scripts/real/`,
  and `--real` on `test/rows.sh` and `test/break.sh`).
- Fixtures: `captures.rs` records `dev/fixtures/claude/*.ndjson` (the recorder is `record.rs`: through
  the daemon, or `record::Direct` with the daemon's argv for a flag the daemon cannot pass yet);
  `fixture.rs` sanitizes them against the committed built-in name lists (`claude-commands-<version>.txt`;
  nothing reads `~/.claude`), and the free test `committed_fixtures_hold_no_personal_data` scans
  every committed fixture. Raw captures stay in `.target/tmp/fixture-raw/` for a free re-sanitize
  (`sanitize_committed_fixtures`). How each fixture was made, the sanitizer rule and the CLI
  findings: `dev/fixtures/claude/README.md`.
