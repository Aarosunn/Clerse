# Port run 2 state

The one source of truth for `docs/plans/port-run-2.md`. Status: todo / doing / done / reverted / stuck / blocked by
<id>. Re-read the plan's Rules and Safety at every batch start. Port-safe = the `refs/port-safe/<name>` the launcher
saved (a stuck or bad batch is reverted to it). Calls = judgement calls made (one line, for the owner).

Start: main at `03adf7c` + prep commits; baseline 957 passed, 13 skipped. Night 1: `docs/status/port-run-state.md`.

| Batch | Lane | Status | Depends on | Port-safe | Commits | Shots | Calls / notes |
|---|---|---|---|---|---|---|---|
| C0 shared components + component map | A | todo |  | | | | |
| C5 chat default size | A | todo | C0 | | | | |
| C6 resize handles | A | todo | C5 | | | | |
| C7 reset size | A | todo | C6 | | | | |
| C8 drag chat | A | todo | C7 | | | | |
| C9 drag carries section | A | todo | C8 | | | | |
| C10 overlap push-down | A | todo | C9 | | | | |
| C11 Section button | A | todo | C10 | | | | |
| C12 full screen | A | todo | C11 | | | | |
| C13 branch placement + hover icon | A | todo | C12 | | | | |
| C14 Tidy tiles Views | A | todo | C13, C15 | | | | |
| C20a+C24a slash_commands + subagents in parser/protocol | B | todo | C0 | | | | |
| C19d descriptions on request | B | todo | C20a+C24a | | | | |
| C22d file-list RPC | B | todo | C19d | | | | |
| C23d permission modes | B | todo | C22d | | | | |
| C21d /clear | B | todo | C23d | | | | |
| C25d link chain sends changed tabs | B | todo | C21d | | | | |
| review: lane B daemon group | B | todo | C25d | | | | |
| C23u mode pill + approvals-off cue | B | todo | review B daemon | | | | |
| C20b slash menu + natives | B | todo | C23u | | | | |
| C21u /clear in the window | B | todo | C20b | | | | |
| C22u @file completion | B | todo | C21u | | | | |
| C3 composer + menu | B | todo | C22u, C2b | | | | |
| C19u description edit | B | todo | C3, C11, C12 | | | | |
| C24b subagent strip | B | todo | C19u, C11, C12 | | | | |
| C1 rail | C | todo | C0 | | | | |
| C2a Add menu | C | todo | C1 | | | | |
| C2b Working Note editor | C | todo | C2a | | | | |
| C4 keys sheet content | C | todo | C2b | | | | |
| C15 Views list popup | C | todo | C4 | | | | |
| C16 btw history list | C | todo | C15 | | | | |
| C17 hover radials | C | todo | C16, C12 | | | | |
| C25u Progress tab | C | todo | C17 | | | | |
| C26h Hub tapes | C | todo | C25u | | | | |
| C18 retry / edit switcher | A | todo | B, C merged | | | | |
| C24c subagent directory + drop-down | A | todo | C18, C24b | | | | |
| C27 deny note + per-branch tasks | A | todo | C24c | | | | |
| C28 verify and fix pass | A | todo | C27 | | | | |
| end of C: gate, e2e, Fable review, fixes | A | todo | C28 | | | | |

## Log
(one line per resume, stop, merge, takeover or watchdog event; resume notes at every lane boundary; per-step
heartbeat goes to `target-port-run/heartbeat.log` as `<time> <lane>:<batch> <step>`)
