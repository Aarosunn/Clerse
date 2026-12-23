//! canvas-1 with another conversation in its main chat: one scene for each look of a thread.

use super::*;
use crate::canvas::scene::{After, PlanState, PlanStep, ToolGroup, ToolRow, ToolState};
use clerse_protocol::{AttachmentId, AttachmentKind, AttachmentRef};

/// The main chat of canvas-1 with `items` in it, at its end or at its first message.
fn chat_of(items: Vec<Item>, scroll_end: bool) -> Scene {
    let mut scene = canvas_1();
    scene.links.clear();
    let w = main_chat(&mut scene);
    w.scroll_end = scroll_end;
    if let Body::Thread { items: old, .. } = &mut w.body {
        *old = items.into();
    }
    scene
}

const MD_ASK: &str = "Make the timeout configurable and keep `permission.respond` working:\n- read it from the settings\n- clamp bad values\n\nfn decide(r: &Request) -> Decision {\n    if r.late() {\n\t\treturn Decision::Deny;\n    }\n}\n\n12:04:11 daemon: request r1 waits\n12:05:11 daemon: request r1 timed out, and this line of the log is longer than the bubble is wide, so it goes on below";

const MD_REPLY: &str = "## Plan\n\nEach request gets a **deadline**; if it passes, the *daemon* writes `deny` back. See [the notes](https://example.com), and ~~drop~~ the old poller.\n\n- the `respond` call\n  - takes an optional `reason`\n- expiry after **60 s**\n\n1. read the config\n2. start the countdown\n\n- [x] daemon\n- [ ] reader\n\n```rust\nfn decide(r: &Request, now: u64) -> Decision {\n    if now > r.deadline { return Decision::Deny; } // long lines scroll inside the block\n    Decision::Wait\n}\n```\n\n> A request nobody answers is a denied request.\n\n---\n\n| Setting | Default |\n|---|---|\n| `timeout` | 60 s |\n| on expiry | deny |";

/// `canvas-1` with its main thread replaced by messages that use every Markdown construct,
/// parsed like live ones. (Streaming is in `gallery-md`; a streaming last item would make the window follow the tail.)
pub(super) fn canvas_md() -> Scene {
    let items = vec![said_by_you(MD_ASK), reply(MD_REPLY)];
    chat_of(items, false) // your bubble shows at the top
}

/// A message of yours, as written.
fn said_by_you(text: &str) -> Item {
    Item::user(markdown::written(text))
}

fn reply(text: &str) -> Item {
    Item::Assistant {
        blocks: markdown::parse(text, false).into(),
        attachments: vec![],
        streaming: false,
        after: Default::default(),
    }
}

/// `canvas-1` with the description row on its three chats.
pub(super) fn canvas_description() -> Scene {
    let mut scene = canvas_1();
    let about = |text: &str, by_agent| About {
        describes: true,
        text: text.into(),
        agent: "Claude".into(),
        by_agent,
        rewriting: false,
    };
    for (id, row) in [
        (1, About::default()),
        (
            2,
            about(
                "Whether a request that times out should be denied or retried",
                false,
            ),
        ),
        (
            3,
            about(
                "Per-tool deadlines for permission requests, kept in PermissionSettings",
                true,
            ),
        ),
    ] {
        if let Some(w) = scene.windows.iter_mut().find(|w| w.id == id) {
            w.about = Some(row);
        }
    }
    scene
}

/// canvas-1 whose first message went out with two pictures, one that cannot be read, and a file.
pub(super) fn sent_files() -> Scene {
    let file = |id: AttachmentId, kind, name: &str| AttachmentRef {
        id,
        kind,
        name: name.into(),
        media_type: None,
        size: 0,
        view_id: None,
    };
    let mut s = canvas_1();
    if let Body::Thread { items, .. } = &mut main_chat(&mut s).body
        && let Some(Item::User { files, .. }) = items.first_mut()
    {
        *files = vec![
            file(1, AttachmentKind::Image, "a.png"),
            file(2, AttachmentKind::Image, "tall.png"),
            file(3, AttachmentKind::Image, "broken.png"),
            file(4, AttachmentKind::File, "notes.md"),
        ];
        // The view stands at the chat's end: the message is all there is.
        items.truncate(1);
    }
    s
}

