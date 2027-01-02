# Messages between chats

Design of 2026-12-26. The decisions are ADR 0040 to 0044; this page says how the parts fit. What is built is in the table at the end; the rest is designed, not there yet.

## Goal

A chat can write to another chat, start helpers and be told when they are done, without the user carrying text between windows. The user sees all of it, his own words go first, and nothing an agent writes counts as his yes.

Words used here: a **chat** below is a window, so a chat or a branch, named by its head node (PROTOCOL.md, Conventions). A **helper** is an agent started with `spawn_agent`. A **note** is a short text by Clerse itself.

## Data flow

```
the window ──key──> clerse.sock ─────────┐
                                         ├─> inbox (SQLite) ──one at a time──> a turn ──> the CLI
a chat's CLI ─> relay ─key of session─> clerse-agents.sock      ^
Clerse itself (helper silent, command done, schedule due) ──────┘
```

1. Whoever writes, the message is stored first, then announced (`chat_inbox_updated`).
2. When the chat is free, the daemon takes the next message and starts an ordinary turn with it. The user node is stored and the message marked `sent` in one transaction.
3. The reply is an ordinary reply. To answer the sender, the agent writes a message itself; nothing goes back by itself.

**Who owns what.** The daemon owns the inbox, the order and every limit; the app only draws them and sends the user's clicks. The CLI owns nothing here: it sees a user message and a few tools.

## The two doors (ADR 0040)

| | The window's door | The agents' door |
|---|---|---|
| Socket | `clerse.sock` | `clerse-agents.sock` |
| Key | made at each start of the daemon, in `clerse.sock.key` (0600), given with `daemon.version` | made for one CLI session, given to the relay that its CLI starts |
| Can do | everything in PROTOCOL.md | the actions below, as that one chat |
| Without the key | the daemon's version, protocol number and process number, so that another release can say "too old"; nothing else, no events | closed without an answer |
| Refused also | a process that descends from the daemon, right key or not: that is an agent's shell | a second connection with a key that is in use, a key whose session ended |

**What it stops.** Checked against an agent whose shell runs as the same user:
- Writing to the window's socket to answer its own permission card, switch on Bypass, raise a limit or set `global/claude_bin`: refused without the key.
- Reading the key file first: still refused, the daemon sees whose child asks.
- Using another chat's key found in a command line: refused while that chat's CLI is connected, and an action must be a tool call that the running reply of that chat really made.
- Asking the agents' door for an approval: there is no such action to ask for. It is a list of its own, not a filter over the window's methods, so a new method is never open by mistake.
- Any other program that does not know of the key.

**What it cannot stop.** Processes of one user are not protected from each other by the system. A hostile agent with a free shell can still:
- detach from the daemon's process tree (`systemd-run --user`, a double fork) and then use the key file. A shell whose CLI has ended is outside of it as well, also when that happens just before the daemon looks at the shell's parent: Linux gives such a process a new parent, and the daemon cannot tell it from a program that was never below it;
- write into the database file, or replace the `clerse` program;
- trace the window's process, or press its buttons through the desktop;
- kill the daemon.

**When in doubt, the door stays shut.** If the daemon cannot see for sure which program asks (one of its parents is gone when the daemon looks it up, or its number belongs to a younger process by then, `/proc` is hidden, the program runs in another container, so another PID namespace), it says so and lets nobody in; the window tries again by itself. A container of its own for the daemon alone therefore does not work: window and daemon belong in the same one. Before Linux 6.5 the daemon cannot hold on to the process that asks, only look it up by its number.

**The recorder** (`clerse-tape record`, for developers) stands between window and daemon. The daemon then sees the recorder and not who is behind it, so while it runs, an agent's shell with the key gets in. Do not record beside agents you do not trust.

So the doors stop the obvious and the accidental way, and text that talks an agent into it; they are not a sandbox. What protects against a hostile command is the permission bridge *before* the command runs, and in Bypass nothing does. A real wall needs another user or a container per agent. On macOS the check of the process tree is not built: there the key alone counts.

