# genui: Claude draws its answer (proof of concept)

Claude writes a small language in a fenced `ui` block inside its normal reply; it is parsed while it streams and drawn natively, forming as it arrives. The app does not use it yet.

- Watch: `just genui` replays real recorded replies at their real speed. Next / Previous (← →), Again (space), Slow (s, 5x slower), Text (r, what Claude wrote), t jumps to the end.
- How it works: `src/lib.rs` (the pipeline), `prompt.md` (what teaches Claude the language).
- `samples/`: real replies (Haiku, Sonnet, Opus; the model is shown top right). Never hand-edit; re-record.
- Record new ones (REAL QUOTA, own cap of $10): `CLERSE_REAL=1 python3 dev/genui/record.py --model haiku --effort low --out DIR` (`--cases cases-wide.json` for the loosely worded prompts).
- Checks (free): `cargo test -p clerse-genui` (every cut, damaged replies, nothing jumps; `GENUI_SAMPLES=DIR` for other recordings), `look.sh` (pictures at exact moments), `speed.sh` (frame times).
