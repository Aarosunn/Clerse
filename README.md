<p align="center"><b>Clerse</b><br>An infinite canvas for working with coding agents</p>

<p align="center"><img src="docs/media/app-canvas.png" width="900" alt="Clerse: a chat, two branches, a diff and a permission card on one canvas"></p>
<p align="center"><sub>The Clerse app (Rust + GPUI) on its built-in sample workspace.</sub></p>

Clerse is a local desktop app for coding agents: Claude Code, and Codex beside it. It replaces the single long terminal scroll with a canvas: chats, branches, side questions, plans and diffs sit next to each other as windows. Underneath, a small Rust daemon keeps every conversation in a branchable graph and drives the **official, unmodified `claude` and `codex` CLIs** under your own login.

*Aaron Sun · EECS 498/598 Open Source Innovation and Impact · v0.1.0*

## What it does

A terminal chat with an agent is one long scroll, and a retry or a side question pushes the answer you need further up.

<p align="center"><img src="docs/media/problem.gif" width="800" alt="Hunting for four answers in a terminal scroll, then the same chat laid out as a map"></p>

The clips below come from the design preview, the clickable HTML prototype in [`docs/artifact/`](docs/artifact/) that the app is built from (sped up 1.5 to 3.5×). The screenshot at the top is the real Rust app.

**Tools, plans and diffs as windows.** Tool calls stream live in the chat. The plan and the file being edited open as Views beside the chat. Tool approvals show as a permission card.

<p align="center"><img src="docs/media/turns.gif" width="800" alt="Four chat turns: a reply, tools running, the plan and diff opening as Views, a permission card"></p>

**Side questions that don't derail the chat.** Ask "btw, what does clamp do?" while a turn is running. The answer appears in a side panel, and you can turn it into a real branch later.

<p align="center"><img src="docs/media/btw.gif" width="800" alt="A side question asked and answered while the main chat keeps running"></p>

**Branches side by side.** One prompt starts three attempts in parallel; the passing one is kept.

<p align="center"><img src="docs/media/branches.gif" width="800" alt="Three branches start, ask for permission, run tests; the passing one is kept"></p>

**Other agents.** A chat can run on Codex instead of Claude. The clip shows the design preview, where a Codex branch also draws a picture.

<p align="center"><img src="docs/media/codex.gif" width="800" alt="A Codex branch generating an app icon shown in a View"></p>

## How it works

```mermaid
flowchart LR
  UI["Clerse UI<br/>(GPUI, Rust)"] -- "local socket<br/>(JSON protocol)" --> D["clerse-daemon<br/>(Rust)"]
  D --> DB[("SQLite<br/>conversation graph")]
  D -- "spawns, stream-json" --> C["claude CLI<br/>(official, unmodified)"]
  D -- "spawns, app-server" --> X["codex CLI<br/>(official, unmodified)"]
  X -- "approval requests" --> P
  C -- "tool approval requests" --> P["permission bridge"]
  P -- "card in the UI" --> UI
```

- **The daemon owns the data.** Every message is a node in a graph (DAG) stored in SQLite. A branch is just another child of a message. Claude Code's own transcript files are a disposable resume cache.
- **The UI is replaceable.** It talks to the daemon only through the socket protocol in [`docs/spec/PROTOCOL.md`](docs/spec/PROTOCOL.md).
- **It drives the real CLI.** Clerse runs `claude -p` with stream-json input and output and forks sessions with `--resume … --fork-session`. Codex chats run on `codex app-server`. It is not a new agent or a model wrapper.

Safety rules:

- Your own `claude` and `codex` logins are used. Clerse never reads, copies or logs auth tokens or credential files, and it strips API-key variables from the child process environment.
- Each `claude` process is labelled `CLAUDE_CODE_ENTRYPOINT=clerse` (override: `CLERSE_CLAUDE_ENTRYPOINT`), never `cli`. Plain `claude -p` reports `sdk-cli`, which in our measurement used the 5-hour limit about 2.5x faster than the interactive CLI for the same work. Anthropic has published nothing on this, and it may change.
- Every tool approval goes through the permission bridge, unless you pick the Auto or Bypass mode for a chat yourself. Clerse never passes `--dangerously-skip-permissions`.
- Tests run against `clerse-fake-claude` and `clerse-fake-codex`, which replay recorded CLI output, so the test suite spends no quota.

## Status

v0.1.0 is the first usable version: workspaces with their own canvas, multiple chats, branches, side questions (btw), plans and diffs as Views, the Hub (workspace and chat browser, inbox, search), undo, permission cards and per-chat permission modes.

Known limits:
- Branches of one workspace share one working directory (no git worktrees yet).
- Linux and macOS only.
- Claude Code and Codex are the agents driven today.

Ideas for later (quota scheduling, multiplayer, a recursive harness) are in [`docs/plans/ideas.md`](docs/plans/ideas.md). Nothing there is decided. The benchmarks behind the design (kept processes, forks and trimming against the prompt cache) are in the presentation deck in [`docs/artifact/`](docs/artifact/).

## Build and run

Prerequisites: Rust stable. Linux needs Wayland or X11, Vulkan, and the xkbcommon and fontconfig development libraries (for GPUI). macOS needs the Xcode command line tools.

```sh
cargo build && .target/debug/clerse
```

