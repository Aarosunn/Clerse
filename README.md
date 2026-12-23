<p align="center"><b>Clerse</b><br>An infinite canvas for working with coding agents</p>

<p align="center"><img src="docs/media/app-canvas.png" width="900" alt="Clerse: a chat with a permission card, two branches of it and a diff in a Views window, all on one canvas"></p>
<p align="center"><sub>The Clerse app (Rust + GPUI): a chat that asks before it runs a command, two branches of it, and a diff beside them.</sub></p>

Clerse is a local desktop app for coding agents: Claude Code, Codex and, basics only, Antigravity (Gemini). It replaces the single long terminal scroll with a canvas: chats, branches, side questions, plans and diffs sit next to each other as windows. Underneath, a small Rust daemon keeps every conversation in a branchable graph and drives the **official, unmodified `claude`, `codex` and `agy` CLIs** under your own login.

*Aaron Sun · EECS 498/598 Open Source Innovation and Impact · v0.2.0*

## What it does

A terminal chat with an agent is one long scroll, and a retry or a side question pushes the answer you need further up.

<p align="center"><img src="docs/media/problem.gif" width="800" alt="Hunting for four answers in a terminal scroll, then the same chat laid out as a map"></p>

The picture above and the clips below show the app itself. The replies in them are written by us and played by stand-in CLIs, so their speed says nothing about a model. The clips are sped up 1.1 to 1.6×.

**Tools, plans and diffs as windows.** Tool calls stream live in the chat. Click one to open its diff, file or output as a card in a Views window beside the chat; nothing opens by itself. A tool that needs your approval shows a permission card in its chat.

<p align="center"><img src="docs/media/turns.gif" width="800" alt="A reply with a plan and two edits, the diff opened beside the chat, then a test command allowed on its permission card"></p>

**Side questions that don't derail the chat.** Press `B` while a reply is running (or use `+`) and ask, for example, what a 429 means. The answer appears in a panel beside the chat and does not enter it. You can turn it into a real branch later.

<p align="center"><img src="docs/media/btw.gif" width="800" alt="A side question asked and answered in a panel while the chat's reply keeps running"></p>

**Branches side by side.** Branch from any message and go on in both chats; ten replies can run at once by default (a setting, up to 12). Retry or edit a message and the new turn takes the old one's place; undo brings the old one back.

<p align="center"><img src="docs/media/branches.gif" width="800" alt="A chat is branched, and the branch and the chat both reply at the same time, side by side"></p>

**Claude and Codex, several accounts.** Every message can go to another model, effort or account: pick it under the text box. The models are the ones each CLI names itself. When the account changes, the chat so far goes along as text, shortened if it is long; the chat then says how many older messages were left out.

<p align="center"><img src="docs/media/codex.gif" width="800" alt="A chat that began with Claude is switched to Codex, which reads it, edits a file and shows the diff"></p>

**Agents and background commands.** A chip in a chat's head lists the agents it started; a round button at its left lists the commands it left running. Click one to read along. With our `spawn_agent` tool a Claude or Codex chat can also start agents on any of your Claude and Codex accounts, at most 3 at once in all.

**Two modes per chat.** *Auto* is the default: the CLI itself approves what it finds safe (Codex: what stays inside its sandbox), and you get a card for the rest. *Bypass* asks nothing and has no sandbox; only you can switch a chat to it. It holds for the CLI you picked it for: when the chat goes on with another one, it is in Auto again. Antigravity has no Bypass.

**A question before a folder's own settings are used.** A project can bring its own Claude settings: hooks, MCP servers, allow rules, variables. Clerse shows them whole and asks before the first message, and again when one of those files changes. If you say no, the chat runs without them. For Antigravity it asks about the files that CLI reads (`AGENTS.md`, `GEMINI.md`, `.agents/` and more). Those cannot be left out, so the choice there is to start or not.

## How it works

```mermaid
flowchart LR
  UI["Clerse UI<br/>(GPUI, Rust)"] -- "local socket<br/>(JSON protocol)" --> D["clerse-daemon<br/>(Rust)"]
  D --> DB[("SQLite<br/>conversation graph")]
  D -- "spawns, stream-json" --> C["claude CLI<br/>(official, unmodified)"]
  D -- "spawns, app-server" --> X["codex CLI<br/>(official, unmodified)"]
  D -- "spawns, acp" --> A["agy CLI<br/>(official, unmodified)"]
  X -- "approval requests" --> P
  A -- "approval requests" --> P
  C -- "tool approval requests" --> P["permission bridge"]
  P -- "card in the UI" --> UI
```

- **The daemon owns the data.** Every message is a node in a graph (DAG) stored in SQLite. A branch is just another child of a message. Claude Code's own transcript files are a disposable resume cache.
- **The UI is replaceable.** It talks to the daemon only through the socket protocol in [`docs/spec/PROTOCOL.md`](docs/spec/PROTOCOL.md).
- **It drives the real CLI.** Clerse runs `claude -p` with stream-json input and output and forks sessions with `--resume … --fork-session`. Codex chats run on `codex app-server`, Antigravity chats on `agy acp`. It is not a new agent or a model wrapper.

