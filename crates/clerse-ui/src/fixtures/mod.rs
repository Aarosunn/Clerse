//! Canned scenes with the mockups' sample data, for `clerse --fixture <name>`.

use crate::canvas::scene::*;
use crate::markdown::{self, paragraph};

pub fn names() -> &'static [&'static str] {
    &["canvas-1", "canvas-2", "canvas-3", "canvas-4", "canvas-5"]
}

/// Every valid `--fixture` name: scenes plus the theme gallery pages.
pub fn all_names() -> Vec<&'static str> {
    let mut v = names().to_vec();
    v.extend(DEV);
    v.extend(perf::PERF);
    v.extend(MENU);
    v.extend(GALLERY);
    v
}

/// Dev-only canvas fixtures (not mockups): `canvas-md` shows Markdown through the real parser;
/// `splash` is the empty canvas with the launch splash over it (main.rs turns the splash on).
pub const DEV: [&str; 40] = [
    "canvas-md",
    "splash",
    "canvas-turns",
    "canvas-plan",
    // C25u: a chat with a pinned Progress View (3 plan steps + 2 own items, one ticked).
    "canvas-progress",
    "canvas-diff",
    "canvas-diff-failed",
    // C6: canvas-1 after its chat was resized by the corner handle.
    "canvas-resized",
    "canvas-image",
    // L4a: three View cards side by side: a new file's diff, a Rust file, an empty image card.
    "canvas-cards",
    "canvas-note",
    "canvas-add-menu",
    // C4: canvas-1 with the `?` keys sheet open.
    "canvas-keys",
    // C15: canvas-1 with its chat's Views list open (open, minimised, closed).
    "canvas-views",
    // C8: canvas-1 after its chat was dragged by its head.
    "canvas-moved",
    // C9: a derived chat with a branch and a View in its section, then during a title drag.
    "canvas-section",
    "canvas-section-moved",
    // C10: two derived chats, before and after dropping the top chat onto the bottom one.
    "canvas-push",
    "canvas-push-after",
    // C16: canvas-1 with its chat's btw history open, one row expanded.
    "canvas-btw",
    // C23u: canvas-1 with a chat per permission mode (the head pills).
    "canvas-modes",
    // C12: canvas-1 with its chat in full screen (main.rs expands it on the first frame).
    "canvas-expanded",
    // C13: a derived chat with two sibling branches and a sub-branch, each at its corner.
    "canvas-branches",
    // C20b: canvas-1 with `/` typed in its composer (main.rs types it): the `/` list open.
    "canvas-slash",
    // C21u: canvas-1's chat with messages, a `/clear` divider, then one more message.
    "canvas-cleared",
    // C22u: canvas-1 with `@` typed in its composer (main.rs types it): the `@` file list open.
    "canvas-mention",
    // C3: canvas-1 with the composer's `+` menu open (main.rs opens it).
    "canvas-plus",
    // C21: a derived chat's section: the chat, two branches and the Views window.
    "canvas-tiles",
    // C22: that section while a branch waits on a permission request: brick outline, amber dot.
    "canvas-tiles-waiting",
    // C32: that section folded to its tab.
    "canvas-tiles-folded",
    // C34: its last branch held by its head over the chat: the landing box first beside it.
    "canvas-tiles-drag",
    // C35: its chat held by the tab past the middle: dimmed, its box at the right end.
    "canvas-tiles-chat",
    // V12: its Views window held by the tab over the chat: dimmed, the landing box first beside
    // the chat (the blob at the pointer is the workbench's, so a shot does not show it).
    "canvas-tiles-views",
    // C19u: canvas-1 whose chats show the description row: the main chat's empty and being
    // written (main.rs opens its field), one chat has the owner's text, one Claude's.
    "canvas-description",
    // C24b: canvas-1's chat with three subagents (running, done, failed), the running one's tab open.
    "canvas-agents",
    // C18: canvas-1's chat whose last message has 3 attempts, the 2nd shown (it ran tools).
    "canvas-attempts",
    // M20: the same chat with its 2nd version a docked branch (green branch icon on the pill).
    "canvas-docked",
    // L3b: hidden reply (M25), edited reply (M26), denied-with-reply + question answer (M37/M38),
    // and permission card with the inline reason box open (M36).
    "canvas-l3b",
    // C24c: the same, with the chat in full screen: the panel drops over it, nothing moves.
    "canvas-agents-full",
    // M67: canvas-1 with a three-line draft in the composer (main.rs types it): the box grows.
    "canvas-draft",
];

/// Menu and overlay fixtures: loaded by `menu::load` (a `MenuScene`, not a [`Scene`]).
pub const MENU: [&str; 39] = [
    "menu-1",
    "misc-7",
    // The live Hub's sidebar (H2b): `menu::hub`.
    "hub-sidebar",
    "hub-sidebar-icons",
    "hub-sidebar-field",
    "hub-sidebar-focus",
    // Its daemon card focused (H8b).
    "hub-sidebar-daemon",
    // Its list (H3): `menu::hub`.
    "hub-list",
    "hub-list-collection",
    "hub-list-archive",
    "hub-list-empty",
    "hub-list-filter",
    "hub-list-filter-open",
    "hub-list-narrow",
    "hub-list-marks",
    // Its marking keys (H4a): `menu::hub`.
    "hub-list-range",
    "hub-list-cut",
    "hub-list-refused",
    "hub-list-archived",
    // An archive taken back with `u` (H8b).
    "hub-list-undone",
    // Dragging rows onto a collection (H4b): `menu::hub`.
    "hub-list-drag",
    "hub-list-dropped",
    // New, folder first (H8a): `menu::hub`.
    "hub-list-new",
    "hub-list-existing",
    "hub-list-restored",
    // Waiting (H6): `menu::hub`.
    "hub-waiting",
    "hub-waiting-open",
    "hub-waiting-keys",
    "hub-waiting-empty",
    // The settings sheet (H7a): Daemon, Permissions, and Daemon in a narrow window (shoot it at
    // SHOT_W=900).
    "hub-settings-daemon",
    "hub-settings-permissions",
    "hub-settings-keys",
    // Permissions (H7b): its choice open, and no always-allowed tool.
    "hub-settings-dropdown",
    "hub-settings-norules",
    // Usage (H7c): both bars, folded header, and empty state.
    "hub-settings-usage",
    "hub-settings-usage-folded",
    "hub-settings-usage-empty",
    // Cost (H7d): 30-day Claude spend and empty state.
    "hub-settings-cost",
    "hub-settings-cost-empty",
];

const GALLERY: [&str; 4] = ["gallery", "gallery-menu", "gallery-md", "gallery-parts"];

/// Theme gallery fixtures (drawn by `clerse_theme::gallery`, not a [`Scene`]): their page number.
pub fn gallery_page(name: &str) -> Option<usize> {
    GALLERY.iter().position(|g| *g == name)
}

/// The rows of the `canvas-views` fixture's Views list: one View in each of three states.
pub fn views_rows() -> Vec<crate::viewer::CollectionRow> {
    use clerse_protocol::ViewState::{Closed, Minimised, Open};
    [
        ("auth.rs +1", Open),
        ("cargo test", Minimised),
        ("notes", Closed),
    ]
    .into_iter()
    .zip(1..)
    .map(|((name, state), view)| crate::viewer::CollectionRow {
        view,
        name: name.into(),
        state,
    })
    .collect()
}

/// What the daemon would answer `project.files` for the `canvas-mention` fixture's `@`: the
/// artifact's stand-in list (`SUG_FILES`).
pub fn mention_files() -> Vec<String> {
    [
        "crates/clerse-ui/src/views/input.rs",
        "crates/clerse-ui/src/queue.rs",
        "crates/clerse-ui/src/views/settings.rs",
        "crates/clerse-ui/tests/composer.rs",
        "crates/clerse-daemon/src/store.rs",
        "crates/clerse-daemon/src/permissions.rs",
        "crates/clerse-daemon/tests/timeouts.rs",
        "crates/clerse-protocol/src/lib.rs",
        "docs/spec/SPEC.md",
    ]
    .map(String::from)
    .into()
}

