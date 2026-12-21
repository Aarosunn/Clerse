# Test: change an early decision, redo only what depended on it

Status: written 2026-12-10, not run. Nothing in Clerse is built for this. The test decides if it should be.

## Question
The user changes a decision made many steps ago. Does Clerse telling Claude **what depended on it** beat the user
just telling Claude "switch X to Y"?

## What others have done
- REVISE (arXiv 2609.00643) redoes only affected steps in fixed agent workflows. On recorded repo work it saved
  about 13% recomputation and no time. It did not measure patch quality or compare with just telling the agent.
- "Forgetting Without Restarting" (arXiv 2609.04875): a small model told to forget a fact still gave it up under
  probing; selective replay did not. Not code, and deletion instead of a change.
- arXiv 2611.35443: finding dependencies with an LLM cost about 102k tokens per episode and saved about 2k.
- No shipped coding tool found in three web searches. That is not proof there is none.

So: do not promise speed. The possible win is **nothing missed, less to check**. Find dependencies from recorded
tool calls, not with another LLM.

## Setup
One scratch repo, one recorded session of about 10 steps. Step 2 decides "money is a decimal number"; later steps
build on it. The change: "money is whole cents". Chosen because the affected places share no word to search for
(rounding, totals, CSV export, display, test data, docs). Before any run, write down every place that must change
and a few that must not, and write hidden tests for them.

Both arms fork from the same last message:
- **A, tell:** "Money is now whole cents, not decimals. Update everything."
- **B, tell + list:** the same message plus the steps and files that came after the decision and depended on it,
  made by a script from the recorded reads and edits. No UI.

## Stage 1 (Haiku, 5 runs per arm, stop at $2)
Measure: places missed, places changed that should not be, lines the user has to review, cost, time.
Also score the list itself: how many listed files really depended, and how many dependents it left out.

- **Too easy:** A misses nothing in all 5 runs. Make the task harder once. If A still misses nothing, drop the idea.
- **Drop:** B does not at least halve A's misses, or costs over 10% more, or under half of the list is right.
- **Go on:** otherwise repeat on Sonnet with two more decisions. Five runs on one task are a hint, not proof.

## If it wins, the smallest version
One action on an old message: change it. Clerse shows one line ("3 files depended on this"), Claude fixes them, and
the user reviews only that diff. No graph view, no new panel.

Every run goes through `dev/scripts/claude-capped.sh` with a ledger row.
