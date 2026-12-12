<p align="center"><b>Clerse</b><br>An infinite canvas for working with coding agents</p>

<p align="center"><img src="docs/media/app-canvas.png" width="900" alt="Clerse: a chat, two branches, a diff and a permission card on one canvas"></p>
<p align="center"><sub>The Clerse app (Rust + GPUI) on its built-in sample workspace.</sub></p>

Clerse is a local desktop app for Claude Code. It replaces the single long terminal scroll with a canvas: chats, branches, side questions, plans and diffs sit next to each other as windows. Underneath, a small Rust daemon keeps every conversation in a branchable graph and drives the **official, unmodified `claude` CLI** under your own login.

*Aaron Sun · EECS 498/598 Open Source Innovation and Impact · v0.1.0*

---

## The problem

A terminal chat with an agent is one long scroll. The answer you need is somewhere above. A retry or a quick side question pushes everything further down. After a while it is easier to ask the same question again than to find the first answer.

<p align="center"><img src="docs/media/problem.gif" width="800" alt="Hunting for four answers in a terminal scroll, then the same chat laid out as a map"></p>
<p align="center"><sub>From the presentation: the same chat as a scroll, then as a map.</sub></p>

## What Clerse does

The clips below come from the design preview, the clickable HTML prototype in [`artifact/`](artifact/) that the app is built from. They are sped up 1.5 to 3.5×. The app screenshots on this page come from the real Rust app.

**Tools, plans and diffs as windows.** Tool calls stream live in the chat. The plan and the file you are editing open as Views beside the chat and stay there while the chat scrolls. Every tool approval goes through a permission card.

<p align="center"><img src="docs/media/turns.gif" width="800" alt="Four chat turns: a reply, tools running, the plan and diff opening as Views, a permission card"></p>

**Side questions that don't derail the chat.** Ask "btw, what does clamp do?" while a turn is running. The answer appears in a side panel, and you can turn it into a real branch later.

<p align="center"><img src="docs/media/btw.gif" width="800" alt="A side question asked and answered while the main chat keeps running"></p>

**Branches side by side.** One prompt starts three attempts in parallel. Each attempt asks for permission, runs the tests, and the passing one is kept.

<p align="center"><img src="docs/media/branches.gif" width="800" alt="Three branches start, ask for permission, run tests; the passing one is kept"></p>

**Not just one provider (planned).** A branch can be handed to another agent: here a Codex branch draws an icon that opens in a View. In v0.1.0 Clerse drives Claude Code only. Other agents are post-v0 work (see below).

<p align="center"><img src="docs/media/codex.gif" width="800" alt="A Codex branch generating an app icon shown in a View"></p>

## How it works

```mermaid
flowchart LR
  UI["Clerse UI<br/>(GPUI, Rust)"] -- "local socket<br/>(JSON protocol)" --> D["clerse-daemon<br/>(Rust)"]
  D --> DB[("SQLite<br/>conversation graph")]
  D -- "spawns, stream-json" --> C["claude CLI<br/>(official, unmodified)"]
  C -- "tool approval requests" --> P["permission bridge"]
  P -- "card in the UI" --> UI
```

- **The daemon owns the data.** Every message is a node in a graph (DAG) stored in SQLite. A branch is just another child of a message. Claude Code's own transcript files are treated as a disposable resume cache.
- **The UI is replaceable.** It talks to the daemon only through the socket protocol in [`docs/spec/PROTOCOL.md`](docs/spec/PROTOCOL.md), so another client (web, terminal) could be written against the same contract.
- **It drives the real CLI.** Clerse is not a new agent or a model wrapper. It runs `claude -p` with stream-json input and output and forks sessions with `--resume … --fork-session`.

### Safety rules (hard rules in the code and the review process)

