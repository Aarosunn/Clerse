# docs

- `spec/SPEC.md` -> current spec: principles, locked decisions (§4), architecture, how the app works today, not-built seams, account rules
- `spec/PROTOCOL.md` -> socket wire contract between the daemon and any client
- `spec/DECISIONS.md` -> ADRs: why each decision or change (one entry per number)
- `spec/DRIVERS.md` -> how each CLI (Claude Code, Codex, Antigravity) can be driven: capabilities, differences, open tests
- `INSTALL.md` -> how to install Clerse
- `DEVELOPING.md` -> how to build, run and test it
- `status/v030-list.md` -> the one to-do list: decisions for the owner, faults, jobs for agents, bigger work, cleanup, what to try by
  hand, and what to do at each release
- `status/` also has `live-progress.md` (side-chat inbox) and `cost-ledger.csv` (real `claude` spend; the cap check reads it)
- `plans/` -> what may come:
  - `ideas.md` -> idea bank, the measurements behind it, and longer notes on ideas that were worked out
  - `autonomous-runs.md` -> rules, runners and lessons for hands-off runs
  - `core-architecture.md`, `roadmap-ideas.md` -> owner's local drafts (untracked)
- `artifact/map/` -> the feature map: every feature and plan on one canvas (Clerse Artifact > Workhub > Feature map); the data is
  in `map-data.js` (its head explains the fields), the still pictures in `pictures/` (made by `pictures/capture.cjs`)
- `artifact/` -> the published HTML prototype "Clerse Artifact" (every screen, the deck, the benchmark data); the design
  source the app is ported from. `versions/v3/` shows what the app does in v0.2.0, plus drawings in the chat: change it together with the app. Files load each other by relative path. Traps: `CLAUDE.md`. `versions/before/` is a
  frozen snapshot: never edit
- `media/` -> images and gifs used by the root `README.md`

Outside `docs/`: `crates/` (the code), `crates/vendor/gpui-0.3` (patched gpui), `dev/packaging/` (Arch package), `dev/scripts/`
(test and measuring scripts) and `dev/fixtures/` (recorded output of `claude`, `codex` and `agy`, and socket tapes; the tests replay them), and
the root `justfile` (short names for the usual commands). The early mockups (`design/`) were removed on 2026-12-20;
they are in git history at tag `pre-restructure-2026-12-20`. The papers of the v0.2.0 run (`plans/v020-run.md`, `plans/next.md`,
`status/overnight-run-state.md`, `status/speed-log.md`, `status/UNSETTLED.md`) were removed on 2026-12-23; read them at tag `v0.2.0`.
