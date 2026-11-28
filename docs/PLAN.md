# Clerse UI rebuild — plan

Branch `ui/handoff-impl`. Lead: Fable. This file and `docs/PROGRESS.md` are the run's memory.

Sources: behaviour = `docs/SPEC.md` + the daemon as built (`docs/PROTOCOL.md`, `crates/clerse-protocol`).
Visuals = `design/HANDOFF.md` + the 14 PNGs in `design/`. The handoff replaces SPEC §7.2 and §7.5.

## 1. Crate layout

| Crate | Holds | Depends on |
|---|---|---|
| `clerse-protocol` (exists) | IPC types, socket/data paths | serde |
| `clerse-daemon` (exists) | store, claude driver, permissions, ipc | protocol, tokio, rusqlite |
| `clerse-tape` (new, P0) | record/replay of the daemon socket (dev tool + lib) | protocol |
| `clerse-theme` (new, P1) | tokens, bundled Geist + Geist Mono, components, shape painters | gpui |
| `clerse-ui` (rewritten view, kept model) | lib + bin `clerse` | protocol, theme, tape, gpui |

Inside `clerse-ui`, three layers, one direction of dependency (views → scene → model):

1. **model** (`state.rs`, kept from v0): pure. `Model::key`, `Model::apply(event)`, `Model::on_response` return
   `Vec<Call>`. No gpui. It already implements the SPEC keymap, the permission queue and the reconnect logic,
   with 41 tests. It grows; it is not rewritten.
2. **scene** (`scene.rs`, `derive.rs`, `layout.rs`, `route.rs`): pure. A `Scene` is what one screen shows:
   crumb, sections, windows (folder-tab threads, diffs, terminals), links. Two producers: `fixtures::load(name)`
   (mockup sample data) and `derive::scene(&Model)` (real data). `layout` places sections and windows;
   `route` turns links plus measured anchors into boxy lane-routed polylines. All unit-tested without a window.
3. **views** (`views/*.rs`): gpui. They draw a `Scene` with `clerse-theme` components and translate input into
   `Model::key` / `Call`s. No protocol knowledge and no layout maths beyond calling the pure functions.