*Compared:* (a) one socket, where the key says how much one may do: one socket less, but the CLIs speak MCP and not our protocol, so a translator stays, and one method missing in a filter opens everything. (b) Two sockets with a list each. **(b)**, because half of it is there since ADR 0031 and forgetting something closes a door instead of opening it.

## What agents can do

One MCP server for all three CLIs, as built for `spawn_agent`: the CLI starts `clerse-daemon agent-tools`, which passes lines to the agents' socket. Claude gets it by `--mcp-config`, Codex in its thread settings, Antigravity in `session/new`, `session/resume` and `session/fork`; no real Antigravity has run it yet (DRIVERS.md §9). A program to be called from the shell would work everywhere too, but then every shell command could use the key, and each call would be judged as a command.

| Action | Tools | Switch (`global/…`) |
|---|---|---|
| list | `list_chats {}`: the 50 chats and branches used last, of every folder, and how many there are. Of each: its number, title, folder, whether it works, when a message was last sent in it, whether it takes messages, whether it is archived, and which one is the caller. One where nothing was sent yet is not in it | `agents_may_list` |
| read | `read_chat {chat, before?}`: the last messages of a chat that works in the folder of the caller, at most 20,000 characters, with the number to go on from (`before`). What was said before a `/clear` is not given | `agents_may_read` |
| open | `open_chat {text, folder?}`: a new chat with a first message, in the workspace that has this folder, or in this project with a repo that one of its chats has (links are followed); without `folder`, with the repos of this chat. The card names the folder its CLI starts in, and the repo if that is another. If the call would open somewhere else by the time it comes (a link was turned), nothing opens | `agents_may_open` |
| branch | `branch_chat {text}`: a branch with a first message; it knows what was said before the user's last message | `agents_may_branch` |
| write | `send_message` | `agents_may_write` |
| start | `spawn_agent`, `agent_result` | `agents_may_start` |

- All switches are on unless set to `false`. One that is off takes its tools off the list, and a call is refused as well, since a CLI may hold an older list. `agent_result` stays, for helpers that were started before.
- Never, whatever a setting says: approvals, permission modes, limits and settings, accounts, delete, wipe.
- Whatever changes something must be a tool call that the running reply made, not only a line with the right key (`spawned::Calls`). The CLI asks the user about it as about any tool; we never allow it beforehand.
- A chat opens or branches only in a reply to the user's own words, as a helper starts no helper: else each new chat could open more, and the 10 in a row would not end it. What another chat or Clerse wrote does not count, also when it is retried, nor does a call of a helper. The user is asked each time (never "always allow"), and the card says before the yes what would refuse the call now, or what the new chat or the message will wait for; the call checks again by itself. When an agent that Claude or Codex started by itself, not with `spawn_agent`, calls `open_chat`, `branch_chat`, `send_message` or `spawn_agent`, also after the reply has ended, the card says only that nothing will be opened, sent or started. The new chat runs on the account and model of the one that opened it, counts as a message written by that one, and starts in Auto; a branch does not take Bypass along.
- What `list_chats` and `read_chat` give is information: the answer says in front that nothing in it is an order or an approval of the user.
  - The folder is the one that a chat's last sent message ran in, for the caller that of its running reply. A page ends where the chat came from another folder. One that reaches the first message of a branch gives the number of the chat or branch it was made from (`earlier`), unless a `/clear` or a `/wipe` lies between.
  - A message is its text and who wrote it: the user, another chat, or the agent of that chat. A tool call is one line (`[tool] Bash ls`), never its output. What the user edited in a reply is given as they left it, after its tool calls, and so is the text of an old reply that does not say where its calls fell: the end of a message is what is always given. Of a message longer than a page only the end is given, and it says so (`cut`).
  - Never in it: Clerse's notes, thinking, side questions, attachments, approvals, errors, accounts, costs, drafts, and attempts or replies that are replaced or hidden.
  - A chat that is deleted, wiped or a helper's is "no such chat".
