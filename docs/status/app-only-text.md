# Text the app shows that the page does not (chat and canvas side), 2026-12-20

For the owner to strike from. Nothing here was removed. Found by reading the code against `docs/artifact/ux.html`,
`ux-menu.js`, `ux-demo.js`; spot-check before striking. Hub and Settings: a second list comes from the verification
sweep (`.runs/run3/owner/app-only-text.md`).

**Main finding:** the page hides its status row (`#demo-status`, `ux.html:1233`, `display:none` on the Play tab). The app
draws one at the top right of the composer, so every message in group A is app-only by place.

Mark each: keep / remove / reword.

## A. The status line at the top right of the composer (the page shows none)

| # | Text | When | Code |
|---|---|---|---|
| A1 | "turn done · $0.0123", "streaming…", "connected", "ready — ? for keys", "project X — Enter to write a prompt", "new chat #N — type a prompt, Enter sends", "connecting to daemon…", "no projects yet — ctrl-n to add one" | every turn, open, start-up | `clerse-ui/theme/src/components/composer.rs:14-33,711-727`; `clerse-ui/src/state/daemon.rs` |
| A2 | red "error" + reason ("turn failed: …", "can't reach clerse-daemon at …", "send failed: …") | any failure. Removing this needs another place for errors | `state/daemon.rs:943-945,1038`; `chat/live.rs:145,403`; `app/client.rs:79,157` |
| A3 | "tool panel: click a file to open it; Esc or the same line closes" | opening the tool panel | `popups/tools_panel.rs:164` |
| A4 | "<Tool> allowed" / "<Tool> denied: <reason>"; "You chose: X"; "question declined" | after answering a card | `state/daemon.rs:912-916`; `state/keys.rs:471,532,551` |
| A5 | "turn cancelled", "cancelling turn…", "no chat selected" | ctrl+c | `state/daemon.rs:1036`; `state/keys.rs:362` |
| A6 | "undid <label>", "redid <label>", "nothing to undo" | `u`, ctrl+r (page words it "undo: <label>", in its hidden row) | `state/chats.rs:62-102` |
| A7 | "message copied" (page: "copied") | copy | `app/workbench/clicks.rs:661` |
| A8 | action notes: "chat cleared: your next message starts a fresh session", "reply hidden to one line: click it to open (u undoes)", "reply edited for display only: …", "Section folded", "full screen at 80% …", "btw: answered now, not added to the chat", and about 25 more | each action | `state/chats.rs`, `app/workbench/{attempts,versions}.rs`, `canvas/{expand,drag,resize}.rs`, `btw/mod.rs` |
| A9 | key hints: "side question: type it, Enter asks, Esc cancels", "description: Enter saves, Esc cancels", "empty prompt — type something, or Esc", "retrying…" | keyboard actions | `state/chats.rs:651-680`; `state/send.rs` |
| A10 | attach results: "attached X", "X: image over 5 MB", "at most N attachments", "no image on the clipboard" | attaching, pasting | `chat/attach.rs`; `chat/composer.rs:577-622` |
| A11 | View and rare errors: "that View is gone", "open a chat first: a View belongs to a chat", "not connected", "daemon disconnected (…); reconnecting…" | failures | `viewer/mod.rs:770-858`; `state/daemon.rs:43,305` |

## B. Other app-only text

| # | Text | Where | When | Code |
|---|---|---|---|---|
| B1 | "ask" mode pill and its tooltip "ask: every tool use asks first · click to change" | chat header | the default mode. The page has auto / plan / bypass only; Ask is your own decision (four modes) | `chat/mode.rs:31,51` |
| B2 | "times out in 47s" on a question card | question card | Claude asks a question (the page has a timer on permission cards only) | `derive/items.rs:122-128` |
| B3 | extra "decline" answer on a question card | question card | same | `derive/items.rs:143` |
| B4 | "Claude wants to use <Tool>", raw JSON of the tool input, "always allow <Tool>" | permission card | any tool other than Bash or Edit (the page only has those two cards) | `derive/items.rs:159-197` |
| B5 | "Display only: Claude still has the original" | beside Cancel / Save | editing a reply | `clerse-ui/theme/src/components/message_actions.rs:237` |
| B6 | "Enter saves, Shift+Enter newline, Esc cancels" and a "Let Claude write it" button | under the description field | editing a description | `chat/window/about.rs:11,37` |
| B7 | "no turn yet", "The breakdown appears after the first reply.", "The breakdown is not available." | context panel | before the first reply | `derive/context.rs:95-105` |
| B8 | "ok" / "failed" footer under command output | Bash output View | opening a Bash tool | `derive/items.rs:633-637` |
| B9 | "answering…", "failed" as a side-chat history answer | btw history | running or failed side question | `btw/mod.rs:137` |
| B10 | "failed · N" | subagent tabs | an agent fails | `chat/agents.rs:48` |
| B11 | "send a message first: the chat starts with it"; "a turn is running: stop it first, then /clear" | slash list box | `/clear` or `/plan` at the wrong time | `chat/slash.rs:259,262` |
| B12 | "offline" | rail | daemon disconnected | `clerse-ui/theme/src/components/rail.rs:572` |
| B13 | "Add a workspace" overlay with "↵ add · esc cancel" | centre of the canvas | ctrl+n | `app/workbench/overlays.rs:271` |
| B14 | "Parked · N", "Pinned · N" sections | canvas | after `p` / shift+p (features the page does not have) | `canvas/layout.rs:188,214` |
| B15 | "image (image/png) cannot be drawn", "image could not be read", "gone: the message that made it was deleted" | View body | broken or deleted source | `viewer/mod.rs:119,162` |

## C. Same place, different words

| # | App | Page | Code |
|---|---|---|---|
| C1 | model button "default" before a model is chosen | "Opus 5.5" with the effort ("High") beside it | `derive/windows.rs:454` |
| C2 | header status "running" while an edit tool runs | "editing" | `derive/windows.rs:557` |
| C3 | failed turn: "Overloaded · …", "Rate limited · …", "Not signed in · …" + the daemon's text | "Failed — API overloaded (529)" | `derive/items.rs:97-113` |
| C4 | description placeholder "What is this chat about?" | "What is this about?" | `chat/window/about.rs:17` |
| C5 | context tooltip "(11.8k)" | "(11.8k tokens)" | `composer.rs:595` |
| C6 | branch chip tooltip "from turn 3 in <chat>" | "Show the message this branch forks" | `derive/items.rs:961` |
| C7 | branch description "Working on: <first message>" | the same + " · N turns, latest: …" | `derive/windows.rs:521` |

## D. Text the page shows that the app lacks (mostly tooltips)

Effort level beside the model name; tooltips on rail buttons ("Clerse", "Add", "Keys (?)", "Waiting on you", "Settings");
"Fold" / "Expand" on the window head; "Close this chat (u undoes)"; bottom bar tooltips ("New chat", "Focus: only this
chat", "Zoom out", "Back to 100%", "Zoom in"); "Hide the map"; crumb "Click to switch chat, double-click to rename"; tool
row "Show the full line", "Minimise to a wrench"; branch window "Rename", "Close", "Delete this branch (u undoes)"; tool
panel "Keep these in a View", "Close all (Esc)"; View head "Add to this View", "Minimise to its tab", "Close this View (u
undoes)"; queue tray "Edit (↑ in an empty box)", "Remove"; "Ask the same message again" on Retry; "How long this turn
took"; "Hidden reply: click to open"; subagent tab tooltip; context bar segment tooltips.
