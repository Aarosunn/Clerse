# ADR 0014 — Descriptions on request
Date: 2026-12-08 · Status: accepted (owner ruling, C19d) · Spec: `docs/spec/V010-SPEC.md` "2026-12-07 tour decisions", `docs/artifact/index.html` (`cdesc`, `const MAX = 200`)

## Context
The daemon previously auto-wrote a chat's title and description after its first successful reply (`features::chat::agent_describe`, taking the reply's first sentence). The 2026-12-07 canvas tour decision changed that rule: only the user writes a chat's description unless the user explicitly asks Claude to ("Let Claude write it"). A mechanism is needed for Claude to write a one-sentence description on request without disturbing the main turn's prompt cache or permission model.

## Decision
- **Remove automatic descriptions.** `features::chat::agent_describe` and its turn-end hook in `drivers/claude/turn.rs` are removed. Finishing a turn never writes a description or title on the chat's root node.
- **One-shot aside RPC (`chat.describe`).** Clicking "Let Claude write it" calls `chat.describe {chat_id} -> {description}`.
  - The daemon spawns a one-shot `claude -p` process sharing the btw aside command path (`drivers/claude/command.rs::describe_command`, `features/btw.rs` runner): `--permission-mode manual --permission-prompts none` (no permission bridge; any `control_request` is denied immediately), `--tools ""` (no tools at all), `--no-session-persistence` (no throwaway transcript left on disk), the chat's model, and `--resume <sid> [--resume-session-at <uuid>] --fork-session` over the chat's latest finished assistant session (with a single text-replay retry if the session is gone).
  - Stdin sends a fixed prompt asking for one plain sentence describing what the chat is about, at most 200 characters (`docs/artifact/index.html` `const MAX = 200`).
  - The daemon trims, collapses whitespace, and cuts to at most 200 characters at a word boundary (`…`). On success, it stores the description on the chat's root node with `described_by = agent` (replacing any prior description, since the owner asked Claude to rewrite it) and emits the existing `node_updated` event so other clients update.
  - On an empty or failed answer, the existing description is left unchanged and the RPC returns a typed error (`internal`). A chat with no finished session yet returns `bad_request` ("nothing to describe yet"). A duplicate concurrent call for the same chat (or more than 2 concurrent describes) returns `busy`.
  - Socket dispatch runs `chat.describe` asynchronously so events and other RPCs on the same connection never block while Claude answers.
- **Hidden from btw history, counted in cost.** The one-shot turn is not a user btw: it emits no `aside_*` events and never appears in `aside.list` or `aside.*` lookups. Its `cost_usd` and token `usage` are recorded in `asides` with `status = 'internal'` so `usage.cost` counts it alongside btws with no SQL migration.
- **Main turn `--tools` unchanged.** Neither `claude::command` nor `claude::aside_command` changes its `--tools` allowlist; ADR 0010's cached prompt prefix stays byte-for-byte identical.

## Rejected alternatives
- **A describe tool in the main turn:** adding a custom tool or altering `--tools` changes the prompt prefix and invalidates ADR 0010's prompt cache on every chat turn, and would add tool-surface complexity for a feature only triggered on demand.
- **Automatic description on turn end (`agent_describe`):** contradicted the 2026-12-07 tour decision ("only you write it unless you ask") and produced noisy first-sentence excerpts from replies instead of summarizing the chat.

## Costs and risks
- Because `describe_command` passes `--tools ""` (differing from the chat's `--tools` list), the one-shot describe call does not reuse the chat's cached prompt prefix. This is accepted because it runs only on explicit user request, never automatically, and hard-disables all tools so it can never act on the workspace or prompt for permission.
- No SPEC §4 decision changes: main turns keep the exact ADR 0010 allowlist and permission bridge; describe turns have zero tools and zero approvals.
