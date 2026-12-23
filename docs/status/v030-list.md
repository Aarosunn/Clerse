# Work list for v0.3.0
Written 2026-12-23, against main at 4544d5e0. Line numbers are from that commit; search for the name if a line has moved.
Everything with a `path:line` was looked up in the code, by reading only. "From the notes" means: a tester saw it, the code was not checked.
Remove an entry when it is done or decided. "The daemon" is the background program that runs the CLIs; "the app" is the window.

## 1. Needs the owner's decision
Behaviour and safety first, looks after that. Agents leave these alone until there is an answer.

1. **Answers given in the Hub's Waiting list.** They wait 5 seconds for an undo; quitting sooner drops them. Send them at quit, or keep it so? Recommended: send them. (`crates/clerse-ui/src/hub/live/mod.rs:268`)
2. **Which `claude` program is started.** Any program running as you can change that path over the socket. Take the setting out of the socket and keep only the environment variable, or accept it? Recommended: take it out. (`crates/clerse-daemon/src/drivers/claude/command.rs:20`)
3. **Codex asks for a card just to read a helper agent's result.** Allow this one call of our own without a card, or keep asking? Recommended: allow only this call. (`crates/clerse-daemon/src/features/agent_tools.rs:16`)
4. **Calls no one uses.** Stop without a message (it stops every chat), stop for a side question, and the function that really erases deleted chats. Remove them, or give them a button? Recommended: remove the first, give side questions a Stop button, and decide the third with question 5.
5. **Deleted chats are never erased.** Add "Erase deleted chats" to Settings, or keep everything? Recommended: add it, never by itself. (`crates/clerse-daemon/src/data/store/purge.rs:24`)
6. **Old recordings in the public git history** hold a login's expiry time, a socket path and real limit values. A search found no token, mail address or name. Rewrite the history, or leave it? Recommended: rewrite once, before others clone it.
7. **Side questions read files without a card.** They can also run what your allow rules permit. Sign this off (ADR 0007 in `docs/spec/DECISIONS.md`)? Recommended: yes.
8. **Task changes made by a side question.** Only ticks reach the chat's plan; new, renamed or deleted tasks do not. Mirror the rest, or leave it? Recommended: leave it. (`crates/clerse-daemon/src/features/plan.rs:108`)
9. **Stop also ends the chat's agents.** Keep, or give agents their own Stop? Recommended: keep.
10. **Replies started by an agent's end** have no limit on their number. Add one? Recommended: no, but watch the cost.
11. **Daemon crash.** Should the app start it again by itself, or keep offering "Try again"? Recommended: keep the button, so that a crash is seen.
12. **Codex asks for every `git commit`.** Leave, or allow it by a rule? Recommended: leave.
13. **A card can still come after "Always allow"** when a hook or a safety check asks. Keep? Recommended: yes.
14. **Commands an agent detached on purpose** go on after Stop. Hunt and end them? Recommended: no.
15. **Many chats make one long column.** Place new chats in several columns? Recommended: yes. (`crates/clerse-ui/src/canvas/section.rs:711`)
16. **Show Claude's thinking?** It is stored already. Not at all, or as one closed line to open? Recommended: the closed line, later.
17. **Older Claude models in the picker?** Recommended: leave them out.
18. **Typing `/co` and Enter picks `/compact`.** Change the order? Recommended: leave it. (`crates/clerse-ui/src/chat/slash.rs`)
19. **Graphics card.** Clerse uses the integrated one. Keep? Recommended: keep, after one look on your own screen.
20. **Reply font:** Geist 14, or the design page's serif 16.5? Recommended: Geist.
21. **About 160 texts exist only in the app,** not on the design page. Which stay? Recommended: go through them once, in one sitting.
22. **One look together at small differences:** times in whole seconds, grey tones, panels off by 2-3 px, "Try again" 2 px over the text box in a narrow window, a chain sign that looks like a button, and the six app and page differences in `docs/status/UNSETTLED.md`.
23. **The logo that did not show.** We could not repeat it. Where did you see it, and does it still happen?
24. **One test fails now and then under load** because two messages can come in either order. May it accept both? Recommended: yes, if losing the text is still checked. (`crates/clerse-ui/src/app/client/tests.rs:573`)
25. **Overnight watchdog:** may it start runs in Bypass mode? Recommended: no.
26. **Old things to delete:** the refs under `refs/port-safe/`, four `archive/` tags, nine older previews. Recommended: delete all three.
27. **Read and approve the foundations:** ADR 0001 and 0002, and `docs/spec/PROTOCOL.md`, which grew without your review.
28. **Data folder:** keep the system's usual places, or put all under `~/.clerse/`? Recommended: keep.
29. **45 W power limit at startup.** Only worth a service if the heat bothers you.
30. **Undo takes a whole branch with its answers.** `u` removes the branch you made last, also hours later when it is full of work; the only sign is a small line. `ctrl-r` brings it back, but only until your next action that can be undone; after that the app has no way back (the messages stay in the database). Keep, or let undo skip a branch that has answers? Recommended: skip it and say so; a deleted branch with answers then needs its own button. (`crates/clerse-ui/src/state/chats.rs`, `undo_step`; the test `a_branch_with_running_shells_asks_before_it_goes` expects today's way)

## 2. Faults a user can meet
Worst first. "Job n" means that part 3 has the fix as a job.

1. **An answer from the Waiting list is lost** if you quit within 5 seconds. `crates/clerse-ui/src/hub/live/mod.rs:279`. Fix: send held answers in the closing step (`crates/clerse-ui/src/app/workbench/unsent.rs`). Waits for decision 1.
2. **The window freezes** while you attach a file from a drive that does not answer. The file is read on the thread that draws. `crates/clerse-ui/src/chat/attach.rs:37`. Job 1.
3. **Stop can miss an agent's report.** If Stop waits behind a message being sent, a report turn that has begun meanwhile runs on. `crates/clerse-daemon/src/execution/pool.rs:180`. Job 2.
4. **Long command output is cut to 4,096 bytes before it is stored.** The rest is gone. `crates/clerse-daemon/src/drivers/rpc/event.rs:8`. Fix: see part 4.
5. **A very large Claude edit looks like an edit without a change.** `crates/clerse-daemon/src/drivers/claude/parser.rs:994`. Job 17.
6. **"Nothing from Claude for 5 min" can come late.** An event of an unknown agent counts for every chat that waits for agents. `crates/clerse-ui/src/state/heard.rs:60`. Job 18.
7. **An agent sent to the background after its start may read as done.** `crates/clerse-daemon/src/features/agents.rs:808`. Fix: needs a real recording first.
8. **Starting an agent can be refused under load,** when Claude's own line about the call comes over 2 seconds late. `crates/clerse-daemon/src/features/spawned.rs:28`. Job 6.
9. **A canvas layout that cannot be read** is put aside and the canvas starts fresh. Only the log says so. `crates/clerse-daemon/src/communication/socket.rs:957`. Fix: a notice in the app (protocol).
10. **An archived chat keeps its CLI process** for up to an hour. `crates/clerse-daemon/src/execution/pool.rs:262`. Job 4.
11. **A failed send leaves its attachments in the database.** Only disk space is lost. `crates/clerse-daemon/src/execution/start/store.rs:131`. Job 3.
12. **Codex rows can show `/usr/bin/zsh -lc "..."`** around the command. `crates/clerse-daemon/src/drivers/codex/translate.rs:747`. Job 7.
13. **The `@` file list can leave files out without a word** in large folders. `crates/clerse-daemon/src/features/files.rs:14`. Job 10.
14. **The context meter stays empty for an hour** after one failed question. `crates/clerse-daemon/src/features/context.rs:29`. Job 16.
15. **Queued messages do not show their files.** The tray lists text only. `crates/clerse-ui/theme/src/components/composer.rs:426`. Fix: a file count at the line's end; needs a look.
16. **Two-finger scrolling may do nothing** after a mouse wheel was used, on compositors that do not name the source. Found by reading. `crates/vendor/gpui/src/platform/linux/wayland/client.rs:1783`. Job 35.
17. **Answers to several questions stand in one line** without their questions. `crates/clerse-ui/src/state/mod.rs:144`. Job 9.
18. **A web address without link marks cannot be clicked.** `crates/clerse-ui/src/markdown/mod.rs:31`. Job 12.
19. **Times that are not true:** a new agent reads "1m" at once (job 11); tools that ran side by side have their times added up (job 14).
20. **"also edited in ..." can hold a whole first message** as the name. `crates/clerse-ui/src/derive/items.rs:684`. Fix: use the short window title; needs a look.
21. **Only the first of several files dropped on a View card is used.** The app says so. `crates/clerse-ui/src/app/workbench/clicks.rs:163`. Fix: one card for each file.
22. **Costs can stand on the wrong day,** an hour off, across a clock change. `crates/clerse-daemon/src/data/store/cost.rs:90`. Job 19.
23. **Claude's transcripts of very long folder paths are never deleted.** `crates/clerse-daemon/src/features/transcripts.rs:37`. Fix: needs a recording of how Claude shortens such names.
24. **From the notes, conversation:** a second message in a chat that does not exist yet stays in the text box; undo of a retry does not say that files stay as they are; the status line is wrong for a moment after clearing the queue and undoing it.
25. **From the notes, windows:** an agent's window is gone after reopening Clerse; Waiting looks empty while the 5 seconds run; a folder question with several typed messages shows only the first; minimising some cards leaves no sign.
26. **From the notes, seen once:** a message of 58 KB was drawn empty.
27. **From the notes, not settled:** the cost of an empty Claude turn may count twice; an image from a linked View may be dropped for Antigravity when its session cannot be resumed; a slow call may hold up all windows.
28. **Found on 23 December with the real Claude** (seen, not looked up further):
    - After you refuse an agent's request in your own words, the chat above does not know it and offers to undo the agent's work.
    - "Stop" while `/compact` and a question wait puts both into the text box as one text; Enter then sends them as one. Fix: ask again as two turns.
    - One agent alone cannot be stopped in the app: Ctrl+C in its window stops the reply and all agents (`crates/clerse-ui/src/state/keys.rs`, `stop_turn`). The daemon can stop one.
    - Cards for Edit and Write have no "deny and tell why" (`crates/clerse-ui/src/derive/items.rs`). A command of 40 lines pushes the buttons out of sight. A question of a hook adds two lines "Clerse does not know this part".
    - "No, leave them out" also drops the folder's `ask` rules, and the card does not say so. The tip of Bypass says "no permission prompts at all", but `ask` rules still show cards.
    - `/clear` while Claude's own agents work: they go on, but no window shows them. A permission request of before the `/clear` is only in Waiting.
    - "Changed by commands" also names Python's cache files when a folder has no `.gitignore`; is missing when the daemon was killed during the reply; and with "Maybe" in front can name files of other chats (Codex test, F69 to F71).
    - `/compact` with words behind it on the same line goes to Codex as a message and compacts nothing. `/clear` during a reply is refused with a small line and is gone from the box.
    - The line from a card to another chat runs over that chat's text and strikes a line through.
    - The row "Changed by commands" cannot be opened to see all files. A picture without text cannot be sent. Tables ignore how columns are aligned.
    - The status line can show another chat's news. The agents' chip counts stopped agents as done.
    - With a folded branch shown through the `2/2` counter, the text box still names `main`, but the message goes to the branch (`crates/clerse-ui/src/derive/windows.rs`, where the box gets its name). Do this one first.
    - Ctrl+A does not select the text in the "Add a workspace" path field, so a typed path is added to the old one.
    - `/compact` needs Enter twice, `/clear` once. `/btw …` typed into the box goes to Claude, which does not know it.
    - A queued message with a blank line in it shows only its first paragraph. "A turn is running: stop it first" stays after the turn has ended.
    - After a finished `/compact` the next message starts a new `claude` process; the old one stays for up to an hour (about 185 MB). Cause not known.

## 3. Jobs an agent can do alone
Size S: up to two hours. Size M: one long sitting. Best value first. Before you start:
- Check that the fault is still there: write the failing test first. If it does not fail, say so and drop the job.
- Use only the fake CLIs. No real quota, no real login. Never loosen a test or raise a limit, also not the one on comment lines.
- One branch for each job. The proof below comes on top of `just check`.
- Jobs marked *protocol* change what app and daemon say to each other: type, test, `docs/spec/PROTOCOL.md`, then the owner reads it before the merge. Run these one after another (17, 18, 19, 33).
- "Apart from" names the jobs that touch the same files. Do not run them at the same time. No such line: the job stands alone.

1. **Read attached files in the background** (M). `crates/clerse-ui/src/chat/attach.rs:37`, `state/send.rs:28`, `chat/composer.rs:728` in the same crate. Do it as View cards do (`app/workbench/clicks.rs:135`). Proof: a test with a reader that is held back; typing still works, the file appears after release, and a send meanwhile loses nothing. Apart from 5.
2. **A waiting Stop also ends a report turn that has begun** (M). `crates/clerse-daemon/src/execution/pool.rs:180`, `communication/socket.rs:1001`. Proof: daemon test: send, Stop behind it, an agent ends in between; no reply runs afterwards. Apart from 4, 31, 33, 34.
3. **A failed send leaves no attachments behind** (S). `crates/clerse-daemon/src/execution/start/store.rs:51-147`. Store all in one transaction, or remove them on failure. Proof: make storing the message fail; the attachments table is as before. Apart from 28.
4. **Archiving a chat ends its idle process** (S). `crates/clerse-daemon/src/features/chat.rs`, with `end_resting` in `execution/pool.rs:262`. Only at rest, never while a reply or an agent runs. Proof: archive with the fake CLI: the process is gone; restore and send: the chat goes on. Apart from 2.
5. **A dropped folder gets a clear message** (S). `crates/clerse-ui/src/chat/attach.rs:44` says "not a file". Say that folders cannot be attached and that `@` names files. Proof: the test in `app/workbench/tests/composer.rs:970` with the new words. Apart from 1.
6. **Wait longer for Claude's line about a new agent** (S). `crates/clerse-daemon/src/features/spawned.rs:28`. Wait up to 30 seconds, and end the wait when the reply ends. Proof: a test where the line comes 5 seconds late (paused clock) and one where it never comes. Apart from 30.
7. **Codex rows show the command, not the shell around it** (M). `crates/clerse-daemon/src/drivers/codex/translate.rs:747`. Take the shell wrapper off only when it can be read without doubt; the card must still offer the raw text. Proof: the recordings in `dev/fixtures/codex`. The test `inputs_keep_the_kinds_promise` expects the raw text today: say in the commit that this changes. Apart from 29.
8. **A command that begins with `{` or `(` shows its first real line** (S). `crates/clerse-ui/src/derive/tool_rows.rs:88`. Proof: table test with several first lines. Apart from 14.
9. **Each answer stands with its question** (S). `chosen` in `crates/clerse-ui/src/state/mod.rs:144`. With one question all stays as it is; with more, put the question's short heading before each answer. Proof: tests with one, two and typed answers.
10. **Say when the `@` list is not complete** (S). The daemon's answer has a `truncated` field that the app never reads. `crates/clerse-ui/src/state/daemon.rs:1247`. Add a quiet last row, "Not all files are listed". Proof: app test with the field set and not set. Apart from 33.
11. **An agent's time says "<1m" in its first minute** (S). `crates/clerse-ui/src/chat/side.rs:198`. Proof: table test at 0, 25, 59, 60 and 119 seconds.
12. **Plain `https://` addresses become links** (M). `crates/clerse-ui/src/markdown/mod.rs`. Not inside code; leave a closing bracket or full stop out. The click still shows the address first. Proof: table test, also while a reply is still being written.
13. **Ctrl+Home and Ctrl+End** in the text box and in notes (S). `crates/clerse-ui/src/app/mod.rs:93-103`. With Shift they select in notes. Proof: app tests with text of several lines.
14. **Tools that ran side by side show the time that passed** (M). `crates/clerse-ui/src/chat/items.rs:324` and `:350` add up. Carry start and end in the row, and count overlaps once. Proof: tests for overlap, gap and a missing end. Apart from 8.
15. **No made-up line numbers** (S). An edit whose place in the file is unknown is numbered from 1, in agents' windows too. `crates/clerse-ui/src/derive/attachment.rs:3`, drawn in `theme/src/components/diff.rs:387`. Leave the number empty. Proof: tests with and without known places. Apart from 17.
16. **Ask for the context size again sooner** (S). `crates/clerse-daemon/src/features/context.rs:29`. After a failure wait 1, 5, then 60 minutes. Proof: unit test of the waits.
17. **An edit that cannot be shown says so** (M, *protocol*). `crates/clerse-daemon/src/drivers/claude/parser.rs:994`, a field in `FilePatch`, and a line in the app (`derive/attachment.rs`). Proof: an edit just under and just over the limit, and an unreadable one. Apart from 15, 30.
18. **Events name their agent** (M, *protocol*). So that `crates/clerse-ui/src/state/heard.rs:60-98` counts an event only for the right chat. Proof: two chats wait for agents, one is silent: only that one says so.
19. **The cost chart uses the right day** (M, *protocol*). Send the time zone's name instead of one offset. `crates/clerse-protocol/src/messages.rs:330`, `crates/clerse-daemon/src/data/store/cost.rs:90`. Proof: tests on both days of a clock change.
20. **Settle a saved failing case** (S). `.runs/wt-L4/crates/clerse-ui/proptest-regressions/app/workbench/tests/partial.txt` lists the steps of a random test that once failed. Write them as a normal test in `crates/clerse-ui/src/app/workbench/tests/partial.rs`. Proof: it passes; if not, find the cause.
21. **A test no longer reads the design page** (S). `crates/clerse-ui/src/app/workbench/tests/rail.rs:82` takes its table from an HTML file. Put the expected table in the test. Proof: a wrong key still makes it fail.
22. **No fixed waits in the session tests** (S). `crates/clerse-daemon/tests/daemon/sessions.rs`, `fresh.rs`. Wait for the thing itself; keep a pause only where "nothing happens" is the point. Proof: 50 runs under load without a failure.
23. **The same for shells and turns** (S). `crates/clerse-daemon/tests/daemon/shells.rs`, `turns.rs`. Proof as in 22. Apart from 25.
24. **The same for Codex, Antigravity and agents** (S). `crates/clerse-daemon/tests/daemon/codex_chats.rs`, `agy_chats.rs`, `agents.rs`. Proof as in 22. Apart from 25.
25. **Tests reach the database in one place** (M). Twelve files under `crates/clerse-daemon/tests/daemon/` open it themselves. Give `harness.rs` a few named helpers. Proof: only `harness.rs` names the database library. Apart from 23, 24, 26.
26. **The test daemon starts once, not up to 200 times** (S). `crates/clerse-daemon/tests/daemon/harness.rs:102`. Wait until the old one has let go of its lock. Proof: 50 runs of the restart tests. Apart from 25.
27. **The Hub copies less on every key and frame** (M). `menu_live` in `crates/clerse-ui/src/state/keys.rs:118`, used in `app/workbench/overlays.rs:315`, copies all lists each time. Measure first; stop if it costs nothing. Proof: a count of allocations before and after, and `just gate`.
28. **One type for "what this session had cost before"** (M). `cost_base` is a bare number in nine daemon files (`git grep cost_base`). Proof: all cost tests unchanged. Apart from 3.
29. **Codex's rules for a turn's start and end in one place** (M). They stand in `crates/clerse-daemon/src/drivers/codex/connection/state.rs:370` and in `drivers/codex/translate.rs:219`. Proof: the Codex tests unchanged. Apart from 7.
30. **Claude's tool names stay in Claude's driver** (M). `crates/clerse-daemon/src/features/agents.rs:301` knows "Read", "Bash" and others by name. Proof: tests unchanged, and a Codex agent's rows read as before. Apart from 6, 17.
31. **"No workspace" is no longer the number 0** (S). `crates/clerse-daemon/src/lib.rs:57`, `communication/socket.rs`. Use `Option`, Rust's type for "maybe a value". Proof: the compiler and the socket tests. Apart from 2, 33, 34.
32. **Give the daemon's log macro its own name** (S). `crates/clerse-daemon/src/lib.rs:8` replaces Rust's `eprintln!` without saying so, in 57 files. Proof: the search finds no `eprintln!` in the daemon but the one it wraps. Run it alone, before or after all other daemon jobs.
33. **Remove the old window list from the canvas layout** (S, *protocol*). `crates/clerse-protocol/src/records/canvas.rs:81`; sections replaced it. Check first that nothing writes it; the undo code (`crates/clerse-ui/src/undo.rs`) still reads it. Proof: a stored layout with the old field still opens. Apart from 2, 10, 31, 34.
34. **The compiler checks that every call is answered** (M). `crates/clerse-daemon/src/communication/socket.rs:1418` would panic for calls answered elsewhere. Split them by type. Proof: no `unreachable!` left there. Apart from 2, 31, 33.
35. **Scrolling without a named source works after a wheel** (S). `crates/vendor/gpui/src/platform/linux/wayland/client.rs:1776`. Forget the source at the end of each scroll frame. Proof: move the rule into a small function with a test, run `dev/scripts/test/gpui.sh`, note it in `crates/vendor/gpui/CLERSE.md`.
36. **A card can be renamed in a second window at the first try** (S). When another window changed the same View card, this window already shows the change, but its first rename or new file is refused and has to be done again. `crates/clerse-ui/src/state/notes.rs`, `card_refused`; the check is in `crates/clerse-daemon/src/features/views.rs`, `update`. After the Views are read again, send the change once more, laid over the fresh card with `undo::merge_item`. Proof: a test with two windows: both changes stand; a second refusal is told.
37. **A text read piece by piece looks like the text read whole** (M). The random test `markdown::tests::a_text_read_on_is_the_text_read_whole` found a mix of list marks and a half-written link address that is formatted differently while the reply is still being written. The input is below. Write it as a normal test first. Until then the random test can fail now and then. Apart from 12.
    ```
    pieces = ["word", "***", "word", "```", "```", "* other", "\n", "- ", "- [x] done", "    ", "  more of it", "- [x] done", "\n\n", "\n", "[", "    ", ":", "  ", "    ", "\r\n", "<b>", "- [x] done", "- [x] done", "  ", "``", "    ", "  ", " ", "  ", "*", " ", "`````", "- item", "**", "  ", "  ", "- [x] done", "* other", "``", "\r\n", "    ", "2. two", "](", "***"]
    steps = [3, 1, 3, 3, 2, 3, 3, 1, 8, 3, 1, 1]
    ```
38. **A kept note text survives a restart** (M). Two windows changed one note; this window promised to keep the other text in a note of its own, but the connection broke before that and the app closed. After the restart it writes over the other text. `crates/clerse-ui/src/state/notes.rs` (`other_texts`), `app/workbench/unsent.rs`. Store the copy that is still to be made beside the unsaved note. Proof: a test that restarts between the two steps.
39. **"Not now" gives back the whole queue** (S). A queued command meets the folder question, another window meanwhile sends in the same chat, then "Not now": the command comes back but the question behind it goes out. `crates/clerse-ui/src/chat/queue.rs` (`next_of`), `state/send.rs`. Give the rest back before following another reply.
40. **Two equal queued commands after a restart** (M). The app closes between sending the first and hearing about it; after the restart the second is taken for the first and dropped. `crates/clerse-ui/src/app/workbench/unsent.rs` (`place_held`). Store what the held text waits for.
41. **Escape counts while an empty canvas loads** (S). `i`, then Escape before the canvas is loaded: the text box takes the keys again. `crates/clerse-ui/src/state/start.rs` (`writes_when_loaded`). Forget the wish as soon as the user chooses for themselves.
42. **The first look at git ends with a quick reply** (S). A reply without tools leaves the git scan of its start running until its time limit. `crates/clerse-daemon/src/features/changed.rs` (`Watch`). Stop it when the watch is dropped.

38 to 42 are from Codex's review of the last fixes (23 December, by reading the code, none seen in use).

43. **The daemon unloads its program code during work too** (S, a trial; owner, 23 December). With five replies at once it holds 12.8 MB (v0.1.0: 9.8), of it 5.1 MB of its own code, and it touched only about 1 MB of that in 1.5 seconds. Today the code is unloaded only after 30 seconds without work: `crates/clerse-daemon/src/memory.rs` (`rest`, `QUIET`). Try it every 30 seconds during work as well. Expected, not tried: 8 to 9 MB. Keep it only if replies do not get slower: compare the time from a message to the first word, and the longest gap between pieces of text, with and without it (after an idle unload the first call took up to 17 ms once). Measure with a single daemon from its own copy of the program file; two daemons that share a file unload nothing.

## 4. Bigger work and new features
Wished for or put off earlier. Each needs a short plan first.

- Select chat text with the mouse and copy it.
- Keep the full output of a command in its own storage and load it when opened (*protocol*).
- Command rows with Claude's own description as the headline, and the command split into its parts.
- Send a message to an agent while it runs.
- Antigravity: agents, side questions, pictures, `/compact`, typed answers, plan list. First try cards and Stop with the real program.
- A separate working copy (git worktree) for each branch, so that branches do not edit the same files.
- A task list for each branch.
- Full keyboard control. Also a key for New chat, and which of two open cards `y` answers.
- Settings rows for idle processes: how much memory, how long.
- Remove an account in the app.
- Tell the user about failures that only the log sees: descriptions, collections, warnings of idle sessions.
- Search in chats, and import of old Claude chats.
- Move to gpui 0.3.0, or decide to stay on our patched 0.2.2.
- Start new chats from a warm base session to save tokens. Measure first; not tried yet.
- Figures drawn in answers, with one fixed style; story mode; demos for the feature map.
- Terminal, dev servers and Neovim as windows on the canvas.
- Memory across chats, and a plan for when to use which quota.
- macOS and Windows, packages for other systems, automatic checks on GitHub.
- Other clients, plugins, and agents that write to each other. `docs/spec/SPEC.md` §9 lists these as not built on purpose.

## 5. Cleanup and tests left

**Structure**
- Split the largest types: `Model`, `Workbench` and `ThreadWindow` in the app.
- Window ids: four kinds share one number (`crates/clerse-ui/src/chat/side.rs:233`, `state/coming.rs:4`, `viewer/mod.rs:25`). Make them an enum, and let clicks name an id instead of a place in a list.
- The daemon's message content has fields for every role in one type. One type for each role.
- Bypass and the CLI it was chosen for are two values that belong together (`crates/clerse-daemon/src/features/mode.rs:17`).
- Merge the two sets of sample screens: theme gallery and menu samples.

**Leftovers**
- Two types say they are always equal (`crates/clerse-ui/src/viewer/mod.rs:289`, `derive/kept.rs:228`). This can hide a change.
- Code that behaves differently in tests: `crates/clerse-ui/src/app/workbench/mod.rs:42`, `chat/live.rs:240`.
- A fallback for tool calls without a place in the text: `crates/clerse-ui/src/derive/items.rs:349`. Check that no stored chat needs it.
- The old name `claude` is still accepted in three places (`crates/clerse-protocol/src/messages.rs:269`, `records.rs:570,581`). Check that no stored data needs it.
- A Claude line that comes twice in a row is dropped (`crates/clerse-daemon/src/drivers/claude/session.rs:114`). No recording shows this. Find out why it is there.
- Waits that were guessed: `crates/clerse-daemon/src/features/shells.rs:27`, `drivers/claude/talk.rs:11`, `execution/pool.rs:32`.

**Tests and scripts**
- Replace the fixed waits in `dev/scripts/test/rows.sh` and `rows.d/`. A first try was merged and taken back on 23 December: read commits 2767ed99 and 1103dcb2 first.
- `dev/scripts/lib/perf-run.sh:61` has its own way to start daemon and app; use the shared one (taken back once too, 6ba9cced).
- Line M8 of the behaviour list fails since 23 December though the app is right: the cursor now stands in the empty text box and touches the "H", which the text reader takes for "-I" (`dev/scripts/test/rows.d/A.sh`, `a_M8`). Take the cursor out of the box before reading; keep the words it checks.
- The $50 rule for real tests is written twice: `dev/scripts/lib/realrun.py` and `crates/clerse-daemon/tests/real/run.rs:11`.
- Run the soak test for more than 140 rounds; below that it does not judge memory and database size.

**Needs real quota or a person**
- Never run so far, by the notes: the `--real` mode of the break, screenshot and speed scripts, `dev/scripts/real/checks.py`, `dev/scripts/real/cost.py`, a real package update, the real file picker, a real power cut.
- Recordings we do not have: the mark where Claude compacts a chat, an overloaded server (status 529), an agent sent to the background late.
- The open questions about each CLI in `docs/spec/DRIVERS.md` §9.