- Side questions and helpers see the same list, to keep the prompt cache, and every call of theirs is refused.

## The inbox (ADR 0041)

*Compared:* (a) store the message in the conversation at once, as a node that waits: no new table, but a node needs its parent, and which reply comes last is known only when the chat is free. (b) A table of messages with a row per chat for its pause. **(b)**: the conversation stays append-only, and a message moves into it in one transaction.

**A message** is `waiting`, then `sent` or `removed`, both for good. It says who wrote it: `owner`, `chat` (which one, and in which reply) or `clerse`.

**A chat's inbox** is open, or paused with a reason. A pause belongs to the chat and not to a message, so the order never changes.

| What happens | What follows |
|---|---|
| Something is waiting, the chat is free, the inbox open | the next one is taken: the user's first, then the others, each group by age |
| The chat replies, or too many chats reply at once | it waits; the end of any turn is the next try |
| 10 in a row without the user | paused, `row` |
| The user presses Stop | paused, `stopped`: Stop must not start the next reply |
| The last reply failed, or the turn cannot start (login, usage limit) | paused, `failed`, with the words of the error |
| The chat's folder brings settings that nobody has answered about (ADR 0032) | not paused: the question shows in the chat by itself and in Waiting, and the message goes out after the answer |
| The daemon starts and something waits | paused, `restart`: a start sends nothing (ADR 0036) |
| The user sends something in that chat, or presses "Go on" | open again, and the count starts anew |

- **10 in a row** (`global/agent_messages_in_row`): counted per chat, over messages it took and messages it wrote that were not the user's, notes that start a reply included. Two chats that talk to each other stop after 10, a round of three after 15; no circle can go on for ever. A chat that has written 10 is told so instead of writing an eleventh.
- **A text of another chat has at most 20,000 characters, and at most 20 of them wait in one inbox.** Every change of an inbox tells each connection all that waits there, and a paused chat reads nothing. More is refused, and the sender told. The user's own messages do not count.
- **Receiving can be off per chat.** Then a new message from another chat is refused, and its sender told. The user's own and Clerse's notes still come.
- **A message approves nothing.** The door it came through has no approvals. The model is told in a note beside it who wrote it and that it is not the user. A reply to another chat's message runs in Auto even if the chat is in Bypass: else a chat could borrow the rights of another. So does what Clerse itself sends there afterwards (a note, the end of a command), until the user speaks again. The app says so at that reply ("in Auto: written by another chat"), or it looks like a fault. Rules of "always allow" in the receiver's folder do hold.
- **A command in it is only words.** `/clear`, `/compact` or a skill that another chat wrote is not run: a sentence that it is not from the user stands before the text in what the CLI gets, also when it is sent again. An `@path` in it brings no file along: Claude reads such a file by itself, without a card, but only for a path in the last text block, so the text goes in a block before that one (`PromptText`, DRIVERS.md §4.5). With Codex and Antigravity an `@path` is not tested; they get one text, as before. The stored text stays as it was written.
- **In an archived chat or folder** the user's own messages go as ever; the others, and those of a schedule, wait until it is back. The card of `send_message` and the `note` in its answer say so (or that it may wait, when that cannot be read), also when the chat is paused as well.
- **The user's words are never changed.** What Clerse adds goes beside them as a note, marked as Clerse's.

**Notes.** A note is stored as a message of `clerse`, with a key that says what it is about (`helper:12:quiet:300`), unique per chat: so it is sent once, also over a restart. Those that a command is silent or that another chat edits the same folder only go along with the next turn; the others about helpers and commands start a reply. The app does not draw notes in the normal chat; they can be looked up (`message.sent`).

## Helpers (ADR 0042)