/// The rows of the `canvas-btw` fixture's history: three btws, the middle one has a branch.
pub fn btw_rows() -> Vec<crate::btw::HistoryRow> {
    let row = |id, question: &str, answer: &str, age: &str, has_branch| crate::btw::HistoryRow {
        id,
        question: question.into(),
        answer: answer.into(),
        age: age.into(),
        has_branch,
        done: true,
    };
    vec![
        row(
            3,
            "Why a Mutex here?",
            "The pool is shared by every turn, and a turn may start while another one is still writing.",
            "2 min ago",
            false,
        ),
        row(
            2,
            "What does the daemon do on a dropped socket?",
            "It keeps the turn running and replays the events the client missed once it is back. A client that never returns is noticed after a minute.",
            "14 min ago",
            true,
        ),
        row(
            1,
            "Is the order of events guaranteed?",
            "Yes, per chat: each event carries a sequence number.",
            "1 h ago",
            false,
        ),
    ]
}

pub fn load(name: &str) -> Option<Scene> {
    let mut scene = match name {
        "canvas-1" => canvas_1(),
        "canvas-2" => canvas_2(),
        "canvas-3" => canvas_3(),
        "canvas-4" => canvas_4(),
        "canvas-5" => canvas_5(),
        "canvas-md" => canvas_md(),
        "canvas-turns" => canvas_turns(),
        "canvas-cleared" => canvas_cleared(),
        "canvas-plan" => canvas_plan(),
        "canvas-progress" => canvas_progress(),
        "canvas-viewer-min" => canvas_viewer_min(),
        "canvas-diff" => canvas_diff(None),
        "canvas-image" => canvas_image(),
        "canvas-cards" => canvas_cards(),
        "canvas-note" => canvas_note(),
        "canvas-modes" => canvas_modes(),
        // The Add menu is opened by main.rs; the scene is the plain canvas.
        "canvas-add-menu" => canvas_1(),
        // The keys sheet is opened by main.rs; the scene is the plain canvas.
        "canvas-keys" => canvas_1(),
        // The Views list is opened by main.rs over [`views_rows`]; the scene is the plain canvas.
        "canvas-views" => canvas_1(),
        // The btw history is opened by main.rs over [`btw_rows`]; the scene is the plain canvas.
        "canvas-btw" => canvas_1(),
        // Its chat goes full screen on the first frame (main.rs); the label is the live app's
        // (100% base), so it reads 80% there.
        "canvas-expanded" => {
            let mut s = Scene {
                zoom_percent: 100,
                ..canvas_1()
            };
            let main = s.selected;
            for w in s.windows.iter_mut().filter(|w| Some(w.id) == main) {
                w.mode = Some(clerse_protocol::PermissionMode::Auto);
                w.status = TabStatus::Idle(String::new());
            }
            s
        }
        // main.rs types `/` into the composer; the scene is the plain canvas.
        "canvas-slash" => canvas_1(),
        // main.rs types `@` and hands the list the files of `mention_files`.
        "canvas-mention" => canvas_1(),
        // main.rs opens the composer's `+` menu; the scene is the plain canvas.
        "canvas-plus" => canvas_1(),
        // main.rs puts a three-line draft in the composer; the scene is the plain canvas.
        "canvas-draft" => canvas_1(),
        "canvas-description" => canvas_description(),
        "canvas-agents" | "canvas-agents-full" => canvas_agents(),
        "canvas-attempts" => canvas_attempts(false),
        "canvas-docked" => canvas_attempts(true),
        "canvas-l3b" => canvas_l3b(),
        "canvas-diff-failed" => canvas_diff(Some("Edit did not apply \u{b7} Nothing changed")),
        "canvas-resized" => canvas_resized(),
        "canvas-moved" => canvas_moved(),
        "canvas-section" => canvas_section(None),
        "canvas-section-moved" => canvas_section(Some((100., 80.))),
        "canvas-push" => canvas_push(None),
        "canvas-push-after" => canvas_push(Some((40., 220.))),
        "canvas-branches" => canvas_branches(),
        "canvas-views-window" => views::views_window(views::Look::Three),
        "canvas-views-folded" => views::views_window(views::Look::Folded),
        "canvas-views-loose" => views::views_window(views::Look::Loose),
        "canvas-tiles" => canvas_tiles(Tiles::Plain),
        "canvas-tiles-waiting" => canvas_tiles(Tiles::Waiting),
        "canvas-tiles-folded" => canvas_tiles(Tiles::Folded),
        "canvas-tiles-drag" => canvas_tiles(Tiles::Drag),
        "canvas-tiles-chat" => canvas_tiles(Tiles::Chat),
        "canvas-tiles-views" => canvas_tiles(Tiles::Views),
        "splash" => splash(),
        _ => perf::load(name)?,
    };
    name_branches(&mut scene.windows);
    Some(scene)
}

/// `canvas-1` with three subagents on its selected chat, made the way the live app makes them
/// (`chat::agents::Book`): a done, a failed and a running one (oldest first), the running one's tab open.
fn canvas_agents() -> Scene {
    use crate::chat::agents::{AgentHit, Book};
    use clerse_protocol::{PlanTask, Subagent, SubagentStatus, TaskStatus};
    let now = 1_000_000;
    let task = |subject: &str, status| PlanTask {
        id: subject.into(),
        subject: subject.into(),
        description: String::new(),
        active_form: None,
        status,
    };
    let agent = |id: &str, label: &str, status, calls, started_ago: i64| Subagent {
        tool_use_id: id.into(),
        task_id: None,
        node_id: None,
        description: label.into(),
        subagent_type: None,
        model: Some("claude-sonnet-5-5".into()),
        status,
        tool_call_count: calls,
        recent_tools: vec![],
        steps: vec![],
        started_at: now - started_ago,
        ended_at: (status != SubagentStatus::Running).then_some(now - started_ago + 40_000),
    };
    let mut done = agent(
        "a",
        "Survey permission call sites",
        SubagentStatus::Done,
        11,
        90_000,
    );
    done.steps = ["List call sites", "Group by tool", "Write summary"]
        .map(|t| task(t, TaskStatus::Completed))
        .to_vec();
    let mut running = agent(
        "b",
        "Draft timeout tests",
        SubagentStatus::Running,
        4,
        12_000,
    );
    running.recent_tools = vec![
        "Edit crates/clerse-daemon/src/permissions.rs".into(),
        "Grep \"timeout\" in crates/clerse-daemon".into(),
        "Read docs/spec/PROTOCOL.md".into(),
    ];
    running.steps = vec![
        task("Read existing tests", TaskStatus::Completed),
        task("Add a fake clock", TaskStatus::InProgress),
        task("Write the timeout case", TaskStatus::Pending),
        task("Run the suite", TaskStatus::Pending),
    ];
    let failed = agent(
        "c",
        "Trace the restart path",
        SubagentStatus::Failed,
        2,
        60_000,
    );
    let mut book = Book::default();
    book.replace(1, vec![done, running, failed]);
    book.hit(1, AgentHit::Bar);
    book.hit(1, AgentHit::Tab(2));
    let mut scene = canvas_1();
    if let Some(w) = scene
        .windows
        .iter_mut()
        .find(|w| Some(w.id) == scene.selected)
    {
        w.agents = book.strip(1, now);
    }
    scene
}