**Who owns input.** The `Model` owns the mode (normal / insert / request / add-project) and every decision that
leads to a `Call`. Exactly one text-input entity is live at a time: the selected window's full composer (plus the
add-project and palette fields, which are modal). It owns editing only (cursor, selection, clipboard, IME through
gpui's input handler). On Enter the view hands the text to `Model::submit(text)`; Esc calls `Model::key("escape")`.
Compact reply boxes are not inputs: activating one selects its window, which then carries the full composer.
`Model.prompt` stops being edited key by key; its tests move to `submit`. `ModalGuard` stays in the model, and
the view asks it before forwarding y/n/a/d.

**Streaming.** Deltas are coalesced: events mutate the model immediately, and the scene is re-derived at most
once per frame. `WinId` = the thread's head `NodeId`, so window entities survive re-derivation; only windows
whose content changed are notified.

The canvas layer is one module (`views/canvas.rs`) behind `fn canvas(scene, camera) -> impl IntoElement`, so it
can be swapped (SPEC §11.1) without touching scene, model or the other views.

## 2. How the UI maps to the existing protocol

Nothing below needs a protocol change.

| UI thing | Comes from |
|---|---|
| Workspace (one canvas) | `Project` (`project.list`, `project.add`) |
| Thread window | a chain of nodes from a **head** to a leaf. Heads: every root, every fork head (below), and any child that is neither a fork head nor its parent's lowest-id non-fork child. A chain continues through the lowest-id child that is not a fork head |
| Fork heads | the node ids `branch.create` returned for `f`, stored per project with `settings.set` (scope `project:<id>`, key `ui.fork_heads`; existing verb, free-form keys). Needed because a draft made by `f` on a leaf is that node's only child and would otherwise read as a continuation; and a later Continue adds a higher-id child that would read as the branch. Forks made by another client fall back to the lowest-id rule |
| Window title | first line of the thread's first user prompt, truncated (the daemon has no titles) |
| Tab meta ("4 min ago", "writing") | `created_at` of the last node; `status == streaming` → "writing" |
| Tab dot | pending permission in the thread → waiting; streaming → running; error → word "failed"; else idle |
| Messages | user node → user bubble; assistant node → text + tool lines from `content.tools` |
| Margin attachment icons | `content.tools`: Edit/Write/MultiEdit → diff, Bash → terminal, Read → file |
| Attachment window | built from the tool call's `input` (+ `result`); opens beside the thread; UI-only state |
| Attachment line | assistant message's icon → its attachment window |
| Branch line | the message a thread forked from (its parent node, in another window) → the top of the new window |
| Sections | derived: Main thread (the chain from the first root), Branches (other threads), Changes (open attachments) |
| Full composer | selected window only. Continue = `turn.send` on the thread's last assistant node, or on the draft itself when the thread ends in a draft. Branch = `branch.create` under the selected assistant message, then `turn.send` on the draft. Branching from a user message is not offered: the daemon would chain user→user and lose resume, so `f` on a user message forks from its parent reply (v0 `send_target` rule kept). Empty project: `branch.create` with no parent, then send (v0 `queued_prompt` kept) |
| Busy | one turn runs at a time, daemon-wide. A send while busy gets `busy`; the text goes back into the composer and the status line says so (v0 `on_send_failed` kept) |
| Cancel | `ctrl-c` → `turn.cancel` (v0) |
| AskUserQuestion | a `control_request` with `tool_name == "AskUserQuestion"`: same inline card, options listed, j/k + Enter choose (v0 logic kept); answered with `allow` + `updated_input.answers` |
| Mode tag | `Model.mode` (normal / insert) |
| Model picker | `settings.get/set global/model` (the daemon already reads it) |
| Inline permission card | `control_request` → card in the thread that owns `node_id`; `permission.respond`; countdown from `deadline_ms`. Options: Allow once (`allow`), Always allow *tool* (`allow_always`: the whole tool, this project, until the daemon restarts — labelled with the tool name, e.g. "Always allow Bash", never a command name as in the mockup's "clippy"), Deny (`deny`) |
| Which request the keys answer | only a card that is on screen: a request for the current project selects its thread window and enters request mode (after the `ModalGuard` grace period; never while typing). Requests for other projects only raise the inbox badge; they are answered after switching project, or in the inbox (P5). y/n/a/d do nothing in the menu, palette or settings |
| Inbox badge | count of pending requests (`events.subscribe` returns all projects') |
| Daemon indicator | socket connected or not |
| Reader view | same scene, one thread as a column, attachments in side columns |
| Menu: workspaces table | `project.list` + one `node.list` per project (thread counts, last active, status) |
| Menu: thread tree, preview | `node.list` |
| Menu: files of a workspace | tool calls across the project's nodes |
| Permission inbox: pending | `events.subscribe` result + `control_request` events |

### Missing from the backend (fixture-backed where a screen shows it; no protocol invented)

| Screen element | Verb or field it would need |
|---|---|
| Context items (PDF, file tree, notes, "btw" side chats) | `context.list/add`, a notes store, side-thread flag on nodes |
| Parked threads, sections, window positions | none strictly: UI state can live in `settings.set` (free-form scope/key). Decision D6 |
| Thread titles and "merged / done / idle" states | `node.rename` or a `title`/`state` field |
| Context meter (11.8k) | `usage` is on the live `result` event only; not persisted on the node. Shown after a turn, hidden after restart |
| Collections, Starred, Archive, Trash, Recent | `collection.*`, flags on `Project` |
| Agent column (Claude Code / Codex CLI) | a provider field (SPEC §9.4, Phase 2); we show "Claude Code" for all |
| Live-session chip ("4 live"), Running across workspaces | the daemon runs one turn at a time; cross-project events are permission-only |
| Decision history, per-tool timeouts, allow rules | `permission.history`, `permission.rules.*`; settings keys exist only for `permission_timeout_secs` and `model` |
| Slash-command list, model list | `system:init` data the daemon drops today. The model picker shows the current `global/model` value and edits it as text; the setting is global, not per branch as the palette mockup words it |
| "Deny and tell Claude why" | exists: `permission.respond` `deny` + `message`. Built in the inbox detail (P5) |
| Composer `+` (attach), rail New and Search, bottom-bar Section and Tidy | no backend and no behaviour in the SPEC. Drawn as in the mockups; Tidy re-runs the auto layout; the others are inert and listed here |
| Window `–` and `⤢` | UI state only: fold to tab (park) and focus stage |
| Branch names ("main", "per-tool") | none in the daemon. "main" for the first root's chain, else the thread title |
| Several threads "writing" at once | one turn at a time in the daemon; fixture-only |
| Terminal footer (exit code, duration, Rerun) | `ToolCall.result` is text only. Footer shows what is known (error or ok); Rerun is fixture-only |
| Tool position inside the reply text | tools are a list beside the text, not interleaved. Tool lines are drawn after the text |
| Diff line numbers | Edit input has old/new strings, no line numbers. Real diffs number from 1; fixture diffs use the mockup's |
| Settings sheet: toggles, timeout action, per-tool timeouts, allow rules, "settings.toml" footer | only `global/permission_timeout_secs` (daemon clamps 1–86400, not the mockup's 10–120) and `global/model` exist. Those two are live; the rest is fixture-only. `global/claude_bin` exists and is never shown or editable |
| Abandoned drafts | no `node.delete`; an unsent fork leaves an empty draft window that can be parked |

## 3. Canvas decision: thin viewport on upstream gpui 0.2.2

Evidence: `docs/spikes/canvas-spike.md`, screenshots beside it, code in `spikes/canvas/` (throwaway, mined for P2).
This confirms ADR 0002. SPEC §7.1 warns against custom canvas maths; the libraries were tried first and each fails a pass criterion:

| Candidate | Result | Deciding evidence |
|---|---|---|
| bezel-canvas 0.2.30 | fail | built on a GPUI fork (`bezel-gpui`): cargo resolves two GPUIs + 36 bezel crates, so a gpui 0.2.2 view cannot be a node; its keymap takes Esc, Enter and the arrows |
| gpui-flow (pacifio) | fail | ported to 0.2.2 (56 lines), then probed: wheel over a node scrolls the body *and* pans; dragging inside the input moves the node; zoom moves positions but never scales content |
| gpui-node-graph | fail | on another GPUI fork; own key bindings. Its `with_rem_size` zoom trick is reused |
| thin viewport | pass | every spike criterion (interactive node, independent scroll, typing, keys, zoom, fps), proven by a gpui test (wheel, drag, click, type, Esc) plus headless runs; 30 windows pan + zoom at 16.9 ms median with LOD. Not built in the spike: lane routing, culling |

What "thin" means, and the rules P2 follows:
- **Zoom** = sizes in rems + one custom element that overrides the rem size for the world subtree (`Window::with_rem_size`). No per-element maths. Rescale scroll offsets on zoom change; round the rem to 0.5 px while animating.
- **Pan** = one px offset on the world container. Each window stops wheel and mouse-down propagation.
- **Windows** = one `Entity` each, own `ScrollHandle`, own text input with its own `FocusHandle`.
- **Keys** = app bindings in key context `"Canvas && !TextInput"`, so letters go to a focused input.
- **Anchors** = tiny `canvas()` probes that record their bounds in prepaint; the line layer is the world's last child, so it reads them in the same frame. The clamp probe sits outside the scroll container.
- **Lines** = `PathBuilder::stroke` with `line_to` + `arc_to`; tab and popout shapes = `PathBuilder::fill` (4x MSAA).
- **Perf** = below ~60% zoom a window body is one painted element (bars, not text); cull off-screen windows.
- **Anchor fallback** = a culled or LOD window has no probes. Its links then use the layout rect: the source point is the window edge at the message's last measured offset, else the edge's vertical middle; the target is always the window's layout rect. No link disappears because an end is off screen.
- **Lines never cross windows.** `route` runs lines in the gutters between window columns; the test checks every segment against every window rect except the two it joins.
- **Custom maths is confined to** `layout.rs` and `route.rs` (pure, tested) and the zoom element. Swapping the canvas layer later means replacing `views/canvas.rs` only.

Open after the spike: frame times were measured headless (a proxy; CPU ms is the portable number) and not on the Intel iGPU.

## 4. Milestones and acceptance checks

Every milestone: task cards → implementer → `cargo build`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`, `cargo fmt --check` → `scripts/shot.sh` → fresh Fable reviewer (1–5 + punch list) →
fix, **max 2 review rounds** (owner, 2026-11-27; was 3) → commit → `docs/PROGRESS.md`.
After round 2: at 4 or more, move on; at 3, log what blocks a 4 and move on; below 3, write BLOCKED.

A rating is the reviewer's judgement, so every visual gate also has **measured checks** the lead runs on the
screenshot with ImageMagick (`scripts/measure.sh`, added in P1): sampled pixel colours equal the token hex at
known points (frame, canvas, window body, selected tab, section fill over canvas); the frame is 18 px thick and
the rail 72 px wide (±1); `#8A4A3B` pixels occur inside one connected region only (the selected thing);
line strokes are 2.5 px `#8C8985` and 1.75 px `#86503F` (±0.5 px at 2×).

| # | Milestone | Model | Target | Acceptance |
|---|---|---|---|---|
| P0.1 | Screenshot harness | lead | — | `scripts/shot.sh x out.png` writes a 1600×1000 PNG headlessly. **Done** |
| P0.2 | `--fixture` + scene model | Sonnet | canvas-1 data | `clerse --fixture canvas-1` renders without a daemon; `Scene::validate` test passes. **Done** |
| P0.3 | Tapes + replay | Sonnet | — | 4 tapes recorded from the real daemon; player test passes; `clerse --replay <tape>` streams a turn. **Done** |
| P0.4 | Canvas spike | Opus | — | evidence file; decision in §3. **Done** |
| P0.5 | Plan review | Fable | — | reviewer findings addressed. **Done** (12 findings, all folded in) |
| P1.1 | `clerse-theme`: tokens, fonts | Sonnet | handoff table | every token from the table, by name; Geist + Geist Mono embedded with OFL text; test: no colour literal outside `clerse-theme` (grep test over `crates/clerse-ui/src`) |
| P1.2 | Shape painters | Opus | — | folder tab with curved slant, popout with concave fillets, boxy stroke with rounded corners: one painter each, parameterised, used by the components |
| P1.3 | Components + gallery | Sonnet | `--fixture gallery` | Popout, FolderTab/Window (selected, unselected, folded; full, compact composer), Section, Button, Kbd, Chip, ListRow (cursor, marked, current), StatusLine, Toggle, Slider in every state; measured checks pass; reviewer ≥ 4 |
| P2.1 | Frame + chrome | Opus | canvas-1 | clay frame, rail, crumb popout, bottom bar popout, minimap (drawn from scene rects; `m` hides it), dotted canvas |
| P2.2 | Windows on the viewport | Opus | canvas-1 | pan/zoom, windows with scroll fades, sections, folded windows, only the selected window has the full composer (test on the scene + visible in the shot) |
| P2.3 | Lines | Opus | canvas-1, canvas-4 | attachment vs branch lines from measured anchors with the layout fallback; one lane per branch. Property test over `route(layout(scene))` for generated trees (≤ 40 threads, random forks and attachments): no two branch segments overlap, no branch segment crosses an attachment segment, no segment crosses a window it does not join |
| P2.4 | Attachments open | Opus | canvas-1 | `o` on a message with a margin icon opens its attachment window beside the thread with an attachment line; `o` again closes it; stacked same-kind windows show offset tabs (canvas-2) |
| P2.5 | Canvases 2–5 | Sonnet (data) + Opus (stacks, lanes layout, focus dim) | canvas-2…5 | each fixture: measured checks pass and reviewer ≥ 4 |
| P3.1 | `derive::scene(&Model)` | Opus | — | unit tests: chains and heads; **fork at a leaf, then Continue on the parent** keeps the fork as its own window and the continuation in the parent's window; fork → branch link; tools → attachments; request → card in the owning thread; AskUserQuestion card |
| P3.2 | Views wired to the model; composer; keys | Opus | — | typing, Enter sends, Esc, j/k, f, y/n/a/d on the visible card with countdown, ctrl-n, ctrl-c; request for another project does not take the keys (test); the v0 key-steal tests still pass |
| P3.3 | Streaming cost | Opus | — | a long-stream tape (≥ 300 deltas) replayed at 4× with 10 windows: one derive per frame, median CPU per frame recorded in PROGRESS.md and under 16 ms headless, or the gap is logged |
| P3.4 | §6.1 checklist | lead | — | scripted end to end against the real daemon with `clerse-fake-claude` (repeatable, no quota), then **one** real-claude smoke run on haiku, capped at 3 turns; transcript and screenshots in PROGRESS.md; daemon restart recovery shown |
| P4 | Reader view | Opus (alignment) + Sonnet | reading-1, reading-2 | side items level with their message and stacked when they would overlap (pure function + test), independent scroll with a thumb, no lines; ≥ 4 |
| P5.1 | Menu home / columns / files / organize | Sonnet | menu-1…4 | real data where §2 has a source, fixtures elsewhere; no frame or folder shapes in the menu; ≥ 4 |
| P5.2 | Palette, inbox, settings sheet | Sonnet (palette input: Opus) | misc-5…7 | palette lists only commands that exist; inbox answers real pending requests incl. deny-with-message; settings edits the two live keys; ≥ 4 |

**Run scope (owner, 2026-11-27, latest):** the whole plan, P0 through P5, in this run (the stop-after-P3.3 instruction was withdrawn again).

Gates: P0 → plan reviewed. P1 → gallery ≥ 4. P2 → every canvas fixture ≥ 4. P3 → checklist transcript. P5 only after P3.

### SPEC §6.1 against the new layout

| §6.1 item | How it is met now |
|---|---|
| 1–5 daemon items | unchanged (daemon tests + the P3.4 run) |
| 6 "the UI shows a modal; y allows; n denies" | the handoff replaces the modal with the inline request card in the thread; same keys, same `ModalGuard` |
| 7 "left sidebar (projects + tree), center canvas (nodes + edges), bottom input, permission modal overlay" | §7.2 is replaced by the handoff: projects → the menu (P5) and `[` / `]` until then; tree → windows + branch lines; bottom input → the selected window's composer; modal → inline card |
| 8 keyboard only | §5 below |

## 5. Keys

SPEC §7.3 wins. Every key hint visible in a mockup is listed, with what we do about it.

| Key | Where | Action | Source / conflict |
|---|---|---|---|
| j / k | canvas, normal | next / previous node in tree order | SPEC. The window owning the node is the selected window |
| h / l, arrows | canvas | pan | SPEC |
| + / - / 0 | canvas | zoom in / out / reset | SPEC; `0` is v0 |
| f | canvas | fork from the selected message (`branch.create`) | SPEC. **Conflict:** palette mockup shows `ctrl b` for "Branch from this message"; we show `f` there |
| Enter / i | canvas | focus the selected window's composer | SPEC; `i` is v0 |
| Enter / Esc | insert | send / back to normal | SPEC |
| g g / G | canvas | first / last node | SPEC. **Conflict:** palette mockup shows `g b` for "Open branch map": not bound (it would shadow `g g`'s prefix handling; the action stays palette-only) |
| y / n / a / d | visible request card | allow / deny / always / defer | SPEC. **Conflict:** mockups label options 1 / 2 / 3 (and 4 in the inbox). We show y / a / n keycaps. `d` (defer; v0 = deny with a fixed message) works but has no button, as in the mockup |
| : and ctrl-k | canvas, menu | command palette | SPEC has `:`; mockups show `ctrl k`. Both open it |
| / | composer, empty | the mockup says "press / for commands". Typed text beginning with `/` is sent to claude unchanged (slash commands pass through). No command list exists (daemon drops it); listed in §2 |
| ctrl-c | canvas | cancel the running turn | v0 |
| ctrl-n | canvas, menu | add project by path | v0; §6.1 needs it. Not in the mockups |
| [ / ] | canvas | previous / next project | v0; in neither source. Kept until the menu (P5) replaces it, then removed |
| ? | canvas | key help | v0; in neither source. Kept as a plain overlay |
| m | canvas | minimap show / hide | handoff |
| z | canvas | focus stage on / off | canvas-5 bottom bar |
| o | canvas | open / close the selected message's attachment | **Decision** (D7): handoff says margin icons open attachment windows, no key shown; `o` matches menu-3's "o show in thread" family |
| p | canvas | park / unpark the selected window (fold to its tab) | palette mockup ("Park branch … p") |
| r / c | canvas, menu | Reader / Canvas | menu mockups ("c Canvas", "r Reader"). Used for the rail switch too |
| tab | canvas | open the menu (and back) | **Decision** (D7): no key in the sources for leaving the canvas |
| ctrl-m | palette | "Switch model for this branch" | mockup hint; opens the model field (global setting, see §2) |
| a | palette | "Browse files and attach" | mockup hint; no backend: listed as inert in §2, not bound, so it cannot collide with allow-always |
| tab (in palette) | palette | "more options" | mockup hint; inert, not bound |
| h l j k, space, v, y, p, m, /, i, ↵ | menu | out/in, move, mark, range, yank, paste, move, filter, details, open | handoff. Menu `y` / `p` / `m` are menu-only; request keys never act in the menu (§2) |
| 1 2 3 4 | inbox | **Conflict:** mockup decides with digits. We use y / a / n, and `N` for "Deny and tell Claude why" (D8) |
| j k, h l, esc | settings sheet | move, change, close | misc-7 |

## 6. Risks

- **GPUI 0.2.2 has no text input widget and no subtree transform.** Both are our code; both were proven in the spike.
- **Line anchors live inside scrolled, text-wrapped content**, so they are only known after layout. Probes + same-frame line layer + layout fallback (§3).
- **Lanes are not built yet** (spike open question). `route` is pure and property-tested before any view uses it.
- **Streaming cost.** gpui rebuilds the element tree each frame; a full frame with 30 windows cost 12 ms CPU in the spike and `AnyView::cached` was not measured. P3.3 measures it; mitigations are coalescing, stable window entities, LOD and culling.
- **Mis-approval.** v0 fixed a key-steal bug (a request appearing while typing). Request keys only act on a visible card, after the grace period, never in insert mode; the v0 tests stay and one is added for cross-project requests.
- **Slow clients drop events**: the daemon drops events for a connection whose queue is full (`ipc.rs`). The UI treats `node_updated` as authoritative and re-runs `node.list` on reconnect (v0 behaviour kept).
- **Stale state for projects we are not subscribed to** (one subscription per connection): menu rows for other projects show the last `node.list` snapshot, refreshed when the menu opens.
- **No IME composition test** (HUMAN.md gap). The input goes through gpui's `EntityInputHandler`, so composition should work; unverified headless.
- **Folder-tab and fillet shapes** rely on gpui path fills (4× MSAA on Linux; an amdgpu/radv bug is noted in gpui). Fallback: embedded SVG.
- **Headless rendering differs from the real compositor** (fonts, GPU). Reported as such; nothing is opened on the owner's desktop.
- **Mockups show data the daemon does not have** (§2). Fixture-only, listed, never wired with fake protocol.
- **Quota.** Tests and gates use `clerse-fake-claude` and tapes. Real claude: one capped smoke run in P3.4.
- **Disk**: ~28 GB free; the spike's target dir is deleted.

## 7. Decisions (not specified by the sources)

- D1. Headless screenshots use sway's headless backend + grim instead of Xvfb + `import` (Xvfb is not installed; installing needs root). Same output: 1600×1000 PNG.
- D2. `PLAN.md` / `PROGRESS.md` live in `docs/` beside the v0 files (repo convention in CLAUDE.md).
- D3. Mockup zoom labels ("72%", "100%") are sample data: fixtures draw at camera scale 1.0 and show the label from the scene. Real data shows the real camera zoom, where 100% is the mockups' natural size.
- D4. The replay player is a fake daemon on a socket, not an in-process shortcut, so the UI still reaches data only through the protocol (CLAUDE.md guardrail).
- D5. j/k keep SPEC semantics (nodes), so a message cursor exists inside the selected window. It is drawn as a lighter grey marker, never orange (accent rule).
- D6. Fork heads are persisted with `settings.set` (scope `project:<id>`, key `ui.fork_heads`), because thread windows cannot be derived correctly without them (§2). Other UI-only state (parked windows, open attachments, minimap hidden) stays in memory.
- D7. Keys the sources leave open: `o` attachment, `tab` menu, `r` / `c` Reader / Canvas on the canvas too.
- D8. "Deny and tell Claude why" is `deny` + `message` (not `defer`), on `N`, in the inbox detail only.
- D9. The model picker edits `global/model` as text and is labelled as global.

## 8. Backend changes

- **B1 (2026-11-27, P3.4, safety).** `crates/clerse-daemon/src/claude.rs`: the daemon now spawns claude with
  `--permission-mode manual`. **Why it was required:** the real-claude smoke run wrote a file with no permission
  card. The owner's `~/.claude/settings.json` has `permissions.defaultMode: "auto"`; the spawned `claude` inherits
  it and approves tools itself, so the request never reaches the permission bridge (CLAUDE.md hard rule: every
  tool approval goes through the bridge). Fake-claude tests could not see this. With the flag, the card appears
  (verified by the same smoke run). **Not covered:** tools matched by the user's own `permissions.allow` rules
  are still allowed by claude without asking; those are approvals the user gave. **Owner: please review**
  (claude driver + safety are hands-on areas in CLAUDE.md; done here because it is two lines, tested, and the
  alternative was leaving the bridge bypassed).