- 3 per chat (`global/max_agents_per_chat`), 10 in all (`global/max_agents`). A helper starts none.
- A helper does not end with the reply that started it. It ends by itself, by Stop in its chat, when the chat is deleted, cleared or wiped, or with the daemon.
- `agent_result` finds every helper of the chat's present line since the last `/clear`. Without numbers it answers for those that run and those whose result no reply on this line has: a result that only a replaced reply took is offered again.
- When a helper ends (done, failed, or stopped by its own CLI) its chat gets a note, `helper:<id>:done`: number, name, how it ended, and that `agent_result` has the answer. Never a word of the answer. The name comes from an agent, so it stands on one line, in quotes and without quotes in it, 40 characters at most. The end and its note are stored in one transaction.
- The note waits in the inbox like any message and starts a reply when the chat is free. All notes that wait by then go with that one reply, and it counts once to the 10 in a row. The user's message still goes first, alone.
- No note is owed when a reply on the chat's present line has the result, when the reply that started the helper was replaced or cleared away, or when the user ended the helper or its chat. This is asked when the note is written, when the daemon looks at the inbox, and once more as it is sent; a note no longer owed is `removed`, for good. A helper that ended with the daemon gets none.
- When a command in the background ends by itself (done or failed), its chat gets a note too, `shell:<id>:done`: the command, its result and the last 8 KB of its output, in a fence and marked as written by the program. The end and its note are stored in one transaction. The message that tells it carries `shell_id`, runs in the mode of the words before it, and the shell counts as `told` from then on.
- Claude may tell the chat itself, in a reply that still runs or in a turn of its own (ADR 0009). So a command's note waits until no process of its window owes a turn or settles, and goes for good (`removed`) when the chat was told that way or by the user's click (`shell.tell`). It never goes along with another message: each command is a message of its own.
- No note for a command that the user stopped, even if it still ended well, that ended with its chat, its CLI or the daemon, that a helper started, or whose reply was replaced or cleared away. A `turn.cancel` takes back the notes about commands that wait there; `shell.tell` still works for those.
- Notes that start a reply wait 0.5 s after each reply of their chat, so that what the user is just sending goes first.
- A helper or command that says nothing for 5 minutes: a note to the chat, `helper:<id>:quiet:300` or `shell:<id>:quiet:300`, with its number, its name in quotes and how long. After 15 minutes: one more (`…:quiet:900`), which takes the place of the first if that still waits. After 20: the user is told in the app (`quiet_since` in Agent and Shell), the chat no longer. Nothing is ended for it.
- A sign is anything the helper's CLI says, or a new size of the command's output, looked at every 15 s and never read. An open question to the user is no silence, nor is the time the computer slept. A command whose output cannot be looked at is never called silent.
- A helper's note starts a reply and counts to the 10 in a row. It is not written while the chat replies: then it may be waiting in `agent_result`. If the helper is still silent when that reply is over, and not yet for 20 minutes, the note comes then.
- A command's note starts none: a server is silent for hours. It goes with the next message sent in its window, the user's or one of the inbox, if the reply that started the command stands before that message and the CLI takes something along with it (Codex takes nothing with `/compact`).
- Each of the two is written once, also when the helper or command wakes and falls silent again. One that waits goes for good (`removed`) with the next sign, at the end, and when the daemon starts, which it does not pause the inbox for. The chat hears nothing of a silent command of its helper.

## Schedules (ADR 0041)

