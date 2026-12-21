# docs

- `spec/SPEC.md` -> original v0 spec: philosophy, locked decisions (§4), architecture, roadmap seams, compliance
- `spec/V010-SPEC.md` -> active v0.1.0 feature rules (its 2026-12-07 tour decisions win)
- `spec/PROTOCOL.md` -> socket wire contract between the daemon and any client
- `decisions/` -> ADRs: why each change from SPEC
- `status/` -> where things stand: `PROGRESS.md` (status + run records), `HUMAN.md` (waiting on the owner),
  `live-progress.md` (side-chat queue log), `cost-ledger.csv` (real `claude` spend), run reports
- `plans/` -> what is next and how to build it:
  - `v0.1.0-slim.md` -> what is still open before the v0.1.0 tag (cut table, open items)
  - `v0.2.0.md` -> owner's decisions for the next version
  - `post-v0.md` -> post-v0 idea bank, nothing decided
  - `decision-change-test.md` -> test plan, not run: change an early decision, redo only what depended on it
  - `parity.md` -> every UX-page behaviour as one row with its state in the app (`dev/scripts/live-rows.sh` reads it)
  - `component-map.md` -> which `clerse-theme` piece draws each UX-page element
  - `autonomous-runs.md` -> rules, runners and lessons for hands-off runs
  - `core-architecture.md`, `roadmap-ideas.md` -> owner's local drafts (untracked)
- `feature-map.html` -> one-page map of every feature by state (prototype, app, planned); open in a browser
- `artifact/` -> the published HTML prototype "Clerse Artifact" (every screen, the deck, the benchmark data); the design
  source the app is ported from. Its files load each other by relative path. `before.html`, `before-menu.css` and
  `before-menu.js` are a frozen snapshot: never edit
- `media/` -> images and gifs used by the root `README.md`
- `archive/` -> replaced specs and old logs, kept for the reasoning other docs point at

Outside `docs/`: `crates/` (the code), `crates/vendor/gpui` (patched gpui), `dev/packaging/` (Arch package), `dev/scripts/`
(test and measuring scripts) and `dev/fixtures/` (recorded `claude` output and socket tapes the tests replay), and
the root `justfile` (short names for the usual commands). The early mockups (`design/`) were removed on 2026-12-20;
they are in git history at tag `pre-restructure-2026-12-20`.
