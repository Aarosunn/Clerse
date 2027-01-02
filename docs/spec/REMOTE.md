# Working on another machine

**For the owner, in ten lines**
1. You name a server as you would for `ssh`. Clerse there works like Clerse here; your laptop is the window into it.
2. Agents there go on when the laptop is closed. Clerse installs itself there after asking once, and updates itself when no agent works there.
3. After a tunnel or sleep it reconnects alone and fetches only what changed. If it cannot tell whether something arrived, it asks you instead of sending it twice.
4. Chats you have seen open at once and can be read offline. One that was wiped elsewhere stays readable on the laptop until it connects.
5. After a restart of the server nothing runs there, scheduled messages included, until you connect.
6. Risky: an agent on your laptop that may use your `ssh` can control Clerse on the server, its permissions too.
7. Those chats are stored unencrypted on the laptop, as the laptop's own chats are.
8. You write offline and close the app: the message is not sent at the next start, it is back in its box, for the chat may have moved on.
9. No laptop is connected and an agent asks for permission: it is denied after 60 s as today, and the agent goes on. A question waits.
10. A server's canvas has no terminals until their missing part is built, which is done now, in v0.2.7. Not yet: the phone, one waiting list for all machines, moving a chat; whether chats of laptop and server may share a canvas stays open.

Design of 2027-01-02, approved by the owner that day. The decision is ADR 0052. Built of it: the daemon's half of `numbers` (§3), `once` (§4) and `files` (§6 pictures, §7), and the connection (§1 and, of §2, `machine`, `client`, `now`), by the setting `CLERSE_MACHINE` only (`DEVELOPING.md`), the store of the copy here (§5, `state/copy.rs` in `clerse-model`), which nothing uses yet, and installing and updating (§8), but for the click that the same release in another build needs. **[C]** marks a choice by Claude; the owner decided: `ssh` carries it, Tailscale at most as a network below (Clerse neither needs nor installs it), Clerse installs and updates its daemon there, small now on a base that stays.

Where code of today is named, paths are short: `app/`, `state/`, `viewer/`, `chat/` and `hub/` lie in `crates/clerse-ui/src` and `crates/clerse-ui/model/src`, `communication/`, `execution/`, `features/`, `data/`, `lib.rs`, `lock.rs`, `program.rs` and `main.rs` in `crates/clerse-daemon/src`, `key.rs`, `paths.rs`, `events.rs`, `messages.rs` and `records.rs` in `crates/clerse-protocol/src`.

Words: **far** is the other machine, **here** the one with the window. A **place** is how far a client has read. All types come into `clerse-protocol`; a field marked `?` is left out when empty.

**What an older side does with this.** Only additions, so `PROTOCOL` is not raised for it. `daemon.version` names in `can` what this daemon really does, and the app uses nothing else of this page (§2). Unknown fields are skipped on both sides, as today.

## 1. The way

    app here  <->  system `ssh`  <->  `clerse-daemon connect` there  <->  clerse.sock there

**The bridge [C].** `clerse-daemon connect` is a small mode of the daemon's program. `ssh` runs it far; it opens the daemon's socket, writes one line, then passes bytes both ways unchanged until one side ends. Two other ways were weighed:
- `ssh -L` to the socket: it works (trial), but leaves a socket file here that agents of this laptop can reach, needs a right some servers switch off, needs the far path beforehand and a second `ssh` for the key.
- A port with pairing (study 111): a door and encryption of our own. Decided against by the owner.

**The bridge's first line**, at most 4 KB, one of:

    {"clerse_bridge":1,"release":"0.2.7","build":"<16 hex digits>","key":"clerse-key-<64 hex digits>"}
    {"clerse_bridge":1,"release":"0.2.7","no":"no_daemon","why":"<text to show>"}

`release` and `build?` are those of the bridge's own program. `build` is the name of the folder it was installed in (§8), left out when it does not lie in one. `no`: `no_daemon` (nothing holds the data folder), `no_key` (the key file cannot be read, `read_key` in `key.rs`), `no_answer` (a daemon holds the data folder, its socket does not answer within 5 s); else `unknown`, show `why`. After `no` the bridge ends with exit 0. The app skips what a login shell prints before this line, at most 64 KB and 200 lines, then gives up with "no Clerse answered". After the line all is the protocol of today: the app sends `daemon.version {key}`. The key stays in memory, is never stored or logged here, and is asked anew for each connection.

**Finding the daemon.** The bridge reads `canvas.db.lock` in the data folder: it names the holder's `pid` and `socket`, and its lock says whether the holder lives (`lock.rs`). So it finds the daemon wherever that listens. It opens the file only to read, makes none, and tries the lock shared and without waiting, for a moment: a daemon that starts just then tries for 10 s (`HOLDER_WAIT`).

**Which data folder.** The link `~/.local/lib/clerse/data` if it is there, else `data_dir()` (`paths.rs`). The installer makes the link (§8). Without it the bridge can look in the wrong place: a command over `ssh` does not read the login's profile, and if that sets `XDG_DATA_HOME`, the daemon has another folder than the bridge thinks (tried: it says `no_daemon` while the daemon runs).

**Agents stay out there as here** (ADR 0040, `communication/door.rs`). The daemon refuses a process below itself, with the right key too. The bridge hangs below `sshd`, so it is let in; a far agent that runs `clerse-daemon connect` hangs below the daemon, so it is refused (both tried with the real daemon). The bridge adds no right and no door: it does what any program of that user can do by hand. What ADR 0040 does not stop, this does not stop either: a program that leaves the process tree, also by `ssh` to its own machine. `ssh` never forwards the login agent for us, so far agents get none from this connection.

**The exception: an agent here that can use the user's `ssh`** can run `clerse-daemon connect` there. It hangs below `sshd`, gets the window's key, and can do all the window can, answer permissions included. It could already do everything else there by hand, also read that key file; but this is a plain way in, not a hidden one. Nothing in this design stops it, and nothing that lies readable on this laptop could, for the agent is the same user. What makes it harder is the user's: a login key with a passphrase or a touch, added with `ssh-add -c`, asks at each use. That shows an agent's try. It also asks at each reconnect of Clerse, and it does not stop an agent once the user says yes.

**The command.** One `ssh` for each machine and running app:

    ssh -T -a -x -e none -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=10
        -o ServerAliveInterval=5 -o ServerAliveCountMax=2 -o ClearAllForwardings=yes
        -o PermitLocalCommand=no -o ControlMaster=no -o ControlPath=none -o RemoteCommand=none
        -o GSSAPIDelegateCredentials=no -o Compression=yes
        -- <name> 'exec "$HOME/.local/lib/clerse/current/clerse-daemon" connect'