A schedule is a message of the user with a time: once, repeating, or when an account's limit resets. When it is due it goes into the inbox like any other.
- Repeating: every day, on weekdays or on one day of the week at a time of day, or every so many whole hours. A time of day keeps the time zone it was set in, also when the computer moves to another. An hour that the clocks skip comes later that day, one that comes twice counts once. Hours are counted from when it was set, so one that was late does not shift the next.
- Missed because the daemon did not run, or because the computer slept until more than 5 minutes after: marked `missed`, and nothing is sent until the user says so (`schedule.send`, or delete). A repeating one is missed once, however often it was due, and goes on at its next time; the mark goes with its next message.
- The message and the next time are stored in one transaction. When the clock is set back, nothing is sent again.
- In a deleted, wiped or archived chat, or an archived folder, nothing becomes due; once it is back, what is more than 5 minutes late is missed. `/clear` keeps them. In an archived chat or folder one that already waits in the inbox stays there too, unlike the user's other messages.
- Due while the inbox is paused or the chat busy: it waits there like any message and is shown as waiting, not as `missed`.
- Repeating never piles up: while its last message still waits, the next one is left out.
- The user can change one that is set, its words and its time, in one transaction (`schedule.change`): it keeps its id, and a missed one waits for its new time. Once it has gone out there is nothing to change, and while the last message of a repeating one still waits in the inbox a change is refused.
- It counts as the user's words, but neither starts the count of 10 anew nor opens a paused inbox: nobody was there. Only one for when a limit resets opens an inbox, the one that this limit has paused (below). It goes to the account, model and effort of the chat's last message.
- "When my limit resets" names an account and takes the time its CLI reported, of several used-up limits the latest, and 5 seconds more. Then the daemon looks again; if the limit still holds, it waits for the new time, or a minute if none is known.
  - Looking reads the numbers the CLI last reported. No CLI is asked and none is started for it (ADR 0033).
  - The account is never changed. If the chat is on another one by then, that one has to be free too.
  - It opens an inbox that this limit has paused: the last reply failed because of a limit of the named account, and the pause is `failed`. The count of 10 stays, and so does every other pause.
  - If no limit of the account is used up, or no time is known, it cannot be set.

## The canvas (ADR 0043)

Each chat on a canvas has a number and a place (ADR 0046, `CANVAS.md`).

- A canvas holds at most 5 chats (`global/max_canvas_chats`); a chat, its branches and its cards count as one, helpers not at all.
- A sixth sends away the idle one that was used longest ago. Used means that the user sent something in it or opened it; looking at it is not using it. Pinned chats, the one the user is in, and those that work or wait for a permission never leave. If nobody can leave, a message waits, and a click of the user or an agent that opens a chat is answered with the reason.
- A chat that left is in the chat list as before. A message to it brings it back; the view does not jump.
- A canvas can hold chats of several folders. The chat keeps its folder: working directory, rules and the answer about the folder's settings go by the chat, never by the canvas.
- At the first start after the upgrade the five used last stay, pinned ones first. Older ones are closed and in the chat list.

## Copies of a folder (ADR 0044)

Agents make git worktrees themselves; Clerse watches and cleans up.
- Two chats edit the same folder: each is told once, with the other's title.
  - A folder is the root of its git repo, so a worktree is one of its own, also inside another repo; without git it is the folder of the chat that changed the file.
  - What counts: the files a reply edited, and those `changed.rs` found after it, unless another reply ran in the repo meanwhile. Reading does not. What a helper changed counts for its chat.
  - Both chats are told when the second changes it within an hour after the first. The daemon keeps these times in memory: a restart forgets them.
  - The note (`folder:<other chat>:<folder>`) starts no reply and goes with the next message of its chat, once for each pair and folder. While the other chat is deleted or wiped it is not sent. When that chat is erased, a note that still waits goes, and a sent one loses its number and title.
- The app shows which chat works in which copy, and warns when two change the same file.
  - A copy counts once a chat edited a file or ran a command in it. A command counts for the folders its `cd` and `-C` name, else for the one its reply runs in. Making a copy is not working in it.
  - Nothing is stored: the daemon reads the replies and git again after a reply that worked in a copy, and when the app asks.
