# Developing Clerse

Rust stable, `cargo`, and for the tests [`cargo nextest`](https://nexte.st). With [`just`](https://github.com/casey/just) the root `justfile` has short names for everything here; `just` alone lists them.

## Build and run

```sh
cargo build && .target/debug/clerse    # or: just run
```

`cargo run -p clerse-ui` alone does not build the daemon.

`cargo build` also builds the terminal engine, which needs Zig 0.17.x or a ready library: [without Zig](#without-zig).

## Without spending quota

Stand-in CLIs replay recorded or scripted output: `clerse-fake-claude`, `clerse-fake-codex` and `clerse-fake-acp`. The normal tests use only these.

```sh
cargo build
env -u CLERSE_HOME CLERSE_SOCKET=/tmp/clerse-fake.sock CLERSE_DATA_DIR=$PWD/.runs/fake \
CLERSE_CODEX_BIN=none CLERSE_AGY_BIN=none CLERSE_CLAUDE_BIN=$PWD/.target/debug/clerse-fake-claude FAKE_CLAUDE_DELAY_MS=20 .target/debug/clerse
```

These variables only reach a daemon that the window starts. If one is already running, stop it (`pkill -x clerse-daemon`) before you switch between fake and real. `CLERSE_SOCKET` and `CLERSE_DATA_DIR` leave your own data alone. The projects' own folders are then in `projects/` of the data folder; `CLERSE_HOME`, if set, wins (so the command drops it), and without both they are in `~/.clerse`.

## A daemon on another machine

There is no button for it yet. Write the machine into `machines.json` in the app's data folder, then start the app with its name:

```sh
echo '{"version":1,"machines":[{"name":"Server","ssh":"myserver"}]}' > ~/.local/share/clerse/machines.json
CLERSE_MACHINE=Server .target/debug/clerse
```

`ssh` is the name you give to `ssh`, and your own settings, login agent and known hosts hold. Over there nothing has to be: the app asks once, then copies the `clerse-daemon` (and `clerse-shells`) that lie beside it to `~/.local/lib/clerse` and starts it, so build both first. Later it starts and updates it without asking. To take it away: end `clerse-daemon` there and delete that folder. The whole design: [REMOTE.md](spec/REMOTE.md). The tests use a machine of their own (`crates/clerse-far`).

## Checks

- `just check`: `cargo fmt --check`, clippy with and without the `replay` feature, all tests, doc tests, and gpui's own tests.
- `just e2e`: the real window against the fake CLI, without a screen.
- `just rows <out-dir>` and `just long <name> <out-dir>`: click-through passes and longer runs.
- `just perf <out.json>` and `just gate`: measuring, and a check that drawing does not cost more work than before.

`dev/scripts/real/` runs the real CLI and spends quota. Read [`CLAUDE.md`](../CLAUDE.md) (Hard rules) first.

## Packages from outside

GitHub runs `dev/scripts/ci/new-packages.py` for each job, as the part `packages`. It compares the job with the `dock` it was merged into. At home it is `just packages`, which needs the network and [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny), in the version that `dev/scripts/ci/tools.sh` names.

| What | A job that brings it | Was there before |
|---|---|---|
| a known fault, or a version taken back | stops | only told; before a release (`ci/ready-*`) it stops, unless `deny.toml` names it with its reason |
| a package nobody maintains | told | told, unless `deny.toml` names it |
| a source other than crates.io, a licence not in `deny.toml` | stops | stops |
| a version less than 14 days old | stops | |
| a new package in a core crate | stops without the owner's yes | |
| a new package in another crate | stops without a line that says why | |

So a fault that becomes known today turns no job red that has nothing to do with it. If the advisories, crates.io or the base cannot be reached, the check fails after three tries.

- **A new package** is one that a crate newly names in its `Cargo.toml`, also when `Cargo.lock` has it already. What a package brings along needs no yes and no line, but the rest of the table counts for it. A crate that did not exist before may take over, without a yes or a line, what a core crate already used, but not ship what core used only in its tests.
- **Core** is every crate but those in `NOT_CORE` in the script: the crates for formulas, Gen UI and terminals, and two for development (see [SPRIGS.md](spec/SPRIGS.md)). A new crate is core until the owner puts it there. The copies in `crates/vendor/` are not core.
- **The line that says why** goes in the `Cargo.toml` of the crate:

  ```toml
  [package.metadata.why]
  some-package = "reads the pictures"
  ```
- **A fix of a fault may be younger than 14 days.** The top `Cargo.toml` names the fault and the reason. It counts only if this job really removes a version with that fault; a package that the fix needs gets a line of its own with the same fault:

  ```toml
  [workspace.metadata.young]
  "some-package@1.2.3" = "RUSTSEC-2027-0001: a message could stop the app"
  ```
- **The owner's yes** is a line in `OWNER_SAID_YES` in the script. No job may change that file without him, so nobody gives the yes to himself. It also lets through a young version or one with a known fault.

Each exception that is used is told in the run. Not covered: what `dev/scripts/test/gpui.sh` adds for gpui's own tests, for cargo picks those versions anew.

## Which Linux systems

A program starts only where glibc is at least as new as the one it needs, and where its libraries are. The oldest system we aim at is Ubuntu 22.04, with glibc 2.35. After a release build:

```sh
dev/packaging/needs.sh --at-most 2.35 .target/release/clerse .target/release/clerse-daemon .target/release/clerse-shells
```

It says for each program which glibc it needs. It exits with 1 when that is newer than 2.35 or when the program links a library that the script does not list, and with 2 when it cannot check. A build on a system with a newer glibc may well be refused. A release build in an Ubuntu 24.04 container passed in December 2026. On a system with a glibc older than 2.39 such a build starts with a warning of the loader on stderr (`weak version 'GLIBC_2.39' not found`) and runs.

The list is `ALLOWED_LIBS` in the script. The app also loads `libvulkan.so.1` and `libwayland-client.so.0` while it runs, so the script does not see these two. The packages for the list and for them, on x86_64, as the package managers named them in December 2026:

| Libraries | Debian 13, Ubuntu 24.04 | Fedora 45 | openSUSE Tumbleweed |
|---|---|---|---|
| `libc.so.6`, `libm.so.6`, `ld-linux-x86-64.so.2` | `libc6` | `glibc` | `glibc` |
| `libgcc_s.so.1` | `libgcc-s1` | `libgcc` | `libgcc_s1` |
| `libxcb.so.1` | `libxcb1` | `libxcb` | `libxcb1` |
| `libxkbcommon.so.0` | `libxkbcommon0` | `libxkbcommon` | `libxkbcommon0` |
| `libxkbcommon-x11.so.0` | `libxkbcommon-x11-0` | `libxkbcommon-x11` | `libxkbcommon-x11-0` |
| `libvulkan.so.1` | `libvulkan1` | `vulkan-loader` | `libvulkan1` |
| `libwayland-client.so.0` | `libwayland-client0` | `libwayland-client` | `libwayland-client0` |

The window also needs a Vulkan driver for the graphics chip, which this table does not cover.

## How the CLIs are run

- Claude: `claude -p` with stream-json input and output; a branch is `--resume … --fork-session`. Codex: `codex app-server`. Antigravity: `agy acp`. Details: [DRIVERS.md](spec/DRIVERS.md).
- Clerse never passes `--dangerously-skip-permissions`. Bypass, which only the user can pick, is `--permission-mode bypassPermissions`; for Codex it is the sandbox `danger-full-access` with approval `never`.
- Variables that carry or pick another login (API keys, `ANTHROPIC_CUSTOM_HEADERS` and the like) are removed from the environment of a CLI.
- Each `claude` process is labelled `CLAUDE_CODE_ENTRYPOINT=clerse` (override: `CLERSE_CLAUDE_ENTRYPOINT`), never `cli`. Plain `claude -p` reports `sdk-cli`, which in our measurement used the 5-hour limit about 2.5x faster than the interactive CLI for the same work. Anthropic has published nothing on this, and it may change.
- Claude Code's own transcript files are a disposable resume cache. The SQLite graph is the source of truth.
- The window talks to the daemon only through the socket protocol in [PROTOCOL.md](spec/PROTOCOL.md), so it can be replaced.

## Graphics chips

On 25 Dec 2026 a test of new drawing code hung the laptop's Intel chip, and the desktop with it. Since then `dev/scripts/lib/gpu-guard.sh` decides, for every script that starts the app in its own sway, where it may draw. A refusal is exit status 3 and one line that names the command to run.

- **Known build:** its drawing library is `crates/vendor/gpui` (0.2.2) over blade-graphics 0.7, the released one or our copy in `crates/vendor/blade-graphics` (`gpu_known` looks for both in the binary). It draws on the chip the laptop booted on. A build with gpui 0.3 is never a known build: it draws through wgpu.
- **Any other build is new**, by the sha256 of `clerse`. In this order:
  1. `dev/scripts/tools/perf.sh --cpu <out.json>` has to pass: each scenario twice on lavapipe with no chip in reach, once with all checks on (`CLERSE_GPU_CHECKS` and the Vulkan validation layer: installed, in `.runs/vulkan-layers/`, or where `VK_ADD_LAYER_PATH` says), once with the shaders that would go to a chip.
  2. From then on only the NVIDIA chip is in its reach (until step 4), because the desktop draws on the Intel one.
  3. Its first run there needs `--gpu-i-am-here` (`perf.sh`, `shot.sh`): a person at the laptop, never a script or an agent.
  4. After that `perf.sh --intel` may draw on the Intel chip alone. The first run there needs `--intel-i-am-here`, by a person too.
- **A hung chip stops everything:** before and after each run the kernel log of this boot is searched. After a hit nothing starts until the laptop is restarted; the log is kept in `~/.cache/clerse-gpu-guard/`. A log that cannot be read stops it too.
- **The guards are the owner's: only he loosens them.** A change that lets more through (`gpu_known`, the refusals, the list of kernel messages, who may pass `--gpu-i-am-here` or `--intel-i-am-here`) needs his yes first, and the commit message says so in its first line.
- `sway_start ... none` is for finished apps of others: only the kernel log is watched.

`dev/scripts/test/gpu-guard.sh` checks all this without a chip. Not guarded: `tools/observe.sh` and `just run`, which open the app on your own desktop.

## The words about commands

`derive/command_words.rs` in `crates/clerse-ui/model` tells in one line what a part of a shell command does, without a network. The open row of a command and a permission card show it when the pointer rests on a part (`derive/command_parts.rs`).

- Our own words are in `command_words/own.txt`, for the basic Unix commands and for gaps in the other list. Each flag was checked against its manual on Linux, except the two of `kubectl apply`. One that means something else on macOS is left out. A command that stands there without a `+` is told from there alone.
- All others come from Fig's list (MIT, `theme/assets/commands.LICENSE`), packed into `theme/assets/commands.bin` by `dev/scripts/tools/pack-commands.py`.
- Both are written alike: `names: text`, one space deeper for what belongs to the line above. `-n=` needs a value, `-i~` may have one attached, `-#` is a number, `'x` is a letter without a dash in the first word (`tar xzf`), and `i >install` has all that `install` has. What stands below `+git` in `own.txt` goes before Fig's words and does not replace the rest.
- Fig does not say which flags have a value. `command_words/values.rs` does, for the commands whose flags people write in one (`-am`) or that start another program (`docker run`). It must name every letter with a value: `-XPOST` would be read as five flags otherwise.
- What neither knows stays unsaid, and so do the words of a program that another one starts: the `-l` in `docker run image ls -l`.

## The terminal engine

`crates/clerse-term` links `libghostty-vt` 1.1.0, a C library written in Zig. `cargo build` and `just check` at the root build it too. It needs `curl` and `tar`, and either [Zig](https://ziglang.org/download/) 0.17.x in `PATH` or a ready library.

### Without Zig

On x86_64 Linux with glibc, load the ready library from our release, unpack it (`zstd`), and name it in `CLERSE_VT_LIBRARY` for every later `cargo` command, best in your shell's profile:

```sh
curl -LsSf https://github.com/Aarosunn/Clerse/releases/download/terminal-engine-b5ca2ad0f45c/libghostty-vt-x86_64-linux-gnu-b5ca2ad0f45c.a.zst | zstd -d -o ~/libghostty-vt.a
export CLERSE_VT_LIBRARY=~/libghostty-vt.a
```

GitHub's machines do the same in `dev/scripts/ci/tools.sh`. On any other machine install Zig: `clerse-ui` links the engine. `cargo build -p clerse-daemon` needs neither.

### How it is built

- The first build fetches two archives (10 MB), compares them with the checksums in `build.rs`, and then compiles for a long time: Zig builds its own build program first. Later builds, of other profiles too, take the finished library and need neither Zig nor a network.
- All of it lies in `ghostty-vt-<version>-<sum>/` of cargo's target folder, about 550 MB, most of it Zig's caches; `cargo clean` removes it. The sum is made from the checksums and the build options, so a change of either starts a new folder.
- A machine need not build it: when `CLERSE_VT_LIBRARY` holds the absolute path of a ready `libghostty-vt.a`, `build.rs` takes that file and starts no Zig. It still fetches the source archive, for the headers. It is taken for x86_64 Linux with glibc only, and only with the sha256 `READY_SHA256` in `build.rs`; anything else stops the build.
- That sha256 belongs to one file, not to the recipe: two builds of the same source can give different bytes. To make a new one, build without the variable in an empty target folder whose path may be public (the library holds it), run `dev/scripts/tools/pack-terminal-engine.sh <target>/ghostty-vt-*/libghostty-vt.a <folder>`, put the "sha256 unpacked" it prints into `READY_SHA256`, and attach that very file to a pre-release `terminal-engine-<first 12 letters of that sha256>`. Those 12 letters and the "sha256 packed" go into `dev/scripts/ci/tools.sh` and `crates/clerse-protocol/tests/ci_zig.rs`, the 12 letters also into the address above.
- The ready library calls `arc4random_buf`, which glibc has only since 2.36. `crates/clerse-term/src/random.rs` provides that function, so that glibc 2.35 is enough. Build the next ready library with the Zig option `-Dtarget=x86_64-linux-gnu.2.35`; that file can then go.
- A new version: change `VERSION` and both checksums in `build.rs`, make a new ready library (a change of the build options needs one too), then run the tests: `tests/header.rs` compares every number, size and offset in `src/engine.rs` with the new headers. The functions declared at its end nobody compares: read them yourself. Renew the licence texts in `crates/clerse-term/licenses/`, which the package installs: unchanged copies from the two new archives (`simdutf-pytorch.txt` is the comment above the CPU detection in `simdutf.h`), but `uucode-unicode.txt` and `hoehrmann-utf8.txt` from `licenses/` in uucode's repository, at the commit that `libghostty-vt-third-party.json` names, as the archive leaves that folder out.
- Licences: `libghostty-vt` is MIT. Compiled into it are simdutf 9.0.0 (Apache-2.0 or MIT), Highway 1.2.0 (Apache-2.0 or BSD-3-Clause), uucode 0.2.0 (MIT and Unicode-3.0), Wuffs 0.4.0-alpha.10 (Apache-2.0 or MIT) and translate_c 2.0.0 (MIT). The list is `deps/libghostty-vt-third-party.json` in its source.

## The shells of the terminal

`crates/clerse-shells` runs one shell in a pseudo terminal (pty) of its own. `open` gives a `Shell` (write, resize, close, `is_busy`) and an `Output`, whose `next` gives the bytes, then the end of the shell once, then nothing. It needs a tokio runtime, and Linux 5.11: it finds a session in `/proc` and hears the end of a process through its pidfd. On other systems the library is empty.

`Kept` holds the last bytes a shell showed, up to a limit, each with its number and the size it was shown at, so a window that opens later can have them (`src/shown.rs`). The keeper feeds it.

- **The environment is all of what is given.** Nothing is inherited, no ignored or blocked signal either, and no open descriptor but the terminal, also none that we were started with ourselves (`close_range`, which gives the Linux version above).
- **The end is that of the shell's process**, not of the terminal: a background program can hold the terminal longer, and a shell can close it and open `/dev/tty` again. So we hold the shell's side open too, and a read that fails with `EIO` only comes after a `vhangup` (`login` makes one). After the end, `next` still gives what the system held, 64 KB at most: Linux holds less (`drivers/tty/pty.c`, `n_tty.c`), and a background program that prints on and on cannot put the end off.
- **`next` can be dropped while it waits** and loses nothing. A `write` that is dropped may have typed a part. After the shell's end, `write` fails with `BrokenPipe`.
- **The shell is reaped only when both `Shell` and `Output` are dropped.** Its process number names the session, and until then the system gives it to nobody else, so `close` reaches nothing foreign. If the shell still runs then, it is killed; only `close` also ends what runs in it.
- **`close` cannot signal a program of another user**, such as `sudo`. When the shell ends, the system hangs up what has the foreground. What still runs after the 3 s makes `close` fail.
- **Where `/proc` hides processes** (`hidepid`, a security module), sessions are still found, because `getsid` tells them and not a file. A program in the background whose state may not be read counts as stopped, so `is_busy` says yes. With `hidepid=2` the system does not even list a program of another user, or one that lets nobody look into it: `close` then does not wait for it. The shell itself is always waited for.
- Only `src/pty.rs` holds unsafe code. Between fork and exec it makes only system calls and what signal-safety(7) allows.

### The keeper

The program `clerse-shells` (`src/keeper.rs`) holds these shells for the daemon. What it must do is in [TERMINAL.md](spec/TERMINAL.md), its messages in `keeper.rs` of `clerse-protocol`. The daemon starts it with the first terminal, from beside itself. Without it the daemon runs as ever, and only a terminal says that it is not installed. `cargo build -p clerse-daemon` alone does not build it; `cargo build`, the package and our scripts do.

**To end a keeper of your own** by its number, which also ends its shells: each one names its data folder, so look for that and never end them all by name.

```sh
pgrep -a clerse-shells    # 12345 clerse-shells /path/of/the/data/folder ...
kill 12345
```

| File in `src/keeper/` | |
|---|---|
| `lock.rs` | `shells.start.lock` and `shells.lock`, the wait for a keeper that is there already, the socket |
| `leave.rs` | the second process: what the first one hands it, and the pipe on which the first one hears that it is ready, or why not |
| `door.rs` | who holds `canvas.db.lock`, from `/proc/locks`. It takes no lock and reads nothing in the file |
| `shells.rs` | which shells there are, the limit of 32, and when the keeper ends |
| `held.rs` | one shell: its last bytes, its size, whether something runs in it, what is typed |
| `connection.rs` | one connection: its calls, its answers, the changes it is told |

- **The lock outlives the first process** because `flock` belongs to the open file, and the second process gets that same open file as its stdin; the socket comes as its stdout. So nothing may unlock it by hand. It is a fresh start of the program and not a bare fork: then no thread, signal setting or descriptor of the first one is left in it. Who starts the program with `--second-process` by hand is refused, because he has no such lock.
- **The system names the first process, which is gone, as the one that listens.** So who connects cannot learn the keeper's number from the connection.
- **A start that has to wait has helper threads**, one that blocks on the lock and one that asks the socket; the first process waits for the word of either. They are only in the first process. It starts the second one with `Command`, and between fork and exec `clean_in_its_own_session` makes only system calls, so it does not matter in what state another thread was. The umask, which counts for the whole process, is changed only for `bind`: no helper creates a file. Without a wait there is no helper.
- **The listening socket is an `AsyncFd`** and not tokio's `UnixListener`: that one stays ready after an error and would fail again at once, here the readiness is cleared and the next connection sets it. `door.rs` looks before the connection is accepted, so that a missing descriptor is never taken for a no, and closes what it opened, so one free descriptor is enough. It looks only once somebody is in the queue: who connects as the daemon had the lock before, so the look cannot come too early for him.
- **`/proc/locks` names a file by device and inode.** On btrfs that device is not the one `stat` gives but that of the whole file system, which `/proc/self/mountinfo` has. The list is read in pieces and can miss a line when another lock ends in between; so it is read up to three times before the answer is no.
- **One thread runs all of the keeper.** Only the start of a shell gets a thread of its own, because a folder on a network that hangs would stop all others. State is changed between two `await`s, never across one, so two calls never see it half changed.
- **A shell that is being opened has its place already.** It counts for the limit and keeps the keeper alive, and a call that names it waits until it is open; a `read` with `wait` only for its 30 s.
- **What waits for a connection that does not read holds no shell**, only a weak pointer to it. Otherwise a closed one would keep its 2 MB and its descriptors until that connection ends.
- **When the keeper itself cannot read a terminal any more**, its shell is told as ended without a reason.

`cargo nextest run -p clerse-shells` takes about 12 s: some tests wait for a time the program has to keep, such as the 3 s after which `close` kills. It builds the terminal engine too, because one test compares pictures. The tests of the keeper start the real program in short folders `/tmp/ks*` and end it by its number. `tests/with_daemon.rs` does the same in `/tmp/kd*` with the real daemon: the test program itself runs as the daemon, so this crate's tests build `clerse-daemon` too.

## A far machine in a test

`crates/clerse-far` is for tests only (`architecture.rs` refuses it elsewhere): another machine behind `ssh`, and a line to it that is slow and cut at will. Name it under `[dev-dependencies]`: `clerse-far = { path = "../clerse-far" }`.

```rust
let machine = Machine::with_daemon("allow");  // or Machine::start(), without a daemon
let line = Line::to(machine.at());
line.delay(Duration::from_millis(200));       // there and back; also bandwidth(bytes per second)
let out = machine.ssh(line.at()).arg("ls").output();
line.swallow();                               // nothing arrives, nobody is told; carry_on() ends it
line.cut();                                   // ends the open connections; new ones go through
line.cut_at_random(Way::Back, 0..50_000);     // or cut_after(way, bytes)
```

- **The machine** is an `sshd` in `bwrap`, on a free port of 127.0.0.1, with keys of its own and the user `far`. Its home is in memory. Of this computer it has `/usr` and the network, no other file and no process, so a path of one side means nothing on the other. It ends with the value, or with the test's process: `src/init.sh` is process 1 there and waits for its input to close, and with process 1 the kernel ends all others.
- **Its daemon** replays `dev/fixtures/claude/<name>.ndjson` and listens on `SOCKET`, the key beside it, both paths of the far machine. Its log is `/tmp/daemon.log` there. The first test that asks builds the daemon, in a folder `clerse-far/` of its own in cargo's target folder, so that no program another test runs is replaced. That took three minutes and 900 MB in January 2027; later only what changed is built.
- **A machine without Clerse**, for what installs it: `Machine::without_daemon("allow").start()`. Before `start`, `.stand_in("/usr/bin/uname", script)` puts a script in the place of a program there, and `.room(bytes)` gives it a home that is really full after so many bytes. `clerse_far::daemon()` is the program to install.
- **`machine.ssh(..)`** reads neither `~/.ssh` nor an agent nor the system's settings. Add options first, then the command.
- **The line** is a proxy without root. What is set holds for open connections too; the bandwidth is that of each connection and each way. What was swallowed arrives after `carry_on()`, as TCP would send it again. `cut_after` counts over all connections; the receiver gets exactly that many bytes and then the end, also while it still sends; everything else is shut at once. A cut closes with a reset, because a sender that waits for room would learn of a normal close only seconds later. A connection the line has not accepted yet is not cut.
- **Random cuts** are numbers of bytes, so they come again when the same is sent. Each is printed with its seed: run the test again with `CLERSE_FAR_SEED=<seed>`, or begin with `Line::seeded`.
- **Needed:** Linux, `bwrap`, `ssh` and `sshd`. When one is missing the test fails and names it.

## Repository layout

| Path | What it is |
|---|---|
| `crates/clerse-protocol` | Every message, record and event of the socket (serde types), socket and data paths. No I/O but the key file (`key.rs`), which whoever opens or shares the socket uses, and the look at who holds the data folder (`bridge.rs`). |
| `crates/clerse-daemon` | SQLite store, permission bridge, session pool, socket server, the drivers for `claude`, `codex` and `agy`, features (side questions, chat, plan, context, views, …), and the stand-in CLIs. |
| `crates/clerse-far` | For tests only: another machine behind `ssh`, with a daemon and the fake CLI, and a line to it with delay, little bandwidth and cuts. See [A far machine in a test](#a-far-machine-in-a-test). |
| `crates/clerse-genui` | The figures an agent draws in a reply: reads the text of a `ui` block, lays it out, forms it and paints it. Knows neither the daemon nor the app; tried out in `dev/genui`. In the app: `crates/clerse-ui/src/figures/` puts them in the place of their code blocks. |
| `crates/clerse-sprig` | What a sprig, an extension of Clerse, gives both programs: its name, its pieces as plain words, and the switch file. It knows neither the daemon nor the app; what needs a window is `sprig.rs` in `crates/clerse-ui/theme`. See [SPRIGS.md](spec/SPRIGS.md). The list is set once in a process, so a test that starts sprigs needs `cargo nextest`, which gives each test its own. |
| `crates/clerse-ui` | The window (GPUI, program `clerse`), one folder per feature: what is drawn, and what takes keys and clicks. It names the modules of `clerse-model` as its own, so `crate::state` is found in both. |
| `crates/clerse-ui/model` | `clerse-model`, what the window shows and why, without drawing it: the state, what one screen holds (`derive/`), undo, Markdown, the places on the canvas. It knows neither `clerse-ui` nor the daemon; its tests run without either. Helpers that tests of `clerse-ui` borrow are behind the feature `test-support`. |
| `crates/clerse-math` | Math that is typed and drawn inside a text: what a key changes, reading and writing LaTeX, and where each sign and the cursor go. In an open bracket of a formula every key belongs to the formula, words too, until the bracket is closed or a new line, a backtick or a dollar ends it; the switch gives the typed text back. Between two dollar signs, as in code, no formula begins: a formula there turns back into the letters that were typed. It knows no window and no app; it holds the font STIX Two Math. |
| `crates/clerse-shells` | One shell in a pseudo terminal of its own: open, type, read, resize, close, hear its end, ask whether something runs in it. Raw bytes only. And the program `clerse-shells`, the keeper, which holds such shells for the daemon and goes on without it. The daemon starts it and the package installs it; see [The shells of the terminal](#the-shells-of-the-terminal). The design is [TERMINAL.md](spec/TERMINAL.md). |
| `crates/clerse-term` | The terminal engine: takes the bytes a shell prints and gives the rows of the screen, which of them changed, the history, the last command with its output, the selected text, what a chat takes of it all, the answers for the program, and the bytes it gets for keys, pastes, the mouse and focus, with Ghostty's `libghostty-vt`. In the app `crates/clerse-ui/src/terminal/` turns its cells into rows to draw, and `TerminalCardView` there is one card with keys, mouse and pastes; only the fixture `terminal-card` opens it yet. See [The terminal engine](#the-terminal-engine). |
| `crates/clerse-ui/theme` | Design tokens, bundled Geist fonts, components, shape painters. Formulas in replies: before Markdown reads the text, `src/markdown/formulas.rs` of `clerse-model` puts a heading of the same length in the place of each one, and `reply_formula.rs` here draws them with RaTeX. |
| `crates/vendor/gpui-0.3` | What the app is built with: gpui 0.3.0, its Linux part, its renderer over wgpu, and wgpu-hal, with our patches (`CLERSE.md` there; state: `docs/status/gpui-0.3.md`). |
| `crates/vendor/{gpui,taffy,blade-graphics}` | Not used any more, kept as the way back: gpui 0.2.2, its layout engine taffy 0.9.0 and what it draws through, blade-graphics 0.7.1, with a few patches, listed in the `CLERSE.md` of each. |
| `dev/clerse-tape` | Record and replay of the daemon socket. The window links it only with `--features replay` (`just replay <tape>`). |
| `dev/fixtures/` | Sanitised recordings of the real CLIs (`claude/`, `codex/`, `agy/`) and of the daemon socket (`tapes/`), used by the tests. |
| `dev/scripts/` | `test/`, `tools/` (screenshots, measuring), `real/` (spends quota). Each script's header says how to run it. |
| `dev/packaging/` | Arch package: `PKGBUILD`, desktop entry, icon. |
| `docs/artifact/` | Clickable HTML prototype of every screen; the design source the app is ported from. |
| `docs/spec/` | [SPEC.md](spec/SPEC.md) (decisions, architecture, how the app works), [PROTOCOL.md](spec/PROTOCOL.md), [DRIVERS.md](spec/DRIVERS.md), [DECISIONS.md](spec/DECISIONS.md). |
| `docs/media/` | The pictures of the README. |
