# Speed of the v0.2.0 run, hour by hour

Written by the hourly review (`.runs/run3/speed`). Goal of the owner: 3x. Slot minutes: four compile slots, 240 per hour.

| Until (22 Dec) | Rows merged | Gates passed / failed | Slots: compiled / waited (min) | Biggest loss | Changed because of it |
|---|---|---|---|---|---|
| 01:31 | 1 (P7a) | 1 / 3 | not logged yet | 35 min of gates failed, only by two tests that depend on the machine's load; 2 builds outside the queue; a benchmark trial in a slot; disk pause at 01:10 | the 50 ms test runs alone, its limit unchanged; P1's test is being fixed at its cause; trial stopped; caches cleared; every slot use is logged (`.runs/run3/slots.log`); P1+P2 and P5a go through one gate, not two |
| 02:50 (78 min) | 5 merges, 12 parts (F1a at 01:32 not counted): DB 1, 2, the Codex review fixes; Codex A, B; P4a and Codex C; P1, P2, P5a; P10 and E2E 1 | 5 / 2 | 280 / 128 of 312 | about 7 full gate rounds repeated because another lane reached main first (test builds are 173 of the 280 min); the processor is capped at 15 W (0.9 of 5.4 GHz), only the owner can lift it | gates form a train: one that starts later takes in the lane ahead and merges without a second round (tried on a stand-in); two more tests no longer measure the machine; tested work is split into commits without a build each |
| 03:49 (59 min) | 8 merges: F1 rest, F2 in three parts, DB B and F, F5 with FX and the review fixes, the permission card fix | 8 / 1 (a real rise in drawn shapes) | 2 / 110 of 236 | nobody waits for a slot any more: slots stand half empty because both accounts are near their 5-hour limit (claude2 back 06:12, this one at 91%, back 05:20); 14 of 32 wake-ups of the orchestrator only said "still waiting"; the gate builds the UI twice in a row (tests, then the app: 1.5 to 2 min) | builders wait inside one call and end a turn only with a result; trial of building tests and app in one go, on a free lane, kept only if faster; until 05:20 the free slots do work that costs no quota |
| 04:49 (60 min) | 6 merges: Codex chats (3 parts, D1 complete), branches (3 parts, P4b complete), a full screen bug | 6 / 5 (a test that failed under load took 2 lanes with it; two needless clones; a shared build folder, which cost a second lane its round too) | 1 / 64 of 240 | usage, not the machine: claude2 has been empty all hour, this account from about 04:15 (99%); nothing compiled after 04:42 | clippy once before a part is reported; the gate locks its build folder; the test is fixed at its cause. From 05:21: at most 4 builders on this account and the xhigh reviews on claude2 from 06:12, so that both windows do not run empty together again |
| 05:50 (61 min, 29 of them working) | 3 merges: P9 1, P3b 1 and 2, D2 C (one more in the gate) | 3 / 0 | 2 / 62 of 244 (116 since 05:21) | 32 minutes without usage; disk at 24 GB, one below the pause; 12 of about 70 builds failed on code still being written | four builders since 05:22 took 11% of the 5-hour window in 29 minutes, so this pace lasts the window; 17 GB of old caches deleted and a script for it (`.runs/run3/clean-caches`), run at each review; the gate checks from a spare lane, so builders went on at once |
| 06:50 (60 min) | 5 merges: P9 2 and 3, D2 D, P5b's engine, D2 E, E2E (two more in the gate) | 11 / 6 (three by mixed folders or my own commit, one by a clock in a test, two conflicts) | 74 / 193 of 240 | slots 80 % full, so the machine is now the limit; three gates at once each built the whole app (about 75 of the 193 minutes); builds of 4 s waited up to 384 s | `gate-many`: parts that arrive during a check go together into the next one; short builds go first (`cap-build`); old units of our crates are deleted at each review (11 GB) |
| 07:50 (60 min) | 7 parts in 4 checks: P5c, P9 4, P3b 3 to 5, P11b, D3a, P5b 5 and 6, P5c's follow-up | 4 / 2 (my script without its executable flag; a lint after two rows met) | 123 / 206 of 240 | nine builders on four slots; a release build for a profile held one for 19 minutes; disk fell from 40 to 23 GB, builds paused for about two minutes | the watchdog deletes old caches below 30 GB by itself, before builds have to pause; caches live 1 hour, not 3; no new builder that compiles until one ends |
| 08:50 (60 min) | 1 part in 1 check (P6's daemon half); 6 finished parts wait | 4 / 3 (a test that raced the clock; +2.02 % allocations while dragging, crept in from many rows; the new zoom count depended on the machine's load) | 68 / 214 of 240 | one shared limit held up all finished parts: main stood at +1.87 % and nobody saw it; a failed test hid the failed count, which cost a second round | shapes that stay the same are cut once (drag -15 %, 20 tiles -9 %, stream -8 % allocations); the check reports tests and counts in one round; it warns from +1 % |
| 09:50 (60 min) | 14 parts in 5 checks: seven waiting parts, P7b, P5b's follow-up, security 1 and 2, zoom, P6, V0's recorder | 5 / 1 (tests that read the wall clock, shown by the faster CPU), 1 conflict | 19 / 164 of 240 (20 s waited since 09:37) | the 15 W limit, until the owner raised it at 09:36: a compile took 71 s on average, now 34 s; a check 9 to 16 min, now 2.5; after that: four conflicts solved by hand, and two outdated click-through tests found only after the merge | the merge check clicks through the whole app by itself (`after-merge`, 1 min 15 s with the build); more threads per compile tried (6 against 14) and dropped: no gain |