Safety rules:

- Your own `claude`, `codex` and `agy` logins are used. Clerse never reads, copies or logs auth tokens or credential files. It removes the variables that carry or pick another login from the child process environment (API keys, `ANTHROPIC_CUSTOM_HEADERS` and the like). If a login is missing, the reply says which command signs in; you run it yourself.
- Each `claude` process is labelled `CLAUDE_CODE_ENTRYPOINT=clerse` (override: `CLERSE_CLAUDE_ENTRYPOINT`), never `cli`. Plain `claude -p` reports `sdk-cli`, which in our measurement used the 5-hour limit about 2.5x faster than the interactive CLI for the same work. Anthropic has published nothing on this, and it may change.
- What the CLI asks approval for goes through the permission bridge to you. In Auto the CLI decides what it has to ask; in Bypass, which only you can pick, it asks nothing. Clerse never passes `--dangerously-skip-permissions`.
- Tests run against `clerse-fake-claude`, `clerse-fake-codex` and `clerse-fake-acp`, which replay recorded or scripted CLI output, so the normal test suite spends no quota.

## Speed and memory

Measured on 23 December 2026 on a laptop with an Intel i9-13900H, integrated graphics, 120 Hz output without a screen:

| What | v0.1.0 | v0.2.0 |
|---|---|---|
| Start to first frame | 63 ms | 40 ms |
| Work per frame while a reply streams | 2.2 ms | 0.75 ms |
| Work per frame with 20 windows open | 4.4 ms | 0.53 ms |
| Time between frames while a reply streams (median / 95th percentile) | 8.1 / 11.8 ms | 8.0 / 11.9 ms |
| Memory of the app, idle / with 100 chats | 46 / 149 MB | 46 / 93 MB |
| Memory of the daemon, idle, after 30 quiet seconds | 7.1 MB | 4.2 MB |

A CLI process stays open after its reply, so that the next message starts sooner. Idle ones may use 4 GB together (the longest unused is closed first) and are closed after 1 hour. Both limits are daemon settings (`global/live_memory_mb`, `global/live_idle_secs`, see [`PROTOCOL.md`](docs/spec/PROTOCOL.md)); there is no control for them in the app yet.

## Status

v0.2.0. New since v0.1.0: Codex, the basics of Antigravity, more than one Claude account, agents and background commands you can follow, several Views windows per chat, the folder question, usage per account, and only two modes (Auto and Bypass).

Known limits:
- All chats and branches of a workspace edit the same folder (no git worktrees), so two that edit the same file can collide. The edit row, or the row of files that commands changed, warns "also edited in …".
- Linux and macOS only, x86_64 Linux for the package.
- A project with only a `CLAUDE.md` gives Codex and Antigravity no instructions: both read `AGENTS.md` (Antigravity `GEMINI.md` too), unless your own Codex settings name other files.
- Codex and Antigravity report no dollars, so the Cost page covers Claude only.
- You can read along with an agent, not write to it; the Stop of its chat ends it.
- Background commands end when the daemon stops.
- Not everything works from the keyboard yet.
- Antigravity (Gemini) runs chats, basics only: no agents, side questions, images or `/compact`. With the real `agy` only one whole turn has been checked: a real Stop, a permission card and the answer after a restart have not.

Ideas for later (quota scheduling, multiplayer, a recursive harness) are in [`docs/plans/ideas.md`](docs/plans/ideas.md). Nothing there is decided. The benchmarks behind the design (kept processes, forks and trimming against the prompt cache) are in the presentation deck in [`docs/artifact/`](docs/artifact/).

## Build and run

Prerequisites: Rust stable, and the `claude` CLI installed and logged in. Codex and Antigravity are optional. Linux needs Wayland or X11, Vulkan, and the xkbcommon and xcb development libraries (for GPUI). macOS needs the Xcode command line tools.

```sh
cargo build && .target/debug/clerse
```

`clerse` opens the folder it is started in, `clerse <folder>` that one; from your home folder or the app menu it opens the list of your canvases (`clerse --help`). The UI starts `clerse-daemon` beside itself if none is running.

**First start after v0.1.0:** close every Clerse window and run `pkill -x clerse-daemon` once. v0.2.0 starts empty: it keeps its data in a new file, `canvas.db`, and neither reads nor deletes v0.1.0's `clerse.db`.

**Codex:** if the daemon finds a `codex` when it starts, Codex appears in the model picker. Log in with `codex` itself. `CLERSE_CODEX_BIN=<path>` names another one.

**Antigravity:** the same with `agy` and `CLERSE_AGY_BIN=<path>`. For both, `none` as the path means: do not use it.

**A second Claude account:** log in once in a terminal, with a settings folder of its own: `CLAUDE_CONFIG_DIR=<folder> claude auth login`. Then add that folder in Settings > Usage > "Add a Claude account".

