# Clerse

Clerse is a desktop app that puts your chats with coding agents on a canvas: Claude Code, Codex and, with the basics only, Antigravity (Gemini).

<p align="center"><img src="docs/media/canvas.png" width="830" alt="One canvas: a chat asking to run a test command, two branches of it side by side, and a diff below them"></p>

A chat, its branches, side questions and diffs are windows next to each other instead of one long scroll. Clerse runs on your computer and drives the official `claude`, `codex` and `agy` command line programs (CLIs) under your own login.

## What it does

These pictures show the real app. The replies are scripted and played by stand-in CLIs, so they say nothing about a model's speed.

**Branch a chat and go on in both.** Press `b` to try another direction from an answer. The first chat stays as it is, and both can reply at the same time.

<p align="center"><img src="docs/media/branches.webp" width="830" alt="A branch opens beside the chat; a question is sent in the branch and a task in the chat, and both reply at once"></p>

**See each change, answer each request.** Click an edit to open its diff beside the chat. When the agent needs your permission, a card in the chat shows what it wants to run.

<p align="center"><img src="docs/media/review.webp" width="830" alt="An edit is opened as a diff beside the chat, then a test command is allowed once on its permission card"></p>

**Ask on the side.** Press `B` while a reply is running. The answer comes in a panel and is not added to the chat.

<p align="center"><img src="docs/media/side-question.webp" width="830" alt="While a reply runs, a side question is asked and answered in a panel beside the chat"></p>

**Change the model in the middle of a chat.** Each message can go to another model, effort or account. When the account changes, the chat so far goes along as text, shortened if it is long.

<p align="center"><img src="docs/media/codex.webp" width="830" alt="A chat that began with Claude is switched to Codex, which reads the chat so far and edits a file"></p>

Also: agents and background commands you can follow, plans, notes, usage limits per account, and what Claude cost by day, chat and model.

## Install

You need Linux on x86_64 with Wayland or X11 and Vulkan, and the `claude` CLI installed and logged in. `codex` and `agy` are optional.

On Arch, download the package from [Releases](https://github.com/Aarosunn/Clerse/releases) and run `sudo pacman -U ./clerse-0.2.3-1-x86_64.pkg.tar.zst`. Elsewhere, with Rust stable and [Zig](https://ziglang.org/download/) 0.17.x ([or without Zig](docs/DEVELOPING.md#without-zig)):

```sh
git clone https://github.com/Aarosunn/Clerse && cd Clerse
cargo build --release --bin clerse --bin clerse-daemon --bin clerse-shells && .target/release/clerse
```

Run `clerse` in a project folder to open that folder. If you used v0.1.0, read [the first start](docs/INSTALL.md#first-start-after-v010) first. [docs/INSTALL.md](docs/INSTALL.md) also covers a second account, Codex, Antigravity, backup and removal.

## How it works

```mermaid
flowchart LR
  UI["Clerse window"] <-- "local socket" --> D["clerse-daemon"]
  D <--> DB[("SQLite")]
  D <--> C["claude / codex / agy<br/>official, unmodified"]
```

A small background program, the daemon, keeps every message in a graph in SQLite, so a branch is just another child of a message. It starts the CLIs and passes their requests to the window. Both parts are written in Rust; the window uses [GPUI](https://www.gpui.rs).

- **Your logins stay yours.** Clerse never reads, copies or logs login tokens or credential files. If a login is missing, it names the command that signs in, and you run it.
- **Auto** is the default mode. The CLI decides what is safe to run without asking (Codex: what stays inside its sandbox); what it asks comes to you as a card, unless you chose "always allow" for it. A card you do not answer counts as "no" after 60 seconds (a setting). Side questions show no cards: they can read files and do what your allow rules permit, anything else is refused.
- **Bypass** runs without permission cards and without a sandbox; only an `ask` rule in Claude's settings still asks. Only you can switch it on, and it holds only for the CLI you picked it for. A new branch keeps the mode of its chat.
- **A project's own Claude settings** (hooks, servers, allow rules) are shown to you before they are used. If you say no, the chat runs without them.

## Speed

Measured on 23 December 2026 on a laptop (Intel i9-13900H, integrated graphics, 120 Hz output without a screen). In both versions a new frame comes about every 8 ms while a reply is written; v0.2.0 needs less work for it.

| | v0.1.0 | v0.2.0 |
|---|---|---|
| Start to first frame | 63 ms | 40 ms |
| Work per frame while a reply is written | 2.2 ms | 0.75 ms |
| Work per frame with 20 windows open | 4.4 ms | 0.53 ms |
| Memory of the window with 100 chats | 149 MB | 93 MB |

## Known limits

- All chats and branches of a project edit the same folder. Two that edit one file can collide; Clerse only warns. Use git.
- Undo (`u`) takes back the branch you made last with all its answers. `ctrl-r` brings it back, but only until your next action. Undo never changes files.
- Stop also ends the chat's agents. Background commands end when the daemon stops. Command output is kept only up to 1 MiB.
- You cannot select chat text with the mouse, and not everything works from the keyboard.
- Antigravity has no agents, side questions or images, and has hardly been tried with the real program.
- Tried on Arch-based Linux only (x86_64). macOS and other distributions are untested; Windows does not work.

---

[Install and update](docs/INSTALL.md) · [Developing](docs/DEVELOPING.md) · [How the app behaves](docs/spec/SPEC.md) · [Socket protocol](docs/spec/PROTOCOL.md) · [Decisions](docs/spec/DECISIONS.md) · [Ideas](docs/plans/ideas.md) · License: [MIT](LICENSE)