/// `canvas-1` with the description row on its three chats.
fn canvas_description() -> Scene {
    use crate::canvas::scene::About;
    let mut scene = canvas_1();
    let about = |text: &str, by_agent| About {
        text: text.into(),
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

/// What live mode shows before the daemon answers: no project, no windows.
fn splash() -> Scene {
    Scene {
        crumb: vec![crumb("clerse", false, true)],
        sections: vec![],
        windows: vec![],
        links: vec![],
        selected: None,
        zoom_percent: 100,
        inbox: 0,
        minimap: true,
        sample_data: false,
        focus: false,
        expanded: None,
    }
}

const MD_ASK: &str = "Make the timeout **configurable** and keep `permission.respond` working.";

const MD_REPLY: &str = "## Plan\n\nEach request gets a **deadline**; if it passes, the *daemon* writes `deny` back. See [the notes](https://example.com), and ~~drop~~ the old poller.\n\n- the `respond` call\n  - takes an optional `reason`\n- expiry after **60 s**\n\n1. read the config\n2. start the countdown\n\n- [x] daemon\n- [ ] reader\n\n```rust\nfn decide(r: &Request, now: u64) -> Decision {\n    if now > r.deadline { return Decision::Deny; } // long lines scroll inside the block\n    Decision::Wait\n}\n```\n\n> A request nobody answers is a denied request.\n\n---\n\n| Setting | Default |\n|---|---|\n| `timeout` | 60 s |\n| on expiry | deny |";

/// `canvas-1` with its main thread replaced by messages that use every Markdown construct,
/// parsed like live ones. (Streaming is in `gallery-md`; a streaming last item would make the window follow the tail.)
fn canvas_md() -> Scene {
    let mut scene = canvas_1();
    scene.links.clear();
    let main = scene.selected;
    for w in scene.windows.iter_mut().filter(|w| Some(w.id) == main) {
        w.scroll_end = false; // show the user bubble at the top
        if let Body::Thread { items, .. } = &mut w.body {
            *items = vec![
                Item::user(markdown::parse(MD_ASK, false)),
                Item::Assistant {
                    blocks: markdown::parse(MD_REPLY, false),
                    attachments: vec![],
                    streaming: false,
                },
            ];
        }
    }
    scene
}

/// P15 / M8 / M72: a chat after `/clear` — empty welcome state ("What are we working on?"),
/// title reset to "New chat", and its former branch detached ("forked from a cleared chat").
fn canvas_cleared() -> Scene {
    use clerse_protocol::{Call, Node, NodeContent, NodeStatus, Project, Role};
    const NOW: i64 = 1_764_200_000_000;
    let mut m = crate::state::Model::new("/w");
    m.on_connected();
    let project = Project {
        id: 1,
        path: "/w".into(),
        name: "clerse".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(serde_json::json!([project])));
    let nodes = vec![
        Node {
            id: 10,
            project_id: 1,
            parent_id: None,
            role: Role::User,
            status: NodeStatus::Done,
            content: NodeContent {
                text: "Try a table keyed by tool instead of one number.".into(),
                detached_from_clear: true,
                ..Default::default()
            },
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: NOW - 4 * 60_000,
        },
        Node {
            id: 11,
            project_id: 1,
            parent_id: Some(10),
            role: Role::Assistant,
            status: NodeStatus::Done,
            content: NodeContent {
                text: "Bash 30 s, Edit and Write 120 s, the rest the default.".into(),
                ..Default::default()
            },
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: NOW - 3 * 60_000,
        },
    ];
    m.on_response(
        &Call::NodeList { project_id: 1 },
        Ok(serde_json::json!(nodes)),
    );
    let size = (440., 520.);
    let detached = crate::canvas::section::Home::new(size, true).layout(10, (560., 100.));
    let saved = clerse_protocol::CanvasLayout {
        sections: vec![detached],
        ..Default::default()
    };
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(serde_json::json!(saved)),
    );
    m.select(None);
    let ui = crate::derive::UiState {
        new_chat_size: Some(size),
        zoom_percent: 83,
        ..Default::default()
    };
    let mut scene = crate::derive::derive(&m, &ui, NOW).scene;
    // Place the cleared "New chat" beside the detached branch.
    let cleared_id = crate::derive::EMPTY_WIN;
    let cleared = Win {
        id: cleared_id,
        section: Some(crate::canvas::layout::MAIN),
        kind: WinKind::Thread,
        title: "New chat".into(),
        meta: None,
        status: TabStatus::Idle(String::new()),
        turn_time: None,
        mode: Some(clerse_protocol::PermissionMode::Auto),
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        scroll_end: true,
        picked: false,
        linked: false,
        scale: 1.,
        branch: Some("main".into()),
        chat: true,
        rect: Rect {
            x: 60.,
            y: 100.,
            w: size.0,
            h: size.1,
        },
        about: None,
        agents: None,
        body: Body::Thread {
            items: vec![],
            composer: Composer::Full {
                branch: "main".into(),
                placeholder: "How can I help you today?".into(),
                mode: "normal".into(),
                context_tokens: String::new(),
                context_fill: 0.,
                context_rows: vec![],
                model: "Opus 5.5".into(),
            },
        },
    };
    for w in &mut scene.windows {
        if w.id == 10 {
            w.title = "Branch".into();
            w.status = TabStatus::Idle(String::new());
        }
    }
    scene.windows.insert(0, cleared);
    scene.selected = Some(cleared_id);
    scene.crumb = vec![
        Crumb {
            text: "clerse".into(),
            mono: false,
            current: false,
        },
        Crumb {
            text: "New chat".into(),
            mono: false,
            current: true,
        },
        Crumb {
            text: "main".into(),
            mono: true,
            current: false,
        },
    ];
    scene
}

/// L3b fixture: hidden reply (item 1), edited reply (item 3), denied-with-reply tool row (item 4),
/// answered question row (item 5), and a Bash permission card (item 6) with the reason box open.
fn canvas_l3b() -> Scene {
    let mut s = canvas_1();
    s.links.clear();
    let main = s.selected;
    if let Some(w) = s.windows.iter_mut().find(|w| Some(w.id) == main)
        && let Body::Thread { items, .. } = &mut w.body
    {
        *items = vec![
            Item::User {
                blocks: crate::markdown::parse(
                    "Check why the permission timeout test flaked.",
                    false,
                ),
                attempts: None,
            },
            Item::Assistant {
                blocks: crate::markdown::parse("This reply is collapsed to a 2 px line.", false),
                attachments: vec![],
                streaming: false,
            },
            Item::User {
                blocks: crate::markdown::parse("Summarize the fix in one sentence.", false),
                attempts: None,
            },
            Item::Assistant {
                blocks: crate::markdown::parse(
                    "Pin the fake clock before spawning the timeout task so the 10 s countdown is deterministic.",
                    false,
                ),
                attachments: vec![],
                streaming: false,
            },
            Item::Tool(ToolRow {
                verb: "$".into(),
                target: "grep -rn timeout crates/".into(),
                stat: Some("denied with a reply\nyou: \u{201c}use rg instead\u{201d}".into()),
                time: None,
                state: ToolState::Failed,
                index: 0,
                opens: false,
                also: None,
            }),
            Item::Tool(ToolRow {
                verb: "You chose:".into(),
                target: "Update the test".into(),
                stat: None,
                time: None,
                state: ToolState::Done,
                index: 1,
                opens: false,
                also: None,
            }),
            Item::Permission(PermissionCard {
                title: "Claude wants to run".into(),
                command: "rm -rf target/tmp-shots".into(),
                seconds_left: 9,
                preview: vec![],
                preview_more: 0,
                options: vec![
                    PermOption {
                        key: "y".into(),
                        label: "Allow once".into(),
                        primary: true,
                    },
                    PermOption {
                        key: "r".into(),
                        label: "Deny and tell Claude why".into(),
                        primary: false,
                    },
                ],
            }),
        ];
    }
    s
}

/// C18: the main chat of canvas-1 whose last message was retried twice; the 2nd of its 3 attempts
/// is shown, and its answer ran tools (the pill carries "ran tools").
fn canvas_attempts(docked: bool) -> Scene {
    let mut scene = canvas_1();
    scene.links.clear();
    scene.minimap = false;
    let main = scene.selected;
    for w in scene.windows.iter_mut().filter(|w| Some(w.id) == main) {
        w.scroll_end = true;
        if let Body::Thread { items, .. } = &mut w.body {
            *items = vec![
                user("Make the permission timeout a setting"),
                asst(
                    vec![s("Done: a clamped timeout field in PermissionSettings")],
                    vec![],
                ),
                Item::User {
                    blocks: paragraph(vec![s("Should Bash get a different timeout from Edit?")]),
                    attempts: Some(clerse_theme::components::Attempts {
                        index: 1,
                        count: 3,
                        ran_tools: true,
                        branch: docked,
                    }),
                },
                asst(
                    vec![s("Probably: I checked how long each tool usually takes")],
                    vec![],
                ),
                edit_group(false, false),
                asst(
                    vec![s(
                        "Bash gets 30 s, Edit 120 s; anything unlisted keeps the default",
                    )],
                    vec![],
                ),
            ];
        }
    }
    scene
}

/// Dev fixture: the main chat of canvas-1 holding the turn endings and the edit/plan lines of run 4.
fn canvas_turns() -> Scene {
    let mut scene = canvas_1();
    scene.links.clear();
    let main = scene.selected;
    for w in scene.windows.iter_mut().filter(|w| Some(w.id) == main) {
        w.scroll_end = true;
        if let Body::Thread { items, .. } = &mut w.body {
            *items = vec![
                user("Rewrite the retry loop"),
                asst(vec![s("Starting with the loop, then the tests")], vec![]),
                Item::Stopped(Some("12s".into())),
                user("Try again"),
                Item::Failed("claude exited with status 1".into()),
                user("Now the settings"),
                asst(vec![s("Editing the settings and the loop")], vec![]),
                edit_group(false, false),
                edit_group(true, true),
                Item::Tool(crate::canvas::scene::ToolRow {
                    verb: "Edit".into(),
                    target: "src/store.rs".into(),
                    stat: Some("rejected".into()),
                    time: None,
                    state: crate::canvas::scene::ToolState::Failed,
                    index: 2,
                    opens: false,
                    also: None,
                }),
                edit_card(),
            ];
        }
    }
    scene
}

/// Dev fixture: the Changes window of canvas-1 as one edit's unified diff.
fn canvas_diff(banner: Option<&str>) -> Scene {
    let mut scene = canvas_1();
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.body = Body::Unified {
            path: "crates/clerse-daemon/src/settings.rs".into(),
            rows: crate::derive::unified(
                "pub struct PermissionSettings {\n    pub enabled: bool,\n}",
                "pub struct PermissionSettings {\n    pub enabled: bool,\n    /// Seconds before denying.\n    pub timeout: u64,\n}",
            ),
            banner: banner.map(Into::into),
            new_file: false,
            hunks: 1,
        };
    }
    scene
}

