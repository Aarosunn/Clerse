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

The canvas layer is one module (`views/canvas.rs`) behind `fn canvas(scene, camera) -> impl IntoElement`, so it
can be swapped (SPEC §11.1) without touching scene, model or the other views.

## 2. How the UI maps to the existing protocol

Nothing below needs a protocol change.

| UI thing | Comes from |
|---|---|
| Workspace (one canvas) | `Project` (`project.list`, `project.add`) |
| Thread window | a chain of nodes: starts at a root or at a non-first child, follows the first child (lowest id) to a leaf |
| Window title | first line of the thread's first user prompt, truncated (the daemon has no titles) |
| Tab meta ("4 min ago", "writing") | `created_at` of the last node; `status == streaming` → "writing" |
| Tab dot | pending permission in the thread → waiting; streaming → running; error → word "failed"; else idle |
| Messages | user node → user bubble; assistant node → text + tool lines from `content.tools` |
| Margin attachment icons | `content.tools`: Edit/Write/MultiEdit → diff, Bash → terminal, Read → file |
| Attachment window | built from the tool call's `input` (+ `result`); opens beside the thread; UI-only state |
| Attachment line | assistant message's icon → its attachment window |
| Branch line | the message a thread forked from (its parent node, in another window) → the top of the new window |
| Sections | derived: Main thread (the chain from the first root), Branches (other threads), Changes (open attachments) |
| Full composer | selected window only; Continue = `turn.send` on the thread's last assistant node; Branch = `branch.create` under the selected message, then `turn.send` on the draft |
| Mode tag | `Model.mode` (normal / insert) |
| Model picker | `settings.get/set global/model` (the daemon already reads it) |
| Inline permission card | `control_request` → card in the thread that owns `node_id`; `permission.respond`; countdown from `deadline_ms` |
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
| Slash-command list, model list | `system:init` data the daemon drops today |

## 3. Canvas decision: thin viewport on upstream gpui 0.2.2

Evidence: `docs/spikes/canvas-spike.md`, screenshots beside it, code in `spikes/canvas/` (throwaway, mined for P2).
This confirms ADR 0002. SPEC §7.1 warns against custom canvas maths; the libraries were tried first and each fails a pass criterion:

| Candidate | Result | Deciding evidence |
|---|---|---|
| bezel-canvas 0.2.30 | fail | built on a GPUI fork (`bezel-gpui`): cargo resolves two GPUIs + 36 bezel crates, so a gpui 0.2.2 view cannot be a node; its keymap takes Esc, Enter and the arrows |
| gpui-flow (pacifio) | fail | ported to 0.2.2 (56 lines), then probed: wheel over a node scrolls the body *and* pans; dragging inside the input moves the node; zoom moves positions but never scales content |
| gpui-node-graph | fail | on another GPUI fork; own key bindings. Its `with_rem_size` zoom trick is reused |
| thin viewport | pass | every criterion, proven by a gpui test (wheel, drag, click, type, Esc) plus headless runs; 30 windows pan + zoom at 16.9 ms median with LOD |

What "thin" means, and the rules P2 follows:
- **Zoom** = sizes in rems + one custom element that overrides the rem size for the world subtree (`Window::with_rem_size`). No per-element maths. Rescale scroll offsets on zoom change; round the rem to 0.5 px while animating.
- **Pan** = one px offset on the world container. Each window stops wheel and mouse-down propagation.
- **Windows** = one `Entity` each, own `ScrollHandle`, own text input with its own `FocusHandle`.
- **Keys** = app bindings in key context `"Canvas && !TextInput"`, so letters go to a focused input.
- **Anchors** = tiny `canvas()` probes that record their bounds in prepaint; the line layer is the world's last child, so it reads them in the same frame. The clamp probe sits outside the scroll container.
- **Lines** = `PathBuilder::stroke` with `line_to` + `arc_to`; tab and popout shapes = `PathBuilder::fill` (4x MSAA).
- **Perf** = below ~60% zoom a window body is one painted element (bars, not text); cull off-screen windows.
- **Custom maths is confined to** `layout.rs` and `route.rs` (pure, tested) and the zoom element. Swapping the canvas layer later means replacing `views/canvas.rs` only.

Open after the spike: frame times were measured headless (a proxy; CPU ms is the portable number) and not on the Intel iGPU.

## 4. Milestones and acceptance checks

