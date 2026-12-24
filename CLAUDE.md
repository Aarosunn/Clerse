# Clerse — agent rules

Clerse is a canvas for coding agents (full keyboard control is planned but deferred, SPEC §2): a local Rust daemon owns a branchable conversation DAG in SQLite and drives the official CLIs, `claude -p`, `codex app-server` and `agy acp` (Antigravity, basics only); a GPUI client draws it. Spec: `docs/spec/SPEC.md` (key decisions §4, how the app works today §7; read only the section a task needs). Contract: `docs/spec/PROTOCOL.md`. Drivers (what each CLI can do, how to add one): `docs/spec/DRIVERS.md`. Decisions/deviations (ADRs): `docs/spec/DECISIONS.md`. To-do list, with the decisions that wait for the owner (part 1): `docs/status/v030-list.md`. Replaced specs and finished plans were deleted on 2026-12-20; they are in git history (tag `pre-cleanup-2026-12-20`, under `docs/archive/`).

## Layout
- `docs/artifact/` — the published HTML prototype "Clerse Artifact" (every screen); the design source the Rust app is ported from. `index.html` + `switcher.js` are only the shell: the screen bar, one frame per screen.
  - `versions/{before,v0,ux,v2,v3}/` — one self-contained page per design iteration (`index.html`, `menu.js`, `menu.css`; all but before also `demo.*`, `icons/`). v2 = the app as it is in v0.2.0 (`ux-check.js` with `UX_URL` on it also runs `ux-check-v2.js`); app tests and the map's demos read `versions/ux/`. v3 = ux plus drawings in the chat (`genui.*`; `genui-engine.js` is built by `dev/genui/web/build.sh`). `versions/before/` is a frozen snapshot: never edit. New iteration: copy a version's folder, rename its localStorage keys, add one line to `VERSIONS` in `switcher.js`.
  - `deck/` (slides; `deck/demo/` = the deck's page, its own copy of v0), `preview/` (one-off previews), `tour/` (items for the owner to decide, data in `items.js`), `map/` (the feature map, data in `map-data.js`). No folder loads files from another.
  - Code comments that say `menu.js` / `menu.css` mean `versions/v0/` (named `ux-menu.*`: `versions/ux/`); `index.html` = `versions/v0/index.html`, `ux.html` = `versions/ux/index.html`.
- `docs/status/live-progress.md` — side-chat queue, open items only: remove an item when it is done.
- `crates/clerse-protocol` — records, messages, events, socket/data paths + `preorder` (`records.rs`, `messages.rs`, `events.rs`, `accounts.rs`, `edits.rs`, `paths.rs`; `lib.rs` re-exports). No I/O.
- `crates/clerse-daemon` — by core area: `data/store` (SQLite, schema in `migrations/`), `control/{paths,permissions}`, `execution/{start,turn,reply,history,pool}`, `communication/{socket,agent_socket}`, `drivers` (`claude`: stream-json; `codex`: `codex app-server`, ADR 0029; `acp`: Antigravity, `agy acp`, ADR 0035; `rpc`: shared by the last two), `features/{accounts,agent_tools,agents,attachments,btw,chat,clear,collections,commands,context,describe,files,folder,mode,models,plan,projects,reports,shells,spawned,transcripts,usage,views}`. Bins: `clerse-daemon`, and the stand-in CLIs for tests/dev `clerse-fake-claude`, `clerse-fake-codex`, `clerse-fake-acp`.
- `crates/clerse-ui` — GPUI client, bin `clerse`. Feature folders: `app` (+ `workbench` core), `canvas`, `chat`, `views`, `btw`, `popups`, `hub` (`model`, `live`, `view`, `picker`), `fixtures`, `state`, `derive`, `markdown`, `viewer`. Pure state/keymap logic separate from rendering so it is unit-testable.
- `dev/clerse-tape` — record/replay of the daemon socket (dev tool + lib, a workspace member; replay is a fake daemon, so the UI still only talks the protocol). The app only links it with `--features replay` (`just replay <tape>`).
- `dev/genui` — proof of concept: Claude writes UI in its reply, drawn natively as it streams (its `README.md`). Not used by the app.
- `crates/clerse-ui/theme` — UI tokens, bundled Geist fonts, components, shape painters (gpui). Design rules (accent, type, avoid): `crates/clerse-ui/theme/src/lib.rs` doc.
- `crates/vendor/gpui` — gpui 0.2.2 with our patches (list and reasons: its `CLERSE.md`), used through `[patch.crates-io]`.
- `crates/vendor/taffy` — taffy 0.9.0, gpui's layout engine, with our patches (its `CLERSE.md`), used the same way.
- `dev/fixtures/claude/` — sanitized real `claude` stream-json captures (2.1.332–2.1.356; what each is and how it was recorded: its `README.md`). Never hand-edit; re-record (recorder + sanitizer in `crates/clerse-daemon/tests/real/`).
- `dev/fixtures/codex/` — recordings of the real `codex app-server` and its pinned schema (its `README.md`). Never hand-edit; re-record.
- `dev/fixtures/agy/` — recordings of the real `agy acp`: a start, a whole turn, a used-up quota, `agy usage` (its `README.md`). Never hand-edit; re-record.
- `dev/fixtures/tapes/` — recorded daemon socket sessions for `clerse-tape` (its `README.md`). Never hand-edit; re-record.
- `dev/scripts/` — each header says how to run it. `test/` (free): `e2e.sh` (+ `e2e.d/`), `ux-check.js` (checks `docs/artifact/versions/ux/index.html`), `rows.sh` (+ `rows.d/`) and `break.sh` (fake by default; `--real` spends quota), `soak.sh` (what grows over hundreds of turns), `gpui.sh` (gpui's own tests), `checks.sh`, and `crowd.sh`, `cut.sh`, `full.sh`, `two.sh`, `update.sh` (`just long <name> <out>` runs one). `tools/` (free): `shot.sh`, `measure.sh`, `perf.sh`, `perf-gate.sh` (counts of drawing work), `observe.sh`, `codex-fixtures.py` (sanitizes recordings), `codex-schema.sh` (pinned schema against an installed Codex). `real/` (real quota): `e2e.sh`, `checks.py`, `cost.py`; all go through `claude-capped.sh`. `runs/watchdog.sh`: overnight-run watchdog. `lib/`: shared helpers.
- `dev/packaging/` — Arch package: `PKGBUILD`, desktop entry, install notes, icon.

## How to work with me
I'm building this to get productive with AI while understanding everything we build. No blind accepting: I need to be able to debug it. So:
- Before non-trivial work, state the approach in 2–3 lines so I can predict and check it.
- Keep each change small enough to review in one sitting.
- After each change: what it does, why this way, and review hotspots (where it could be wrong, what to check).
- Explain at the system level (data flow, ownership, failure modes). Explain language details only when they're a trap.
- When fixing a bug, state the root cause in one line, not just the fix.
- Make routine calls yourself and note them. Only stop for decisions that are hard to reverse.
- Prefer simple, readable code. Don't build what SPEC §9 lists as not built — only keep its seams.
- When I ask for review practice, don't reveal your findings until I've given mine.

## Commands (repo root)
- Checks: `cargo nextest run --workspace` + `cargo test --workspace --doc` (same tests as `cargo test --workspace`, faster) · `cargo clippy --workspace --all-targets -- -D warnings` (+ `cargo clippy -p clerse-ui --all-targets --features replay -- -D warnings`) · `cargo fmt --check`
- Daemon: `cargo run -p clerse-daemon` · UI: `cargo build && .target/debug/clerse` (starts the daemon beside it if no socket answers; `cargo run -p clerse-ui` alone doesn't build the daemon)
- Dev without quota (`just fake`): `CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none CLERSE_CLAUDE_BIN=.target/debug/clerse-fake-claude cargo run -p clerse-daemon`
- Poke the socket: `socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/clerse/clerse.sock` then `{"id":1,"method":"project.list","params":{}}`
- Env overrides: `CLERSE_SOCKET`, `CLERSE_DATA_DIR`, `CLERSE_CLAUDE_BIN`, `CLERSE_CODEX_BIN` and `CLERSE_AGY_BIN` (`none` = no Codex, no Antigravity), `CLERSE_TRANSCRIPTS_DIR`.
- Shortcuts: the root `justfile` names these (`just` lists them): `just check` (the five checks), `test`, `build`, `run`, `daemon`, `fake`, `e2e`, `long`, `shot`, `measure`, `perf`, `gate`, `observe`, `rows`, `replay`, `release`; `e2e-real` spends real quota (Hard rules apply).

## Architecture guardrails (reasoning: SPEC §2, §5)
- The daemon never depends on a UI crate. The UI reaches the daemon only through the socket protocol — no in-process shortcuts.
- Every protocol message lives in `clerse-protocol`, is serde-serializable, and is documented in `docs/spec/PROTOCOL.md`. Changing it = protocol type → test → PROTOCOL.md → my review.
- Our SQLite DAG is the source of truth. Claude's JSONL transcripts are a disposable resume cache.
- Ids are SQLite integers; timestamps are unix-ms UTC.
- No hard-coded paths or separators: use `clerse_protocol::{socket_path, data_dir}` and the `directories` crate.
- Parse CLI output defensively: unknown message types are ignored, never fatal.
- Comments say what the code cannot, in 3 lines at most, and never excuse it: `crates/clerse-protocol/tests/comments.rs` checks this and says what to do instead. It also counts the comment lines of each area against a limit that only goes down (`LIMITS`; only the owner raises one) and refuses a comment on a test.

## Hard rules (reasoning: SPEC §10)
- Never read, copy, log, or reuse provider auth tokens or credential files. Always spawn the official `claude`, `codex` or `agy` (Antigravity) binary.
- Scrub child env: remove ANTHROPIC_API_KEY, ANTHROPIC_AUTH_TOKEN, ANTHROPIC_CUSTOM_HEADERS, CLAUDE_CODE_OAUTH_TOKEN, CLAUDE_CODE_USE_*, and for Codex OPENAI_* and CODEX_* (except CODEX_HOME, which the account sets, CODEX_SQLITE_HOME and CODEX_CA_CERTIFICATE), and for `agy` GEMINI_*, GOOGLE_*, ANTIGRAVITY_*, AGY_* (except AGY_CLI_DISABLE_AUTO_UPDATE and AGY_CLI_AUTO_COMPACT_OVERRIDE) and the Google Cloud variables, so the user's own login is used.
- Every tool approval goes through the permission bridge. The only exceptions are a chat's permission modes (ADR 0023): Auto, the default (the CLI's own classifier approves safe actions), and Bypass, only when the user picks it in the UI (`--permission-mode bypassPermissions`, no prompts; with Codex the sandbox `danger-full-access` and approval `never`); Bypass counts only for the CLI it was picked for. Never pass those modes, `--dangerously-skip-permissions`, or auto-allow tools otherwise.
- Do not change a decision in SPEC §4 without adding an entry in `docs/spec/DECISIONS.md` and saying so.
- Real `claude` usage is allowed (owner, 2026-12-07), capped at $50 from the start of the v0.2.0 run (owner, 2026-12-21; marker row in the ledger). Two test tiers:
  - Free tier, on every commit: unit + proptest on pure state, `clerse-fake-claude` fixture replay, tape-driven UI, `dev/scripts/test/e2e.sh` headless screenshots.
  - Real tier, opt-in per batch: `#[ignore]` + `CLERSE_REAL=1`, `dev/scripts/real/`. Haiku by default. Each real test logs `total_cost_usd` to a ledger; stop at $50. Real runs also record new fixtures.
  - Ledger: `docs/status/cost-ledger.csv`. Real tests: the `crates/clerse-daemon/tests/real/` target (`run.rs`: gate, $50 check, reserve row, spend from kept stdout; `client.rs`: `run_daemon`); every real `claude` runs through `dev/scripts/real/claude-capped.sh` (per-process `--max-budget-usd`, process limit). `dev/scripts/real/` follows the same rules (through `dev/scripts/lib/realrun.py`).

## When to loop vs. stay hands-on
- Loop on your own until the check passes for mechanical work: lint/clippy fixes, fixture tests, boilerplate, compile-driven migrations. Show me the final diff, not each attempt.
- Hands-on (small steps, explain, wait for my review) for core design: protocol, event schema, claude driver, permission bridge, anything touching auth or safety.
- Never make a check pass by weakening it: don't delete, skip, or loosen tests, lints, or assertions. If a check seems wrong, stop and tell me.

## Approved autonomous runs
- When the owner has approved a run plan in `docs/plans/` (rules for such runs: `autonomous-runs.md`), its rules replace "How to work with me" and "When to loop vs. stay hands-on" for that run: nothing waits for review. Architecture guardrails and Hard rules still apply.

## Workflow
- Commit on `main`, small commits, one concern each.
- A task is done only when checks pass and it is verified (test, or fake-claude demo).
- The commit message is the record: what changed, how verified. Open questions go to the owner in the reply.

## Learned rules
<!-- Add a rule here whenever an agent makes the same mistake twice. Keep this file under ~80 lines. -->