/// Dev fixture: an image View (a PNG from `artifact/`) where the changes window is.
fn canvas_image() -> Scene {
    let mut scene = canvas_1();
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.title = "View".into();
        w.meta = Some("1".into());
        w.kind = WinKind::File;
        w.status = TabStatus::None;
        w.rect.h = 300.;
        w.body = Body::Image {
            name: "ref-t3code.png".into(),
            media_type: "image/png".into(),
            bytes: include_bytes!("../../../../artifact/ref-t3code.png")
                .as_slice()
                .into(),
        };
    }
    scene
}

/// Dev fixture: `canvas-1`'s changes window as a new file's diff, with a Rust file card and an empty
/// image card beside it (every card 480 px wide, the narrowest that is still side by side).
fn canvas_cards() -> Scene {
    let mut scene = canvas_diff(None);
    let Some(first) = scene.windows.iter().position(|w| w.kind == WinKind::Diff) else {
        return scene;
    };
    let diff = scene.windows[first].clone();
    let next = scene.windows.iter().map(|w| w.id).max().unwrap_or(0) + 1;
    let rust = "//! Deadlines per tool.\n\nuse std::time::Duration;\n\n#[derive(Debug, Clone)]\npub struct PermissionSettings {\n    pub enabled: bool,\n    /// Seconds before denying.\n    pub timeout: u64,\n}\n\nimpl PermissionSettings {\n    pub fn deadline(&self, tool: &str) -> Duration {\n        let secs = if tool == \"Bash\" { 120 } else { self.timeout };\n        Duration::from_secs(secs.clamp(10, 120))\n    }\n}\n";
    let mut file = Win {
        id: next,
        title: "settings.rs".into(),
        kind: WinKind::File,
        picked: false,
        body: Body::Code {
            lines: rust.lines().map(Into::into).collect(),
            lang: crate::canvas::scene::CodeLang::Rust,
            first: 1,
            footer: None,
        },
        ..diff.clone()
    };
    let mut empty = Win {
        id: next + 1,
        title: "image".into(),
        kind: WinKind::File,
        picked: false,
        body: Body::Blank {
            want: crate::canvas::scene::Want::Image,
        },
        ..diff.clone()
    };
    if let Body::Unified {
        new_file, hunks, ..
    } = &mut scene.windows[first].body
    {
        (*new_file, *hunks) = (true, 2);
    }
    // Only the cards, loose and side by side (480 px wide: the narrowest a diff is still side by side).
    let mut diff = scene.windows.swap_remove(first);
    scene.windows.clear();
    scene.links.clear();
    for (i, w) in [&mut diff, &mut file, &mut empty].into_iter().enumerate() {
        w.section = None;
        w.meta = None;
        w.rect.w = 480.;
        w.rect.h = 380.;
        w.rect.x = 100. + i as f32 * 500.;
        w.rect.y = 120.;
    }
    scene.selected = Some(diff.id);
    scene.windows.extend([diff, file, empty]);
    scene
}

/// Dev fixture: a note View (text, the caret in it: main.rs focuses it) where the changes window is.
fn canvas_note() -> Scene {
    let mut scene = canvas_1();
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.section = None;
        w.title = "Retry idea".into();
        w.meta = None;
        w.kind = WinKind::Note;
        w.body = Body::Note {
            text: "Retry idea\nBack off 200 ms, then double it up to 5 s.\nCheck the permission bridge first. Then wrap a long line to see it wrap".into(),
        };
    }
    scene
}

/// C6: `canvas-1` with its chat 100 px narrower and 150 px shorter, the size a corner drag of
/// (-100, -150) canvas px saves (`canvas::resize`); the scene draws a stored w / h as its rect.
fn canvas_resized() -> Scene {
    let mut scene = canvas_1();
    let main = scene.selected;
    for w in scene.windows.iter_mut().filter(|w| Some(w.id) == main) {
        w.rect.w -= 100.;
        w.rect.h -= 150.;
    }
    scene
}

/// C8: `canvas-1` with its chat 100 px right and 80 px down, the spot a head drag of
/// (+100, +80) canvas px saves (`canvas::drag`); the scene draws a stored x / y as its rect.
/// Only the chat moves (C9 carries its section); its branch lines follow it.
fn canvas_moved() -> Scene {
    let mut scene = canvas_1();
    let main = scene.selected;
    for w in scene.windows.iter_mut().filter(|w| Some(w.id) == main) {
        w.rect.x += 100.;
        w.rect.y += 80.;
    }
    scene
}

