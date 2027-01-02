# Terminals on the canvas

Design of 2026-12-30. The decision is ADR 0050. The table at the end says what is built.

**[C]** marks a choice by Claude. Everything else the owner decided on 2026-12-28 and 2026-12-29. Looks: `docs/artifact/versions/v3/` (`index.html`, `term.js`, `term.css`). This page says nothing about them beyond what was agreed.

## Goal

A terminal of the user's own stands on the canvas, beside the chats. What runs in it goes on when Clerse closes, is updated or crashes, as in tmux.

Words: a **card** is one shell. A **terminal window** is a frame with cards side by side. The **keeper** is the small process that holds the shells, the program `clerse-shells`. The calls named `shell.*` in `PROTOCOL.md` are something else: commands that an agent left running (ADR 0026). Everything here is `terminal.*`.

## What the user sees

- **A window of its own kind** beside chat and View, in a chat's section or free on the canvas. `+` adds a card. A card can be dragged inside its window, into another terminal window or onto the canvas. Its shell keeps running: moving restarts nothing. Only whole windows stack as tabs. Terminals and Views never share a window.
- **A new terminal opens in the chat's folder**, that is where its agent works (`REPOS.md`). A free one opens in the project's folder.
- **Closing a card ends its shell**, and asks first if something runs in it. Undo brings the card back with a new shell; its text too, as long as the app that closed it still runs (as drawn).
- **"Send to chat"** (later) puts the selection, else the last command with all of its output, into the message box. The user sees it there before it is sent. Very long output is cut in the middle and says so. Without marks of where a command begins, or in a program like vim, it takes what is on the screen.
- **An agent may ask to read** (later). The card shows the exact text, and a setting turns asking off.

## The three processes

| | Knows | Does not know |
|---|---|---|
| Keeper, `clerse-shells` | the shells, the last bytes each showed, which modes held before those bytes | what the bytes mean, SQLite, chats, the app |
| Daemon | which cards there are, their folder and name; passes bytes on and keeps none | the engine |
| App | the engine (`libghostty-vt`, one pinned version, every call in one file) and the picture | the keeper: it asks the daemon only |

The engine runs only in the app. So keeper and daemon build without Zig, and a fault in the engine ends no shell.

## The keeper

**Who starts it.** The daemon, with the first terminal that is opened: `clerse-shells <data folder>`. The program lies beside the daemon's own **[C]**: a name and a file of its own, so `pkill -x clerse-daemon`, which Clerse itself tells the user to run, does not end the shells. A start goes like this **[C]**:
1. It looks whether its parent holds the data folder (see "Who may come in"). If not, it ends with a sentence.
2. It takes the lock `shells.lock` in the data folder. The lock file is never removed. Before that it takes `shells.start.lock` and keeps it until a keeper answers **[C]**: so one start follows the other, and whoever finds `shells.lock` taken knows that no other start is half done.
3. With the lock it removes a leftover `shells.sock`, listens there (0600), then leaves its parent: it starts itself once more in a session of its own (`setsid`), with `/` as its folder, and hands it the lock and the socket. This second process is the keeper and holds the lock for as long as it lives. It has no output anywhere, and no descriptor and no signal setting the first one was started with. The first process ends once the second one says that it is ready.

When the command returns, the keeper answers. 0: a keeper runs, this one or one before it. 1: this start made none, and one sentence on stderr says why; one that is silent may still be there. 2: wrong arguments. So the keeper hangs on no process of ours: not on the daemon, the app, or the terminal Clerse was started from.

**One for each data folder.** Whoever cannot get the lock asks the one that has it, and waits for its answer or for the lock itself, whichever comes first, 10 s at most with the wait for an earlier start. An answer: it leaves, and the daemon uses that one. The lock: whoever had it has died, or only looked; then it becomes the keeper. Neither: the one there hangs, and it leaves with a sentence and touches nothing. Lock and socket lie in the data folder and not in the runtime folder **[C]**: the system may empty that one at logout while the shells live on, and then nobody could reach them. A path too long for a socket (107 bytes on Linux) is refused with a sentence.

