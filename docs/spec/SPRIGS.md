# Sprigs

Design of 2027-01-02. The decision is ADR 0053. Built: the description, the two lists, the switches and the first points (see [What is built](#what-is-built)). No sprig ships yet: both lists are empty, and LaTeX is still woven into the core.

**[C]** marks a choice by Claude. The rest is the owner's.

A **sprig** is an extension of Clerse. A **bundled** sprig ships with it. The first one is LaTeX: formulas in replies and in what the user types. A **point** is a place where the core lets a sprig in.

Paths below are short: `ui/` is `crates/clerse-ui/src/` or `crates/clerse-ui/model/src/`, `theme/` is `crates/clerse-ui/theme/src/components/`, `daemon/` is `crates/clerse-daemon/src/`, `protocol/` is `crates/clerse-protocol/src/`.

## What is core

A part is core when one of these is true. Otherwise it can be a sprig.

| Reason | Examples today |
|---|---|
| Others build on it | the protocol (`protocol/`), the database (`daemon/data/`), turns (`daemon/execution/`), the canvas (`ui/canvas/`) |
| It must be trusted | the permission bridge (`daemon/control/`), the two doors (`daemon/communication/`), the drivers that start the CLIs (`daemon/drivers/`) |
| Almost everyone needs it on day one | the message box (`ui/chat/note_editor.rs`), Markdown (`ui/markdown/`) |

That a part could be a sprig does not make it one. Only LaTeX is decided.

## What a sprig may do

It may do what a point offers, and nothing else: for LaTeX that is the table under "The points LaTeX needs".

It never may:
- **approve a permission**, or hide or change the card that asks for one. Only the user answers it.
- **read a login**: no token, no credential file, no variable that holds one. It starts no CLI of its own; it asks the core, which removes those variables (`daemon/drivers/process.rs`).
- **change core**: not its code, its rows in the database, its messages on the socket or its looks.

**The direction.** A sprig depends on the core. The core never names a sprig: no import, no variant of an enum, no field, no text for one. Each of the two programs has one list of the bundled sprigs where it starts, `BUNDLED_SPRIGS` in its `main.rs`, and that list is not core **[C]**. `architecture.rs` in `crates/clerse-protocol/tests/` refuses any other place that names one.

**No wall.** A bundled sprig is our own Rust code, built into the two programs. The points give it no way to do the three things above, but nothing stops code that goes around them. Review does, as for the rest of Clerse.

**Where the points lie.** `clerse-ui` and `clerse-daemon` are each a library and a program in one package. If a sprig's crate depended on such a package and the package's own list named the sprig, that would be a circle, and Cargo refuses it. So the points lie in crates below: `crates/clerse-sprig` for both programs, `sprig.rs` in `clerse-theme` for what needs a window. The crates of a sprig go into `crates/sprigs/`; what the daemon lists must not need a UI crate, so a sprig with an app half has a crate for each half.

## Its description

| Field | Meaning | LaTeX |
|---|---|---|
| name | short, lasting, one of its kind | `latex` |
| version | its own number, not that of Clerse **[C]** | |
| daemon half | what runs on the machine of the chat, where its daemon and CLI are | formulas in titles and descriptions; what the agent is told when it corrects one |
| app half | what runs where the window is | finding, drawing and typing formulas, and the "Fix" button |

A sprig may have only one half. The halves meet only over the socket, like the app and the daemon themselves, so they also work on two machines. Each half has to do without the other **[C]**: if the daemon half is missing, formulas are still drawn, and "Fix" is not offered. For now the description is a value in the code; no file and no format **[C]**.

## What is built

| Point | Where a sprig gives it | What the core does with it |
|---|---|---|
| Description | `About` in `crates/clerse-sprig`: name, version | the name is the one in the switch file and on each piece in a reply |
| Plain words | `TextHalf::plain`: which bytes of a text are a piece, and its words | titles, descriptions, lists and queued messages show the words. The message itself goes to the CLI, and is saved, as it was typed |
| How to answer | `TextHalf::how_to_answer` | told to the agent when it corrects a piece (`aside.ask` with `formula`), in place of the core's own text |
| A piece in a reply | `AppHalf::signs`, `AppHalf::draw` | text that begins with such a sign at the start of a line, and ends with its other sign at the end of one, becomes `Block::Sprig`, also while it streams. When `draw` gives nothing, its source stands there as code |
| An action with its key | `Typing::action` | the key goes to the message box that has the cursor. A key that the core or an earlier sprig binds is left out, and the app says so on stderr |
| The editor of a message box | `Typing::open_box`, `Typing::button`, the trait `BoxEditor` | asked when a text is loaded, typed, pasted, or the action is used; from then on it has the text, the keys and the drawing until undo leaves it. Only in boxes with `Field::math`. Places are bytes of its `text()`; what is still being composed counts as a change once it is settled. Typed math goes through the same trait, after the sprigs |

`TextHalf` is the daemon half and the part of the app half that both need; `AppHalf` holds it. All of it is read once, at the start, and nothing is loaded while a program runs. Of the points below, 3 (the "Fix" button) and 6 (typed text at rest) are not built.

**The switches.** `sprigs.json` in the data folder turns bundled sprigs off by name: `{"off": ["latex"]}`. Each program reads the one on its own machine when it starts, so a change counts after both were started again. Without the file all are on. A file that cannot be read turns none off, and the program says so on stderr. A name that no bundled sprig has does nothing. The app has no control for it yet.

## The points LaTeX needs

Read from the code of 2027-01-02. Two engines do the work. RaTeX draws the formulas of replies (`theme/reply_formula.rs`). Our crate `crates/clerse-math` does those the user types; it knows no window and no app.

| # | Half | What the core has to offer | Where LaTeX is woven in now |
|---|---|---|---|
| 1 | app | **Find a block in a reply** before Markdown reads the text, also while it still streams. The length of the text must stay, because places in it are counted in bytes | `ui/markdown/formulas.rs`, called twice in `ui/markdown/mod.rs` |
| 2 | app | **A block of its own**: draw it, give its text, show it bit by bit, say when its look changed | the variant `Block::Formula` in `theme/markdown.rs`, drawn by `theme/reply_formula.rs`; also named in `theme/new_parts.rs`, `ui/markdown/mod.rs`, `ui/markdown/places.rs`, `ui/chat/reveal.rs`, `ui/chat/window/blocks.rs`, `ui/btw/mod.rs`, and shown in `crates/clerse-ui/theme/src/gallery/mod.rs` |
| 3 | app | **A button on that block, with a state**: a click reaches the sprig, and the sprig says what the block shows now | the button: `theme/reply_formula/fix.rs`. The state: `ui/state/fixes.rs`, fed by `ui/state/daemon.rs`, `ui/state/mod.rs`, `ui/state/heard.rs` and `ui/app/workbench/sync.rs`, and `formulas_as_written` in `ui/derive/mod.rs`. The way to the block: `ui/derive/windows.rs`, `ui/canvas/scene.rs`, `ui/chat/window/list.rs`, `ui/chat/window/message.rs`. The click: `ui/chat/window/mod.rs`, `ui/chat/window/draw.rs`, `ui/app/workbench/clicks.rs`, `ui/app/workbench/attempts.rs` |
| 4 | both | **A side question with words of its own**, asked only on the user's click, kept out of the list of side questions, its answer given to the sprig, and undone like any other | `ABOUT_THE_FORMULA` in `daemon/features/btw.rs`; `daemon/communication/socket.rs`; `daemon/data/store/asides.rs`; `FormulaAsk` in `protocol/messages.rs`; `formula` in `protocol/records.rs`; asked in `ui/state/fixes.rs`, left out of the list in `ui/btw/mod.rs` |
| 5 | app | **Take over a text box**: keys, cursor, selection, undo, copy and drawing, in the boxes that allow it; with a key and a button over the selection | `ui/chat/note_editor.rs` and in its folder `boxes.rs`, `math.rs`, `math_text.rs`, `switch.rs`; the yes of a box is `Field::math` in `field.rs` there; the key `ctrl-shift-m` is in `MATH` of `math.rs`, bound in `ui/app/mod.rs` |
| 6 | app | **Draw typed text at rest**: a sent message, a box without the cursor, the question of a btw | `theme/formula/still.rs`, with the page of `theme/formula/mod.rs` that point 5 draws with too, and its colour `FORMULA_UNREAD` in `crates/clerse-ui/theme/src/tokens.rs`; used in `ui/chat/window/message.rs`, `ui/chat/note_editor/field.rs`, `ui/btw/mod.rs` |
| 7 | both | **Typed text as plain words**, for titles, descriptions and lists | `as_typed` of `clerse-math`, called in `daemon/features/describe.rs` and, for the app, in `plain_words` of `sprig.rs` in `clerse-theme`, which `ui/derive/items.rs`, `ui/derive/format.rs`, `ui/btw/words.rs`, `ui/btw/mod.rs` and `theme/composer.rs` use |

- **No point needed:** fonts. The one for typed formulas is registered when it is first used (`theme/formula/pen.rs`), and RaTeX brings its own.
- **Cards** with notes and files draw no formulas: `parse_with_checkboxes` and `parse_file` in `ui/markdown/mod.rs` do not look for them. That stays.
- **Dependencies:** `clerse-daemon`, `clerse-ui` and `clerse-ui/theme` name `clerse-math` in their `Cargo.toml`, and the theme names RaTeX. These lines leave the core too.

**What is saved stays.** A typed formula is LaTeX inside the message's own text, so it is readable without the sprig. A correction is a side question with `formula` in its content, and `aside.ask` has a field of that name (`PROTOCOL.md`). These two names are core's today, against the direction above. Chats hold them, so old ones must stay readable, and taking a name away or changing it needs the owner's yes.

## Later, a direction only

Five kinds of points we think of. None is designed. The last column is what lies nearest today, not a promise.

| Kind | What a sprig would bring | Nearest today |
|---|---|---|
| Actions | something the user can start by key, button or menu | keys in `ui/app/mod.rs`; the agents' actions in `daemon/features/actions.rs` |
| Events | hearing that something happened | `protocol/events.rs` |
| Panels | a card or panel of its own | the fixed `ViewKind` in `protocol/records/canvas.rs` |
| Agent tools | a tool that a chat's agent can call | `daemon/features/agent_tools.rs` |
| Storage of its own | data that belongs to it, erased with the chat it is about | none; the core's tables are in `daemon/data/store/` |

## Open: sprigs of other people

Nothing is decided, not even whether there will be any. It would need an answer to each of these:
- **A wall.** Their code cannot be trusted as ours is, so the three "never" rules must hold against it, not only by review.
- **Rights.** What one may reach (files, network, the text of chats), and how the user sees and takes back that right.
- **Points that last.** Today we can change a point together with its sprig. Then we could not.
- **Coming and going.** Where one is found, who checked it, how it is updated, and what happens to what it saved when it goes.
- **New UI from them.** In what form it is described, since their code could not simply draw in our window; who keeps it fast; and how it never covers or imitates a permission card.

## Not now

No sandbox, no installer, no library of sprigs, and no control in the app for the switches.