/// C9 / C30: a chat drawn by `derive` as the app draws it: two turns, a branch from its first
/// reply and a note View made at its last reply, tiled in the chat's section; chats made 440 x 300.
/// `drag` = the section dragged by its title that far (canvas px) and still held: the layout the
/// hold puts on (`UiState::section_hold`), which derive draws.
fn canvas_section(drag: Option<(f32, f32)>) -> Scene {
    use clerse_protocol::{
        Call, Event, Node, NodeContent, NodeStatus, Project, Role, View, ViewItem, ViewKind,
        ViewState,
    };
    const NOW: i64 = 1_764_200_000_000;
    let node = |id, parent_id, role, text: &str| Node {
        id,
        project_id: 1,
        parent_id,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            ..Default::default()
        },
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: NOW - 4 * 60_000,
    };
    let nodes = vec![
        node(
            1,
            None,
            Role::User,
            "Show permission requests on the canvas.",
        ),
        node(
            2,
            Some(1),
            Role::Assistant,
            "Requests now appear as an inline card.",
        ),
        node(3, Some(2), Role::User, "Time them out after 60 seconds."),
        node(
            4,
            Some(3),
            Role::Assistant,
            "Done: a timeout field, clamped.",
        ),
        node(5, Some(2), Role::User, "Try a table keyed by tool instead."),
        node(
            6,
            Some(5),
            Role::Assistant,
            "Bash 30 s, Edit 120 s, the rest the default.",
        ),
    ];
    let mut m = crate::state::Model::new("/w");
    m.on_connected();
    let project = Project {
        id: 1,
        path: "/w".into(),
        name: "clerse".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(serde_json::json!([project])));
    m.on_response(
        &Call::NodeList { project_id: 1 },
        Ok(serde_json::json!(nodes)),
    );
    m.apply(Event::ViewUpdated {
        view: View {
            id: 1,
            project_id: 1,
            node_id: Some(4),
            linked_id: None,
            state: ViewState::Open,
            item: ViewItem {
                kind: ViewKind::Note,
                title: "Retry idea".into(),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: Some("Deny on restart rather than replay.".into()),
                media_type: None,
                data: None,
            },
            place: None,
            created_at: 0,
            updated_at: 0,
        },
    });
    let mut ui = crate::derive::UiState {
        new_chat_size: Some((440., 300.)),
        zoom_percent: 100,
        ..Default::default()
    };
    if let Some((dx, dy)) = drag {
        let d = crate::derive::derive(&m, &ui, NOW);
        let s = &d.sections[0].layout;
        ui.section_hold = Some(clerse_protocol::SectionLayout {
            x: s.x + f64::from(dx),
            y: s.y + f64::from(dy),
            ..s.clone()
        });
    }
    crate::derive::derive(&m, &ui, NOW).scene
}

/// C10 / C31: two derived chats (each with a note View, sized 440 x 260 so both sections fit a
/// shot at zoom 1), before and after dropping chat 1's section onto chat 2's through the real
/// drop path (`canvas::drag::arrange`: the dropped section stays, the other yields 80 px clear).
fn canvas_push(drop_delta: Option<(f32, f32)>) -> Scene {
    use clerse_protocol::{
        Call, Event, Node, NodeContent, NodeStatus, Project, Role, View, ViewItem, ViewKind,
        ViewState,
    };
    const NOW: i64 = 1_764_200_000_000;
    let node = |id, parent_id, role, text: &str| Node {
        id,
        project_id: 1,
        parent_id,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            ..Default::default()
        },
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: NOW - 4 * 60_000,
    };
    let nodes = vec![
        node(1, None, Role::User, "Fix the retry timeout."),
        node(2, Some(1), Role::Assistant, "Timeout clamped to 60 s."),
        node(3, None, Role::User, "Add section push-down."),
        node(
            4,
            Some(3),
            Role::Assistant,
            "Overlapping chats now yield 80 px clear.",
        ),
    ];
    let mut m = crate::state::Model::new("/w");
    m.on_connected();
    let project = Project {
        id: 1,
        path: "/w".into(),
        name: "clerse".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(serde_json::json!([project])));
    m.on_response(
        &Call::NodeList { project_id: 1 },
        Ok(serde_json::json!(nodes)),
    );
    for (id, node_id, title, text) in [
        (1, 2, "Retry notes", "Back off 200 ms, cap at 5 s."),
        (2, 4, "Push notes", "Keep GAP = 80 px between sections."),
    ] {
        m.apply(Event::ViewUpdated {
            view: View {
                id,
                project_id: 1,
                node_id: Some(node_id),
                linked_id: None,
                state: ViewState::Open,
                item: ViewItem {
                    kind: ViewKind::Note,
                    title: title.into(),
                    node_id: None,
                    tool_use_id: None,
                    path: None,
                    text: Some(text.into()),
                    media_type: None,
                    data: None,
                },
                place: None,
                created_at: 0,
                updated_at: 0,
            },
        });
    }
    let ui = crate::derive::UiState {
        new_chat_size: Some((440., 260.)),
        zoom_percent: 100,
        ..Default::default()
    };
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(serde_json::json!(clerse_protocol::CanvasLayout::default())),
    );
    if let Some((dx, dy)) = drop_delta {
        let d = crate::derive::derive(&m, &ui, NOW);
        let s = &d.sections[0];
        let moved = clerse_protocol::SectionLayout {
            x: s.layout.x + f64::from(dx),
            y: s.layout.y + f64::from(dy),
            ..s.layout.clone()
        };
        let mover = crate::canvas::relax::Mover {
            section: s.id,
            dir: Some(crate::canvas::relax::dir_of(dx, dy)),
        };
        let was = &s.layout;
        let _ =
            crate::canvas::drag::arrange(&mut m, &d.sections, was, moved, mover, "move section");
    }
    crate::derive::derive(&m, &ui, NOW).scene
}

/// C21-C25: a derived chat with two branches from its first reply and two note Views made at its
/// last reply: one section, the chat a whole column, then the branches and the Views window in a
/// row. Its saved section stands at (-360, 100), so the whole of it shows in a 2600 x 1200 shot at
/// zoom 1.
/// The states `canvas_tiles` shows its section in.
#[derive(Clone, Copy, PartialEq)]
enum Tiles {
    Plain,
    Waiting,
    Folded,
    Drag,
    Chat,
    Views,
}