- The user's own `ssh` settings, login agent, jump hosts and known hosts hold for the rest.
- It can ask nothing (`BatchMode`), so it cannot hang at a question nobody sees.
- **Jump hosts:** `ssh` starts a second `ssh` for a jump host, and our options do not reach it. So ours runs in a session of its own without a terminal (`setsid`) and with `SSH_ASKPASS_REQUIRE=never`, which the second one inherits: it can ask nothing either (tried; without the variable it opened the password window). Older than OpenSSH 8.4 does not know the variable; there `SSH_ASKPASS` and `DISPLAY` are taken out too. For the host key of the jump host the user's own settings count; the key of the far machine is checked by ours all the same. Signals go to the whole session.
- From OpenSSH 8.7 on also `-o StdinNull=no -o SessionType=default -o ForkAfterAuthentication=no`, against such settings of the user. An older one ends with an error at an unknown name, so the app reads `ssh -V` once per start; if it cannot read a number, it leaves the three out. Not `IgnoreUnknown`: given by us it replaces the user's own, and a file that needs it breaks (tried).
- **[C]** `StrictHostKeyChecking=yes` also when the user's settings say `no`: with `no`, `ssh` goes on with a changed host key (tried). Clerse is stricter here than the user's settings, never looser.
- It is started without a shell, as a list of words. Its stdin and stdout are one end of a `UnixStream::pair()` **[C]** (tried), so `Link` (with the key of the bridge's line in place of the one it reads from the file), `Conn` and `Writer` of `app/client.rs` work on it as on a socket. Its stderr is read, at most 16 KB.
- The far command is fixed text. Nothing the user types becomes part of it.
- It ends with the app: at the end the app closes its side, after 1 s SIGTERM, after 1 s more SIGKILL, and waits for it. On Linux it also gets `PR_SET_PDEATHSIG`; that hangs on the thread that starts it, which must live as long as the app.

**The name** is 1 to 255 letters, digits or `. _ - : @ [ ]`. It and what follows an `@` begin with a letter, a digit, `_` or `[`. Anything else is refused before `ssh` starts, and `--` stands before it. Who needs more writes a `Host` entry in the `ssh` settings.

**The list of machines**: `machines.json` in the app's data folder, 0600, replaced whole: `{"version":1,"machines":[{"name":"Server","ssh":"myserver","id":"<32 hex, once known>"}]}`. At most 32 **[C]**. Not in `ui-prefs.json`: an older app drops fields it does not know when it saves that file (`app/prefs.rs`). Nothing secret is in it.

**What fails, in words.** `ssh` ends with 255 for its own faults. The app looks in all of stderr for the words on the left, from the top of the table down: with a jump host the reason is not the last line, which is then "Connection closed by UNKNOWN port 65535" (tried). Where it shows `ssh`'s own words, that is the last line without control characters, at most 300 letters.

| Sign | State | The user reads | Tries again by itself |
|---|---|---|---|
| `REMOTE HOST IDENTIFICATION HAS CHANGED` | `needs_you` | "<name> shows another host key than before. That can be a new system, or somebody in between. Clerse does not connect." | no |
| `Host key verification failed` without it | `needs_you` | "This laptop does not know <name> yet. Run `ssh <name>` once in a terminal and compare the key." | no |
| `Permission denied`, `Too many authentication failures` | `needs_you` | "ssh could not log in to <name>. Run `ssh <name>` in a terminal to see why: a locked key must be unlocked first." | no |
| `Could not resolve`, `timed out`, `No route`, `refused`, `not responding`, a cut | `offline` | "Can't reach <name>." | yes, §5 |
| `Bad configuration option`, `Bad owner or permissions` | `needs_you` | "ssh does not take its settings: <its own words>" | no |
| any other 255 (closed, reset, broken pipe, …), or the far side ends without a word | `offline` | "Can't reach <name>: <its own words>" | yes, §5 |
| exit 126 or 127 | `no_clerse` | "Clerse is not on <name> yet." and the question of §8 | no |
| the bridge says `no_daemon` | `again` | "Starting Clerse on <name>…" | starts it, §8 |
| `no_key`, `no_answer`, a first line that is none | `needs_you` | the bridge's `why` | no |
| no bridge line after 30 s **[C]** | `needs_you` | "ssh waits for something, maybe a touch of your security key." The app ends it after 60 s | no |

Where the table says `ssh <name>`, the sentence has the name that `ssh` gets. Until §5 is built `offline` too waits for a click, after one new try at once.

`needs_you` and `no_clerse` are tried again on a click only. A far daemon that is `locked`, newer or older: §8.

**The daemon there** is an ordinary one. Its socket lies in the data folder, `<data_dir>/clerse.sock`, given by `CLERSE_SOCKET` at its start **[C]**: the runtime folder, where `paths.rs` puts it, can be emptied when the last login ends. (`TERMINAL.md` does the same for the shells.) The agents' socket lies beside it. A path too long for a socket (107 bytes) is refused by the installer with a sentence.

**A Clerse window on the far machine itself** looks for the socket in the runtime folder, finds none and starts a second daemon, which refuses because the data is held (`lock.rs`). So the app finds its daemon as the bridge does: if `canvas.db.lock` in its data folder is held, it uses the socket that is named there; else all is as today. With `CLERSE_SOCKET` set, that one counts. The code that reads the file is one function for both, in `clerse-protocol` beside `read_key` (SPEC §5 then names this file too).

## 2. Whose is what

**The first answer.** `daemon.version` gets two params beside `key` and `tells_user`, `client` and `lean` (§6). Its answer (`DaemonVersion`), once the connection is open, gets five fields:

| | |
|---|---|
| param `client?` | 32 lowercase hex digits, random for each running app. When a connection opens with a `client` that an older one has, the daemon closes the older one first: what was read from it but not begun is dropped, what was begun is finished, and only then is the new one answered. It waits three seconds at most: a request that stands still must not keep the app out. Such a one goes on, and with its id (§4) it is still done once. So a dead connection never holds on, and a late request of it cannot arrive after the new one. Anything else than 32 such digits is `bad_request`. A second connection that the same app opens on purpose (`store_text_on_its_own_connection`, `app/client.rs`) sends none |
| `can?: string[]` | what this daemon does of this page: `numbers` (§3), `once` (§4), `files` (§7), `terminals` (§7). Each daemon half adds its word in the change that builds it. Unknown words are skipped |
| `machine?: {"id": string}` | the lasting id, 32 lowercase hex digits |
| `at?: Place` | where the numbers stand now (§3). With `numbers` or `once`, and then every event has its `n` |
| `now?: i64` | the daemon's clock. Times of another machine must not be compared with ours (`PROTOCOL.md`), and deadlines of permissions are such times: the app takes the difference once per connection and shows all far times by it |
| `lean?: bool` | echo of the param `lean` (§6): this connection leaves pictures out. Only with `files` |

    {"id":51,"method":"daemon.version","params":{"key":"clerse-key-…","client":"5f0c…e1","lean":true}}
    {"id":51,"result":{"version":"0.2.7","protocol":6,"started_at":1798900000000,"pid":4711,"turns":1,
      "can":["numbers","once"],
      "machine":{"id":"9b1d…07"},"at":{"run":"c41a…9e","n":88120},"now":1798900012345}}

A daemon asked for something of this page that it does not do answers `bad_request`, "This daemon cannot do that yet." The app never asks for it.

**The machine's id.** 32 hex digits from `/dev/urandom`, made once by the daemon and kept as the setting `global/machine_id`. `settings.set` refuses that key, as it does `old_words_gone` (`communication/socket.rs`). It moves with the database, so a server that is set up again from its data stays the same machine.

**The app keys all it knows by `(machine, id)`.** The ids on the wire and in SQLite stay as they are. This machine has the key `here`, so nothing local changes. One model for each machine, never one list with both, and one connection for each machine opened since the app's start, kept until its end **[C]**: so switching waits for nothing.
- Two names with one id: the second is refused, "That is <name> already." A copied database on two machines looks the same; its places differ (§3), so nothing mixes, but both cannot be in the list. Known limit.
- Another id under a known name: "This is another Clerse than before." A running app does not go on with it; the next start does. It gets a copy of its own; the old one stays until it is forgotten.

**Two laptops** are two clients, as two windows are today. What one answers or changes the other hears by events; a message on a chat that went on is refused with `went_on` and stays in its box; a canvas or card changed on both gives `conflict` and goes on top (`PROTOCOL.md`).

## 3. Numbered updates

**Today** events have no number on the wire. `App::emit` (`lib.rs`) writes most of them to the table `events` without their words (`STORED_ELSEWHERE`, ADR 0021) and sends them to all connections, of which each keeps 4,096 (`EVENTS_KEPT`). After a loss the app reads all lists anew, and `node.list` of every canvas (`load_others` in `state/daemon.rs`).

**The choice [C].** Not "keep the last events and send them again": one running reply makes thousands, kept ones hold words that a /wipe must find, and a night away would always be too long. Instead the daemon keeps, for each thing, the number of its last change, and sends each changed thing once, **as it is now**. That is little, holds no words, and what is gone is told as gone.

**The place.** `Place {"run": string, "n": u64}`. `run` is 32 hex digits, new at each start of the daemon. `n` grows by one for each event, for each request that is noted (§4) and for each row below that makes no event, across all canvases, also over restarts; it stays below 2^53. Each event gets `n` beside its other fields:

    {"event":"assistant_delta","n":88121,"node_id":412,"text":"hi","offset":90}

A connection gets only some canvases' events, so it sees gaps. They mean nothing: within a connection nothing is lost (`PROTOCOL.md`, Transport). Number, row below and sending happen under one lock, so the order of the numbers is the order of sending.

**What is stored** (one migration):

| Table | |
|---|---|
| `event_runs(run PRIMARY KEY, first_n, up_to, last_n NULL)` | one row for each start. `last_n` is written at an orderly end, after the last event. `up_to`: numbers are taken from the disk in blocks of 100,000 **[C]**, so a crash never gives one twice |
| `event_changes(what PRIMARY KEY, project_id, n, at)`, index on `(project_id, n)` | one row for each thing below, with the number of its last change and when that was (`at`, for the 30 days below). `project_id`: the canvas the thing **belongs to**, not who heard of it; 0 for what belongs to none |
| setting `global/events_floor` | places at or below it are too old. No client can set it or `requests_floor` (§4) |

`event_runs`, `at` and `n` are also what §4 stands on. Of the two daemon halves the one that is merged first brings them, exactly as here; the other builds on them.

Text deltas (`assistant_delta`, `thinking_delta`, `tool_coming`, `tool_output`, `aside_delta`, `compaction`, `context_fill`) write no row. The daemon remembers in memory the last number of each reply and side question that runs; when it ends, `node_updated` or `aside_updated` writes the row.

**At each start** the daemon makes a new run that begins above all numbers before, and takes the first number for itself. The floor goes up to the highest number before:
- if the last run has no `last_n` (crash, power cut, database put back from a copy made while it ran);
- after every migration;
- if the start altered something and wrote no row for it.

**What a start alters** has no event today, also after an orderly end: `open_store` (`lib.rs`) fails replies and side questions, ends agents and shells, removes notes, pauses inboxes and misses schedules, `folder::resolve_old_answers` rewrites answers about folders, and `canvas_chats::settle_all_at_start` gives places and closes chats. The rows of what will be altered are written first, with numbers of the new run; a failed reply also `project_activity:<project>`. If the daemon crashes between the rows and the change, its run has no `last_n`, and the next start raises the floor. A row that cannot be written raises the floor too. All of it is done before the first client is let in (`accept_loop`): the socket is there earlier, since `start` binds it before the last two steps, and who connects then waits. What goes on after that, such as the look at the links in repos, sends events as ever.

Rows of things that are gone are dropped after 30 days **[C]**, and the floor goes up to the highest of them.

**Is a place good?** Its `run` is known, `n` is above the floor, and not above that run's last number. Else the client reads anew, and is told why: `old` (too long ago, or a crash), or `other` (the run is unknown, or the number was never given: another or a restored database). So a restored database can never pass for the newer one the client has seen.

**The call** `events.resume`:

| Param | |
|---|---|
| `project_id?` | the canvas to hear of from now on, as `events.subscribe`. Left out: that stays as it is |
| `common?: Place` | how far the client is with what belongs to no canvas (rows with `project_id` 0) |
| `projects?: [{"project_id", "after": Place}]` | the canvases it wants to catch up with, at most 1,000. Not only the open one: also those it has a copy of |

    {"id":52,"method":"events.resume","params":{"project_id":3,"common":{"run":"c41a…9e","n":87000},
      "projects":[{"project_id":3,"after":{"run":"c41a…9e","n":87000}}]}}
    {"id":52,"result":{"at":{"run":"d07e…12","n":88120},"common":"missed",
      "projects":[{"project_id":3,"is":"missed"}],"missed":10,"permissions":[]}}

- `common` (there if it was asked) and `is`: `missed` (what changed follows), `old`, `other`, `gone` (only `is`: no such canvas); else `unknown`, to be taken as `old`.
- More than 2,000 changed things in one canvas: `old` **[C]**; reading the lists is then cheaper.
- `missed`: how many events follow because of this call, a whole number. They come before anything new, so the client knows which are which.
- `permissions`: every request that waits now, of all canvases, as `events.subscribe` gives. It replaces the client's list.
- These events follow the answer at once, each an event of today with the `n` of its row. They come **by kind**: first canvases, collections, accounts and other whole lists; then `node_updated`, each parent before its children; then `chat_wiped` and `chat_cleared`; then all that hangs on a chat (agents, shells, side questions, cards, plans, modes, inboxes, canvas chats); last everything `_deleted`. By number an agent could come before its chat, and the app drops an agent or shell whose chat it does not have (`state/daemon.rs`); and a branch that was cut loose from a deleted chat must have moved before the chat goes.
- Nothing falls between: the daemon notes `at` and begins to listen for the connection under the lock above, and only then reads what changed. What changed meanwhile comes again as an ordinary event; that is harmless, for each event replaces a whole thing and deltas have an `offset`.
- Errors: `not_found` for an unknown `project_id`, `bad_request` for a malformed place. Then nothing changed.

| Changed by (events of today) | Row `what` | Sent for it |
|---|---|---|
| `node_*`, `tool_use`, `tool_result`, `result`, `error` with a node, `permission_resolved` | `node:<id>` | `node_updated`; `node_deleted` if it does not stand any more |
| `aside_*`; `view_*` | `aside:<id>`; `view:<id>` | the `_updated` event; `_deleted` if it is gone |
| `agent_updated`, `shell_updated`, `project_updated`, `project_activity`, `usage_updated`, `context_usage`, `plan_updated`, `canvas_chats_updated`, `chat_repos_updated`, `chat_inbox_updated`, `saved_prompts_updated`, `chat_commands_updated`, `chat_mode_updated`, `chat_cleared`, `chat_remote_control_updated` | its name without `_updated`, and the ids it is about, such as `chat_mode:<head>` or `chat_commands:<chat>:<account>` | the same event with what holds now; nothing if the thing is gone |
| `collections_updated`, `allow_rules_updated`, `accounts_updated`, `schedules_updated`, `folder_answered` | the name alone, without `_updated` | the whole list; `folder_answered` once for each answer |
| `chat_wiped` | `chat_wiped:<id>`; also `node:` of the chat, the heir and each of `chats` | the event as the table `events` has it (numbers only, ADR 0049); nothing when it is not there any more |

**Whose row.** `project_id` is 0 for `project:`, `project_activity:`, `usage:`, `chat_wiped:` and the rows that are a name alone; for all others it is the canvas of the thing, also when the event of today goes to every connection (`emit_to_all`: `canvas_chats_updated`, `chat_inbox_updated`, `saved_prompts_updated`, and `agent_updated` at times, `features/spawned.rs`). Else this is lost: a client hears such an event of a canvas that it has not open, drops it because it lacks the chat, and moves its `common` past it. With the row at the canvas, catching up with that canvas brings it.

**Not sent afterwards:** `control_request` and `permission_deadline` (in `permissions`), `copies_updated`, `terminal_updated` and `terminal_closed` (in `terminal.list`, which the app reads after each connection), `error` without a node. Changes without an event today (`canvas.set`, `settings.set`) have none here either, and some lists across all canvases have no event for all that ends in them. So after each connection the app still reads `settings.get`, `canvas.get` of the open canvas, `agent.waiting`, `message.waiting`, `wipe.list` and, once a daemon names `terminals`, `terminal.list`; `copy.list` when it shows copies, and `shell.running` when Settings shows them. They are small, and nothing waits for them.

**/wipe and deleting.** No row holds a word. What was wiped or erased is no longer there to be sent, and its rows say `node_deleted`.

**What the client does.**
- It keeps one place for `common` and one for each canvas, each either a `Place` or none. None means: read its lists.
- **Catching up:** it takes in all `missed`. Only when the last one is in the model, `common` and the canvases of that call stand at `at`. If the line breaks before, they stay where they were, and the same comes again. That does no harm; to keep it short, each call names one canvas.
- **Live:** an event taken in moves `common` and the open canvas, if they have a place, to its `n`, in the run of this connection's `at`. A number moves after the event is in the model, not when it arrives.
- **Reading anew** (`old`, `other`, or no place): the place is none at once. A canvas gets one only when all its lists are in the model (`node.list`, `aside.list`, `view.list`, `canvas.chats`, `canvas.get`, `repo.list`); then it is the `n` of the last event taken in on this connection **before the first of these lists was asked for**, or `at` if there was none. Not a later one: events of a canvas that is read only for its copy do not reach this connection, so a later number would hide them. At worst a few things come twice. Events that come in between are taken in as today. If the line breaks before, there is no place, and all lists are read again. The same for `common` with its lists: `project.list`, `collection.list`, `account.list`, `usage.limits`, `allow_rule.list`, `schedule.list`, `folder.list`.
- `other`: it also throws away all it kept of this machine (§5), for the ids may mean other things now.
- **A place of another run than `at`:** what lived only in the daemon's memory is gone without an event (the slash commands of a chat, remote control, the coming tool call). The client forgets it, as it does after a loss today.
- It treats `node_created` and `node_updated` alike: a node it does not know is new.
- **Going to another canvas** on a live connection: `events.resume {"project_id":B,"projects":[{"project_id":B,"after":…}]}`, without `common`, which goes on live. Until the answer comes, events still belong to the old canvas A and move its place; with the answer A's place stands still. If B has no place, `projects` is left out and its lists are read.
- **Order of reading:** first `events.resume` for the open canvas and `common`; then, for lists that must be read anew, small ones first, `chat.nodes` of the chat in front, then `node.list`. Then one `events.resume` after the other, without `project_id`, for each other canvas it has a copy of. Of large lists (`node.list`, `view.list`, `chat.nodes`) never more than one is unanswered.
- All this holds for the local daemon too. Without `numbers` in `can`, all is as today.

**A client that reads slowly.** Today the daemon cuts a connection, also in the middle of an answer, once 4,096 events wait for it (`write` and `missed` in `communication/socket.rs`). On a slow line the first long `node.list` would be cut again and again. So for a connection that has called `events.resume`, the daemon goes on taking in events while it writes, into a line of that connection:
- Text deltas (`assistant_delta`, `thinking_delta`, `tool_output`, `aside_delta`) are left out of it once 256 events wait **[C]**. In the place of the first one left out of a reply stands a mark; when its turn comes, `node_updated` (`aside_updated`) goes out with the reply as it is then and the `n` of that first one, and later waiting deltas of this reply are dropped. So nothing that came before is missing at any place the client can be at. The running output of a command that was left out comes with its `tool_result`. If an answer to `events.resume` goes out while the mark waits, and text or the end of this reply was dropped with a number above its `at`, the mark goes behind the answer, with the `n` of the last one dropped, and counts for the canvas that is open then. A client that breaks off before it stands at a smaller `n` than the reply's row, so it gets the reply on its next `events.resume`.
- Only when 4,096 events wait without these is the connection cut, as today; and when the reply of a mark cannot be read: nothing with a number from its mark on has gone out, so the next `events.resume` brings it, and no other client is touched.
- `remote-slow-network-test` has the case: a first `node.list` of 5 MB over a slow line while several replies write. It comes whole, over one connection.

**Conflicts over a reconnect.** What a connection has read of a canvas's layout or a card is known to the daemon only for that connection (`canvases_seen`, `views_seen` in `communication/socket.rs`), and one that never read it overwrites. Who only catches up has never read it. So `canvas.set`, and `view.update` with `item`, get `seen?: Place`: the client's place when the user began this change. It counts only when this connection has not read the thing: then it is `conflict` if it changed after `seen`, or if the place is not good. For this the daemon keeps rows `layout:<project>` and `item:<view>`, which make no event.

## 4. Done once

**Today** the daemon stores the request's `id` as `send_id` in the message it made (`execution/start/store.rs`), and the app looks for it after a loss (`TurnOut::made`, `state/mod.rs`). `id`s begin at a random number of 52 bits for each connection (`first_id`, `app/client.rs`). That `id` becomes the one id of every request that changes something; no second one beside it **[C]**.

**One field beside `id`:**

    {"id":3921740012345678,"once":{"since":{"run":"c41a…9e","n":88120}},"method":"turn.send","params":{…}}

- `once.since`: the newest place the client knew on that connection (`at`, or the `n` of a later event) when it **first** sent this request. Each repeat carries the same `id` and the same `since`.
- `once.drop?` (`true`): do not carry it out if that has not happened, and never later.
- A new `id` is never one this app used before. A repeat keeps its old `id` on a new connection, so the order of sending is no longer the order of ids (`Conn::drain` relies on that today).
- It counts for every method that changes something: all but the first group, the reads, in `changes_no_answer` (`communication/socket.rs`), and except `daemon.*`, `events.*`, `upload.*`, `terminal.write`, `terminal.resize`, `canvas.show`, and those that only fetch something anew (`account.models`, `chat.commands`, `context.refresh`, `usage.refresh`). On others it is ignored. Without `once` all is as today.

**What the daemon answers:**

| Case | Answer |
|---|---|
| New | as today. The id is noted |
| Carried out before | the result with `"again":true` beside `id`, built from the rows as they are now: same ids, maybe newer content. If what it made is gone: `"result":null,"again":true` |
| Refused before | the same `code`, `"again":true`, a plain `message`, no further fields. Nothing was done: to try again, send a new id |
| Still at work, also for another connection | it waits for that one and gives its answer. Nothing starts twice |
| Same id, other method or params | error `used_id`. This request was not carried out |
| `drop`, and not carried out | error `dropped`. The id is spent |
| It was begun, and the daemon ended before its end | error `unsure` |
| `since.run` unknown, or `since.n` at or below the floor of dropped ids | error `unsure`. Not carried out now; whether it ever was, nobody knows |
| It names an upload that is not there, or not whole | error `no_upload`. Not carried out, and the id is **not** spent: nothing is noted. The app sends the upload again under the same upload id, then the same request with the same id. This is looked at last, after all cases above |

`used_id`, `dropped`, `unsure`, `no_upload` are new codes; an older client reads them as `unknown`, a failure.

**What is stored** (one migration): `requests(id PRIMARY KEY, method, what, state, code NULL, made NULL, n, at)`. `state`: `begun`, `done`, `refused`, `dropped`. `what`: SHA-256 over a random secret of this database and the request without `id` and `once`, so short texts cannot be guessed from it. `made`: the ids of what came of it, as JSON, numbers only. **No text of the user.** Kept 30 days and at most 100,000 **[C]**; what goes raises `global/requests_floor` to its `n`.

**One transaction.** The note and the change are stored together, for `turn.send`, `turn.resend`, `inbox.send`, `message.post` and all that is one change of the database. What reaches beyond it (`copy.merge`, `file.save`, `chat.describe`, `permission.respond`, stopping) is noted as `begun` before, with the log of the database synced to the disk **[C]**, and `done` after; a crash between gives `unsure`.

**Known limit.** All this knows only what the database knows. A database put back from a copy, or one that lost its last moments in a power cut (`synchronous=NORMAL`, ADR 0021), has no note of a request, while its work may be done: files written, a reply that ran commands. Sent again, that work can happen a second time. After a power cut the app sends again only what had no answer; that is seconds of work. After a restored copy it can be more, if the run was known already when the copy was made.

**What the app sends again**, after `daemon.version`, in the old order, before anything new:

| | After a loss |
|---|---|
| What has the user's words or sets a value: sends, side questions, descriptions, saved prompts, messages for later, cards and notes, `file.save`, the layout, and all that `sets` names (`state/lost.rs`: names, collections, closed, docked, the timeout, the model) | again, until there is an answer. Of several unsent values for one thing only the newest |
| `permission.respond` | again only if the `permissions` of `events.resume` still have that `request_id` with the same node, tool call and input. Else never: the card goes, and own words go where ADR 0036 puts them |
| `turn.cancel` | with `drop`. If it is `dropped` and the reply the user saw still runs, a new Stop goes out; another reply is never stopped |
| Every other click that `Model::once` names (`state/lost.rs`): delete, `/clear`, `/wipe`, mode, allow rules, the answer about a folder, undo, … | with `drop`: so it is known for sure whether it happened. If not, the status line says "That did not arrive." (ADR 0036: a click is meant for its moment) |
| Keys for a terminal | never |

- `unsure`: nothing is sent again. A message goes back into its box with "Clerse can't tell whether this arrived. Look before you send it again." Other things are read anew.
- `used_id`: a new id, once.
- **Kept over the end of the app** with the unsent text of ADR 0036: `id`, `since` and the call. At the next start it goes out with `drop`: `again` means it had arrived; `dropped` puts the text into its box. So the rule stands that a start sends nothing by itself.
- Without `once` in `can`, the app does as today (`send_id`, `state/lost.rs`) and sends nothing else again.

## 5. Offline, and the copy here

**Connected again.** `ssh` notices a dead line after 10 to 15 s (14 s in the trial) and ends; any byte that arrives counts as life, so a slow line is not a dead one. The app waits for the old `ssh` to be gone, then tries at once, then after 1, 2, 4, 8 and at most every 15 s **[C]**. At once again: after a jump between the clock that stops in sleep and the one that does not (Linux `CLOCK_MONOTONIC` and `CLOCK_BOOTTIME`, looked at when a wait ends), when the kernel tells of a new address (a netlink socket that is only read), on a click, on a message sent. One try at a time. A connection that held for a minute begins the waits anew. Waiting wakes no sleeping machine. The waits against a daemon that lets a client go again and again (`PROTOCOL.md`, Transport) stay beside these; the longer one counts.

**States** the app shows: `connected`, `again` (trying; shown after 3 s **[C]**), `offline` with since when, `needs_you`, `no_clerse`, `update_waits`; beside them how much is unsent.

**The copy.** Files here, one folder for each machine: `<data_dir>/far/<machine id>/`, folders 0700, files 0600. The local daemon gets none.

| File | Holds |
|---|---|
| `index.json` | canvases, collections, for each canvas its place, chats on it, layout, cards without pictures, side questions; for each chat its place, size and when it was last read; the place of `common`; what was removed (below) |
| `chat-<root id>.json` | the nodes of one chat as `chat.nodes` gives them |
| `unsent/` | the unsent text for this machine, as ADR 0036 keeps it, in a folder of its own: an older app would take it for a text of this machine |

Not kept: permission requests and questions, the own chats of agents, terminal output, contents of files, pictures, settings of folders (their variables), links of remote control, keys.

**Why one file for each chat [C],** not SQLite: to remove a chat is to remove a file. SQLite leaves words in free pages and its log (ADR 0049 had to solve that), and a second store with queries would invite use as a second truth.

- **Form:** the first line is `{"clerse_copy":1,"release":"0.2.7","machine":"…","what":"chat","id":412,"at":{…},"bytes":81234,"crc32":2893741056}`, then that many bytes of JSON. The sum finds damage, not forgery, for whoever can write here can write a sum too: it is the CRC-32 of this line with `crc32` 0 and of the JSON **[C]**. `release` is the release of the app that wrote it. Another number, release, machine, id, length or sum: the file is removed and the thing fetched anew. So an app that learned new fields never shows records without them; the price is that the copy begins empty after an update of the app. `unsent/` is not touched by this. Nothing is shown of a file that does not fit whole.
- **Writing:** a new file `.new-<pid>-<n>` beside it, synced, renamed over it. Chats first, `index.json` last. A chat whose place is older than the index says was not written in time and is thrown away. At the start leftovers of ended processes are removed. Written at most every 5 s and at the end.
- **Two windows:** each write and removal holds the lock `far/<id>.lock`, and looks first: what has a newer place is not replaced. Numbers go on over restarts (§3), so this holds across runs; the run that got `other` is noted in the index, and nothing of it is taken again. A chat behind the place of its canvas is not taken either, for catching up from there would never mend it. The index also says which chats each window has open. A window whose machine was forgotten in another one gets an error and writes nothing.
- **Size:** 500 MB for each machine **[C]**. Above it the chat unread for longest goes, never one that is open. A canvas without a place (§3) has none in the index; its chats can still be shown until the lists are there.
- **Rights and crypt:** readable for the user only, and not encrypted: any program of this user can read it, agents here too, just as the local database `canvas.db`. Encrypting with a key beside it would only look safe.
- **The server wins.** The copy is shown until the daemon answers, then what it says replaces it. Nothing is ever sent from the copy, except `unsent/`. Cards of permissions are not in it, so none can be pressed.
- **Forget a machine:** its folder and its entry go; if something is unsent, the app says what, and asks.

**What is wiped or deleted reaches the copy.** At each connection the app catches up with **every** canvas it has a copy of (§3), not only the open one. `node_deleted` and `chat_wiped` remove the chat's file or the branch's nodes at once; `/clear` comes as changed nodes. After `old` the chats not in the new `node.list` are removed; after `other` the whole copy is. What was removed is noted in the index with its id and number, so another window that has not heard of it cannot write it back; only a copy with a newer place may (after Undo). The lists of its canvas (cards, side questions) go with it until the app puts in new ones. The old index is deleted first, so a full disk or a crash in between leaves an empty copy, never the words. Two things stay as they are, and the app does not hide them: until this laptop connects, the copy still has what was wiped elsewhere; and removing a file does not overwrite the disk below it. `/wipe-now` on a far chat says so.

**Writing while offline.** A message goes into the queue, marked as unsent, and out when the line is back, after the chat has caught up, with `goes_on`. If the chat went on meanwhile (`went_on`), it is back in its box. Nothing else can be done offline that needs the daemon; the buttons say so.

## 6. What goes first

One connection carries all **[C]**. A second one, or a second `ssh`, would need two orders kept in step; an order of importance in the daemon would not help, for what it has handed to `ssh` cannot be overtaken. So the rule is: **large things are asked for in small pieces.**

1. Answers and events go as today, in order: approvals, messages, text. The daemon already sends events before the next request's answer (`serve_open`).
2. Files, pictures and terminal output come only as answers to `…read`, and go only in pieces. The app has **one** piece under way for all of them together, the terminal in front first. The size begins at 16 KB, doubles when a piece took under 250 ms, halves above 500 ms, between 4 and 256 KB **[C]**. So about a quarter second of line is filled with them, and an approval waits about that long.
3. Skipped: terminal output that piled up (§7), and single pieces of a reply's text, for which the whole reply comes instead (§3). Nothing of a chat is missing in the end.
4. The daemon answers all calls of §7, and `picture.read`, when they are done, without holding up the requests after them (as `spawn_async_response` does today). In `changes_no_answer` those that read stand with the reads, and `upload.*` with what changes no answer: else a permission could not go ahead of them (`go_ahead`, `communication/socket.rs`).

**Pictures left out.** With `daemon.version {"lean":true}` a card's picture (`ViewItem.data`) is not sent in lists, answers and events of this connection; `data_bytes?: u32` says how large it is. `view.update` with an image `item` that has `data_bytes` and no `data` keeps the stored picture. The app reads it with:

`picture.read {"view_id" or "attachment_id", "from", "most"}` gives `{"bytes":…,"from":…,"data":"<base64>"}`: a piece of the picture itself, not of its base64. `not_found`: no such thing, or no picture in it. `bad_request`: both ids or none, `from` above `bytes`, `most` not 1 to 262,144.

**Known limit.** A long list (`node.list`, one long chat, `view.list` with long notes) is still one answer, and an approval waits behind it. The order in §3 keeps that to one list, and the copy to rare cases. If `remote-slow-network-test` finds more than a second in ordinary use, the addition is a general "answer in pieces"; nothing here stands in its way.

## 7. Folders, files, terminals

### Paths

A path of a far chat is text. The app keeps it as `FarPath(machine, String)`, never as `PathBuf`, so no function that touches the disk here takes it. "Open in …" says "This file is on <name>." Copying the path works. Of the links in a far chat only `http`, `https` and `mailto` open; any other (`file:`, an editor's) can only be copied. What this page's calls return is shown, never opened, started or used as a file name here.

### Folders and files: `files`

Today the daemon lists names (`project.files`, `features/files.rs`) and opens no file for the window. The app itself reads and saves the file of an `.md` card (`viewer/on_disk.rs`, `viewer/rights.rs`), reads what is dropped or attached (`chat/attach.rs`), and picks folders with yazi or the system's dialog (`hub/picker.rs`). Notes, lists and pictures on cards lie in the database. For far canvases the app uses the calls below; here all stays. What is dropped is always read here and then uploaded.

**What may be reached.** A folder may be **listed** wherever this user may (names only). A file may be **read and saved** only below a folder of that project: its own folder, a repo of one of its chats, a copy of one of those repos (`copy.list`); or if it is the `item.path` of a standing View of that project. Never, also if it lies there: the daemon's data folder, `~/.ssh`, `~/.gnupg`, and the login folders of the accounts **[C]**. Agents get none of this: it is not at their door. The daemon opens the allowed folder and from there each next one from the one before (`openat` with `O_NOFOLLOW`, `features/files/reach.rs`), reads links itself, and works on what it opened; so a link or `..` that leads out, or a folder exchanged meanwhile, is refused. That holds without `openat2` too (Linux before 5.6). Only regular files. Refused is `not_allowed` with "Clerse may not open that file from here."

| Call | Answer |
|---|---|
| `dir.list {"path"?, "hidden"?}` | `{"path","parent"?,"entries":[{"name","is_dir","is_link"?}],"truncated"}`. Without `path`: the home folder. `path` in the answer has its links resolved. Folders first, then by name, at most 2,000. Names that are no UTF-8 are left out and set `truncated`. `bad_request` as `project.add` (`look_at`, `features/projects.rs`): not there, no folder, no right, or silent for 3 s. Picking then is `project.add` or `repo.add`, as today |
| `file.read {"project_id","path","from","most","mark"?,"unless"?}` | `{"path","bytes","mark","from","data"}`, `data` base64. `path` absolute, or from the project's folder. `mark`: an opaque text for this state of the file. Up to 1 MB its content counts too: a file system's clock can be too coarse to tell two quick changes apart. Give it with each further piece: `conflict` if the file changed, begin again. `unless`: a mark the client has; if it still holds, the answer is `{"same":true}`. `most` 1 to 262,144; files up to 20 MB, else `bad_request` with the size. `not_found`: gone |
| `file.save {"project_id","path","upload","mark"}` | `{"mark"}`. Replaces the file whole with that upload, if its mark is still `mark`; else `conflict`, and nothing is written. Owner, mode and access list stay, or it fails, as `viewer/rights.rs` does today. At most 1 MB, as today. It makes no new files. The upload is used up, also after `conflict`. Not there or not whole: `no_upload` (§4) |
| `upload.begin {"upload","bytes"}` | `{"have":0}`. `upload`: 32 hex digits the app makes. The same again with the same size gives how much is there. At most 20 MB each, 32 at once, 64 MB together, else `busy` |
| `upload.piece {"upload","from","data"}` | `{"have"}`. Written only if `from` is what is there; else the answer says what to go on from. At most 262,144 bytes. `no_upload`: no such upload, begin again |
| `upload.drop {"upload"}` | `null` |

- **Attachments:** `AttachmentInput` gets `upload?`; `data` is then `""`. The daemon takes the bytes from there and checks them by the limits of today; the upload must be whole. Images go as bytes, text as UTF-8. The app sends the message after the answer to the last piece. It is used up only when the message is stored. Not there or not whole: `no_upload` (§4).
- **Uploads** lie in `uploads/` of the data folder (0600), belong to the connection's `client`, and go when used, 10 minutes after their last piece **[C]**, and at the daemon's start. So one goes on after a short drop, and half a one leaves nothing.
- **A card that is shown** asks `file.read` with `unless` every 5 s **[C]**; here the app looks at the file itself.
- **Conflict:** the app reads the file and puts both together as today (`lines::merge` in `viewer/`); what does not fit goes into a note beside the card. Nothing is overwritten in silence.
- `file.save` carries `once`. After `unsure` the app reads the file: if it has the text, it was saved.

### Terminals: `terminals`

**Not there yet:** of `TERMINAL.md` the shell, the kept bytes, the engine, the card, the program `clerse-shells`, the table and all calls `terminal.*` are built; the two events and the windows are not (its last table), and no `remote-*` job builds them. Nothing else waits for them: installing works with the daemon alone, the final test has its terminal part only when the daemon names `terminals`, and the far features are opened without it. Terminals then open by themselves when a daemon names them; until then a far canvas offers none. This page adds to those calls, and replaces one rule:

| | |
|---|---|
| `terminal.read` | params `most?` (1 to 262,144) and `skip?: bool`; answer `skipped?: u64` |
| `terminal.write` | the daemon hands on what one connection writes to one shell in the order it came. So the app may have up to 64 KB unanswered **[C]**, and typing does not wait for a round trip. This replaces "The app sends the next only after the answer" in `TERMINAL.md`; the job that builds it changes the sentence there |

- **After a drop** the app asks with `from` where it stopped. The numbers of the bytes only grow. A larger `from` in the answer means a gap: begin anew with `start`, and the card says "Some output is missing."
- **Behind:** with `skip`, when more than 256 KB wait, the answer begins at the last 64 KB, behind a line end **[C]**, with the `start` for that point and `skipped` bytes. The keeper finds it by running its small reader from its oldest byte on. The card says how much it left out. The shell is never slowed; other windows notice nothing.
- **Memory:** the daemon keeps none; the keeper 2 MB for each shell and one answer of at most 256 KB for each shell and connection.
- **Keys:** never sent again, never kept, never logged. When a connection ends, the daemon drops what it has not handed on. The app takes no keys while it is not connected, nor when a write is unanswered for 2 s **[C]**, and the card says "Not connected: what you type does not arrive." For unanswered ones: "The last keys may not have arrived." Keys that are in the line when it stalls can still arrive up to 15 s later. Known limit.
- **No letter is shown before the server sends it** **[C]**. A shell's prompt and a program that reads a password both switch the echo off, so the app cannot tell them apart for sure.
- Copy, paste and links belong to this laptop.

## 8. Installing and updating

**Where**, all in the user's home, no root:

    ~/.local/lib/clerse/<build>/clerse-daemon
    ~/.local/lib/clerse/<build>/clerse-shells
    ~/.local/lib/clerse/current -> <build>
    ~/.local/lib/clerse/data    -> the data folder (§1)

`<build>` is the first 16 hex digits of the SHA-256 over the text that `sha256sum clerse-daemon clerse-shells` prints in that folder (without the second where there is none). The app makes it once per start from the files beside itself, not on the thread that draws. The running daemon's build is the one the bridge says: the installer switches `current` and starts the daemon together.

`clerse-shells` is copied if the app was installed with one. Without it everything works but terminals, and the daemon does not name `terminals`.

The data lies where it always does: `data_dir()` as a login shell of that user sees it. A Clerse from a package on that machine is not touched.

**Look first** (`ssh`, a fixed `sh` script, nothing written): system, processor, `getconf GNU_LIBC_VERSION`, free room, `current`, and whether `sha256sum` is there. For now only x86-64 Linux with glibc, as the app's own package **[C]**; the smallest glibc is what the programs beside the app need: the app reads it from them, and finds the same as `dev/packaging/needs.sh` (a test compares them) **[C]**. Each refusal is said before anything is copied: "Clerse needs glibc 2.35, <name> has 2.31."

**Ask once**, before the first install on a machine: what is copied, how large, where, that a program then runs there in the background, and how to remove it. The app that was started alone, without `clerse-daemon` beside it, says so in place of the question.

**Copy.** Each file over an `ssh` of its own, with the options of §1, into `<build>.part-<random>/`, then its SHA-256 is made there and compared here with that of the file the app was installed with. Equal: the folder is renamed to `<build>`. Else the part is removed. A cut or a full disk leaves only a part; parts older than a day are removed by the next install. Nothing copied runs before its sum was compared. The sum guards against a broken copy; the trust lies in `ssh` and in the app's own package.

**Take over.** The app runs, over `ssh`:

    exec "$SHELL" -l -c 'exec "$HOME/.local/lib/clerse/<build>/clerse-daemon" install'

Through the login shell, because a command over `ssh` does not read the profile: so the installer, and the daemon it starts, have the user's `PATH`, find the CLIs, and see the right data folder (tried with bash). What the shell prints before the first line is skipped as in §1. If no line comes, as from a shell that does not take `-l -c`, the same runs once without the login shell.

It writes lines `{"clerse_install":1,"is":…,"why"?,"work"?,"release"?}`. `is`: `doing` (not final; `why` is a text to show), `done`, `busy` (`work`: the counts of `daemon.version`), `newer`, `failed` (`why`); else `unknown`, to be taken as `failed`. `release`: of the daemon that runs now. A step that takes long says its line again every 10 s **[C]**; the app gives up after 120 s without a line, and after 30 minutes in all. `install --force` is "Restart now" **[C]**.

1. It takes the lock `~/.local/lib/clerse/install.lock`; two laptops go one after the other. Under it, it makes the link `data`.
2. The running daemon, else `current`, has a higher `protocol` or release: `newer`, nothing is done (ADR 0027: never back). If it is itself what `current` names: `done` when the daemon runs, else it goes on at 5 and only starts it.
3. **Try:** it copies the database as migrations do (`data/store/backup.rs`), moves the copy forward, opens it, and removes it. That happens while the old daemon works on. The copy has a fixed name, `canvas.db.try`, and is removed first of all at the next `install`, so a cut leaves no old words lying there for good. It fails: `failed`, and the old one never stopped.
4. `daemon.version` counts work: `busy`. Else `daemon.stop` without `force`; the daemon itself refuses when something began meanwhile (`busy`). Then it waits for that daemon's end.
5. `current` is switched with one rename. The new daemon starts and must answer `daemon.version` with its own release: within 60 s, or as long as it says that it copies data.
6. It answers: `done`. Builds other than this one and the last go.
7. It does not: what was started is ended, `current` goes back, the old one starts: `failed`. Only if the new one had already moved the data forward, the old one cannot read it (`refuse_newer`, `data/store/schema.rs`): then nothing is put back by itself, and `why` names the copy that lies beside it. Step 3 makes that unlikely.

**How the daemon is started:** by the installer, in a session of its own, no input, output to `daemon.log`, without the `SSH_*` variables, `CLERSE_SOCKET` as in §1, `CLERSE_START_NOTE` as today (`app/client.rs`). It lives on when `ssh` ends, and the next `ssh` is let in (tried). Where the system ends all programs at logout, it does not: if the daemon is gone without an orderly end twice in a row, the app says so and names `loginctl enable-linger`.

**The logins** of `claude`, `codex` and `agy` there are the user's own, made there. Clerse copies none.

**When the versions differ** (only far; here ADR 0027 holds as it is):

| The far daemon | |
|---|---|
| same `protocol`, any release | the app goes on, and uses what `can` names |
| same `protocol`, older release | it goes on, and updates when nothing works there; until then "An update waits: 1 reply runs." |
| same release, other build | as above, but only after a click, or two laptops would take turns |
| older `protocol` | no work with it. Idle: updated at once. Busy: "waits", with "Restart now" (`force`, the user's own word) |
| newer `protocol` | "Clerse on <name> is newer. Update Clerse on this laptop." |

"Nothing works": what `daemon.stop` counts (turns, side questions, descriptions, commands and agents in the background). The user's own terminals do not count **[C]**: they run on in the old `clerse-shells` through an update (`TERMINAL.md`), and one dev server would hold it up for ever. The app asks again when `project_activity` tells of an end, and every 10 minutes.

After a restart of the server nothing starts Clerse there until somebody connects: no reply, no scheduled message (those due meanwhile are marked as missed, `miss_all_due` in `lib.rs`). When somebody does, the bridge's `no_daemon` makes the app run the `install` of `current`, which only starts it, without a question. A daemon from a package, which the bridge finds too, is used as it is; an update then starts Clerse's own build on the same data.

## 9. What each job takes from here

| Job | |
|---|---|
| `remote-messages` | The types, not what they do: §2 `client`, `lean`, `can`, `machine`, `at`, `now`; §3 `Place`, `n`, `events.resume`, `seen`; §4 `once`, `again`, four codes; §6 `picture.read`, `data_bytes`; §7 `dir.*`, `file.*`, `upload.*`, `AttachmentInput.upload`. The terminal fields come with the calls they belong to. In which group of `changes_no_answer` a new call stands (§6). The words "This daemon cannot do that yet." |
| `remote-test-line` | nothing. An `sshd` of one's own gives the daemon an empty home with `SetEnv HOME=…` (tried) |
| `remote-ssh-connection` | §1 whole, with `clerse-daemon connect` (it reads the link `data`, it does not make it); §2 `machine`, `client`, `now`; §7 "Paths" as the type. It starts no far daemon |
| `remote-numbered-updates` | §3, the daemon, with "What a start alters" and "A client that reads slowly"; adds `numbers`. If it is merged first also what §4 stands on |
| `remote-numbered-app` | §3 "What the client does", switching canvases too; `seen` |
| `remote-send-once` | §4, the daemon; adds `once`. If it is merged first also `event_runs`, `at` and `n` |
| `remote-send-once-app` | §4 from "What the app sends again"; changes "Clicks are never sent again" in ADR 0036 |
| `remote-copy-store` | §5 "The copy" to "Size", "Forget" |
| `remote-laptop-copy` | §5 the rest: what is filled in, how removal reaches it, writing offline |
| `remote-reconnects` | §5 "Connected again" |
| `remote-connection-shown` | §1 the table of words, §5 the states, §8 what is asked and what waits |
| `remote-files-daemon` | §6 pictures, §7 files; adds `files` |
| `remote-folders-and-files` | §6 rule 2, §7 paths and files |
| `remote-terminals-daemon` | §7 terminals, with the sentence of `TERMINAL.md` it replaces; adds `terminals`. Needs the keeper and its calls first |
| `remote-terminals` | §7 terminals, §6 rule 2 |
| `remote-installs-itself` | §8, with or without `clerse-shells`; §1 "A Clerse window on the far machine itself" |
| `remote-slow-network-test` | all of it; the limits of §6 and §7 are its numbers; the slow first list of §3. Terminals only if the daemon names them: it waits for no terminal job |
| `security-pass-remote` | §1 names and host keys, §5 rights and /wipe, §7 what may be reached, §8 sums. A hostile server: every far line over 256 MB ends the connection **[C]** (a long canvas is one line, and here there is no limit), far text is shown without control characters, ids that become file names are checked as 32 hex digits or numbers, and nothing far opens or starts anything here |

**Later, and what keeps the way open.** The phone: another client of the same calls. One waiting list: `permissions` comes for all canvases of a machine, and the app holds one connection for each machine opened since its start. Moving a chat: the machine's id beside each id says whose it is. Starting Clerse when the server starts.

## Open, for the owner

- **May chats of the laptop and of a server stand on one canvas?** Not decided, and not ruled out: a canvas belongs to one daemon today, but in the app every chat and card is named by machine and id.
**Decided by the owner on 2027-01-02:**
- The copy here is not encrypted.
- A message written offline goes back into its box when the app was closed before it was sent; it is not sent by itself.
- A request for permission while no laptop is connected is denied after the time in Settings, 60 s, as today. A question of an agent waits without an end, as today (ADR 0037), and the agent with it.
- The missing part of the terminals (§7) is built now, in v0.2.7.

## What was tried

On 2027-01-02, with OpenSSH 10.2 on Linux and a throwaway `sshd` on the loopback address. All of it was thrown away afterwards.

**With the real `clerse-daemon`** (0.2.3) and a fake CLI, a small script in the place of `connect`: the daemon found by `canvas.db.lock`, also with the link `data` when the profile moves the data folder, and not without it; its key through `ssh`; without the key, or with a wrong one, `not_allowed`; a message, its events and the answer to a permission; the message's `send_id` is the request's `id`; a command of the agent with the same bridge and the right key refused ("This program was started by an agent of Clerse"); a line of 2 MB there and back; `ssh` killed, and the daemon goes on and lets the next one in; a daemon started over `ssh` that outlives it.

**What `ssh` does with the options of §1:** lines before the bridge's own are skipped; an unknown and a changed host key refused, the changed one also against a setting `no`, and nothing written to `known_hosts`; three names with options or commands in them, none ran; a locked key refused within 2 s without a question; odd settings of the user (forwards, `RemoteCommand`, `LocalCommand`, a shared connection, `StdinNull`, `SessionType`, `ForkAfterAuthentication`) without effect; a line that swallows everything noticed after 14 s. Through a jump host: in, and refused without a question at a locked key and at an unknown host key. In an earlier trial with a stand-in for the daemon: `ssh -L` to the socket, a copy of 20 MB with its sum, a copy that was cut, `IgnoreUnknown`.

**Not tried:** the app itself over `ssh` (its code for that is not there), a real or slow network, another system than this one, older `ssh` or other login shells than bash, a server that ends programs at logout, §3 to §8 beyond the above.
