# Five chats on a canvas

Design of 2026-12-27. The decision is ADR 0046; it builds on ADR 0043 (`MESSAGES.md`, "The canvas"). The table at the end says what is built.

**[C]** marks a choice by Claude. Everything else the owner decided on 2026-12-27.

**The page is the model for looks and motion:** entry `five`, "Five chats on a canvas", in `docs/artifact/preview/previews.html`. The owner likes it (2026-12-27), with two changes that the entry does not show yet, so there this page counts and not the entry: the chats stand further apart, and the view and the swap are faster.

## Goal

Move between up to five chats, each perhaps in another repository, without looking for them. The chat in use is in the middle, the others stand around it like a plus sign. Each has a number that stays the same.

## What the user sees

- **Numbers 1 to 5** in the left bar, under the "+". A number is a name tag: it does not change while the chat is on the canvas. Only numbers of chats that are there are shown.
- **A click on a number moves only the view.** It glides there; no chat moves.
- **A send moves the chat to the middle.** It swaps places with the one there, and the view goes along, so the chat stays where it is on the screen. Typing does nothing. A send in the middle chat moves nothing.
- **A new chat** takes the middle and the lowest free number. The chat that was there goes to the free place.
- **With five,** the one used longest ago leaves. Used means: sent in, or just opened. One that works, waits for the user or is pinned never leaves. If none can leave, one calm line says so and nothing else happens.
- **A dot on a number:** the chat works, or it waits for the user.
- **Hovering a number** shows its name and, small, its repository. They grow out of the card of the numbers, in its colour and as one piece with it.
- **The map** (bottom right) shows the plus with its numbers and the view. A click goes there. "See all" zooms out until all five fit.
- Mouse only. No keys.

## Who owns what

| Fact | Owner |
|---|---|
| Which chats are on the canvas, their number, their place, when used | the daemon, table `canvas_chats` |
| Where a place is in canvas units | each window, from the sizes of the chats and of the window. Not stored **[C]** |
| Where the view is | each window, as today |

So two windows agree on numbers and places, and each spreads the plus for its own size.

## Data and protocol

Migration 0016: `canvas_chats` gets `number INTEGER NULL` (1-5) and `place INTEGER NULL` (0 middle, 1 top, 2 right, 3 bottom, 4 left), each unique per canvas where it is not null. Both are null for a chat that is not on the canvas.

`CanvasChat` gets `number` and `place`. No new call and no new event: `canvas_chats_updated` carries the whole list already.

| When | Then |
|---|---|
| The user's own words start a turn (`turn.send`, `turn.resend`, a waiting message of the user) | `used_at` is now; the chat swaps its place with the one in the middle |
| Words of another chat, a note or a shell start a turn | nothing moves, `used_at` stays. If the chat had left, it comes back to a free arm, never to the middle **[C]** |
| `canvas.show` of a chat that is there | it only says where the user is. `used_at` and places stay. This changes ADR 0043, where looking was using |
| `canvas.show` of one that is not there, or a new chat by the user | it comes: middle, lowest free number, `used_at` now |
| A chat opened by an agent (`open_chat`) | it comes to a free arm **[C]** |
| A chat leaves, is archived or deleted | number and place are free. An empty middle stays empty until the next send **[C]** |
| `/wipe` | the window stays, so the new empty chat in it keeps both. Undo gives them back to the old chat (ADR 0049) |
| `/wipe` of another chat, whose window goes too (`keep_window` `false`) | the hidden chat keeps both until a standing chat takes one of the two. Undo brings it back there, else to a free place; on a full canvas it is off the canvas, in the list of chats (ADR 0049) |
| Undo of a delete | the chat comes back if there is room, else it is off the canvas, in the list of chats. An undo is never refused **[C]** |
| `/clear` | the chat keeps both. Branches cut loose are chats of their own now: each gets a place, or is off the canvas if there is none **[C]** |
| First start after the upgrade | the five used last get places, in that order. Older ones leave the canvas and are in the list of chats **[C]**. ADR 0043 had said that nothing moves |

One function, `settle` (new, in `features/canvas_chats.rs`), makes numbers and places right for a canvas. Every way onto or off a canvas ends in it, under `canvases_stored()`.

`global/max_canvas_chats` becomes 1-5 (it was 1-20): a plus has five places. A larger stored value counts as 5 **[C]**.

## Where the places are [C]

One pure function in the app, `stand_as_a_plus` in `canvas/layout.rs`: places, sizes of the sections and of the canvas area in, positions out. A chat that has no place yet, because it is newer than the list, gets a free one until the list comes. A wiped chat keeps its place: the app gives the number of the new chat to the list it has.

