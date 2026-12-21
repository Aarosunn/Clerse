# ADR 0016 — Retry / edit attempts are one message with a `‹ n/N ›` switcher
Date: 2026-12-09 · Status: accepted (owner decision "port the artifact's switcher", port run 2, C18) ·
Supersedes: the branch-window part of ADR 0005 (its data rule stays)

## Context
ADR 0005 made retry and edit-and-resend a sibling turn: a new user node under the same parent, with
`content.resend_of` naming the message it asks again; nothing sent is rewritten. The canvas then drew the
newest attempt in the old one's place and every older attempt as an extra branch window. The artifact
(`docs/artifact/index.html` `attNew`, `attGo`, `attDraw`, CSS `.batt`) draws the attempts of one message as ONE
message with a small `‹ n/N ›` pill under it: flipping shows another attempt and its answer, an attempt that
ran tools says "ran tools" (flipping never undoes what those tools did), and older attempts are not drawn
inline. The owner chose to port the switcher (port-run-2 "Owner decisions carried over").

## Decision
- **Data: unchanged (ADR 0005).** `turn.resend {node_id, prompt?}` still makes a sibling turn with
  `resend_of`; the original, its reply and its tool calls are never changed or deleted. No protocol change,
  no migration.
- **Attempts of one message.** The user nodes linked by `resend_of` (the original and every resend of it,
  transitively: a resend of a resend belongs to the same message) are the attempts of one message. A link is
  followed only between siblings (same parent), and never past a fork head: a fork head is always the first
  attempt of its own message, so retrying a branch's first message stays in that branch.
- **One attempt shown.** In the window, only the shown attempt's user node and the chain under it are drawn;
  the other attempts and everything under them are not drawn and get no window of their own. The pill under
  the message reads `n/N` (attempts ordered oldest first), its arrows are disabled at the ends, and it carries
  "ran tools" (with the artifact's tooltip) when the shown attempt's reply ran tools.
- **Which attempt is shown: the newest by default.** Flipping is UI state (`UiState::attempt_pick`, in memory,
  not saved, nothing sent): a pick holds only until a newer attempt of that message exists, so after a
  retry or an edit the new attempt is shown (`N/N`, N grown). Nothing needs it to persist: a restart shows
  every message at its newest attempt, which is also what the CLI session at the window's tip continues from.
- **Flipping is refused while that window's turn runs** ("switch attempts once this answer finishes", the
  artifact's words, on the window's status line), as the artifact refuses it while its demo turn runs.
- **Deliberate forks stay windows.** A branch made with `b` / `branch.create` (a fork head, also a btw's
  branch) is a window whatever attempt is shown. A fork made from a message inside an attempt that is not
  shown keeps its window; its branch line leaves from the shown attempt's message (the message the attempts
  share), as do the lines of Views made inside a hidden attempt. Other threads inside a hidden attempt (an
  implicit second continuation, ADR 0008) are drawn again when their attempt is shown.
- **Window ids stay.** A window whose first message has attempts keeps the first attempt's id (its head), so
  its title, description, size and placement survive a retry of that message.
- **Mode and `/clear` follow the shown attempt (ADR 0013, 0015; F1a).** The daemon makes every retry or edit
  a window of its own, starting in Ask. The canvas window shows the daemon window of the chain on screen:
  its nearest shown retry / edit attempt, else its head (`derive` `daemon_head`). The mode pill reads that
  window's mode; the pill, `/plan` and `/clear` name it in `chat.set_mode` / `chat.get_mode` /
  `chat.clear`; the "cleared" divider follows its epoch. So after a retry the pill reads Ask, and flipping
  back to an older attempt shows that attempt's window's mode again.

## Consequences
- The canvas no longer grows a branch window per retry; retrying a message deep in a chat swaps the whole
  rest of the chain under it for the new attempt's (flip back to see the old one).
- A selection inside a hidden attempt still resolves to the window (`win_of_node` maps hidden nodes to the
  window of the shown attempt); a flip selects the tip of the newly shown chain, so the next prompt continues
  the attempt on screen.
- A resend of a root message is still a root node in the DAG. The Hub counts threads with the same
  `derive::threads` (newest attempt shown), so such a chat counts once; its Hub row and the crumb read the
  stored title from the first attempt (`Thread::head`, C28 b21b81d), as the canvas window does.
