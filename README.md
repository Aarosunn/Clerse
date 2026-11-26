# Clerse

Clerse is a keyboard-driven, canvas-native control plane for Claude Code. It replaces the linear chat scroll with a branchable conversation graph, and drives the official `claude` CLI locally under your own login. It is a Rust daemon plus a replaceable UI client; it is not a new agent or model wrapper.

## Status

v0 feature-complete against `docs/SPEC.md` §6.1, pending three real sessions of daily use. Progress and verification: `docs/PROGRESS.md`.

## Layout

- `crates/clerse-protocol`: the client API (serde types, NDJSON framing, socket path). The only contract between daemon and UI.
- `crates/clerse-daemon`: SQLite store, `claude -p` driver, permission bridge, IPC server.
- `crates/clerse-ui`: GPUI client. Talks to the daemon only over the socket.
- `fixtures/claude/`: recorded `claude` output used by tests and the fake `claude`.
- `docs/`: spec, protocol, `decisions/` (ADRs).

## Prerequisites

- Rust stable.
- Linux: Wayland or X11, Vulkan, xkbcommon and fontconfig development libraries (for GPUI).
- macOS: Xcode command line tools.
- Windows is not supported in v0.

## Quick start

    cargo build && target/debug/clerse

`cargo build` builds every binary; the UI starts `clerse-daemon` from beside itself if none is
running. (`cargo run -p clerse-ui` alone does not build the daemon.)

Dev mode without spending quota, using the fake `claude`:

    cargo build
    CLERSE_CLAUDE_BIN=$PWD/target/debug/clerse-fake-claude FAKE_CLAUDE_DELAY_MS=20 target/debug/clerse

`FAKE_CLAUDE_DELAY_MS` slows output so streaming is visible. The env only reaches a daemon the UI
starts: `pkill clerse-daemon` first when switching between fake and real.

Run against real Claude: have `claude` installed, logged in, and on `PATH`. No extra setup.

## Keybindings

| Key | Mode | Action |
|---|---|---|
| ctrl-n | normal | add project |
| j / k | normal | next / previous node |
| h / l | normal | pan canvas left / right |
| f | normal | fork from selected node |
| Enter | normal | focus prompt input |
| Esc | insert | back to normal mode |
| Enter | insert | send prompt |
| g g / G | normal | first / last node |
| : | normal | command palette (stub) |
| y / n | modal | allow / deny tool |
| a | modal | allow always (until daemon restart) |
| d | modal | defer (v0: deny with message) |
| j / k, 1-9, Enter | modal | pick an AskUserQuestion answer |
| [ / ] | normal | previous / next project |
| + / - / 0 | normal | zoom in / out / reset |
| i | normal | focus prompt input |
| ctrl-c | normal | cancel the running turn |
| ctrl-v | insert | paste |
| ? | normal | help overlay |
| ctrl-q | any | quit |

The daemon keeps running after the UI quits; stop it with Ctrl-C or `kill`.

## Known limitations

- Branches share one working directory (no worktrees).
- One turn at a time; a second send is rejected as `busy`.
- Linux and macOS only.

## Docs

- `docs/SPEC.md`: what v0 is and is not.
- `docs/PROTOCOL.md`: IPC contract for writing a client.
- `docs/decisions/`: architecture decision records.