fn canvas_tiles(variant: Tiles) -> Scene {
    use clerse_protocol::{
        Call, Event, Node, NodeContent, NodeStatus, Project, Role, View, ViewItem, ViewKind,
        ViewState,
    };
    const NOW: i64 = 1_764_200_000_000;
    let node = |id, parent_id, role, text: &str| Node {
        id,
        project_id: 1,
        parent_id,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            ..Default::default()
        },
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: NOW - 4 * 60_000,
    };
    let nodes = vec![
        node(
            1,
            None,
            Role::User,
            "Make the permission timeout a setting.",
        ),
        node(
            2,
            Some(1),
            Role::Assistant,
            "A timeout field in PermissionSettings, clamped to a sane range.",
        ),
        node(3, Some(2), Role::User, "Deny when the timer fires."),
        node(
            4,
            Some(3),
            Role::Assistant,
            "Done: the daemon denies on timeout.",
        ),
        node(5, Some(2), Role::User, "Try a table keyed by tool instead."),
        node(
            6,
            Some(5),
            Role::Assistant,
            "Bash 30 s, Edit 120 s, the rest the default.",
        ),
        node(
            7,
            Some(2),
            Role::User,
            "What happens to a request on restart?",
        ),
        node(
            8,
            Some(7),
            Role::Assistant,
            "It is lost: I would deny on restart.",
        ),
    ];
    let mut m = crate::state::Model::new("/w");
    m.on_connected();
    let project = Project {
        id: 1,
        path: "/w".into(),
        name: "clerse".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(serde_json::json!([project])));
    m.on_response(
        &Call::NodeList { project_id: 1 },
        Ok(serde_json::json!(nodes)),
    );
    let size = (440., 520.);
    let mut first = crate::canvas::section::Home::new(size, true).layout(1, (-360., 100.));
    first.folded = variant == Tiles::Folded;
    // The part a shot is about on screen: the right end (the chat's landing box) or the left
    // (the waiting section's tab and dot). Folded fits in full at 62% zoom.
    first.x += match variant {
        Tiles::Chat | Tiles::Views => -400.,
        Tiles::Waiting => 120.,
        Tiles::Folded => 420.,
        _ => 0.,
    };
    let saved = clerse_protocol::CanvasLayout {
        sections: vec![first],
        ..Default::default()
    };
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(serde_json::json!(saved)),
    );
    m.select(Some(4));
    for (id, title, text) in [
        (1, "Retry idea", "Deny on restart rather than replay."),
        (2, "cargo test", "test result: ok. 12 passed; 0 failed"),
    ] {
        m.apply(Event::ViewUpdated {
            view: View {
                id,
                project_id: 1,
                node_id: Some(4),
                linked_id: None,
                state: ViewState::Open,
                item: ViewItem {
                    kind: ViewKind::Note,
                    title: title.into(),
                    node_id: None,
                    tool_use_id: None,
                    path: None,
                    text: Some(text.into()),
                    media_type: None,
                    data: None,
                },
                place: None,
                created_at: 0,
                updated_at: 0,
            },
        });
    }
    if variant == Tiles::Waiting {
        m.apply(Event::ControlRequest(clerse_protocol::PermissionRequest {
            request_id: "r1".into(),
            project_id: 1,
            node_id: 8,
            tool_name: "Bash".into(),
            input: serde_json::json!({"command": "cargo test"}),
            description: None,
            decision_reason: None,
            requested_at: None,
            deadline_ms: 0,
            tool_use_id: None,
            mode: Default::default(),
        }));
    }
    let mut ui = crate::derive::UiState {
        new_chat_size: Some(size),
        zoom_percent: 100,
        ..Default::default()
    };
    // Held mid-drag, the pointer where the release would land it (as `canvas::drag` holds it).
    let d = crate::derive::derive(&m, &ui, NOW);
    let s = &d.sections[0];
    let solved = crate::canvas::section::solve(&s.layout, &s.open);
    use crate::canvas::section::{Held, SectionDrop};
    ui.section_drop = match variant {
        Tiles::Drag => {
            let t = clerse_protocol::SectionTile::Branch(7);
            let (chat, own) = (solved.chat, solved.tile(t).expect("branch 7 is a tile"));
            let at = (chat.x + 60., chat.y + chat.h / 2.);
            let (_, mark) = crate::canvas::section::tile_drop(s, t, at).expect("a move");
            let by = (at.0 - own.x - 120., at.1 - own.y - 20.);
            Some(SectionDrop {
                root: 1,
                held: Held::Tile(7, by),
                mark: Some(mark),
            })
        }
        Tiles::Views => {
            let at = (solved.chat.x + 60., solved.chat.y + solved.chat.h / 2.);
            let t = clerse_protocol::SectionTile::Views;
            let (_, mark) = crate::canvas::section::tile_drop(s, t, at).expect("a move");
            Some(SectionDrop {
                root: 1,
                held: Held::Views,
                mark: Some(mark),
            })
        }
        Tiles::Chat => {
            let f = s.frame();
            let at = (f.x + f.w - 200., f.y + 300.);
            let (_, mark) = crate::canvas::section::chat_drop(s, at).expect("a flip");
            Some(SectionDrop {
                root: 1,
                held: Held::Chat,
                mark: Some(mark),
            })
        }
        _ => None,
    };
    crate::derive::derive(&m, &ui, NOW).scene
}

/// Dev fixture: the changes window folded to its tab.
fn canvas_viewer_min() -> Scene {
    let mut scene = canvas_diff(None);
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.folded = true;
        w.body = Body::Empty;
        (w.rect.w, w.rect.h) = (
            clerse_theme::tokens::MIN_VIEW_W,
            clerse_theme::tokens::FOLD_TAB,
        );
    }
    scene
}

/// Dev fixture: Claude's task list as a card in the main chat (a done, a running, a todo step).
fn canvas_plan() -> Scene {
    use crate::canvas::scene::{PlanState as P, PlanStep};
    let step = |t: &str, state| PlanStep {
        text: t.into(),
        state,
    };
    let mut scene = canvas_1();
    scene.links.clear();
    let main = scene.selected;
    for w in scene.windows.iter_mut().filter(|w| Some(w.id) == main) {
        w.scroll_end = false;
        if let Body::Thread { items, .. } = &mut w.body {
            *items = vec![
                user("Add per-tool timeouts"),
                asst(vec![s("Here is the plan.")], vec![]),
                match tool_group() {
                    Item::ToolGroup(g) => {
                        Item::ToolGroup(crate::canvas::scene::ToolGroup { open: false, ..g })
                    }
                    it => it,
                },
                Item::ToolsFolded(3),
                Item::Plan(vec![
                    step("Read the permission settings", P::Done),
                    step("Add a per_tool map to PermissionSettings", P::Done),
                    step("Look up the deadline by tool name", P::Doing),
                    step("Clamp each value to 10-120 s", P::Todo),
                    step("Cover it with a test", P::Todo),
                ]),
            ];
        }
    }
    scene
}

