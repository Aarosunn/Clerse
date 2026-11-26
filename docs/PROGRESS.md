# v0 progress

Acceptance criteria: `docs/SPEC.md` §6.1. Orchestrator updates this file; `ALL DONE` at the bottom ends the overnight loop.

## Tasks
- [x] P0 restructure repo, spec → `docs/SPEC.md`, ADR 0001, fixtures recorded, `clerse-protocol` crate
- [ ] D  daemon: store, ipc, claude driver, permission bridge, fake-claude, integration tests (agent: daemon)
- [ ] U  GPUI client: window, sidebar, canvas, input, modes/keys, permission modal (agent: ui)
- [ ] I  integration: UI ↔ daemon ↔ fake-claude end-to-end demo + screenshots
- [ ] R  independent review (fable) → fixes
- [ ] W  docs: PROTOCOL.md, README

## Run log
- 2026-11-26 02:10 — P0 done. Wire format verified live against claude 2.1.332 (4 haiku turns).
