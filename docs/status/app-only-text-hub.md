# Text the app can show that the page does not (VERIFY1)

Strike what you do not want. Nothing was removed. `{}` is a value filled in. Paths are under `crates/`.

Method: UI string literals in my screens' code, minus those found anywhere in `docs/artifact/ux*`, then
filtered by hand. A text the page shows somewhere else is NOT listed. Chat rows (`chat/**`) are not covered.

## Hub (Recent, sidebar, Waiting sheet)
- `Archive canvases` — clerse-ui/src/hub/live/home.rs:136
- `New` — clerse-ui/src/hub/live/sidebar.rs:344
- `Daemon stopped` — clerse-ui/src/hub/live/sidebar.rs:389
- `Claude has a question` — clerse-ui/src/hub/live/waiting.rs:126
- `Claude's plan` — clerse-ui/src/hub/live/waiting.rs:131
- `Take the last answer back` — clerse-ui/src/hub/live/waiting.rs:367
- `Timed out, denied: {}` — clerse-ui/src/hub/live/waiting.rs:449
- `Allowed once: {}` — clerse-ui/src/hub/live/waiting.rs:542
- `Allowed always` — clerse-ui/src/hub/live/waiting.rs:546
- `Add a workspace` — clerse-ui/src/app/workbench/overlays.rs:282

## Hub toasts and folder picker
- `Nothing to undo` — clerse-ui/src/hub/live/keys.rs:219
- `Nothing to redo` — clerse-ui/src/hub/live/keys.rs:254
- `Nothing cut: x cuts the marked canvases` — clerse-ui/src/hub/live/marks.rs:152
- `Chat is running, can't archive` — clerse-ui/src/hub/live/marks.rs:266
- `Paste goes into a collection: ctrl h, pick one, p` — clerse-ui/src/hub/live/keys.rs:126
- `Paste goes into a collection` — clerse-ui/src/hub/live/sidebar.rs:151
- `No canvas yet: + New adds one` — clerse-ui/src/hub/live/sidebar.rs:182
- `Inbox can't be deleted` — clerse-ui/src/hub/live/sidebar.rs:250
- `no folder picker, type a path with ctrl-n ({why}; folder dialog: {e})` — clerse-ui/src/hub/picker.rs:36
- `no folder picked, type a path with ctrl-n ({why}; folder dialog closed)` — clerse-ui/src/hub/picker.rs:38
- `yazi is not installed` — clerse-ui/src/hub/picker.rs:53
- `$TERMINAL is not set` — clerse-ui/src/hub/picker.rs:61
- `could not start {terminal}: {e}` — clerse-ui/src/hub/picker.rs:64
- `{terminal} exited with {status}` — clerse-ui/src/hub/picker.rs:68

## Settings, Usage, Cost
- `Your plan limits, as each provider's CLI reports them.` — clerse-ui/src/hub/live/settings.rs:190
- `Reset, no report since` — clerse-ui/src/hub/live/settings.rs:312
- `Input · uncached` — clerse-ui/src/hub/live/settings.rs:487
- `Input · cached` — clerse-ui/src/hub/live/settings.rs:492
- `{pct}% of input · saved {}` — clerse-ui/src/hub/live/settings.rs:553
- `your {n_days}-day average · {avg_cents}` — clerse-ui/src/hub/view/settings/cost.rs:568
- Daemon > Socket shows the real path (the page shows the variable name form).

## btw panel
- `select a chat to ask about` — clerse-ui/src/btw/mod.rs:247
- `btw pinned as a note View` — clerse-ui/src/btw/mod.rs:468
- `btw deleted: u brings it back` — clerse-ui/src/btw/mod.rs:506
- `side question asked` — clerse-ui/src/state/daemon.rs:501
- `btw turned into a branch` — clerse-ui/src/state/daemon.rs:524
- `side question failed: {e}` — clerse-ui/src/state/daemon.rs:970
- tooltip `Go to the branch made from this btw` — clerse-ui/theme/src/components/btw_list.rs:101

## Views window, View cards, Views list, tools panel
- `View fills the Views window; double-click its header to restore` — clerse-ui/src/views/drag.rs:120
- `rename the Views window` — clerse-ui/src/views/window.rs:132
- `View: select a chat first` — clerse-ui/src/views/window.rs:278
- `add a Views window` — clerse-ui/src/views/window.rs:304
- `gone: the message that made it was deleted` — clerse-ui/src/viewer/mod.rs:119
- `image could not be read` — clerse-ui/src/viewer/mod.rs:162
- `that View is gone` — clerse-ui/src/viewer/mod.rs:770
- `that card holds something else` — clerse-ui/src/viewer/mod.rs:772
- `pick an image file` — clerse-ui/src/viewer/mod.rs:776
- `fill card` — clerse-ui/src/viewer/mod.rs:780
- `add a project first` — clerse-ui/src/viewer/mod.rs:790
- `no View of kind {kind}` — clerse-ui/src/viewer/mod.rs:796
- `open a chat first: a View belongs to a chat` — clerse-ui/src/viewer/mod.rs:841
- `cannot read: {e}` — clerse-ui/src/derive/mod.rs:161
- tooltips `Add a View` — clerse-ui/theme/src/components/views_window.rs:175; `Close the Views list` — views_list.rs:59; `Close the tool panel` — tools_panel.rs:60

