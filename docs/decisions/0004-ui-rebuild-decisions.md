# ADR 0004 — UI rebuild from the design handoff: decisions
Date: 2026-11-27 · Status: accepted (B1 pending owner review)

## Context
The UI was rebuilt from `design/HANDOFF.md` (removed 2026-12-08, in git history; its rules now sit in the `clerse-theme` crate doc) and its mockups, which replace the old SPEC §7.2 and §7.5 visually (`git show 338b7a0f:docs/spec/SPEC.md`). Behaviour still comes from the SPEC and the daemon as built. The sources left some things open, and one daemon change was needed for safety. The mapping from UI to protocol is SPEC §7.7; the keys are SPEC §7.3; the canvas choice is ADR 0002.

## Decisions
- D1. Headless screenshots use sway's headless backend + grim instead of Xvfb + `import` (Xvfb is not installed; installing needs root). Same output: 1600×1000 PNG.
- D2. `PROGRESS.md` lives in `docs/` beside the v0 files (repo convention in CLAUDE.md).
- D3. Mockup zoom labels ("72%", "100%") are sample data: fixtures draw at camera scale 1.0 and show the label from the scene. Real data shows the real camera zoom, where 100% is the mockups' natural size.
- D4. The replay player is a fake daemon on a socket, not an in-process shortcut, so the UI still reaches data only through the protocol (CLAUDE.md guardrail).
- D5. j/k keep the old SPEC's semantics (nodes), so a message cursor exists inside the selected window. It is drawn as a lighter grey marker, never orange (accent rule).
- D6. Fork heads are persisted with `settings.set` (scope `project:<id>`, key `ui.fork_heads`), because thread windows cannot be derived correctly without them (old SPEC §7.7). Other UI-only state (parked windows, open attachments, minimap hidden) stays in memory.
- D7. Keys the sources leave open: `o` attachment, `tab` menu, `r` / `c` Reader / Canvas on the canvas too (cut 2026-12-07: Read mode removed).
- D8. "Deny and tell Claude why" is `deny` + `message` (not `defer`), on `N`, in the inbox detail only.
- D9. The model picker edits `global/model` as text and is labelled as global.

## Backend change
- **B1 (2026-11-27, P3.4, safety).** `crates/clerse-daemon/src/claude.rs`: the daemon now spawns claude with
  `--permission-mode manual`. **Why it was required:** the real-claude smoke run wrote a file with no permission
  card. The owner's `~/.claude/settings.json` has `permissions.defaultMode: "auto"`; the spawned `claude` inherits
  it and approves tools itself, so the request never reaches the permission bridge (CLAUDE.md hard rule: every
  tool approval goes through the bridge). Fake-claude tests could not see this. With the flag, the card appears
  (verified by the same smoke run). **Not covered:** tools matched by the user's own `permissions.allow` rules
  are still allowed by claude without asking; those are approvals the user gave. **Owner review pending**
  (claude driver + safety are hands-on areas in CLAUDE.md; done here because it is two lines, tested, and the
  alternative was leaving the bridge bypassed).

## UI layers
Inside `clerse-ui`, three layers, one direction of dependency (views → scene → model):

1. **model** (`state.rs`): pure. `Model::key`, `Model::apply(event)` and `Model::on_response` return `Vec<Call>`.
   No gpui. It owns the keymap, the permission queue, the reconnect logic and which view is shown.
2. **scene** (`scene.rs`, `derive.rs`, `layout.rs`, `route.rs`, `reader.rs` (removed 2026-12-07), `menu_live.rs`): pure. A scene is
   what one screen shows. Two producers: fixtures (mockup sample data, `--fixture <name>`) and derives from the
   live `Model`. `layout` places windows, `route` turns links plus measured anchors into lane-routed polylines.
   All unit-tested without a window.
3. **views** (`views/*.rs`): gpui. They draw a scene with `clerse-theme` components and turn input into
   `Model::key` / `Call`s. No protocol knowledge and no layout maths beyond calling the pure functions.

**Who owns input.** The `Model` owns the mode (normal / insert / request / add-project) and every decision that
leads to a `Call`. Exactly one text input is live at a time: the selected window's full composer (plus modal
fields). It owns editing only (cursor, selection, clipboard, IME through gpui's input handler). Enter hands the
text to `Model::submit(text)`; Esc calls `Model::key("escape")`. Compact reply boxes are not inputs: activating
one selects its window, which then carries the full composer. `ModalGuard` stays in the model, and the view asks
it before forwarding y / n / a / d.

**Streaming.** Events mutate the model immediately; the scene is re-derived at most once per frame. `WinId` is the
thread's head `NodeId`, so window entities survive re-derivation.

## Known limits kept on purpose
- Request keys act only on a card that is on screen, after the grace period, never while typing; a request for
  another project only raises the inbox badge.
- One event subscription per connection: menu rows for other projects show the last `node.list` snapshot,
  refreshed when the menu opens.
- The daemon drops events for a connection whose queue is full; the UI treats `node_updated` as authoritative
  and re-runs `node.list` on reconnect.
- Mockup data the daemon has no source for (old SPEC §7.7) is fixture-only and never wired to invented protocol.

## Addendum (2026-11-29): waiting highlight is solid
The owner changed the "waiting for you" highlight in the preview (L2tcXA8W v9/v10): a solid frame in `#C27A4E`
(`tokens::WAITING`) with no glow and no tab shadow; the waiting pill uses the same colour. Later (v19) the frame got a
border-colour-only pulse, `#D45A46` <-> `#5E2C25` over 1.8 s, on the window border and the tab outline; with motion
off it stays solid `#C27A4E`. This replaces the
run 3 glow (commit 409d155) and removes its deviation from `design/HANDOFF.md` ("avoid soft glowing accents").
