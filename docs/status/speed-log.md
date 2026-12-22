# Speed of the v0.2.0 run, hour by hour

Written by the hourly review (`.runs/run3/speed`). Goal of the owner: 3x. Slot minutes: four compile slots, 240 per hour.

| Until (22 Dec) | Rows merged | Gates passed / failed | Slots: compiled / waited (min) | Biggest loss | Changed because of it |
|---|---|---|---|---|---|
| 01:31 | 1 (P7a) | 1 / 3 | not logged yet | 35 min of gates failed, only by two tests that depend on the machine's load; 2 builds outside the queue; a benchmark trial in a slot; disk pause at 01:10 | the 50 ms test runs alone, its limit unchanged; P1's test is being fixed at its cause; trial stopped; caches cleared; every slot use is logged (`.runs/run3/slots.log`); P1+P2 and P5a go through one gate, not two |

To check at the next review: did a gate fail on load again; did anything build outside the queue; how long builders wait for a slot.
