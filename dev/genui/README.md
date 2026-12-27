# genui: Claude draws its answer (proof of concept)

Claude writes a small language in a fenced `ui` block inside its normal reply; it is parsed while it streams and drawn natively, forming as it arrives. The engine is the crate `crates/clerse-genui`; this folder is its workbench: the player, the recorded replies, the scripts and the build for the web. v3 of the Clerse Artifact uses that build (`docs/artifact/versions/v3/`).

- Watch: `just genui` replays real recorded replies at their real speed. Next / Previous (← →), Again (space), Slow (s, 5x slower), Text (r, what Claude wrote), t jumps to the end. "New drawing" / "Old drawing" (o) plays the same reply the other way.
- Two ways of forming (`build::Look`), to compare: the old one puts every part up the moment its text arrives. The new one (default) evens out the bursts (`pace.rs`, about 0.3 s behind), shows outlines for what is coming, and draws trees, logic, circuits and plots stroke by stroke once their text is complete (`score.rs` finds the order and evens out the ink; `TEMPO` there is the speed, 2 = twice as slow; `is_drawn` in `build/mod.rs` is the switch for which kinds).
- How it works: the table below, `prompt.md` (what teaches Claude the language).
- `samples/`: real replies (Haiku, Sonnet, Opus; the model is shown top right). Never hand-edit; re-record.
- Record new ones (REAL QUOTA, own cap of $10): `CLERSE_REAL=1 python3 dev/genui/record.py --model haiku --effort low --out DIR` (`--cases cases-wide.json` for the loosely worded prompts, `cases-cards.json` for one block = one card).
- Checks (free): `cargo nextest run -p clerse-genui` (both ways: every cut, damaged replies, nothing jumps; for drawings: no stroke out of nowhere, logic from left to right, an even ink rate, nothing moves; `GENUI_SAMPLES=DIR` for other recordings), `look.sh` (pictures at exact moments; `LOOK_ARGS=--old` for the old way), `speed.sh` (frame times).

## The code, file by file

Files without a folder are in `crates/clerse-genui/src/`. Data flow: reply text → `pace` → `lang` → `build` → `motion` → `paint`. Only `paint` and the player (`dev/genui/src/main.rs`) know gpui, so forming is tested frame by frame without a window.

| File | What it does |
|---|---|
| `pace.rs` | Text arrives in bursts and is let out at an even speed, about 0.3 s behind (`LAG`). Moves in fixed 4 ms ticks, so the frame rate changes nothing. |
| `lang.rs` | Parses the whole reply again on every delta. Forgiving: whatever part has arrived is a value, marked done or not. |
| `build/` | One function per component: parsed values to a tree of `Node`s at a width. A name not written yet holds its room with an outline; what nothing can draw shows as its own source. |
| `layered.rs` | Places boxes in layers and routes the edges between them (`Flow`, `Logic`). |
| `score.rs` | The stroke order of a drawing. Ink spreads by touch at one speed; then the clock is bent so the ink of the whole figure flows evenly. `TEMPO` is the speed. |
| `motion.rs` | The one animation layer. Nodes are matched by key path; all movement is the same critically damped spring, so things laid out together stay attached on every frame. A figure with a `play` is laid out once and its parts come in at their cues. |
| `figure.rs` | One figure over its life: its text, its width, its movement. The app and the web build use this. |
| `paint.rs` | Draws a frame with gpui, at a place and a scale. |
| `dev/genui/web/` | The same engine without gpui as WebAssembly, for v3 of the artifact: `dev/genui/web/build.sh docs/artifact/versions/v3/genui-engine.js` after a change of the engine. Needs `wasm-ld` and Rust's `wasm32-unknown-unknown` library (Arch: `rust-wasm`; or unpacked anywhere, with `WASM_SYSROOT`). `page.rs` mirrors `paint.rs`: change both. |
| `node.rs` | The plain data in between: `Node`, `Kind`, `Enter`, `Cue`, `Play`. |

`look.sh <out-dir> <times> <sample.json>...`: times are `end` or fractions from the first word to the last (`0.2,0.5,end`); env `LOOK_SIZE`, `LOOK_BIN`, `LOOK_ARGS`. `speed.sh <sample.json>...`: needs a release build. The code has no comments (`crates/clerse-protocol/tests/comments.rs`); the ones it had are in commit `c36672d7`.
