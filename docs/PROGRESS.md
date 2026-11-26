# v0 progress

Acceptance criteria: `docs/SPEC.md` §6.1. Orchestrator updates this file; `ALL DONE` at the bottom ends the overnight loop.

## Tasks
- [x] P0 restructure repo, spec → `docs/SPEC.md`, ADR 0001, fixtures recorded, `clerse-protocol` crate
- [x] D  daemon: store, ipc, claude driver, permission bridge, fake-claude, 21 tests (commit "feat(daemon)")
- [x] U  GPUI client (commit "feat(ui)"), verified visually with fake-claude, screenshots in /tmp/claude-1000/clerse-ui-test/
- [~] I  integration: real-claude socket smoke PASS; final UI e2e after UI review fixes
- [ ] R  independent review (fable) → fixes
- [x] W  docs: PROTOCOL.md, README (re-check against daemon behaviour in R)

## Run log
- 2026-11-26 02:10 — P0 done. Wire format verified live against claude 2.1.332 (4 haiku turns).
- 2026-11-26 02:25 — daemon + ui agents (opus) dispatched in parallel; docs (sonnet) done.
- 2026-11-26 02:40 — daemon done, checks green; fable review of daemon dispatched; ui still running.
- 2026-11-26 03:00 — fable daemon review: 13 findings (no data loss). Added turn.cancel to protocol. Sonnet fix pass dispatched (items 1-13). Note: subagents see a stale session-start CLAUDE.md snapshot and report it as outdated; the file on disk is current.
- 2026-11-26 03:05 — UI done (27 tests). Next: fable review of UI in parallel with daemon fix pass; then I (end-to-end) on default target.
- 2026-11-26 03:25 — daemon fix pass committed (35 tests). Orchestrator fix: only chmod dirs the daemon creates (was: unconditional chmod 700 of the socket's parent, e.g. $HOME).
- 2026-11-26 03:30 — **Real-claude smoke (haiku, ~$0.02) via socket: PASS.** Write → control_request → allow → file created; branch from that reply resumed with context ("hello.txt"); sibling branch Bash rm → deny → graceful end; every assistant node has its own session id; restart → 6 nodes intact. Daemon criteria §6.1 #1–#6 verified against the real CLI.