## Context panel
- `no turn yet` — clerse-ui/src/derive/context.rs:96
- `The breakdown is not available.` — clerse-ui/src/derive/context.rs:104
- `The breakdown appears after the first reply.` — clerse-ui/src/derive/context.rs:105
- `auto-compact soon · {shown}% used` — clerse-ui/src/derive/context.rs:211

## Composer status lines and canvas toasts
- `no file picker: {e}` — clerse-ui/src/app/workbench/clicks.rs:142
- `message copied` — clerse-ui/src/app/workbench/clicks.rs:661
- `this is the message's only version: it stays in the chat; retry or edit it first` — clerse-ui/src/app/workbench/versions.rs:140
- `not connected — description not saved` — clerse-ui/src/state/about.rs:39
- `description kept as it is: {}` — clerse-ui/src/state/about.rs:69
- `the canvas is still loading` — clerse-ui/src/state/chats.rs:62
- `nothing to undo` / `nothing to redo` — clerse-ui/src/state/chats.rs:80-81
- `folded onto its message: the ‹ › left of the message flips to it (u undoes)` — clerse-ui/src/state/chats.rs:217
- `the branch is its own chat tile again (u undoes)` — clerse-ui/src/state/chats.rs:222
- `reply hidden to one line: click it to open (u undoes)` — clerse-ui/src/state/chats.rs:302
- `reply opened` — clerse-ui/src/state/chats.rs:304
- `select a message to ask about` — clerse-ui/src/state/chats.rs:651
- `side question: type it, Enter asks, Esc cancels` — clerse-ui/src/state/chats.rs:655
- `select a chat to describe` — clerse-ui/src/state/chats.rs:668
- `description: Enter saves, Esc cancels` — clerse-ui/src/state/chats.rs:680
- `add a project first: ctrl-n` — clerse-ui/src/state/keys.rs:335
- `no chat selected` — clerse-ui/src/state/keys.rs:362
- `cancelling turn…` — clerse-ui/src/state/keys.rs:365
- `path is empty` — clerse-ui/src/state/keys.rs:387
- `question declined` — clerse-ui/src/state/keys.rs:471
- `Stop the branch's running turn first, then close it` — clerse-ui/src/state/mod.rs:755
- `edit cancelled: you moved to another thread` — clerse-ui/src/state/nav.rs:63
- `{name} is already attached` — clerse-ui/src/state/send.rs:32
- `{}: not an image` — clerse-ui/src/state/send.rs:42
- `not connected — prompt kept` — clerse-ui/src/state/send.rs:80
- `empty prompt — type something, or Esc` — clerse-ui/src/state/send.rs:97
- `this prompt has no reply yet — select its reply, or b to branch` — clerse-ui/src/state/send.rs:119
- `sending the edit as a new attempt…` — clerse-ui/src/state/send.rs:190
- `Attached: {}` — clerse-ui/src/derive/windows.rs:274
- `Reply on {}` (placeholder on a branch) — clerse-ui/src/canvas/select.rs:40

## Undo titles (shown after u)
- `delete branch`, `delete view`, `move a reply into a note View`, `hide reply`, `show reply`, `edit reply` — clerse-ui/src/state/chats.rs:157-331
- `rename View` (viewer/place.rs:107), `resize View` (canvas/resize.rs:69), `move window` (canvas/save.rs:44), `minimise view` (canvas/window_moves.rs:20)

## Connection and daemon status
- `can't reach clerse-daemon at {}: {e}` — clerse-ui/src/app/client.rs:79
- `window closed` / `socket closed` — clerse-ui/src/app/client.rs:121,128
- `daemon disconnected ({why}); reconnecting…` — clerse-ui/src/state/daemon.rs:43
- `ready — ? for keys` — clerse-ui/src/state/daemon.rs:381
- `no projects yet — ctrl-n to add one` — clerse-ui/src/state/daemon.rs:390
- `{method}: the answer did not read` — clerse-ui/src/state/daemon.rs:402,426,782
- `project {} — Enter to write a prompt` — clerse-ui/src/state/daemon.rs:463
- `new {what} #{id} — type a prompt, Enter sends` — clerse-ui/src/state/daemon.rs:636
- `turn done · ${c}` — clerse-ui/src/state/daemon.rs:949
- `turn cancelled` — clerse-ui/src/state/daemon.rs:1036
- `connecting to daemon…` — clerse-ui/src/state/mod.rs:447
