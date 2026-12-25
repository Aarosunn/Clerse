# Clerse — agent rules

Clerse is a canvas for coding agents: a local Rust daemon owns a branchable conversation DAG in SQLite and drives the official CLIs (`claude -p`, `codex app-server`, `agy acp`); a GPUI client draws it.

Read only what the task needs:
- `docs/spec/`: `SPEC.md` (decisions §4, how it works §7), `PROTOCOL.md`, `DRIVERS.md`, `DECISIONS.md`
- `docs/DEVELOPING.md`: what each crate holds
- `docs/status/v030-list.md`: to-do list and open owner decisions
- `docs/status/live-progress.md`: side-chat queue, open items only

## Traps
- `docs/artifact/versions/before/` is frozen: never edit. App tests and map demos read `versions/ux/`.
- New design iteration: copy a version folder, rename its localStorage keys, add one line to `VERSIONS` in `switcher.js`. No artifact folder loads files from another.
- In code comments `menu.js` / `menu.css` mean `versions/v0/`; `ux-menu.*` means `versions/ux/`.
- `genui-engine.js` is built by `dev/genui/web/build.sh`. `dev/genui` is a proof of concept the app doesn't use.
- Never hand-edit `dev/fixtures/`: re-record (each folder's `README.md`).
- `cargo run -p clerse-ui` doesn't build the daemon.
- `crates/vendor/{gpui,taffy}` are patched; reasons in their `CLERSE.md`.
- Design rules: doc comment in `crates/clerse-ui/theme/src/lib.rs`.
- Scripts live in `dev/scripts/`; each header says how to run it. `real/` spends quota.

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
- `just` lists them. `just check` runs every check (see Testing).
- App: `cargo build && .target/debug/clerse`. Without quota: `just fake`.
- Env overrides: `CLERSE_SOCKET`, `CLERSE_DATA_DIR`, `CLERSE_CLAUDE_BIN`, `CLERSE_CODEX_BIN`, `CLERSE_AGY_BIN` (`none` = off), `CLERSE_TRANSCRIPTS_DIR`.

## Testing
- Test only what you changed, once: `cargo nextest run -p <crate> <part of the test's name>` and `cargo clippy -p <crate> --all-targets -- -D warnings`. `dev/scripts/test/e2e.sh` only if a flow it drives changed.
- `just check` is rare: before a release, or for a change that reaches everything (protocol, migrations, permission bridge, toolchain, dependencies). Never as a baseline before a change, never again after a pass.
- Run checks in the background, and say what you did not test.
- Never make a check pass by weakening it: don't delete, skip, or loosen tests, lints, or assertions. If a check seems wrong, stop and tell me.

## Architecture guardrails (reasoning: SPEC §2, §5)
- The daemon never depends on a UI crate. The UI reaches the daemon only through the socket protocol — no in-process shortcuts.
- Every protocol message lives in `clerse-protocol`, is serde-serializable, and is documented in `docs/spec/PROTOCOL.md`. Changing it = protocol type → test → PROTOCOL.md → my review.
- Our SQLite DAG is the source of truth. Claude's JSONL transcripts are a disposable resume cache.
- Ids are SQLite integers; timestamps are unix-ms UTC.
- No hard-coded paths or separators: use `clerse_protocol::{socket_path, data_dir}` and the `directories` crate.
- Parse CLI output defensively: unknown message types are ignored, never fatal.
- Comments say what the code cannot, in 3 lines at most, and never excuse it (`crates/clerse-protocol/tests/comments.rs`; only the owner raises a limit).

## Hard rules (reasoning: SPEC §10)
- Never read, copy, log, or reuse provider auth tokens or credential files. Always spawn the official `claude`, `codex` or `agy` (Antigravity) binary.
- Scrub child env: remove ANTHROPIC_API_KEY, ANTHROPIC_AUTH_TOKEN, ANTHROPIC_CUSTOM_HEADERS, CLAUDE_CODE_OAUTH_TOKEN, CLAUDE_CODE_USE_*, and for Codex OPENAI_* and CODEX_* (except CODEX_HOME, which the account sets, CODEX_SQLITE_HOME and CODEX_CA_CERTIFICATE), and for `agy` GEMINI_*, GOOGLE_*, ANTIGRAVITY_*, AGY_* (except AGY_CLI_DISABLE_AUTO_UPDATE and AGY_CLI_AUTO_COMPACT_OVERRIDE) and the Google Cloud variables, so the user's own login is used.
- Every tool approval goes through the permission bridge. The only exceptions are a chat's permission modes (ADR 0023): Auto, the default (the CLI's own classifier approves safe actions), and Bypass, only when the user picks it in the UI (`--permission-mode bypassPermissions`, no prompts; with Codex the sandbox `danger-full-access` and approval `never`); Bypass counts only for the CLI it was picked for. Never pass those modes, `--dangerously-skip-permissions`, or auto-allow tools otherwise.
- Do not change a decision in SPEC §4 without adding an entry in `docs/spec/DECISIONS.md` and saying so.
- Real `claude` usage is allowed (owner, 2026-12-07), capped at $50 from the start of the v0.2.0 run (owner, 2026-12-21; marker row in the ledger). Two test tiers:
  - Free tier: unit + proptest on pure state, `clerse-fake-claude` fixture replay, tape-driven UI, `dev/scripts/test/e2e.sh` headless screenshots.
  - Real tier, opt-in per batch: `#[ignore]` + `CLERSE_REAL=1`, `dev/scripts/real/`. Haiku by default. Each real test logs `total_cost_usd` to a ledger; stop at $50. Real runs also record new fixtures.
  - Ledger: `docs/status/cost-ledger.csv`. Real tests: the `crates/clerse-daemon/tests/real/` target (`run.rs`: gate, $50 check, reserve row, spend from kept stdout; `client.rs`: `run_daemon`); every real `claude` runs through `dev/scripts/real/claude-capped.sh` (per-process `--max-budget-usd`, process limit). `dev/scripts/real/` follows the same rules (through `dev/scripts/lib/realrun.py`).

## When to loop vs. stay hands-on
- Loop on your own until the check passes for mechanical work: lint/clippy fixes, fixture tests, boilerplate, compile-driven migrations. Show me the final diff, not each attempt.
- Hands-on (small steps, explain, wait for my review) for core design: protocol, event schema, claude driver, permission bridge, anything touching auth or safety.

## Approved autonomous runs
- When the owner has approved a run plan in `docs/plans/` (rules for such runs: `autonomous-runs.md`), its rules replace "How to work with me" and "When to loop vs. stay hands-on" for that run: nothing waits for review. Architecture guardrails and Hard rules still apply.

## Workflow
- Commit on `main`, small commits, one concern each.
- A task is done when the tests for its change pass, or a fake-claude demo shows it.
- The commit message is the record: what changed, how verified. Open questions go to the owner in the reply.
- A mechanical mistake made twice becomes a check, not a new line here.