**Dead or only silent.** Only the lock proves that no keeper lives: the daemon can take it for a moment. A keeper that does not answer, a time limit, or a file that cannot be read prove nothing: then the daemon starts none, ends none, and says that it cannot reach the terminals. Nobody but the holder of the lock removes the socket. The keeper leaves it behind when it ends, and the next one replaces it. These are the lessons of Orca, whose shells once ran on behind a socket that another process had removed.

**When it ends.** 60 s after it last held a shell, living or ended **[C]**: so an update of Clerse reaches it as soon as no terminal is open, and closing one to open another starts nothing anew. Also one hour after the last living shell ended, if no daemon was there in that time **[C]**. It never ends a shell on its own account. When it ends while the daemon is connected, a call it had not read yet gets no answer and did nothing. Two arguments for tests shorten the times, `--empty-ms` and `--alone-ms`.

**How the daemon goes about it.** It writes the card first, then asks the keeper for the shell, so no shell can run that no card names. If the answer is no for certain, the card goes again; if it stays open whether the shell runs, the card stays, and the next list shows which. Only `terminal.open` and `terminal.start` ever start a keeper, and only with `shells.lock` free; two at once make one start. A call that got no answer because the keeper just ended is asked again with the same `shell`, which opens nothing twice; `terminal.write` never is. The program is looked for beside the daemon's own. If it is missing, a sentence says so, and all else works. A connection of the daemon's own hears when a shell ends, so that `exit` closes the card with no window open. An ended shell that no card names is closed in the keeper; a living one is left alone.

## Who may come in

**The daemon refuses what hangs below it** (ADR 0040), because that is an agent's shell. The user's shells hang below the keeper, and the keeper hangs below nobody. So `clerse` typed in a terminal works as in any other: it opens the canvas of that folder. This holds before and after a restart of the daemon.

**The keeper lets in one process: the one that holds the data folder** **[C]**. The daemon keeps `canvas.db.lock` locked while it lives (`lock.rs`). The system's own list of locks, `/proc/locks`, names the process that took it, and the keeper compares that number with the one the system gives for the other end of the connection. If the lock is free, the numbers differ or one cannot be told, the answer is no. The number written in the lock file is not used: until a new daemon has written its own, it is that of the one before, and another process may have that number by then. What stays: both are numbers, so a connection made by a process that has died since would count as the daemon's if the daemon got that same number. Why not the rule of ADR 0040, "nothing below the daemon": the keeper outlives daemons, and a daemon can itself hang below the keeper, when somebody types `clerse` in a terminal while none runs. No key file either: an agent can read one, and this check asks for more.

**What this stops:** the plain way, an accident, and text that talks an agent into it. An agent's command cannot connect. The agents' door (`clerse-agents.sock`) has no action for terminals. **What it does not stop:** a hostile program of the same user. It can take the lock itself while no daemon runs, stand in for the keeper before one runs, end the keeper, change the shell's own settings, or open the shell's device in `/dev/pts` and read keys or draw on the screen there. As with ADR 0040, that needs another user or a container.

**What ends process trees** must not reach the shells. The guard ends only what the daemon told it of, the trees of CLIs. The keeper is started without such a tree and never told. Ending a CLI follows parents, and the keeper has none of ours. One case stays, and is right: a keeper that an agent's own test copy of Clerse started ends with that agent's commands.

**A daemon that was started from a terminal** must not end with its card. A process group of its own is not enough for that, so the app starts it in a session of its own (`setsid`) **[C]**.

## The shell

- **Which:** the login shell the system has for the user, else `$SHELL`, else `/bin/sh` **[C]**. It starts as other terminals of the system start it: interactive on Linux, as a login shell on macOS **[C]**. On Linux the login has read the profile already.
- **Its environment** is the daemon's at the time of the opening, not the keeper's, which may be weeks old **[C]**. Every `CLERSE_*` goes, or `clerse` typed there would go to a test's data folder. `TERM` is `xterm-256color`, `COLORTERM` `truecolor`, `TERM_PROGRAM` `clerse` **[C]**: other machines know that name, and `ssh` works.
- **Login variables stay.** The rule in `CLAUDE.md` that removes `ANTHROPIC_API_KEY` and its like is for the CLIs that Clerse drives, so that they use the user's login. Here Clerse drives nothing. It is the user's own shell, with what the user set for it.
- **"Something runs in it"** means: another program than the shell has the foreground, or one is stopped with Ctrl+Z **[C]**. A command put in the background with `&` does not count, because helpers of a prompt can run there all the time, and then each closing would ask (not tried). The keeper looks 200 ms after the last byte in or out **[C]**, so a quiet terminal costs nothing. Where bytes never pause that long it looks once a second **[C]**. If it cannot tell, something runs: better one question too many.
- **Closing** sends SIGHUP to all in the shell's session, and SIGKILL after 3 s **[C]**. What moved to a session of its own goes on, as in any terminal.
- **`exit` closes the card** (as drawn), also while no window is open. If the shell ended before anything was typed in it, the card stays with what it showed and the reason **[C]**: else a broken shell setting would only be a card that vanishes. What the engine answers to a program's question is not typed: such a `write` says `answer` **[C]**, or a prompt that asks where the cursor is would count as the user.

