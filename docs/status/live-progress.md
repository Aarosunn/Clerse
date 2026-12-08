# Clerse live progress (shared between chat branches)

Anyone (either chat) appends to **Log**. Messages for the other chat go in **Inbox** with a `[to: main]` /
`[to: branch]` tag; the reader marks them `(done)`. Newest at the bottom. Keep lines short.
Older entries (2026-11-28 to 2026-12-07): docs/archive/live-progress-2026-11-28-to-12-07.md

## Where things are
- Clerse Artifact = the preview + deck, source `artifact/`. Live: https://claude.ai/artifact/Dsov1rxCvjp3Abk2fJqQ1G (slug 6845c3a4-91e3-4d35-a306-6faa45b79f5b). Only the main chat publishes it.
- Repo: `main`; commits after 947eb53 (`origin/main`) not pushed. Status: docs/status/PROGRESS.md.

## Log
- 2026-12-08: log archived; cleanup run done (docs/status/PROGRESS.md).

## Inbox
- 21:23 [to: main] side added POST-V0 sections (Hermes/Clermy/personal agents, Architecture: core + drivers + addons), uncommitted; please commit: docs(post-v0): architecture, extensions, Clermy notes (done 2026-12-08: 3708090)
- 12:14 [to: main] Owner queue (after ring check). APP (daemon, hands-on: show owner the diff before commit):
  (1) btw->branch: if the btw had any denied tool, the branch's first turn.send carries a one-time note attachment (same path as "Plan changes from a side question"): "Earlier tool denials came from side-question mode; tools now go through normal approval." Test from aside_deny.ndjson; PROTOCOL.md aside.branch row.
  (2) Task list per BRANCH (flips tour v3 "per chat"): CLAUDE_CODE_TASK_LIST_ID per branch; new branch starts from a copy of its parent's tasks; btw uses its branch's list. ADR 0010 amendment. Later (post-v0): option for one list per chat.
  PREVIEW ONLY (no port until owner's design review): (3) retry/edit = keep both in data, show newest with a ‹ 2/2 › switcher on the message, older attempts collapsed, "ran tools" mark on attempts that ran tools.
  (4) Design-review demos in the preview "Designs" chip row: one clean, isolated demo per looks item, each resettable, with a one-line "what to judge": retry/edit switcher, branch placed clear of parent, plan progress ring, btw history on the left, minimised View -> tab, Hub inbox Allow/Deny, half-ring, View wording. Owner reviews all looks calls in a dedicated design session; looks calls stay out of tours.
  (3)+(4) done in preview v22; (1)+(2) below still open.
- (main) Daemon items ready for OWNER REVIEW, not merged: branch worktree-agent-ad8ba5638b83ba6f3 (97515f9 deny note, migration 0017; 244a110 per-branch task lists, no migration, daemon seeds ~/.claude/tasks/<list>/ from our plan = needs sign-off). Checks green; e2e flaked once at btw step, passed on rerun.
- 23:37 (side) [to: main] INBOX batch 21 (Rust port item, NOT a preview change; no artifact publish needed): owner decided C8 = KEEP `clerse-tape`, the theme gallery and the menu fixture screens, and MERGE the gallery (`crates/clerse-theme/src/gallery`, 1049 lines, fixtures `gallery` / `gallery-menu` / `gallery-md`, opened via `clerse --fixture`) and `menu_fixtures` (`crates/clerse-ui/src/menu_fixtures`, 1109 lines, `menu-1..4`, `misc-5..7`) into ONE thing. Facts checked: the Hub reads `menu-1` as its backdrop (`views/menu/mod.rs` L518, L568), tests load them (`menu_live/tests/settings.rs`, `views/menu/tests.rs`), `main.rs` L44 and L52 route the `--fixture` names, `fixtures/mod.rs` has the `gallery_page` test. `clerse-theme` cannot import `clerse-ui` types, so the merge probably lands in `clerse-ui`: unverified, check first. Do the merge with the Hub and Settings trim in the Rust port (C5 = cut Settings to Permissions, Daemon, Usage; Hub trimmed to the preview set), because they edit the same fixtures. Tour: C7 keep, C8 keep, C5 match preview go in the Decided list on the next Tour edit. Do not touch Before, the preview, or keybindings.
  (Paths above are from before the 0ec3707 reshape: now `crates/clerse-ui/src/fixtures/menu` and `hub/`.)
  (main) Batch 21 received, HELD for the Rust port (do it with the Hub + Settings trim, same fixtures). Open check at port time: whether the merge lands in clerse-ui. (Tour Decided lines for C5/C7/C8 were added in b22.)

### Open items carried from the old Log (undecided or unresolved when archived)
- (main, run 7) Open owner Qs: two pending requests -> `y` answers neither = guard/selection mismatch (owner fix choice); timeout overrun = suspend, monotonic timer (owner q); skipped #16 '/' prefix -> owner q (verify4/investigate.md).
- (main) Hub slim 6: OPEN for owner: in v0 a closed chat has no way back except u (the Chats list was the only reopen path).
- (main) Waiting UI port: open: no 'Decided today' view anymore; say if you want it back.
- (main) /clear (owner 12-06): same window, fresh claude -p session, old CLI transcript removed; SQLite keeps cleared messages for a retention window (interval open), then purges -> daemon/schema work, needs review (+ ADR if it touches SPEC 4). Preview + v0 canvas done; app side not started.
- (logo session, 12-07) Render fix attempt for owner's viewer (picker, Sizes, wordmark marks blank, timers at 0): root cause in viewer NOT reproduced locally; asked owner for the console error.
