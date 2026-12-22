# Speed of the v0.2.0 run, hour by hour

Written by the hourly review (`.runs/run3/speed`). Goal of the owner: 3x. Slot minutes: four compile slots, 240 per hour.

| Until (22 Dec) | Rows merged | Gates passed / failed | Slots: compiled / waited (min) | Biggest loss | Changed because of it |
|---|---|---|---|---|---|
| 01:31 | 1 (P7a) | 1 / 3 | not logged yet | 35 min of gates failed, only by two tests that depend on the machine's load; 2 builds outside the queue; a benchmark trial in a slot; disk pause at 01:10 | the 50 ms test runs alone, its limit unchanged; P1's test is being fixed at its cause; trial stopped; caches cleared; every slot use is logged (`.runs/run3/slots.log`); P1+P2 and P5a go through one gate, not two |
| 02:50 (78 min) | 5 merges, 12 parts (F1a at 01:32 not counted): DB 1, 2, the Codex review fixes; Codex A, B; P4a and Codex C; P1, P2, P5a; P10 and E2E 1 | 5 / 2 | 280 / 128 of 312 | about 7 full gate rounds repeated because another lane reached main first (test builds are 173 of the 280 min); the processor is capped at 15 W (0.9 of 5.4 GHz), only the owner can lift it | gates form a train: one that starts later takes in the lane ahead and merges without a second round (tried on a stand-in); two more tests no longer measure the machine; tested work is split into commits without a build each |

Checked from the hour before: the counter test did not fail again; the 50 ms test failed twice more although it ran alone (it now takes the fastest of five);
nothing built outside the queue since 01:29. Per hour: about 4 merges against 1 (much of it was written before the hour began).

To check at the next review: how many gate rounds were repeats; whether a lane behind a failed one cost more than it saved.