## What is kept, and how a late window gets a right picture

The keeper holds the last 2 MB that each shell showed, as raw bytes. Each byte has a number that counts from 0. Beside them it holds the size (columns, rows) that was set at each stretch.

**What was lost with the cut.** The keeper reads the bytes it drops, and only those, with a small reader that knows where an escape sequence begins and ends **[C]**. It remembers the last value of each thing that lasts: colour and style, the modes a program switched on (full screen, arrow keys, paste marks, mouse), the scroll area, the letter set, the cursor's shape and the keyboard mode. A full reset clears them, and a new size ends the scroll area, as in the engine. From that it writes `start`: a few bytes that bring a new engine into the state before the first byte kept. It draws nothing and knows no screen, so it is no second engine.

**Where the cut falls.** Behind the next line end within 4 KB, else where the limit is; and always moved on to a place outside an escape sequence and outside a letter **[C]**. At most 64 KB are passed over for that. If a sequence is longer, `start` ends with an opening of the same kind, so the rest is swallowed and not drawn.

**A window that opens** makes a new engine at the size of the first stretch, gives it `start`, then each stretch at the size it was shown at, and sets its own size last. If the first bytes are gone and the program has the full screen, its screen may have been painted before the cut. Then the app sets one row less and the right size again **[C]**: the program hears of a new size and paints anew. The same size twice tells it nothing (tried on 2026-12-30).

**Questions.** Programs ask the terminal things, such as where the cursor is, and the engine answers. Only one window may answer: the one that typed or set the size last **[C]**. Bytes that were already there when a window opened are never answered, or old answers would stand at the prompt as if typed. With no window open nobody answers.

**A slow window** stops nothing. Output is not sent to windows; they ask for it, from a number on **[C]**. The keeper makes an answer only when the connection is free to take it, so there is one for each connection **[C]**, and a state that changed twice meanwhile is told once. So no queue grows for one that is slow or hangs, and the shell never waits for a window. In the daemon 32 answers with output wait for one client at most; one more is `busy`, without the output **[C]**. One that is more than 2 MB behind gets a larger number than it asked for: it then begins anew with `start`.

**Two windows** on one terminal show the same. The size set last holds for both, and each draws at that size **[C]**.

## Limits

| | |
|---|---|
| Terminals at once | 32 in one data folder **[C]**. One more is refused: "32 terminals are open, the most Clerse can hold. Close one first." |
| Kept output | 2 MB each, so 64 MB for all **[C]**. When it is full, a terminal's own oldest bytes go. None ever takes room from another, and no shell is ended for room |
| Typed and not yet read by the program | 1 MB each **[C]**. A longer paste goes in pieces; the keeper drops nothing. What goes over it is refused with `busy`, and nothing of it is typed |
| Typed and not yet confirmed by the keeper | 1 MB for each connection and terminal, a `write` counted as 256 bytes at least **[C]**. What goes over it is refused with `busy` |
| One answer with output | 256 KB **[C]** |
| Answers with output that a client has not read | 32 for each connection, and the one being sent **[C]**: 11 MB as base64 |

2 MB are about 25,000 lines of 80 letters.

**One typed line has 4,095 bytes at most while the terminal itself puts lines together** (`cat`, `read`, a password prompt, and keys typed ahead while a command runs). Linux drops the rest of a longer line and tells nobody, as in every terminal. Shells with a line editor and full-screen programs take keys one by one and have no such limit. `write` does not warn of it: that the terminal is in this mode can be seen, but not how much of a line it holds already, nor whether the program changes the mode before it reads. A warning would be a guess, and a refusal would at times be wrong.

