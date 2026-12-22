# genui: Claude draws its answer (proof of concept)

Claude writes a small language in a fenced `ui` block inside its normal reply; it is parsed while it streams and drawn natively, forming as it arrives. The app does not use it yet.

- Watch: `just genui` replays real recorded replies at their real speed. Next / Previous (← →), Again (space), Slow (s, 5x slower), Text (r, what Claude wrote), t jumps to the end. "New drawing" / "Old drawing" (o) plays the same reply the other way.
- Two ways of forming (`build::Look`), to compare: the old one puts every part up the moment its text arrives. The new one (default) evens out the bursts (`src/pace.rs`, about 0.3 s behind), shows outlines for what is coming, and draws trees, logic, circuits and plots stroke by stroke once their text is complete (`src/score.rs` finds the order and evens out the ink; `TEMPO` there is the speed, 2 = twice as slow; `is_drawn` in `src/build/mod.rs` is the switch for which kinds).
- How it works: `src/lib.rs` (the pipeline), `prompt.md` (what teaches Claude the language).
- `samples/`: real replies (Haiku, Sonnet, Opus; the model is shown top right). Never hand-edit; re-record.
- Record new ones (REAL QUOTA, own cap of $10): `CLERSE_REAL=1 python3 dev/genui/record.py --model haiku --effort low --out DIR` (`--cases cases-wide.json` for the loosely worded prompts, `cases-cards.json` for one block = one card).
- Checks (free): `cargo test -p clerse-genui` (both ways: every cut, damaged replies, nothing jumps; for drawings: no stroke out of nowhere, logic from left to right, an even ink rate, nothing moves; `GENUI_SAMPLES=DIR` for other recordings), `look.sh` (pictures at exact moments; `LOOK_ARGS=--old` for the old way), `speed.sh` (frame times).
