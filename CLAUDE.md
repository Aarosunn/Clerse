# Clerse — agent rules

Clerse is a desktop control surface for coding agents (Claude Code, Codex). Rust core + React/TS frontend in a thin Tauri 2 shell. Spec and reasoning live in `docs/PRD.md`: read only the section a task needs, before planning it.

## How to work with me
I'm building this to get productive with AI while understanding everything we build (goals: PRD §1). No blind accepting: I need to be able to debug it. So:
- Before non-trivial work, state the approach in 2–3 lines so I can predict and check it.
- Keep each change small enough to review in one sitting.
- After each change: what it does, why this way, and review hotspots (where it could be wrong, what to check).
- Explain at the system level (data flow, ownership, failure modes). Explain language details only when they're a trap.
- When fixing a bug, state the root cause in one line, not just the fix.
- Make routine calls yourself and note them. Only stop for decisions that are hard to reverse.
- Prefer simple, readable code. Don't build for future scope unless a guardrail below requires it.
- When I ask for review practice, don't reveal your findings until I've given mine.

## Commands (set up in Week 1; until then they don't exist)
- Dev (in `ui/`): `bun run tauri dev`
- Rust checks (repo root): `cargo test --workspace` · `cargo clippy --workspace -- -D warnings` · `cargo fmt --check`
- Frontend checks (in `ui/`): `bun run lint` · `bun run typecheck` · `bun run test` (not `bun test`, which skips the package script)
- Regenerate TS types + JSON Schema from Rust (in `ui/`): `bun run gen:types`

## Architecture guardrails (reasoning: PRD §7 D9–D13)
- `crates/clerse-core` must never depend on `tauri` or any UI crate. All logic lives there; `crates/clerse-desktop` (Tauri) is a thin transport shell.
- The frontend reaches the core only through the Client API (commands + event stream). No other path, no in-process shortcuts.
- Every Client API message must be serde-serializable and transport-agnostic.
- Schemas are defined in Rust only. Never hand-edit generated TS types or files in `schema/`.
- IDs are UUIDv7; timestamps are UTC; mutable records have `updated_at`.
- No hard-coded paths, shells, or separators. Use the `directories` crate and the binary resolver in `adapters/resolve.rs`. Code must build and pass tests on Linux, macOS, and Windows.
- Skill-app data lives in the app's own store with a schema, readable without any agent session.

## Hard rules (reasoning: PRD §3)
- Never read, copy, log, or reuse provider auth tokens or credential files. Always spawn the official `claude` / `codex` binaries.
- Scrub child process env: remove ANTHROPIC_API_KEY, ANTHROPIC_AUTH_TOKEN, CLAUDE_CODE_OAUTH_TOKEN, CLAUDE_CODE_USE_* unless the profile sets them.
- Safety settings (permissions, auto-approve, allowed tools, network) are never changeable via agent tools.
- Secrets go in the OS keychain, never in config files.
- Do not change a decision in PRD §7 without writing an ADR in `docs/decisions/` and saying so.
- Use the replay adapter for tests and dev by default; do not burn real quota in tests.

## When to loop vs. stay hands-on (reasoning: PRD §4)
- Loop on your own until the check passes for mechanical work: lint/clippy fixes, getting replay-fixture tests green, boilerplate, type regeneration, compile-driven migrations. Show me the final diff, not each attempt.
- Hands-on (small steps, explain, wait for my review) for core design: event schema, process supervisor, adapter boundaries, Client API, anything touching auth or safety settings.
- Never make a check pass by weakening it: don't delete, skip, or loosen tests, lints, or assertions. If a check seems wrong, stop and tell me.
- Repeated procedures follow a fixed path with me as a required step, e.g. new event kind: Rust type → `bun run gen:types` → normalizer → fixture test → my review.

## Workflow
- For anything beyond a small fix: propose a plan with acceptance criteria first.
- Small commits, one concern each.
- A task is done only when checks pass and it is verified (test, or replay-driven demo).
- Finish with a run record: what changed, how verified, open questions.

## Learned rules
<!-- Add a rule here whenever an agent makes the same mistake twice. Keep this file under ~80 lines. -->