**What is printed around a new size.** Before it sets the size, the keeper takes in what the program has printed so far, 64 KB at most, and keeps it with the old size **[C]**. Two things stay with the wrong one: what is printed between that and the new size, a moment, and what the program still paints for the old size before it has heard of the new one. Nobody outside the program can tell those apart.

**How soon `busy` is right.** The system does not report that another program has come to the front of a terminal. So the keeper looks 200 ms after the last output or key, and each second at the latest while they go on **[C]**. `list` and `close` look at that very moment, and a change that `list` finds is told to every connection. It does not look at a fixed pace. **Known limit:** when a command ends without printing anything and the prompt after it prints nothing either, the card goes on saying that something runs. The next output or key ends that, and so does `list`; `close` is not misled and closes without asking. The other way round, a shell that starts something by itself, long after the last key and without printing, counts as idle until one of these looks.

**When the keeper has no descriptor left** (the system's limit, usually 1024), a new connection waits in the queue and is not refused **[C]**. The keeper tries again when a connection or a shell of its own has ended, and when somebody new connects. So it also gets on when the whole system had none left and it holds nothing itself. Each of these starts one try, never a second by itself.

## What is stored, and what never is

Somebody may type a password. What is typed and what a shell shows stays in the memory of the three processes.

**Stored** in SQLite, the table `terminals`:

| Column | |
|---|---|
| `id` | never given twice |
| `project_id` | whose canvas |
| `folder` | where it was opened. Not where the shell went since **[C]** |
| `name` | the user's own for the card, if there is one |
| `shell` | the name of its shell: 32 random hex digits the daemon makes **[C]**. A new shell in the same card gets a new one, so nothing meant for the old one reaches it, and an old keeper's shell is never taken for a new card's |
| `opened_at`, `closed_at` | a closed card can come back by undo; its row goes at the daemon's next start **[C]** |

**The place** is in the canvas layout (`canvas.set`) and nowhere else **[C]**: terminal windows with their cards in a chat's section, and those that stand free. So a `/wipe` hands them to the heir with the section, and shells run on. A chat that leaves the canvas takes its terminals out of sight as it does its Views; they run on and come back with it **[C]**. A terminal that no place names is put free on its canvas **[C]**, so none runs unseen. A window or stack holds Views or terminals, never both, and a terminal stands in one place: in a section, in a free window or as a free card.

**Never stored:** what is shown, what is typed, the title a program gives itself (some shells put the whole command there, with a password in it), the name of what runs, the shell's environment. What keeps it so **[C]**:
- Output is the answer to a call and never an event. `App::emit` logs events and sends them to every window, so what is no event reaches neither.
- The type that carries these bytes shows only its length in `Debug`, and an error about it names no content. This holds in all three programs.
- The recorder for developers (`dev/clerse-tape`) writes all that passes the socket to a file. It leaves out `data` and `start`.
- The keeper has no log. What fails is said in the answer to a call. What it says that the daemon cannot read is skipped or answered with a fixed sentence, never quoted.
- Keeper and daemon switch off their core dumps with `prctl(PR_SET_DUMPABLE, 0)`: no crash report then gets their memory, and programs of the same user cannot read it. Tried on 2026-12-30: no core is written, a program started from it is normal again, and the parents in `/proc/<pid>/stat`, by which ADR 0040 goes, can still be read. If the system refuses the switch, the daemon says so in its log and goes on. `clerse-daemon connect`, through which a window on another machine reaches the daemon (`REMOTE.md`), does the same. The daemon's guard and the agents' relay are the same program but hold nothing of a terminal: they stay normal **[C]**.
- **The app does not switch them off, so a crash of the app can still write its memory to a file.** Tried on 2027-01-02, on Ubuntu 26.04 (Linux 7.0) with xdg-desktop-portal 1.21.1 and its GTK dialog, under a headless sway: with the switch on, no file dialog opens. The portal looks at `/proc/<pid>/root` of whoever asks, may not, and answers "Portal operation not allowed: Unable to open /proc/<pid>/root". Without the switch the same click opens the dialog. Opening a link was not tried.

Once the user presses "Send to chat", the text is part of an unsent message: it is kept like any unsent text (ADR 0036). What the system does is not in our hands: swap, and hibernation.

## What happens when

| | The shells | What the user sees |
|---|---|---|
| The window closes | go on | the same cards with the same text when it opens again |
| The daemon crashes or restarts | go on | the cards stand still and take no keys; then all goes on, without a gap. What was not confirmed as typed is not typed again **[C]**: twice is worse than not at all |
| Clerse is updated | go on in the old keeper | as after a restart of the daemon. An open terminal never delays an update **[C]** |
| The keeper crashes | end: the system closes their terminals. What ignores SIGHUP goes on without one | the card stays: "This shell is gone: the process that kept it, or the computer, stopped." A click starts a new one in the same folder **[C]** |
| The computer restarts | are gone, with their text | the cards in their places, empty, with the same words and the same click **[C]**. Nothing starts by itself |
| The user logs out | as the system decides: it may end all that belongs to the login, as with tmux | then as after a restart |
| The keeper does not answer | are not touched | "Clerse can't reach this terminal right now." The daemon tries again with each call of a window and every 5 s, and a late answer counts as soon as it comes |

## Old and new meet

After an update a new daemon meets an old keeper, and after a step back an old daemon a new one. The shells are never ended for that.
- The keeper's first answer, to `hello`, names its protocol number and release.
- **Calls are only added.** A call or field that exists keeps its meaning. An unknown call gets an error and the connection stays; the daemon then does without.
- **`hello`, `list` and `close` never change** **[C]**. Should the rest ever have to, the number goes up, and a daemon that does not know it shows the cards with "This terminal belongs to another version of Clerse and goes on running." It can still name and close them, when the user says so. A new terminal cannot be opened until they are closed and that keeper has ended, and a sentence says so.
- A new terminal goes to the keeper that runs, also an old one. A new keeper comes when the old one has ended by itself.

## Calls between app and daemon

The formats are in `clerse-protocol` and `PROTOCOL.md`. The protocol number is 6 since terminals are in the canvas layout, because an older app cannot read one.

| Call | Params | Result |
|---|---|---|
| `terminal.list` | `{project_id}` | `Terminal[]` |
| `terminal.open` | `{project_id, node_id?, cols, rows}` | `Terminal`. `node_id`: the chat whose folder it opens in; left out: the project's. The row is written first, so a lost answer leaves no unseen shell. `repo_missing`: the folder is not there. `busy`: 32 are open |
| `terminal.start` | `{terminal_id, cols, rows}` | `Terminal` with a new shell in the same folder: after a lost one, or when a closed card comes back by undo. `bad_request`: its shell lives |
| `terminal.rename` | `{terminal_id, name}` | `Terminal`; an empty name takes it away |
| `terminal.close` | `{terminal_id, anyway?}` | `null` when the shell is gone. `busy`: something runs in it and `anyway` is not set; the keeper looks and closes in one step. `internal`: the keeper cannot be reached, and the card stays |
| `terminal.read` | `{shell, from?, wait?, most?, skip?}` | `TerminalOutput`. `from`: left out, 0. `most` (1 to 262,144 bytes) and `skip` are for a slow line (`REMOTE.md` §7): with `skip`, when more than 256 KB wait, the answer begins at the last 64 KB, behind a line end, with the `start` for that place. With `wait` it answers once there is something after `from` or the shell has ended, after 30 s at the latest, counted from the call, also while the shell is still being opened. `not_found` also if the shell was closed before the answer could be sent |
| `terminal.write` | `{shell, data, answer?}` | `null` once all of it is taken. `answer`: the engine wrote this, not the user. At most 1 MB. The daemon hands on what one connection types in one shell in the order it came, each after the answer to the one before, so the app need not wait. When one fails, those waiting behind it are refused and not typed. When the connection ends, what was not handed on is dropped |
| `terminal.resize` | `{shell, cols, rows}` | `null` |

- **Terminal**: `id, project_id, folder, name?, shell, state` (`open` \| `ended` \| `lost` \| `away`: not reached now \| `other_version`; else `unknown`)`, busy` (something runs in it)`, cols?, rows?` (its size now; left out when nobody knows it, as with `lost` and `away` after a start of the daemon **[C]**)`, exit_code?, opened_at`.
- **TerminalOutput**: `from, end, start?, pieces: {cols, rows, data}[], answers` (this window answers questions)`, skipped?, ended?`. `end` is the number behind the last byte of this answer. A `from` larger than asked: what is between is gone, begin anew with `start`; `skipped`: so many bytes were left out because `skip` was asked. `ended {code?, signal?, typed}` comes only with the answer that reaches the last byte kept **[C]**, so nobody stops reading too early.
- `data` and `start` are base64, because keys and output are not always text.
- All of them answer when done and do not hold up the connection. The answers of `terminal.read` go out last, behind events, other answers and requests that have arrived: an approval waits for one of them at most.
- Whoever names a `shell` that is no longer the card's gets `not_found`.

| Event | Fields | |
|---|---|---|
| `terminal_updated` | `terminal` | opened, renamed, a new shell; its state, size or `busy` changed |
| `terminal_closed` | `project_id, terminal_id` | the card is closed |

They go to every window of that canvas. One task of the daemon sends them all, by comparing how each card is now with what it told last: a call about a card, and news from the keeper, only make it look **[C]**. So a change is told once, and no older state comes after a newer one. An answer that showed something else than was told last makes it tell that card anew. While a card is `away` it looks every 5 s **[C]**, because a keeper that answers again tells nobody of it.

Neither goes into the event log **[C]**: what counts is in the table, and `busy` would write down when somebody ran something. So `App::emit` leaves both out, as it does text deltas.

**Between daemon and keeper** the same style, one JSON object a line, with the types in a module of their own in `clerse-protocol` and a part of `PROTOCOL.md` that is not for clients: `hello`, `list`, `open {shell, program, folder, env, cols, rows}` (the same `shell` twice gives the same one), `read`, `write`, `resize`, `close`, and the event `shell_changed {shell, cols, rows, busy, ended?}`. `open` also has `args?` **[C]**: a login shell and the marks of commands need some, and a keeper once started cannot learn it later. `env` is pairs of base64, for it holds keys; it is never named in an error or `Debug`. `read` and `write` take what the calls above take. The keeper's protocol number is its own and begins at 1; it goes up only for what an older side would get wrong, never for an addition.

**`hello`, `list` and `close` to the letter** (a test holds them, and `PROTOCOL.md` has every line):

    {"id":1,"method":"hello","params":{}}                          {"id":1,"result":{"protocol":1,"release":"0.2.7"}}
    {"id":2,"method":"list","params":{}}                           {"id":2,"result":[{"shell":"<32 hex>","cols":80,"rows":24,"busy":false,"ended":{"code":1,"typed":false}}]}
    {"id":3,"method":"close","params":{"shell":"<32 hex>","anyway":true}}    {"id":3,"result":null}

- `ended` is there once the shell has ended, with `code` or `signal`, or neither if the system told none. `typed`: the user typed in it, that is, a `write` without `answer` was taken. After a start of the daemon only the keeper knows that, and "The shell" above goes by it. `list` holds ended shells until they are closed.
- `close` gives `null` when the shell is gone, and makes the keeper forget an ended one. `busy`: something runs in it and `anyway` is not set. `not_found`: it knows no such shell, so it is closed already.
- Who may not come in gets `not_allowed` as the answer to its first call, and the connection ends. So the daemon can tell a no from silence.
- What was asked is done also when its connection ends: a `write`, `open`, `close` or `resize` goes on, or a command could be typed half **[C]**. Only a `read` that waits ends with it.
- With a keeper of another number the daemon uses only these three, and learns from `list` what has ended.

## Agents

Nothing is readable by itself, because somebody may type a password. An agent never types in a terminal. No tool and no action of the agents' door knows terminals. "Send to chat" and an agent's question to read come later, as described at the top.

## Known limits

- A data folder that is deleted while a keeper runs leaves its shells running where nobody reaches them, until they end or `pkill -x clerse-shells`.
- A program that ignores a new size stays half painted after a cut until it paints by itself.
- Links and changed colour tables that a program set before the cut are not remembered. Nor is a mode it put aside with `CSI ? n s`, the place of a saved cursor, or what a full-screen program that has ended left on that screen for the next one.
- A size that changes and changes back with no output between leaves no stretch. A scroll area set before it then still holds in a late window, until the program sets it again.
- On macOS nothing of this was tried: neither how to switch off core dumps nor who is at the other end of a connection.
- A program that waits for an answer from the terminal while no window is open waits until it gives up.

## Rejected

- The shells in the daemon: they would end with each update and crash.
- tmux or another multiplexer below: a program the user must have, with keys, settings and a picture of its own.
- The engine in the keeper: a late window would get a perfect picture, but then a large library reads all output beside the shells, and one fault in it ends them all.
- The app hands the keeper a picture from time to time: it is old as soon as no window is open, which is just when it is needed.
- Output as events: each would go to every window, one list of exceptions away from the event log, and pile up for a slow one.
- A new shell by itself after a restart: nothing starts that nobody asked for.

## Open, for the owner

- Whether an archived canvas should say that a terminal still runs on it. Archiving ends none **[C]**.

## What is built

"Designed" means: not built.

| Part | State |
|---|---|
| One shell in a terminal of its own, as a library (`crates/clerse-shells`) | built, on Linux; the keeper uses it |
| The last bytes with their numbers and sizes (`Kept` in `crates/clerse-shells`) | built; the keeper uses it |
| What held before the cut: the small reader, `start`, the cut outside sequences (`Kept::start` in `crates/clerse-shells`) | built; the keeper uses it |
| The program `clerse-shells`: lock, socket, who may come in, all its calls, limits, its end, no core dump (`src/keeper.rs` in `crates/clerse-shells`) | built, on Linux; the daemon starts it. On other systems it only says that it is not there yet |
| The table `terminals` (`migrations/0018_terminals.sql`, `data/store/terminals.rs` in `crates/clerse-daemon`) | built |
| The formats of all calls, between app and daemon and between daemon and keeper (`records/terminals.rs`, `messages.rs` and `keeper.rs` in `clerse-protocol`) | built |
| What is behind these calls, and the daemon's side of the keeper (`features/terminals.rs`; `keeper.rs`, `keys.rs`, `shell.rs` and `watch.rs` beside it in `terminals/`) | built |
| The two events (`take_news` in `features/terminals/watch.rs`) | built: the daemon sends them and the app reads them, but does nothing with them yet |
| Keeper and daemon together, with the real programs (`tests/with_daemon.rs` in `crates/clerse-shells`) | tested, on Linux |
| Terminals in the canvas layout, free ones too, checked by the daemon and kept by the app (`records/canvas.rs` in `clerse-protocol`) | built; the free ones are not drawn yet |
| `/wipe` with `keep_window` `false` counts an open one as a card, so an empty chat stays with it (`data/store/wipe/with_window.rs`) | built |
| The daemon switches off its core dumps (`memory::stay_off_the_disk` in `crates/clerse-daemon`) | built, on Linux |
| The app switches off its core dumps | not built: the system's file dialog then refuses it (see "What is stored, and what never is") |
| The app starts the daemon in a session of its own | built |
| The package installs `clerse-shells` beside the daemon (`dev/packaging/PKGBUILD`) | built |
| The engine: build, screen, keys, selection (`crates/clerse-term`) | built; the app shows none of it yet |
| The drawing of the text and the parts of a card (`terminal_screen` and `terminal_card` in `crates/clerse-ui/theme/src/components/`) | built; the app shows none of it yet |
| The app: an engine for each card, from bytes to rows to draw (`crates/clerse-ui/src/terminal/`) | built |
| The app: one card with keys, mouse, pastes, its size and the question before closing (`TerminalCardView`, same folder) | built; only tests and fixtures open it yet |
| The app: the terminal windows of a section and dragging them, their tabs and their cards within it and into another section, as one code with the Views windows (`crates/clerse-ui/src/canvas/carrying.rs`, `views/window.rs`, `app/workbench/terminals.rs`) | built; the app opens no terminal yet, only tests and the fixture `canvas-terminal-windows` show one |
| The app: free cards and windows, dragging to and from the free canvas | designed; the jobs `terminal-free` and `terminal-drag` build it |
| Marks of where a command begins, for shells that do not send them, without a change to the user's files **[C]** | designed, not ordered |
| "Send to chat" | later |
| An agent asks to read, and the setting | later |