`clerse` opens the folder it is started in, `clerse <folder>` that one; from your home folder or the app menu it opens the list of your canvases (`clerse --help`). The UI starts `clerse-daemon` beside itself if none is running. With `claude` installed and logged in, that is all.

With [`just`](https://github.com/casey/just) installed, the root `justfile` has short names for all of this: `just run`, `just check`, `just e2e`; `just` alone lists them.

Without spending any quota, using the replay CLI:

```sh
cargo build
CLERSE_CLAUDE_BIN=$PWD/.target/debug/clerse-fake-claude FAKE_CLAUDE_DELAY_MS=20 .target/debug/clerse
```

The environment variable only reaches a daemon that the UI starts. If a daemon is already running, stop it (`pkill -x clerse-daemon`) before switching between fake and real.

Checks: `just check` (tests with [`cargo nextest`](https://nexte.st), doc tests, clippy with and without the `replay` feature, `cargo fmt --check`, gpui's own tests by `dev/scripts/test/gpui.sh`) · `dev/scripts/test/e2e.sh`

## Install on Arch

`dev/packaging/PKGBUILD` builds a pacman package from this checkout (no download). It installs `clerse` and `clerse-daemon` to `/usr/bin`, a menu entry and an icon. You still need your own `claude` CLI, installed and logged in.

```sh
(cd dev/packaging && makepkg -f)                           # about 15 minutes; git ignores the package file
paru -U dev/packaging/clerse-0.1.0-1-x86_64.pkg.tar.zst    # install or update
```

- **After an update** start Clerse again: it replaces the old daemon by itself, and while that one still writes replies it waits for them or restarts it when you press "Restart now". If it could not start, the Hub says why and offers "Try again". Only v0.1.0's daemon has to be stopped by hand: close every Clerse window and run `pkill -x clerse-daemon` (it saves and exits).
- **Copy your data before an update.** Everything lives in `~/.local/share/clerse/` (`canvas.db` plus its `-wal` and `-shm` files; a `clerse.db` there is v0.1.0's, which v0.2.0 neither reads nor removes). A newer Clerse that upgrades the database first copies it to `canvas.db.v<n>.bak` in the same folder (`<n>` is the old schema number; a later copy is `canvas.db.v<n>.2.bak`, then `.3`) and never deletes a copy; an older Clerse refuses the upgraded one and leaves it as it is. For a copy of everything, stop the daemon, then `cp -a ~/.local/share/clerse ~/clerse-data-backup`.
- **Go back to an older version:** stop the daemon, install the older package file with `paru -U`, move the newer data folder aside and copy the backup back to `~/.local/share/clerse`. With only the copies in the folder take the newest, the one with the highest number (`canvas.db.v1.3.bak` before `canvas.db.v1.bak`); the older Clerse names it when it refuses the data. Move `canvas.db`, `canvas.db-wal` and `canvas.db-shm` aside, all three (a leftover `-wal` would be read into the older file), then copy that `.bak` to `canvas.db`.
- **Remove:** `paru -R clerse`. Your data stays until you delete it yourself.

## Repository layout

| Path | What it is |
|---|---|
| `crates/clerse-protocol` | Every IPC message, record and event (serde types), socket and data paths. No I/O. |
| `crates/clerse-daemon` | SQLite store, permission bridge, session pool, socket server, the drivers for `claude` and `codex`, features (btw, chat, plan, context, views, …). Also the stand-in CLIs `clerse-fake-claude`, `clerse-fake-codex` and `clerse-fake-acp`. |
| `crates/clerse-ui` | GPUI client (binary `clerse`), one folder per feature (canvas, chat, btw, views, hub, …). Pure state logic is kept apart from rendering so it can be unit tested. |
| `crates/clerse-ui/theme` | Design tokens, bundled Geist fonts, components, shape painters. |
| `dev/clerse-tape` | Record and replay of the daemon socket, for development. The app links it only with `--features replay` (`just replay <tape>`). |
| `crates/vendor/gpui` | gpui 0.2.2 with a few patches (listed in `crates/vendor/gpui/CLERSE.md`). |
| `docs/artifact/` | The clickable HTML prototype (every screen, the deck, the benchmark data). The design source the app is ported from. |
| `dev/fixtures/` | `claude/` and `codex/`: sanitised recordings of the real CLIs, used by tests. `agy/`: the start of an Antigravity session. `tapes/`: recorded daemon socket sessions that `clerse-tape` replays. |
| `dev/scripts/` | `test/` (`e2e.sh`: end-to-end run against the replay CLI; `rows.sh`, `break.sh`: click-through passes of the real window), `tools/` (`shot.sh` and `measure.sh`: headless screenshots and pixel checks; `perf.sh`, `observe.sh`), `real/` (the real CLI, spends quota: `e2e.sh`, `checks.py`, `cost.py`). Each script's header says how to run it. |
| `dev/packaging/` | Arch package (`PKGBUILD`, desktop entry, icon). |
| `docs/` | [`SPEC.md`](docs/spec/SPEC.md) (decisions, architecture, how the app works), [`PROTOCOL.md`](docs/spec/PROTOCOL.md) (the client contract), [`DECISIONS.md`](docs/spec/DECISIONS.md) (ADRs). |

License: MIT (declared in `Cargo.toml`).
