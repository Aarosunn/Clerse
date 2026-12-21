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
  - `parity.md` -> every UX-page behaviour as one row with its state in the app (`scripts/live-rows.sh` reads it)
  - `component-map.md` -> which `clerse-theme` piece draws each UX-page element
  - `autonomous-runs.md` -> rules, runners and lessons for hands-off runs
  - `core-architecture.md`, `roadmap-ideas.md` -> owner's local drafts (untracked)
- `feature-map/index.html` -> one-page map of every feature by state (prototype, app, planned); open in a browser
- `media/` -> images and gifs used by the root `README.md`
- `archive/` -> replaced specs and old logs, kept for the reasoning other docs point at