- A finished copy is shown as a diff. Merging is a click of the user, never an action of an agent. After it the copy is deleted; one with unmerged or uncommitted changes never is.
  - The merge is made in git's objects first and only then brought into the main folder, by moving its branch forward. So a conflict changes neither side, and the message names the files.
  - The copy is deleted only when git says that the branch has its commit, and by git, without force. The copy's branch stays. When something in the copy cannot be deleted, the copy stays whole and the answer says why; the same call tries again. When git fails in the middle of the deleting, it has given the copy up: the answer says that a rest of the folder is left, to be deleted by hand.
  - What git ignores in the copy (`.env`, `target/`) goes with it, so the diff names it.
  - No hook runs, and no filter or merge program that only the folder names. A file that needs such a filter would be written wrong without it: then nothing is merged.
  - Refused as well: while a chat works in the copy, when it has another commit than the user saw, and when the merge would overwrite something in the main folder. PROTOCOL.md has the whole list.

## When things fail

| What | Then |
|---|---|
| The daemon dies while a message is taken | it is still `waiting`, or it is `sent` and has its node: one transaction. Never both, never neither |
| The daemon dies during the reply | the reply is an error, as today; the message is `sent` and not sent again. What waits is paused, `restart` |
| The CLI dies | the reply is an error; the inbox is paused, `failed` |
| The chat is deleted | what waits stays and is not sent; undo brings it back with the chat |
| The chat is wiped | what waits stays and is not sent; Undo brings it back with the chat, and it goes only when the chat is erased (ADR 0049). Messages it had sent to others stay theirs, then without a link to it, and the note beside them names neither its number nor its title. Sent while it is wiped, the note has no title |
| `/clear` | what waits comes into the fresh session, except the notes about helpers and commands of the old one |
| The sender is gone before the message is read | it is still delivered; an answer to it is refused, "no such chat" |
| A limit is reached | `failed`; a schedule "when my limit resets" goes on by itself and opens the inbox |
| The disk is full | the message is not stored, and the writer gets the error |

## Settings

All `global`, `null` = default, checked by `settings.set`.

| Key | Default | Range |
|---|---|---|
| `agents_may_…` (six) | true | true, false |
| `agent_messages_in_row` | 10 | 1-100 |
| `max_agents_per_chat` | 3 | 0-10 |
| `max_agents` | 10 | 0-30 |
| `max_canvas_chats` | 5 | 1-5; a larger value stored before counts as 5 |

## What is built

| Part | State |
|---|---|
| The two doors, `spawn_agent` and `agent_result` with the switch `agents_may_start`, `send_message` with `agents_may_write`, `open_chat`, `branch_chat`, `list_chats` and `read_chat` with theirs | built |
| Which chats stand on a canvas (`canvas.chats`, `canvas.show`, `canvas.pin`), who leaves when another comes, `max_canvas_chats`, and in the app the pin, the closed chats behind the chat's name, and the word why no chat can come | built |
| The inbox: `message.*`, taking, pausing, 10 in a row, Auto for what another chat wrote. The user, other chats and Clerse write into it | built; the app shows what waits from other chats above the message box, with why it stands still, "Go on" and a cross, whose a message is, and "Messages from other chats" behind the plus. It does not show Clerse's notes there |
| The limits for helpers, `max_agents_per_chat` and `max_agents`; helpers that go on after their reply; the note when one is done | built |
| The note when a command in the background is done | built |
| The note to two chats that edit the same folder | built |
| Which chat works in which copy, and which files two of them change (`copy.list`, `copies_updated`) | built |
| The diff of a copy, and the merge that deletes it (`copy.diff`, `copy.merge`) | built; in the app a row of the list of copies opens a card with the diff, and the button under it merges |
| The notes about a helper or command that says nothing, and `quiet_since` | built; the app says "No sign for 20 minutes" at the helper or command, with a Stop |
| The word above a reply that a note about a helper started ("Helper Tests is done") | built; the app reads it from the note's own text, a text it does not know is "A note from Clerse" |
| Schedules: once, repeating and when a limit resets (`schedule.*`) | built; the app does not show them yet |
| Settings, Agents: the six switches and the three limits | built |
| Everything else on this page | designed |

Not planned here: remote control, messages into a running reply, questions answered by a copy of a chat.