/// L3b fixture: hidden reply (item 1), edited reply (item 3), denied-with-reply tool row (item 4),
/// answered question row (item 5), and a Bash permission card (item 6) with the reason box open.
pub(super) fn canvas_l3b() -> Scene {
    let denied = "denied with a reply\nyou: \u{201c}use rg instead\u{201d}";
    let items = vec![
        said_by_you("Check why the permission timeout test flaked."),
        reply("This reply is collapsed to a 2 px line."),
        said_by_you("Summarize the fix in one sentence."),
        reply(
            "Pin the fake clock before spawning the timeout task so the 10 s countdown is deterministic.",
        ),
        Item::Tool(ToolRow {
            state: ToolState::Failed,
            ..tool_row("$", "grep -rn timeout crates/", Some(denied))
        }),
        Item::Tool(ToolRow {
            index: 1,
            ..tool_row("You chose:", "Update the test", None)
        }),
        Item::Permission(PermissionCard {
            active: true,
            seconds_left: Some(9),
            ..request(
                "Claude wants to run",
                "rm -rf target/tmp-shots",
                &[("y", "allow once"), ("r", "deny and tell Claude why")],
            )
        }),
    ];
    chat_of(items, true)
}

/// M20: the main chat of canvas-1 with the first of the two branches at its last message shown in
/// place. `docked`: with a branch of its own there, so two counters; else nothing sent in it yet.
pub(super) fn canvas_attempts(docked: bool) -> Scene {
    let counter = |index, names: &[&'static str]| clerse_theme::components::Attempts {
        index,
        count: names.len() + 1,
        names: names.iter().map(|&n| n.into()).collect(),
    };
    let outer = counter(
        1,
        &["Try a table keyed by tool", "Read it from the environment"],
    );
    let counters = if docked {
        vec![outer, counter(0, &["Only for Bash"])]
    } else {
        vec![outer]
    };
    let question = "Should Bash get a different timeout from Edit?";
    let items = vec![
        user("Make the permission timeout a setting"),
        say("Done: a clamped timeout field in PermissionSettings"),
        Item::User {
            blocks: paragraph(vec![s(question)]).into(),
            files: vec![],
            attempts: counters,
            unsent: !docked,
        },
        say("Probably: I checked how long each tool usually takes"),
        edit_group(false, false),
        say("Bash gets 30 s, Edit 120 s; anything unlisted keeps the default"),
    ];
    Scene {
        minimap: false,
        ..chat_of(items, true)
    }
}

/// Dev fixture: the main chat of canvas-1 as the UX page's chat looks in its demos: your
/// message, a reply, tool lines (done, running, failed), a stopped and a failed turn, and Claude
/// asking a question.
pub(super) fn canvas_look() -> Scene {
    let tool = |verb: &str, target: &str, stat, index, state| {
        Item::Tool(ToolRow {
            index,
            state,
            ..tool_row(verb, target, stat)
        })
    };
    use ToolState as T;
    let store = "crates/clerse-daemon/src/store.rs";
    let items = vec![
        user("Where does the store keep a message's parent?"),
        say("Each message row has a parent_id; a branch is a second child of the same reply."),
        tool("Read", store, Some("14 lines"), 0, T::Done),
        tool("$", "cargo test -p clerse-daemon", None, 1, T::Running),
        tool("$", "cargo clippy", Some("exit 101"), 2, T::Failed),
        Item::Stopped(Some("1s".into())),
        Item::Failed {
            why: "API overloaded (529)".into(),
            more: None,
        },
        Item::Permission(request(
            "Which store should the branch test use?",
            "",
            &[
                ("1", "The in-memory store"),
                ("2", "A temp file"),
                ("n", "decline"),
            ],
        )),
    ];
    chat_of(items, true)
}