Checked from the hour before (03:49): the train works. Repeated gate rounds went from about 7 to 2, one of them begun before the train
existed; no lane stood behind a failed one yet, so that cost is unknown. Merges per hour: 8 against about 4.

Trial of 04:01: tests and app in one go took 54 and 45 s, one after the other 35 and 57 s, each under another load: no clear gain, so the
gate stays as it is. A lane behind a failed one has now happened once (L5 behind L9, 03:52): 6 minutes of gate repeated for a test that failed
under load; that test is fixed at its cause.

Found at 04:08: the build folders of L6 and L9 are one (a link), and two gates ran in it at once: one failed on a mix of old and new code,
the other built the UI twice (about 8 minutes lost). The gate now locks its build folder; a second one waits.

Checked at 04:49: "still waiting" wake-ups went from 14 of 32 to 0 of 14. No lint has stopped a gate since the clippy rule.

Checked at 05:50: the rows started one to two minutes after 05:21; gates repeated or failed: 0 (5 the hour before).

Checked at 06:50: 5 merges in the hour, not 8; disk 40 GB. No gate failed over files of another row since `cap-build` follows the code (06:20), but one more was lost to crates already mixed in `target-L6` (cleaned 06:25).

Checked at 07:50: joint checks work (26 slot minutes for 7 parts; about 75 for 5 the hour before). Short builds first works in part: five builds under 10 s waited over 2 minutes, the longest 178 s (384 s the hour before). Total waiting did not fall: 123 minutes, about 14 % of the builders' time.

Checked at 08:50: disk stayed above 25 GB without a pause; one release build only (none over 8 minutes); waiting fell from 123 to 68 minutes; 2 short builds waited over 2 minutes (5 before). Merged parts fell from 7 to 1.

Checked at 09:50: all waiting parts are on main; no check lost to a sum of small rises; the failed check showed tests and counts in one round; 14 parts (goal 8).

To check at the next review: every merge has an `E2E ok` line without a turn of mine; no wall-clock test fails a check again; the 45 W limit still holds; usage is the limit now, so both accounts must not run empty together (claude2 back 11:10).
Mistake at 06:50: the new `cap-build` was put in place without its executable flag, so every build failed (exit 126) for two minutes and a gate was lost. A script that others use is replaced with `install -m 755`, and tried once right after.
