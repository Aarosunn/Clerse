# docs

- `spec/SPEC.md` -> current spec: principles, locked decisions (§4), architecture, how the app works today, not-built seams, account rules
- `spec/PROTOCOL.md` -> socket wire contract between the daemon and any client
- `spec/DECISIONS.md` -> ADRs: why each decision or change (one entry per number)
- `spec/DRIVERS.md` -> how each CLI (Claude Code, Codex, Antigravity) can be driven: capabilities, differences, open tests
- `status/` -> `UNSETTLED.md` (open questions for the owner), `live-progress.md` (side-chat inbox), `release-v0.2.0.md` (draft release notes), `cost-ledger.csv` (real `claude`
  spend; the cap check reads it), `overnight-run-state.md` (state of the running v0.2.0 run), `speed-log.md` (its log of time and waste)
- `plans/` -> what is next:
  - `next.md` -> what is left: before the release, open items, small open points, later work, deferred keyboard work
  - `v020-run.md` -> the approved plan of the v0.2.0 run
  - `ideas.md` -> idea bank (nothing decided) and the measurements behind it
  - `autonomous-runs.md` -> rules, runners and lessons for hands-off runs
  - `core-architecture.md`, `roadmap-ideas.md` -> owner's local drafts (untracked)
- `artifact/map/` -> the feature map: every feature and plan on one canvas (Clerse Artifact > Workhub > Feature map); the data is
  in `map-data.js` (its head explains the fields), the still pictures in `pictures/` (made by `pictures/capture.cjs`)
- `artifact/` -> the published HTML prototype "Clerse Artifact" (every screen, the deck, the benchmark data); the design
  source the app is ported from. `versions/v2/` shows what the app does in v0.2.0: change it together with the app. Files load each other by relative path. Layout: `CLAUDE.md`. `versions/before/` is a
  frozen snapshot: never edit
- `media/` -> images and gifs used by the root `README.md`

Outside `docs/`: `crates/` (the code), `crates/vendor/gpui` (patched gpui), `dev/packaging/` (Arch package), `dev/scripts/`
(test and measuring scripts) and `dev/fixtures/` (recorded output of `claude`, `codex` and `agy`, and socket tapes; the tests replay them), and
the root `justfile` (short names for the usual commands). The early mockups (`design/`) were removed on 2026-12-20;
they are in git history at tag `pre-restructure-2026-12-20`.
