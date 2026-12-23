# Clerse v0.2.0: release notes

## New
- **Codex** as a second agent, with the same chats and permission cards. **Antigravity** (Gemini), basics only.
- **Several accounts.** Pick account, model and effort for every message; add a Claude account in Settings > Usage.
- **Agents and background commands** you can follow. A chat can start agents on your Claude and Codex accounts.
- **Questions wait for you** until you answer, or choose "Don't wait" in Settings. You can answer in your own words.
- **A folder's own settings** (hooks, servers, allow rules) are shown and asked about before they are used.
- Unsent and queued text is kept when you close Clerse. Copied files can be pasted as attachments.
- `clerse` started in a folder opens that folder. The Hub's Waiting list also shows folder questions.
- **Links in answers** can be clicked: Clerse shows the whole address first, then Open or Copy.
- In a git folder a reply also names the files its commands changed.
- Usage limits of all accounts, several Views windows per chat, and a test command's line says how many passed.

## Changed
- Two modes per chat: **Auto** (default) and **Bypass**.
- Ten replies run at once by default. Idle CLI processes stay ready for up to an hour, within 4 GB.
- "Always allow" says how far it reaches; an `ask` rule in your Claude settings still asks.
- When the daemon stopped or could not start, Clerse says why and offers "Try again".
- When you say no with a reason, Claude is told that you refused, and why.
- Less work per frame and per message.

## Known limits
- **Your data from v0.1.0 is not taken over.** v0.2.0 starts empty; the old file is left as it is.
- Undo (`u`) takes back the branch you made last with all its answers. `ctrl-r` brings it back, but only until your next action.
- Undo brings chats and messages back, not files. Chats of one folder edit the same files: use git.
- Stop also ends the chat's agents. Background commands end when the daemon stops or you press "Restart now".
- An answer given in the Hub's Waiting list is sent after 5 seconds; quitting sooner drops it.
- Long command output is cut to 4,096 bytes before it is stored.
- A permission card is denied after 60 seconds unless you change that. Ten unanswered questions block all chats.
- Side questions run read-only tools, and what your allow rules permit, without a card.
- Codex: your own Codex rules and hooks can run things without a card. "Always allow" covers any command or
  edit outside its sandbox in that project. Every `git commit` asks. No prices in dollars.
- Antigravity decides more by itself (use it only in folders you trust). No agents, side questions, pictures,
  `/compact`, Bypass or "Always allow". With the real program, cards and Stop have not been tried.
- You cannot select text with the mouse. Not everything works from the keyboard.
- Attaching a file to a message from a drive that hangs freezes the window.
- Accounts cannot be removed in the app.
- Built and tried on x86_64 Linux only. macOS is untested; Windows does not work.

## Install (Arch)
Close every Clerse window. Coming from v0.1.0, stop its daemon once: `pkill -x clerse-daemon`.
```sh
(cd dev/packaging && makepkg -f)
paru -U dev/packaging/clerse-0.2.0-1-x86_64.pkg.tar.zst
```
You need your own `claude` CLI, logged in; `codex` and `agy` are optional.

## Go back to v0.1.0
1. Close Clerse and run `pkill -x clerse-daemon`.
2. Install the v0.1.0 package file if you kept it, or build it from the `v0.1.0` tag the same way, with `paru -U`.
3. Start Clerse. It finds its old data (`~/.local/share/clerse/clerse.db`); what you did in v0.2.0 stays in
   `canvas.db` beside it and v0.1.0 does not read it.