/// Dev fixture: the UX page's sample conversation in its playground chat, as it shows with the
/// tool lines minimised, plus a line of wrenches of its own and an edit's
/// permission card, and one finished line left full for its mark. Item 2 ends turn 1 (18s),
/// item 5 turn 2 (41s, edited by you).
pub(super) fn canvas_look_full() -> Scene {
    let row = |verb: &str, target: &str, time: &str, index| ToolRow {
        time: Some(time.into()),
        index,
        opens: true,
        ..tool_row(verb, target, None)
    };
    let turn = "crates/clerse-daemon/src/turn.rs";
    let (settings, permissions) = (
        "crates/clerse-daemon/src/settings.rs",
        "crates/clerse-daemon/src/permissions.rs",
    );
    let group = |lead: &str, rest: &str, stat: Option<&str>, rows| {
        Item::ToolGroup(ToolGroup {
            lead: lead.into(),
            rest: rest.into(),
            stat: stat.map(Into::into),
            state: ToolState::Done,
            rows,
            open: false,
            warn: None,
        })
    };
    let reads = group(
        "Read 3 files",
        "\u{b7} 1 search",
        None,
        vec![
            row("Read", permissions, "0.9s", 0),
            row("Read", settings, "0.6s", 1),
            row("Search", "pending", "1.0s", 2),
            row("Read", turn, "0.6s", 3),
        ],
    );
    let edits = group(
        "Edited 3 files",
        "",
        Some("+21 \u{2212}8"),
        vec![
            row("Edit", settings, "2.1s", 0),
            row("Edit", permissions, "2.2s", 1),
            row(
                "Edit",
                "crates/clerse-daemon/tests/permissions.rs",
                "1.1s",
                2,
            ),
        ],
    );
    let say_with = |text: &str, plan, tools| {
        let mut it = say(text);
        if let Item::Assistant { after, .. } = &mut it {
            *after = After {
                card: None,
                plan,
                tools: vec![tools],
            };
        }
        it
    };
    let items = vec![
        user(
            "Permission requests hang forever if I walk away. Can we make them time out and deny after a while?",
        ),
        say_with(
            "Yes. I'll look at how the daemon holds a pending request first.",
            None,
            reads.clone(),
        ),
        say(
            "A pending request is just a oneshot channel in a map keyed by request id. Nothing removes it until you answer, so a timer around the wait can deny it and clean up the entry.",
        ),
        user("Good. Make the timeout a setting, and clamp bad values instead of rejecting them."),
        say_with(
            "Two changes: a timeout field in PermissionSettings, clamped to a sane range, and the daemon denies the request when the timer fires.",
            Some((1, 3)),
            edits,
        ),
        say(
            "Done. A typo in settings now clamps instead of stopping the daemon, and an expired request is denied and logged. The permission tests are next.",
        ),
        user("Should Bash get a different timeout from Edit?"),
        // A full line beside the minimised ones, for its mark (a picture, not a state the
        // app reaches: minimising takes every finished line).
        reads,
        Item::Tool(ToolRow {
            time: None,
            state: ToolState::Running,
            ..row("$", "cargo test -p clerse-daemon", "", 4)
        }),
        Item::ToolsFolded(vec![Item::Tool(row("Read", turn, "0.4s", 5))]),
        edit_card(),
    ];
    as_live(chat_of(items, false))
}

/// Dev fixture: the main chat of canvas-1 holding the turn endings and the edit/plan lines.
pub(super) fn canvas_turns() -> Scene {
    let items = vec![
        user("Rewrite the retry loop"),
        say("Starting with the loop, then the tests"),
        Item::Stopped(Some("12s".into())),
        user("Try again"),
        Item::Failed {
            why: "claude exited with status 1".into(),
            more: None,
        },
        user("Now the settings"),
        say("Editing the settings and the loop"),
        edit_group(false, false),
        edit_group(true, true),
        Item::Tool(ToolRow {
            index: 2,
            state: ToolState::Failed,
            ..tool_row("Edit", "src/store.rs", Some("rejected"))
        }),
        edit_card(),
    ];
    chat_of(items, true)
}

/// Dev fixture: Claude's task list as a card in the main chat (a done, a running, a todo step).
pub(super) fn canvas_plan() -> Scene {
    use PlanState as P;
    let items = vec![
        user("Add per-tool timeouts"),
        say("Here is the plan."),
        tool_group(),
        Item::ToolsFolded(vec![edit_group(false, false)]),
        Item::Plan(vec![
            step("Read the permission settings", P::Done),
            step("Add a per_tool map to PermissionSettings", P::Done),
            step("Look up the deadline by tool name", P::Doing),
            step("Clamp each value to 10-120 s", P::Todo),
            step("Cover it with a test", P::Todo),
        ]),
    ];
    chat_of(items, false)
}

fn step(text: &str, state: PlanState) -> PlanStep {
    PlanStep {
        text: text.into(),
        state,
    }
}

/// C25u: a chat with a pinned Progress View (3 plan steps in Done / Doing / Todo + 2 own items,
/// one ticked; tab title `progress 2/5`, chat shows the quiet Progress note instead of the card).
pub(super) fn canvas_progress() -> Scene {
    use PlanState as P;
    let items = vec![
        user("Add per-tool timeouts"),
        say("Here is the plan."),
        Item::PlanNote { done: 1, total: 3 },
    ];
    let mut scene = Scene {
        links: canvas_1().links,
        ..chat_of(items, false)
    };
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.title = "progress 2/5".into();
        w.meta = None;
        w.kind = WinKind::Note;
        w.rect.h = 340.;
        w.body = Body::Progress {
            plan: vec![
                step("Read the permission settings", P::Done),
                step("Look up the deadline by tool name", P::Doing),
                step("Cover it with a test", P::Todo),
            ],
            mine: vec![
                ("Check the preview shot".into(), true),
                ("Update the component map".into(), false),
            ],
        };
    }
    scene
}