/// C25u: a chat with a pinned Progress View (3 plan steps in Done / Doing / Todo + 2 own items,
/// one ticked; tab title `progress 2/5`, chat shows the quiet Progress note instead of the card).
fn canvas_progress() -> Scene {
    use crate::canvas::scene::{PlanState as P, PlanStep};
    let step = |t: &str, state| PlanStep {
        text: t.into(),
        state,
    };
    let mut scene = canvas_1();
    let main = scene.selected;
    for w in scene.windows.iter_mut().filter(|w| Some(w.id) == main) {
        w.scroll_end = false;
        if let Body::Thread { items, .. } = &mut w.body {
            *items = vec![
                user("Add per-tool timeouts"),
                asst(vec![s("Here is the plan.")], vec![]),
                Item::PlanNote { done: 1, total: 3 },
            ];
        }
    }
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

/// The approval card of an edit: its change as a few rows.
fn edit_card() -> Item {
    let Item::Permission(mut p) = perm_card() else {
        unreachable!()
    };
    p.title = "Claude wants to edit".into();
    p.command = "src/settings.rs".into();
    p.preview = crate::derive::unified(
        "pub timeout: u64,",
        "/// Seconds before denying.\npub timeout: u64,\npub per_tool: HashMap<String, u64>,",
    );
    Item::Permission(p)
}

/// A fold of file edits: closed "Edited 2 files +34 −6", or one still running.
fn edit_group(running: bool, open: bool) -> Item {
    use crate::canvas::scene::{ToolRow, ToolState};
    let row = |verb: &str, target: &str, stat: &str, index, state| ToolRow {
        verb: verb.into(),
        target: target.into(),
        stat: Some(stat.into()),
        time: None,
        state,
        index,
        opens: false,
        also: None,
    };
    let last = if running {
        ToolState::Running
    } else {
        ToolState::Done
    };
    Item::ToolGroup(crate::canvas::scene::ToolGroup {
        lead: if running { "Editing" } else { "Edited 2 files" }.into(),
        rest: if running {
            "settings.rs".into()
        } else {
            String::new()
        },
        stat: Some("+34 \u{2212}6".into()),
        state: last,
        rows: vec![
            row("Edit", "src/loop.rs", "+12 \u{2212}6", 0, ToolState::Done),
            row("Write", "src/settings.rs", "+22", 1, last),
        ],
        open,
        warn: None,
    })
}

/// Each thread's branch name, from what its composer shows in the mockups: the full composer's
/// branch tab ("main"), or the compact box's "Reply on <branch>".
fn name_branches(windows: &mut [Win]) {
    for w in windows {
        let Body::Thread { composer, .. } = &w.body else {
            continue;
        };
        w.branch = match composer {
            Composer::Full { branch, .. } => Some(branch.clone()),
            Composer::Compact { placeholder } => {
                placeholder.strip_prefix("Reply on ").map(str::to_owned)
            }
        };
    }
}

pub(crate) fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn s(text: &str) -> Span {
    Span::plain(text)
}

fn c(text: &str) -> Span {
    Span::plain(text).code()
}

fn user(t: &str) -> Item {
    Item::user(paragraph(vec![s(t)]))
}

fn asst(spans: Vec<Span>, attachments: Vec<Attachment>) -> Item {
    Item::Assistant {
        blocks: paragraph(spans),
        attachments,
        streaming: false,
    }
}

fn att(kind: WinKind, opens: Option<WinId>, active: bool) -> Attachment {
    Attachment {
        kind,
        opens,
        active,
    }
}

fn compact(p: &str) -> Composer {
    Composer::Compact {
        placeholder: p.into(),
    }
}

/// The mockups give a tab a word and a dot; the scene wants a typed status for chats and a
/// plain word for everything else. Returns (meta, status). A chat whose mockup tab has a dot
/// but no word (board cards, the front tab of the canvas-2 stack, Ideas) gets no status: its
/// tab has no room for one, and a board card says it in its footer.
fn tab(kind: WinKind, meta: Option<&str>, dot: Dot) -> (Option<String>, TabStatus) {
    if kind != WinKind::Thread {
        return (meta.map(Into::into), TabStatus::None);
    }
    let status = match (dot, meta.filter(|m| !m.is_empty())) {
        (Dot::Waiting, _) => TabStatus::Waiting,
        (_, None) => TabStatus::None,
        (Dot::Running, Some("writing")) => TabStatus::Writing,
        (Dot::Running, Some(_)) => TabStatus::Running,
        (_, Some(m)) => TabStatus::Idle(m.into()),
    };
    (None, status)
}

fn folded(
    id: WinId,
    section: SectionId,
    kind: WinKind,
    title: &str,
    meta: &str,
    dot: Dot,
    rect: Rect,
) -> Win {
    let (meta, status) = tab(kind, Some(meta), dot);
    Win {
        about: None,
        agents: None,
        id,
        section: Some(section),
        kind,
        title: title.into(),
        meta,
        status,
        turn_time: None,
        mode: None,
        folded: true,
        stack: None,
        dimmed: false,
        clay: false,
        scroll_end: false,
        picked: false,
        linked: false,
        scale: 1.0,
        branch: None,
        chat: false,
        rect,
        body: Body::Empty,
    }
}

fn dl(number: u32, text: &str, kind: DiffKind) -> DiffLine {
    DiffLine {
        new_number: None,
        number,
        text: text.into(),
        kind,
    }
}

pub(crate) fn perm_card() -> Item {
    let opt = |key: &str, label: &str, primary| PermOption {
        key: key.into(),
        label: label.into(),
        primary,
    };
    Item::Permission(PermissionCard {
        title: "Claude wants to run".into(),
        command: "cargo clippy -p clerse-daemon -- -D warnings".into(),
        seconds_left: 41,
        // The mockups show keys 1/2/3; the product keys are y / a / n (spec wins).
        options: vec![
            opt("y", "Allow once", true),
            opt("a", "Always allow clippy", false),
            opt("n", "Deny", false),
            opt("d", "Defer", false),
        ],
        preview: vec![],
        preview_more: 0,
    })
}

pub(crate) fn main_composer() -> Composer {
    Composer::Full {
        branch: "main".into(),
        placeholder: "Reply, or press / for commands".into(),
        mode: "normal".into(),
        context_tokens: "11.8k".into(),
        context_fill: 0.1,
        context_rows: vec![("Context".into(), "11.8k".into())],
        model: "Opus 5.5".into(),
    }
}

/// The main thread of canvases 2–5. `turn2` = margin icons on the second reply;
/// `tail` = the rest of the thread (settings reply and the permission card).
pub(crate) fn main_items(turn2: Vec<Attachment>, tail: bool) -> Vec<Item> {
    let mut v = vec![
        user("Show permission requests on the canvas instead of denying them in headless mode."),
        asst(
            vec![
                s(
                    "Requests now appear as an inline card with the command, a countdown and three choices. Answers go back to Claude through ",
                ),
                c("permission.respond"),
                s("."),
            ],
            vec![],
        ),
        user("Requests from Claude should time out after 60 seconds and be denied automatically."),
        asst(
            vec![s(
                "Each pending request now gets a deadline. If you haven't answered when it passes, the daemon writes a deny back to Claude and the turn carries on.",
            )],
            turn2,
        ),
    ];
    if tail {
        v.extend([
            user("Make the timeout configurable, up to 120 seconds."),
            asst(
                vec![
                    s("Added "),
                    c("permission.timeout"),
                    s(" to settings, clamped to 10–120 s. I'd like to run clippy before finishing."),
                ],
                vec![att(WinKind::Diff, None, false)],
            ),
            perm_card(),
        ]);
    }
    v
}

fn closed_icons() -> Vec<Attachment> {
    vec![
        att(WinKind::File, None, false),
        att(WinKind::Diff, None, false),
        att(WinKind::Terminal, None, false),
    ]
}

/// A window with the common defaults: unfolded, not stacked, not dimmed.
#[allow(clippy::too_many_arguments)]
fn win(
    id: WinId,
    section: SectionId,
    kind: WinKind,
    title: &str,
    meta: Option<&str>,
    dot: Dot,
    rect: Rect,
    body: Body,
) -> Win {
    let (meta, status) = tab(kind, meta, dot);
    Win {
        about: None,
        agents: None,
        id,
        section: Some(section),
        kind,
        title: title.into(),
        meta,
        status,
        turn_time: None,
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        scroll_end: false,
        picked: false,
        linked: false,
        scale: 1.0,
        branch: None,
        chat: false,
        rect,
        body,
    }
}

fn thread(items: Vec<Item>, composer: Composer) -> Body {
    Body::Thread { items, composer }
}

fn tool(verb: &str, target: &str, stat: Option<&str>) -> Item {
    Item::Tool(crate::canvas::scene::ToolRow {
        verb: verb.into(),
        target: target.into(),
        stat: stat.map(Into::into),
        time: None,
        state: crate::canvas::scene::ToolState::Done,
        index: 0,
        opens: false,
        also: None,
    })
}

/// "Read 2 files · 1 search": a folded run of reads, as under a reply that looked around first.
fn tool_group() -> Item {
    let row = |verb: &str, target: &str, index| crate::canvas::scene::ToolRow {
        verb: verb.into(),
        target: target.into(),
        stat: None,
        time: Some("0.2s".into()),
        state: crate::canvas::scene::ToolState::Done,
        index,
        opens: false,
        also: None,
    };
    Item::ToolGroup(crate::canvas::scene::ToolGroup {
        lead: "Read 2 files".into(),
        rest: "\u{b7} 1 search".into(),
        stat: None,
        state: crate::canvas::scene::ToolState::Done,
        rows: vec![
            row("Read", "src/permissions.rs", 0),
            row("Search", "per_tool", 1),
            row("Read", "src/settings.rs", 2),
        ],
        open: false,
        warn: None,
    })
}

fn streaming(spans: Vec<Span>) -> Item {
    Item::Assistant {
        blocks: paragraph(spans),
        attachments: vec![],
        streaming: true,
    }
}

/// The "Per-tool timeouts" branch thread. `ask` = its opening user message (scrolled out in 1/4).
fn per_tool_items(ask: bool) -> Vec<Item> {
    let mut v = vec![];
    if ask {
        v.push(user("What if Bash got 30 s and file edits got 120 s?"));
    }
    v.extend([
        asst(
            vec![s(
                "control_request already carries the tool name, so each pending entry can look up its own deadline. I'd keep one default and let a few tools override it.",
            )],
            vec![],
        ),
        // A reply looks around first, then edits (a node's tools come after its text).
        tool_group(),
        tool("Edit", "src/settings.rs", Some("+22 −4")),
        streaming(vec![
            s("Adding a "),
            c("per_tool"),
            s(" map to PermissionSettings. A tool that isn't listed falls back to the default"),
        ]),
    ]);
    v
}

fn survive_items(long: bool) -> Vec<Item> {
    let mut v = vec![];
    if long {
        v.extend([
            user("Can pending requests survive a daemon restart?"),
            asst(
                vec![s(
                    "Only if they're persisted. Claude's process exits with the daemon, so the turn would also have to be resumed once the daemon is back.",
                )],
                vec![],
            ),
        ]);
    }
    v.extend([
        user("Is that worth doing for v0?"),
        asst(
            vec![s(
                "Probably not. Restarts mid-request are rare and a denied request is easy to retry. I'd note it as a known limitation.",
            )],
            vec![],
        ),
    ]);
    v
}

fn sec(id: SectionId, label: &str, count: Option<u32>, rect: Rect) -> Section {
    Section {
        id,
        label: label.into(),
        count,
        detail: None,
        dot: Dot::None,
        label_inset: 0.0,
        rect,
        tiled: None,
    }
}

fn crumb(text: &str, mono: bool, current: bool) -> Crumb {
    Crumb {
        text: text.into(),
        mono,
        current,
    }
}

pub(crate) fn crumbs(mid: &str, last: &str) -> Vec<Crumb> {
    vec![
        crumb("clerse", false, false),
        crumb(mid, false, true),
        crumb(last, true, false),
    ]
}

fn branch(from_win: WinId, from_item: usize, to_win: WinId) -> Link {
    Link {
        kind: LinkKind::Branch,
        from_win,
        from_item,
        from_attachment: None,
        to_win,
    }
}

fn attach(
    from_win: WinId,
    from_item: usize,
    from_attachment: Option<usize>,
    to_win: WinId,
) -> Link {
    Link {
        kind: LinkKind::Attachment,
        from_win,
        from_item,
        from_attachment,
        to_win,
    }
}

/// Defaults shared by every fixture; callers override what differs.
fn scene(crumb: Vec<Crumb>, sections: Vec<Section>, windows: Vec<Win>, links: Vec<Link>) -> Scene {
    Scene {
        crumb,
        sections,
        windows,
        links,
        selected: Some(1),
        zoom_percent: 72,
        inbox: 1,
        minimap: true,
        sample_data: true,
        focus: false,
        expanded: None,
    }
}

/// Folded windows from `(id, title, meta, dot)` rows stacked down a column.
fn folded_col(
    section: SectionId,
    kind: WinKind,
    x: f32,
    y: f32,
    w: f32,
    step: f32,
    rows: &[(WinId, &str, &str, Dot)],
) -> Vec<Win> {
    rows.iter()
        .enumerate()
        .map(|(i, &(id, title, meta, dot))| {
            folded(
                id,
                section,
                kind,
                title,
                meta,
                dot,
                r(x, y + step * i as f32, w, 64.0),
            )
        })
        .collect()
}

mod canvas;
use canvas::*;
pub mod menu;
mod perf;
mod views;

/// C13: a derived chat (the artifact's Prefilled "Permission timeouts") with two sibling
/// branches off its replies and a sub-branch off the first branch, placed by the real derive:
/// each branch at its parent's bottom-right corner, the second sibling under the first
/// (`canvas::branches`). Windows 400 x 260 so the tree fits a 1800 x 1100 shot at zoom 1.
fn canvas_branches() -> Scene {
    use clerse_protocol::{Call, Node, NodeContent, NodeStatus, Project, Role};
    const NOW: i64 = 1_764_200_000_000;
    let node = |id, parent_id, role, text: &str| Node {
        id,
        project_id: 1,
        parent_id,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            ..Default::default()
        },
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: NOW - 4 * 60_000,
    };
    let nodes = vec![
        node(
            1,
            None,
            Role::User,
            "Make the permission timeout a setting.",
        ),
        node(
            2,
            Some(1),
            Role::Assistant,
            "A timeout field, clamped to a sane range.",
        ),
        node(
            3,
            Some(2),
            Role::User,
            "Should Bash get a different timeout?",
        ),
        node(
            4,
            Some(3),
            Role::Assistant,
            "Probably: a command is judged in seconds.",
        ),
        node(5, Some(2), Role::User, "Try a table keyed by tool instead."),
        node(
            6,
            Some(5),
            Role::Assistant,
            "Bash 30 s, Edit 120 s, the rest the default.",
        ),
        node(
            7,
            Some(4),
            Role::User,
            "What happens to a pending request on restart?",
        ),
        node(
            8,
            Some(7),
            Role::Assistant,
            "It is lost: I would deny on restart.",
        ),
        node(9, Some(6), Role::User, "And WebFetch?"),
        node(10, Some(9), Role::Assistant, "45 s, like a slow page."),
    ];
    let mut m = crate::state::Model::new("/w");
    m.on_connected();
    let project = Project {
        id: 1,
        path: "/w".into(),
        name: "clerse".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(serde_json::json!([project])));
    m.on_response(
        &Call::NodeList { project_id: 1 },
        Ok(serde_json::json!(nodes)),
    );
    let ui = crate::derive::UiState {
        new_chat_size: Some((400., 260.)),
        zoom_percent: 100,
        // 7 and 9 continue their parent's thread unless they are fork heads (`b`).
        fork_heads: [7, 9].into(),
        ..Default::default()
    };
    crate::derive::derive(&m, &ui, NOW).scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_1_is_valid() {
        let s = load("canvas-1").unwrap();
        assert_eq!(s.validate(), Ok(()));
        assert_eq!(s.windows.len(), 10);
    }

    #[test]
    fn canvases_2_to_5_have_their_windows_and_links() {
        for (n, w, l) in [
            ("canvas-2", 14, 2),
            ("canvas-3", 10, 0),
            ("canvas-4", 6, 5),
            ("canvas-5", 9, 2),
        ] {
            let s = load(n).expect(n);
            assert_eq!(s.validate(), Ok(()), "{n}");
            assert_eq!((s.windows.len(), s.links.len()), (w, l), "{n}");
        }
        assert_eq!(names().len(), 5);
    }

    /// R-F2e: each canvas's main thread is a chat (`Win::chat`), so it goes full screen as
    /// canvas-1's do.
    #[test]
    fn each_canvas_main_thread_is_a_chat() {
        for n in ["canvas-1", "canvas-2", "canvas-3", "canvas-4", "canvas-5"] {
            let s = load(n).expect(n);
            let main = (s.windows.iter())
                .find(|w| w.id == 1 && w.kind == WinKind::Thread)
                .expect(n);
            assert!(main.chat, "{n}");
        }
    }

    #[test]
    fn stacks_and_focus_are_recorded() {
        let s = load("canvas-2").unwrap();
        assert_eq!(s.windows.iter().filter(|w| w.stack == Some(1)).count(), 3);
        let f = load("canvas-5").unwrap();
        assert!(f.focus && f.windows.iter().filter(|w| w.dimmed).count() == 8);
    }

    #[test]
    fn every_name_loads_and_validates() {
        for n in names() {
            assert_eq!(load(n).expect(n).validate(), Ok(()), "{n}");
        }
    }

    #[test]
    fn gallery_names_are_listed_and_map_to_pages() {
        assert_eq!(gallery_page("gallery"), Some(0));
        assert_eq!(gallery_page("gallery-menu"), Some(1));
        assert_eq!(gallery_page("canvas-1"), None);
        for n in ["canvas-1", "gallery", "gallery-menu"] {
            assert!(all_names().contains(&n), "{n}");
        }
    }

    #[test]
    fn canvas_md_is_valid_and_parsed() {
        let s = load("canvas-md").unwrap();
        assert_eq!(s.validate(), Ok(()));
        assert!(all_names().contains(&"canvas-md"));
        let Body::Thread { items, .. } = &s
            .windows
            .iter()
            .find(|w| Some(w.id) == s.selected)
            .unwrap()
            .body
        else {
            panic!()
        };
        let Item::Assistant { blocks, .. } = &items[1] else {
            panic!()
        };
        // heading, paragraph, 2 lists + tasks, code, quote, rule, table: every construct is a block
        assert!(blocks.len() >= 9, "{blocks:?}");
    }

    #[test]
    fn unknown_name_is_none() {
        assert!(load("nope").is_none());
    }
}