- Your own `claude` login is used. Clerse never reads, copies or logs auth tokens or credential files, and it strips API-key variables from the child process environment.
- Each `claude` process is labelled `CLAUDE_CODE_ENTRYPOINT=clerse` (override: `CLERSE_CLAUDE_ENTRYPOINT`), our own name, never `cli`. Plain `claude -p` reports `sdk-cli`, which in our measurement used the 5-hour limit about 2.5x faster than the interactive CLI for the same work; Anthropic has published nothing on this, and how it meters `claude -p` may change at any time.
- Every tool approval goes through the permission bridge. Clerse never passes `--dangerously-skip-permissions`, and nothing is auto-allowed that you did not approve.
- Tests run against `clerse-fake-claude`, which replays recorded CLI output, so the test suite spends no quota.

## Benchmarks: why the UI's choices matter

Every message sends the whole chat again. Claude Code keeps it in a prompt cache for an hour, and cached tokens cost a fraction of new ones. So how a UI starts, forks and trims chats decides what you pay and how long you wait. Results from prototype scripts (median of about 10 runs each, unless noted):

| Benchmark | Question | Result |
|---|---|---|
| **A**: first word | Does the answer start sooner if the CLI process stays running? | **0.6 to 1.7 s sooner** (Haiku and Fable). Same tokens, less waiting. |
| **B1**: new chat | Is forking a prepared ("pinned") chat cheaper than explaining the project again? | **13 to 16% of the cost** (Haiku). On Fable each fork wrote the notes again, so no saving is claimed for Fable. |
| **B2**: 20 forks | Branch a chat 20 times: do you pay for the shared history 20 times? | **No**: about 27k tokens read from cache per fork, about 0.5k paid again (Haiku, clean setup). |
| **B**: trim at a miss | After an hour away the chat is paid again. Is the work as good if old tool output is trimmed first? | **2.6 to 3.5× fewer tokens**, with no drop in the work score seen (Haiku 5.5 and Sonnet 5.5, about 20 runs each). |

Caveats are stated on each slide of the presentation. For example, the trim rule was tuned on one of the two Haiku chats, and Sonnet scored 100 on both chats, so the task was easy for it.

## Status

**v0.1.0 is the first usable version:** workspaces with their own canvas, multiple chats, branches, side questions (btw) with history, plans and diffs as Views, the Hub (workspace and chat browser, inbox, search), undo, and the permission card. It is tested with unit tests and an end-to-end script against the replay CLI, plus click-through runs of the real app in a headless Wayland session.

Known limits:
- Branches of one workspace share one working directory (no git worktrees yet).
- Linux and macOS only.
- Claude Code is the only agent driven today.

## Future work (not built)

- **Recursive harness.** Let the agent edit the files around the model (prompts, skills, tool rules, scripts), test each edit and keep the ones that help, as in Google's [Harness² paper](https://arxiv.org/abs/2610.14224). Clerse already runs branches side by side, so it could host that loop.
- **Quota scheduling.** Use quota that would otherwise expire: shortly before a usage window resets, run saved workflows and evals. One example is checking whether a smaller model can reliably take a task.
- **More agents.** Codex, Gemini (Antigravity) and others through the Agent Client Protocol, behind the same permission bridge.
- **Multiplayer.** Each person keeps their own Clerse and login, with chats shared peer to peer (for example over Tailscale), so a team works from the same context.
- **Hackathon teams.** Give beginners the same organised, reviewable agent workflow that experienced teams use.

Design notes for all of this live in [`docs/plans/POST-V0.md`](docs/plans/POST-V0.md).

## Try it

Prerequisites: Rust stable. Linux needs Wayland or X11, Vulkan, and the xkbcommon and fontconfig development libraries (for GPUI). macOS needs the Xcode command line tools.

```sh
cargo build && target/debug/clerse
```

The UI starts `clerse-daemon` beside itself if none is running. With `claude` installed and logged in, that is all.

Without spending any quota, using the replay CLI:

