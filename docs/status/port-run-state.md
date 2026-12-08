# Port run state

The one source of truth for `docs/plans/port-run.md`. Status: todo / doing / done / stuck / blocked by <id>.
Re-read the plan's Rules and Watchdogs at every batch start. Calls = judgement calls made (one line, for the owner).

| Batch | Status | Depends on | Commits | Shots | Calls / notes |
|---|---|---|---|---|---|
| B1 e2e-fake without Read mode | done | | bfc88eb, 5750212 | B1-e2e-plan.png | e2e passes headless (peak 178 MB). It exposed 2 UI bugs, fixed with tests: follow-tail dropped when a turn started; culling ignored scroll offset. Pre-existing, not fixed: a reopened chat shows its top, not its tail. 678 tests |
| B2 real tier: helper, ledger, $50 stop | done | | 2ef2baa, eabefd8, c467406 | | Real tier in `crates/clerse-daemon/tests/real/`; every real claude goes through `scripts/claude-capped.sh` (--max-budget-usd 1 per process, process cap, stdout kept); ledger rows are true spend read from the kept stdout; a provisional reserve row covers killed runs. 1 real run, $0.006. 714 tests |
| B3 shot.sh pointer support | doing | | | | |
| B4 sanitizer + real captures | todo | B2 | | | |
| B5 memory baseline | todo | B1 | | | |
| H1 delete old Hub screens + migration | todo | | | | |
| H2a collections store | todo | H1 | | | |
| H2b sidebar | todo | H2a | | | |
| H3 list | todo | H1 | | | |
| H4a yazi marking | todo | H2a, H3 | | | |
| H4b drag onto a collection | todo | H4a, H2b | | | |
| H5 archived restores on send | todo | H1 | | | |
| H6 Waiting list | todo | | | | |
| H7a Settings shell + Daemon | todo | | | | |
| H7b always-allow rules | todo | H7a | | | |
| H7c Usage | todo | H7a | | | |
| H7d Cost | todo | H7a | | | |
| H8a new canvas folder-first | todo | | | | |
| H8b Hub undo, daemon card, V010 §9 | todo | H4a | | | |
| C1 rail | todo | H1 | | | |
| C2a Add menu | todo | | | | |
| C2b Note editor | todo | C2a | | | |
| C3 composer + menu | todo | | | | |
| C4 keys sheet | todo | | | | |
| C5 chat default size | todo | | | | |
| C6 resize | todo | C5, B3 | | | |
| C7 reset size | todo | C6 | | | |
| C8 drag chat | todo | B3 | | | |
| C9 drag carries section | todo | C8 | | | |
| C10 overlap push-down | todo | C9 | | | |
| C11 Section button | todo | | | | |
| C12 full screen | todo | | | | |
| C13 branch placement + hover icon | todo | | | | |
| C14 Tidy tiles Views | todo | | | | |
| C15 Views list popup | todo | | | | |
| C16 btw history list | todo | | | | |
| C17 hover radials | todo | C15, C16 | | | |
| C18 retry/edit switcher | todo | | | | |
| C19 descriptions on request | todo | | | | |
| C20a slash_commands in protocol | todo | | | | |
| C20b slash menu + natives | todo | C20a | | | |
| C21 /clear | todo | C20b | | | |
| C22 @file | todo | | | | |
| C23 permission modes | todo | B4 | | | |
| C24a subagents parser/protocol | todo | B4 | | | |
| C24b subagent strip | todo | C24a | | | |
| C24c subagent directory + drop-down | todo | C24b, C12 | | | |
| C25 Progress tab + link chain check | todo | | | | |
| C26 tapes for new flows | todo | | | | |
| C27 deny note + per-branch tasks | todo | | | | |
| C28 verify pass | todo | | | | |

## Log
(one line per resume, stop or watchdog event; per-step heartbeat goes to `target-port-run/heartbeat.log`)
- 2026-12-08 01:26 run start (session 1): baseline 673 passed / 2 ignored (test peak 306 MB); MemAvailable 18 GB, disk 46 GB; preview server `port-artifact-http` on 8740; morning page artifact 511c3f1b; cap wrappers in `target-port-run/bin/`.