With [`just`](https://github.com/casey/just) installed, the root `justfile` has short names for all of this: `just run`, `just check`, `just e2e`; `just` alone lists them.

Without spending any quota, using the replay CLI:

```sh
cargo build
CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none CLERSE_CLAUDE_BIN=$PWD/.target/debug/clerse-fake-claude FAKE_CLAUDE_DELAY_MS=20 .target/debug/clerse
```

These variables only reach a daemon that the UI starts. If a daemon is already running, stop it (`pkill -x clerse-daemon`) before switching between fake and real.

Checks: `just check` (tests with [`cargo nextest`](https://nexte.st), doc tests, clippy with and without the `replay` feature, `cargo fmt --check`, gpui's own tests by `dev/scripts/test/gpui.sh`) · `dev/scripts/test/e2e.sh`

## Install on Arch

`dev/packaging/PKGBUILD` builds a pacman package from this checkout (no download). It installs `clerse` and `clerse-daemon` to `/usr/bin`, a menu entry and an icon. You still need your own `claude` CLI, installed and logged in; `codex` and `agy` are optional.

```sh
(cd dev/packaging && makepkg -f)                           # about 15 minutes; git ignores the package file
paru -U dev/packaging/clerse-0.2.0-1-x86_64.pkg.tar.zst    # install or update
```

- **After an update** start Clerse again: it replaces the old daemon by itself, and while that one still writes replies it waits for them or restarts it when you press "Restart now". If it could not start, the Hub says why and offers "Try again". Only v0.1.0's daemon has to be stopped by hand (see "First start after v0.1.0"); it saves and exits.
- **Copy your data before an update.** Everything lives in `~/.local/share/clerse/` (`canvas.db` plus its `-wal` and `-shm` files; a `clerse.db` there is v0.1.0's, which v0.2.0 neither reads nor removes). A newer Clerse that upgrades the database first copies it to `canvas.db.v<n>.bak` in the same folder (`<n>` is the old schema number; a later copy is `canvas.db.v<n>.2.bak`, then `.3`) and never deletes a copy; an older Clerse refuses the upgraded one and leaves it as it is. For a copy of everything, stop the daemon, then `cp -a ~/.local/share/clerse ~/clerse-data-backup`.
- **Go back to an older version:** stop the daemon, install the older package file with `paru -U`, move the newer data folder aside and copy the backup back to `~/.local/share/clerse`. With only the copies in the folder take the newest, the one with the highest number (`canvas.db.v1.3.bak` before `canvas.db.v1.bak`); the older Clerse names it when it refuses the data. Move `canvas.db`, `canvas.db-wal` and `canvas.db-shm` aside, all three (a leftover `-wal` would be read into the older file), then copy that `.bak` to `canvas.db`.
- **Remove:** `paru -R clerse`. Your data stays until you delete it yourself.

## Repository layout

| Path | What it is |
|---|---|
| `crates/clerse-protocol` | Every IPC message, record and event (serde types), socket and data paths. No I/O. |
| `crates/clerse-daemon` | SQLite store, permission bridge, session pool, socket server, the drivers for `claude`, `codex` and `agy`, features (btw, chat, plan, context, views, …). Also the stand-in CLIs `clerse-fake-claude`, `clerse-fake-codex` and `clerse-fake-acp`. |
| `crates/clerse-ui` | GPUI client (binary `clerse`), one folder per feature (canvas, chat, btw, views, hub, …). Pure state logic is kept apart from rendering so it can be unit tested. |
| `crates/clerse-ui/theme` | Design tokens, bundled Geist fonts, components, shape painters. |
| `dev/clerse-tape` | Record and replay of the daemon socket, for development. The app links it only with `--features replay` (`just replay <tape>`). |
| `crates/vendor/gpui` | gpui 0.2.2 with a few patches (listed in `crates/vendor/gpui/CLERSE.md`). |
| `crates/vendor/taffy` | taffy 0.9.0, gpui's layout engine, with a few patches (listed in `crates/vendor/taffy/CLERSE.md`). |
| `docs/artifact/` | The clickable HTML prototype (every screen, the deck, the benchmark data). The design source the app is ported from. |
| `dev/fixtures/` | `claude/` and `codex/`: sanitised recordings of the real CLIs, used by tests. `agy/`: the same for Antigravity: a start, a turn, an end without quota, the limits. `tapes/`: recorded daemon socket sessions that `clerse-tape` replays. |
| `dev/scripts/` | `test/` (`e2e.sh`: end-to-end run against the replay CLI; `rows.sh`, `break.sh`: click-through passes of the real window; `update.sh`, `two.sh`, `cut.sh`, `crowd.sh`, `full.sh`: an update, two windows, a lost connection, twelve turns, a full disk), `tools/` (`shot.sh` and `measure.sh`: headless screenshots and pixel checks; `perf.sh`, `observe.sh`), `real/` (the real CLI, spends quota: `e2e.sh`, `checks.py`, `cost.py`). Each script's header says how to run it. |
| `dev/packaging/` | Arch package (`PKGBUILD`, desktop entry, icon). |
| `docs/` | [`SPEC.md`](docs/spec/SPEC.md) (decisions, architecture, how the app works), [`PROTOCOL.md`](docs/spec/PROTOCOL.md) (the client contract), [`DECISIONS.md`](docs/spec/DECISIONS.md) (ADRs). |

License: MIT ([`LICENSE`](LICENSE)).