```sh
cargo build
CLERSE_CLAUDE_BIN=$PWD/target/debug/clerse-fake-claude FAKE_CLAUDE_DELAY_MS=20 target/debug/clerse
```

The environment variable only reaches a daemon that the UI starts. If a daemon is already running, stop it before switching between fake and real.

Checks: `cargo test --workspace` · `cargo clippy --workspace --all-targets -- -D warnings` · `cargo fmt --check` · `scripts/e2e-fake.sh`

## Install on Arch

`packaging/PKGBUILD` builds a pacman package from this checkout (no download). It installs `clerse` and `clerse-daemon` to `/usr/bin`, a menu entry and an icon. You still need your own `claude` CLI, installed and logged in.

**Build** (about 15 minutes; the package file lands in `packaging/` and git ignores it):

```sh
cd packaging && makepkg -f
```

**Install or update:**

```sh
paru -U packaging/clerse-0.1.0-1-x86_64.pkg.tar.zst
```

**After an update**, the old daemon is still running the old code: it never stops by itself. Close every Clerse window, run `pkill -x clerse-daemon` (it saves and exits), then start Clerse again.

**Copy your data before an update.** Everything lives in one SQLite database, `~/.local/share/clerse/clerse.db` (plus `clerse.db-wal` and `clerse.db-shm` beside it). A newer Clerse may upgrade that database the first time it starts. After that, an older Clerse may not read it correctly, so going back to an older version is **not safe** unless you put back a copy made before the update. To make one, stop the daemon first, then copy the whole folder:

```sh
pkill -x clerse-daemon
cp -a ~/.local/share/clerse ~/clerse-data-before-0.2.0
```

**Go back to an older version:** keep the older package files in `packaging/` (each version has its own file name). Stop the daemon, install the older file, and put the copy back:

```sh
pkill -x clerse-daemon
paru -U packaging/clerse-0.1.0-1-x86_64.pkg.tar.zst
mv ~/.local/share/clerse ~/clerse-data-newer
cp -a ~/clerse-data-before-0.2.0 ~/.local/share/clerse
```

Anything you did in the newer version is then only in `~/clerse-data-newer`.

**Remove:** `paru -R clerse`. Your data in `~/.local/share/clerse` stays until you delete it yourself.

## Repository layout

| Path | What it is |
|---|---|
| `artifact/` | The clickable HTML prototype (every screen, plus the benchmark data). The design source the app is ported from. |
| `design/` | The mockups the colour tokens were sampled from, and provider icons. |
| `crates/clerse-protocol` | Every IPC message, record and event (serde types), socket and data paths. No I/O. |
| `crates/clerse-daemon` | Organised by area: SQLite store, permission bridge, session pool, socket server, `claude` driver and stream-json parser, features (btw, chat, plan, context, views). Also `clerse-fake-claude`. |
| `crates/clerse-ui` | GPUI client (binary `clerse`), one folder per feature (canvas, chat, btw, views, hub, …). Pure state logic is kept apart from rendering so it can be unit tested. |
| `crates/clerse-theme` | Design tokens, bundled Geist fonts, components, shape painters. |
| `crates/clerse-tape` | Record and replay of the daemon socket, for development. |
| `fixtures/claude/` | Sanitised recordings of the real `claude` CLI, used by tests. |
| `scripts/` | End-to-end run against the replay CLI (`e2e-fake.sh`), real-CLI smoke test, screenshot and measuring helpers. |
| `docs/` | [`SPEC.md`](docs/spec/SPEC.md) (what and why), [`V010-SPEC.md`](docs/spec/V010-SPEC.md) (the v0.1.0 spec), [`PROTOCOL.md`](docs/spec/PROTOCOL.md) (the client contract), [`decisions/`](docs/decisions/) (ADRs), [`PROGRESS.md`](docs/status/PROGRESS.md) (run records), `archive/` (replaced specs and finished plans). |

License: MIT (declared in `Cargo.toml`).