- The **chat window** of the middle chat is centred on the origin, not its section. So opening a branch there moves nothing but the right neighbour.
- Nothing of a neighbour is in sight, not even its outline, until the user is zoomed far out (the owner). So its near edge is where the view ends with the middle chat centred at zoom 0.33 (the owner, 31 December): half the view's width, or height, divided by 0.33, away from the origin. Up and down it is 12 px on the screen more, because the app centres a chat between its bars and not in the view **[C]**. It is never closer than 80 to the chat beside it (`GAP` in `canvas/relax.rs`).
- If two arms would touch, because one is very wide or tall, left and right move further out.
- The loose cards of a chat count as part of it: no chat or card stands closer than 80 to those of another chat, and a neighbour's card is out of sight like the neighbour. The neighbour moves further out until that is so; the middle chat never moves. A card that lies clear of all others moves nobody **[C]**.
- The stored `x`, `y` of a section stay as they were and are no longer read for its place. Cards that lie loose keep their distance to their chat: they are drawn at their stored place plus the way their chat was moved.
- The app asks for the list of chats before it asks for the nodes and the layout, so no chat is drawn in a wrong place first. A canvas whose list has no place at all (the sample scenes) stands where its sections are stored.
- When the window gets another size, the view keeps what is in its middle, as before, and the selected chat keeps its distance to that middle. The camera that follows from places and window size alone is not stored.
- A saved camera belongs to a window size. If less than half of the selected chat that could be seen is in view after a start, the view brings that chat to the middle and keeps the zoom. Back from another workspace the stored view and its zoom stay when at least half of the chat is in view; with less, and a zoom closer than the one that fits the chat, the chat is fitted into the view. When a start or a return moves the view by itself, that is not stored either.
- One change of places is the user's own: his send brings a chat from outside to the middle. The view that went along with it is stored at once, one time, so that it is the same after a start. When another window caused the change, nothing is stored. "Send now" of a set message counts as his send while it waits; once it is removed, or the chat's messages are held back, it counts no more.

**The view holds on to the selected chat.** Whenever its place changes, for whatever reason, the view moves by the same way on the same clock: 360 ms, cubic, in and out (the owner: faster than the 680 ms of the entry; the number is **[C]**). A click on a number glides on this clock too. So a send looks still, and so does a swap that another window caused. While the view is about to go to another chat, such as a new one, it holds on to none: the goal is that chat, also when its place changes before the next frame. A permission card that takes the view to another chat, one not whole in sight, brings it to the same place as a click on its number. A click that turns Focus on brings the selected chat back when less than half of it is in view.

**Open, the owner decides later:** dragging a chat by its title. On 2026-12-05 the owner wanted it, and a plus has fixed places. Until then **[C]**: a chat still follows the hand with everything in its section, and glides back to its place when it is let go; nothing is stored. Resizing and the tiles inside stay.

## Far out

- On the map a chat is one mark with its number; its branches and cards are quiet tiles behind it. A click on a number is the same as one in the bar. A press that moves is a drag of the view, as everywhere on the map.
- "See all" stands in the map's head, between its name and the minus **[C]**. It shows every chat with its title, with 20 px round them, in the middle of the canvas area. When a chat would stand under the open map, all of them move left, up or both, the shortest way, until 20 px lie between them and the map. Without that room the gap narrows first, and only then do the chats get smaller **[C]**. Only it may zoom out to 10 %; by hand 20 % stays the least, and from below that the hand can only zoom in. When not every chat can be clear of the map, at least the names are; when 10 % is too large for that too, all of them stand as far from the map as the edges allow **[C]**. What does not fit at 10 % is cut off evenly at the edges. It never shows chats larger than 30 %, so that the names are whole **[C]**.
- While it is on, all chats stay in view: when the window gets another size, when the map is opened or folded, when a chat comes or leaves, and when another window swaps two. It ends when the user moves or zooms the view, or chooses or makes a chat, and when a permission request takes the view to another chat, as it does without "See all" **[C]**.
- The second click brings back the chat that was selected, with the zoom and the part of it that was in view. A click on a large name keeps the zoom from before "See all", and so does one after a move by hand.
- The large names fade in between 40 % and 30 % and the text of the chat fades out **[C]**. They are as large on the screen at every zoom. Only whole numbered chats have them. A press on one reaches nothing in the chat; the wheel over it still moves the view, and a dropped file goes to that chat.
- A key answers no permission card whose text has begun to fade: the first press ends "See all" and goes to the chat, and only the next one answers.
- "See all" and its view are not stored: a window opens where it was before **[C]**.

## Traps

- Positions during a glide, and positions that come from places, are never saved as if the user had dragged something: two windows of different size would overwrite each other for ever (`canvas.set` answers `conflict`).
- A swap touches two rows with unique numbers: null first, then set, in one transaction.
- The answer to a send and the event can arrive in either order; the glide starts once.
- `looked_at` protects the chat the user is in from leaving. It stays, also when the look is not a use.

## What stays

One canvas per workspace; a chat with its branches and cards counts as one; helpers do not count; pins; the list of chats; zoom and panning; the size of a new chat (860 x 900).

## Rejected

- Numbers by place (1 is always the middle): every send would rename the chats.
- A click that swaps: looking around would shuffle everything.
- Swapping on the first typed letter: a draft is not a use.
- Places stored as coordinates: wrong in every other window size.
- A free arrangement with the plus only as a start: after two swaps nobody knows where a chat is.
- A second ring for more than five: no number, no key place on the map, and the owner wants five.

## What is built

| Part | State |
|---|---|
| Which chats are on a canvas, pins, who leaves (ADR 0043) | built in the daemon; the app's part comes before anything here |
| Numbers, places and `used_at` in the daemon, `max_canvas_chats` 1-5, the first start after the upgrade ("Data and protocol") | built |
| Where the chats stand, the view that holds on to a chat, loose cards, a dragged chat that glides back ("Where the places are"), the clock of the swap | built |
| Numbers in the bar, their dots, the way to a chat by its number | built |
| The popup of a number | built |
| The map with the numbers, "See all", the large names ("Far out") | built |