Every milestone: task cards → implementer → `cargo build`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`, `cargo fmt --check` → `scripts/shot.sh` → fresh Fable reviewer (1–5 + punch list) →
fix, max 3 rounds → commit → `docs/PROGRESS.md`.

| # | Milestone | Model | Target | Acceptance |
|---|---|---|---|---|
| P0.1 | Screenshot harness | lead | — | `scripts/shot.sh x out.png` writes a 1600×1000 PNG headlessly. **Done** |
| P0.2 | `--fixture` + scene model | Sonnet | canvas-1 data | `clerse --fixture canvas-1` renders without a daemon; `Scene::validate` test passes |
| P0.3 | Tapes + replay | Sonnet | — | 4 tapes recorded from the real daemon; player test passes; `clerse --replay <tape>` streams a turn |
| P0.4 | Canvas spike | Opus | — | evidence file; decision in §3 |
| P0.5 | Plan review | Fable | — | reviewer findings addressed |
| P1.1 | `clerse-theme`: tokens, fonts | Sonnet | handoff table | every token from the table, by name; Geist + Geist Mono embedded with OFL text; no hex outside the crate |
| P1.2 | Components + gallery | Sonnet (shapes: Opus) | `--fixture gallery` | Popout, FolderTab/Window (selected, unselected, folded; full, compact composer), Section, Button, Kbd, Chip, ListRow (cursor, marked, current), StatusLine, Toggle, Slider in every state; reviewer ≥ 4 |
| P2.1 | Frame + chrome | Opus | canvas-1 | clay frame, rail, crumb popout, bottom bar popout, minimap, dotted canvas |
| P2.2 | Windows on the viewport | Opus | canvas-1 | pan/zoom, windows with scroll fades, sections, only the selected window has the full composer |
| P2.3 | Lines | Opus | canvas-1, canvas-4 | attachment vs branch lines from measured anchors; one lane per branch; `route` property test: no two branch segments overlap, no branch segment crosses an attachment segment |
| P2.4 | Canvases 2–5 | Sonnet (data) + Opus (stacks, focus dim) | canvas-2…5 | each fixture ≥ 4 |
| P3.1 | `derive::scene(&Model)` + wire views to the model | Opus | — | unit tests: thread chains, fork → branch link, tools → attachments, permission → card |
| P3.2 | Composer + keys end to end | Opus | — | typing, Enter sends, Esc, j/k, f, y/n/a/d on the inline card with countdown, ctrl-n add project |
| P3.3 | §6.1 checklist on the real daemon + claude | lead | — | transcript in PROGRESS.md; daemon restart recovery shown |
| P4 | Reader view | Opus (alignment) + Sonnet | reading-1, reading-2 | side items level with their message, independent scroll, no lines; ≥ 4 |
| P5.1 | Menu home / columns / files / organize | Sonnet | menu-1…4 | real data where §2 has a source, fixtures elsewhere; ≥ 4 |
| P5.2 | Palette, inbox, settings sheet, minimap | Sonnet (palette input: Opus) | misc-5…7 | ≥ 4 |

Gates: P0 → plan reviewed. P1 → gallery ≥ 4. P2 → every canvas fixture ≥ 4. P3 → checklist transcript. P5 only after P3.

## 5. Keys (SPEC §7.3 wins; conflicts with mockups logged here)

| Key | Where | Action | Note |
|---|---|---|---|
| j / k | normal | next / previous node in tree order | selection moves between messages; the window that owns the message is the selected window |
| h / l, arrows | normal | pan | |
| + / - | normal | zoom | |
| f | normal | fork from the selected message (`branch.create`) | new window + branch line |
| Enter | normal → insert | focus the selected window's composer | |
| Enter / Esc | insert | send / back to normal | |
| g g / G | normal | first / last node | |
| y / n / a / d | request pending | allow / deny / always / defer | **Conflict:** mockups label the options 1 / 2 / 3. We show y / a / n keycaps. `d` (defer = deny with a message in v0) has no button in the canvas mockup; it is offered in the inbox detail ("Deny and tell Claude why") |
| : | normal | command palette | **Conflict:** mockup opens it with ctrl k. Both work; `:` is the SPEC key |
| m | normal | minimap show / hide | handoff |
| z | normal | focus stage | canvas-5 bottom bar |
| ctrl-n | normal | add project by path | v0 behaviour, not in SPEC or mockups; kept because §6.1 needs a way to add a project |
| [ / ] | normal | previous / next project | v0 behaviour, kept |
| Menu keys (h l j k space v y p m / i ↵) | menu | per handoff | SPEC has no menu |

## 6. Risks

- **GPUI 0.2.2 has no text input widget and no subtree transform.** The composer and zoom are both our code. Spike covers them first.
- **Line anchors live inside scrolled, text-wrapped content**, so they are only known after layout. Mitigation: record anchor bounds during prepaint, paint the line layer after the windows in the same frame, clamp to the window edge when scrolled out.
- **Folder-tab and fillet shapes** need path fills with anti-aliasing. If gpui paths alias badly, fall back to embedded SVG masks (decision to log).
- **Headless rendering differs from the real compositor** (fonts, GPU). Final P3 check also runs on the live desktop only if the owner is away from it; otherwise headless only (noted in the report).
- **Mockups show data the daemon does not have** (§2 table). Risk of inventing features: fixture-only, listed, never wired with fake protocol.
- **Disk**: ~28 GB free; one extra target dir for spikes, deleted after P0.
- **Mis-approval**: v0 fixed a key-steal bug (a request appearing while typing). The inline card keeps the same `ModalGuard` grace period and insert-mode rule; tests stay.

## 7. Decisions (not specified by the sources)

- D1. Headless screenshots use sway's headless backend + grim instead of Xvfb + `import` (Xvfb is not installed; installing needs root). Same output: 1600×1000 PNG.
- D2. `PLAN.md` / `PROGRESS.md` live in `docs/` beside the v0 files (repo convention in CLAUDE.md).
- D3. Mockup zoom labels ("72%", "100%") are sample data: fixtures draw at camera scale 1.0 and show the label from the scene. Real data shows the real camera zoom, where 100% is the mockups' natural size.
- D4. The replay player is a fake daemon on a socket, not an in-process shortcut, so the UI still reaches data only through the protocol (CLAUDE.md guardrail).
- D5. j/k keep SPEC semantics (nodes), so a message cursor exists inside the selected window. It is drawn as a lighter grey marker, never orange (accent rule).
- D6. UI-only state (parked threads, open attachment windows, minimap hidden) is kept in memory in P2–P3. Persisting it through `settings.set` is possible without a protocol change; deferred until asked.

## 8. Backend changes

None so far.
