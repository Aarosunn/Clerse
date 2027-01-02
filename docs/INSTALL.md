# Install, update, remove

Clerse is two programs: `clerse` (the window) and `clerse-daemon` (keeps your chats and runs the CLIs). The window starts the daemon itself.

## What you need

- Linux on x86_64 with Wayland or X11, and a Vulkan driver for your graphics card. Only Arch-based systems have been tried. The code also has the macOS parts, but nobody has tried them. Windows does not work.
- Your own `claude` CLI (Claude Code), installed and logged in. `codex` and `agy` are optional.
- Optional: `yazi` as the folder picker (with `$TERMINAL` set), or `xdg-desktop-portal` for the system's file and folder dialogs.

## Arch package

Download it from [Releases](https://github.com/Aarosunn/Clerse/releases), then:

```sh
sudo pacman -U ./clerse-0.2.6-1-x86_64.pkg.tar.zst    # install or update; paru -U works too
```

It installs both programs to `/usr/bin`, a menu entry and an icon. To build the same package from a checkout (about 15 minutes; it needs Zig or the ready library, [as below](#from-source)):

```sh
cd dev/packaging && makepkg -f
```

## Other Linux systems

From v0.2.6 on, [Releases](https://github.com/Aarosunn/Clerse/releases) also has a `.tar.gz` with the same files, for systems with glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora, openSUSE Leap 16). The libraries it needs are in [this table](DEVELOPING.md#which-linux-systems). To install or update, for your user alone:

```sh
mkdir -p ~/.local && tar xzf clerse-0.2.6-linux-x86_64.tar.gz -C ~/.local --strip-components=1
```

`~/.local/bin` has to be in your `PATH`. To remove it: `rm ~/.local/bin/clerse ~/.local/bin/clerse-daemon ~/.local/share/applications/clerse.desktop ~/.local/share/icons/hicolor/scalable/apps/clerse.svg ~/.local/share/licenses/clerse/LICENSE`.

## From source

You need Rust stable, the development libraries of xkbcommon and xcb, `curl`, `tar`, and Zig 0.17.x or the ready library of the terminal engine: [without Zig](DEVELOPING.md#without-zig).

```sh
cargo build --release --bin clerse --bin clerse-daemon
.target/release/clerse
```

Keep the two programs in the same folder: `clerse` starts the `clerse-daemon` beside it.

## Start

`clerse` opens the folder it is started in, `clerse <folder>` that one. From your home folder or the app menu it opens the list of your canvases. `clerse --help` lists the rest.

## First start after v0.1.0

Close every Clerse window and stop the old daemon once; it saves and exits:

```sh
pkill -x clerse-daemon
```

v0.2.0 starts empty. It keeps its data in a new file, `canvas.db`, and neither reads nor deletes v0.1.0's `clerse.db`.

## Codex and Antigravity

If the daemon finds a `codex` or an `agy` when it starts, it appears in the model picker. Log in with that program itself. `CLERSE_CODEX_BIN=<path>` and `CLERSE_AGY_BIN=<path>` name another one; `none` means: do not use it. These variables reach only a daemon that `clerse` starts, not one that already runs.

- **Instructions.** Both read `AGENTS.md`, Antigravity `GEMINI.md` too. A project with only a `CLAUDE.md` gives them none, unless your own Codex settings name other files.
- **Codex in Auto** writes in the project, `/tmp` and `$TMPDIR`, without network, and asks for more. Its web search is on and does not ask. Your own Codex rules and hooks can run things without a card.
- **Antigravity** decides more by itself, so use it only in folders you trust. Before the first message Clerse asks about the files it reads there (`AGENTS.md`, `GEMINI.md`, `.agents/` and more). They cannot be left out: the choice is to start or not. It has no side questions, images, `/compact`, Bypass or "always allow".
- **Costs.** Both report no dollars, so the Cost page covers Claude only.

## A second Claude account

Log in once in a terminal, with a settings folder of its own:

```sh
CLAUDE_CONFIG_DIR=<folder> claude auth login
```

Then add that folder in Settings > Usage > "Add a Claude account". An account cannot be removed in the app yet.

## Memory and idle CLIs

A CLI process stays open after its reply, so that the next message starts sooner. Idle ones may use 4 GB together (the longest unused is closed first) and are closed after 1 hour. Both limits are daemon settings, `global/live_memory_mb` and `global/live_idle_secs` in [PROTOCOL.md](spec/PROTOCOL.md); the app has no control for them yet.

## Update

Install the new package and start Clerse again. It replaces the old daemon by itself. While that one still writes replies, Clerse waits for them, or restarts it when you press "Restart now". If the daemon could not start, the Hub says why and offers "Try again". Only v0.1.0's daemon has to be stopped by hand.

## Backup

Everything is in `~/.local/share/clerse/`: `canvas.db` with its `-wal` and `-shm` files. Copy it before an update, with Clerse closed:

```sh
pkill -x clerse-daemon
cp -a ~/.local/share/clerse ~/clerse-data-backup
```

A newer Clerse that has to upgrade the database first copies it to `canvas.db.v<n>.bak` in the same folder. `<n>` is the old schema number; a later copy is `canvas.db.v<n>.2.bak`, then `.3`. It never deletes a copy. An older Clerse refuses an upgraded database and leaves it as it is. v0.2.1, v0.2.3 and v0.2.6 upgrade the database of the versions before them, from v0.2.0 on.

## Go back to an older version

**To v0.1.0:** stop the daemon (`pkill -x clerse-daemon`) and install the v0.1.0 package, or build it from the `v0.1.0` tag. It finds its old `clerse.db`. What you did in v0.2.0 stays in `canvas.db`, which v0.1.0 does not read.

**Between later versions:**

1. Stop the daemon and install the older package.
2. With a backup of your own: move `~/.local/share/clerse` aside and copy the backup to that place.
3. With only the `.bak` copies: move `canvas.db`, `canvas.db-wal` and `canvas.db-shm` aside, all three (a leftover `-wal` would be read into the older file). Then copy the newest `.bak`, the one with the highest number (`canvas.db.v1.3.bak` before `canvas.db.v1.bak`), to `canvas.db`. The older Clerse names it when it refuses the data.

## Remove

```sh
sudo pacman -R clerse
```

Your data stays in `~/.local/share/clerse/` until you delete it.
