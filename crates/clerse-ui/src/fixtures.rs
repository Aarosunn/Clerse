//! Canned scenes with the mockups' sample data, for `clerse --fixture <name>`.

use crate::markdown::{self, paragraph};
use crate::scene::*;

pub fn names() -> &'static [&'static str] {
    &["canvas-1", "canvas-2", "canvas-3", "canvas-4", "canvas-5"]
}

/// Every valid `--fixture` name: scenes plus the theme gallery pages.
pub fn all_names() -> Vec<&'static str> {
    let mut v = names().to_vec();
    v.extend(DEV);
    v.extend(READER);
    v.extend(MENU);
    v.extend(GALLERY);
    v
}

/// Dev-only canvas fixtures (not mockups): `canvas-md` shows Markdown through the real parser;
/// `splash` is the empty canvas with the launch splash over it (main.rs turns the splash on).
pub const DEV: [&str; 6] = [
    "canvas-md",
    "splash",
    "canvas-turns",
    "canvas-plan",
    "canvas-diff",
    "canvas-diff-failed",
];

/// Reader-view fixtures: loaded by `reader_fixtures::load`, not [`load`] (they are not a [`Scene`]).
pub const READER: [&str; 2] = ["reading-1", "reading-2"];

/// Menu and overlay fixtures: loaded by `menu_fixtures::load` (a `MenuScene`, not a [`Scene`]).
pub const MENU: [&str; 5] = ["menu-1", "menu-4", "misc-5", "misc-6", "misc-7"];

const GALLERY: [&str; 3] = ["gallery", "gallery-menu", "gallery-md"];

/// Theme gallery fixtures (drawn by `clerse_theme::gallery`, not a [`Scene`]): their page number.
pub fn gallery_page(name: &str) -> Option<usize> {
    GALLERY.iter().position(|g| *g == name)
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
        "canvas-plan" => canvas_plan(),
        "canvas-viewer-tabs" => canvas_viewer_tabs(),
        "canvas-viewer-min" => canvas_viewer_min(),
        "canvas-diff" => canvas_diff(None),
        "canvas-diff-failed" => canvas_diff(Some("Edit did not apply \u{b7} Nothing changed")),
        "splash" => splash(),
        _ => return None,
    };
    name_branches(&mut scene.windows);
    Some(scene)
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
                Item::User(markdown::parse(MD_ASK, false)),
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
                Item::Tool(crate::scene::ToolRow {
                    verb: "Edit".into(),
                    target: "src/store.rs".into(),
                    stat: Some("rejected".into()),
                    time: None,
                    state: crate::scene::ToolState::Failed,
                    index: 2,
                    opens: false,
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
        };
    }
    scene
}

/// Dev fixture: the changes window as a tabbed Viewer (three tabs, the first shown).
fn canvas_viewer_tabs() -> Scene {
    let mut scene = canvas_diff(None);
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.tabs = [
            "settings.rs",
            "cargo test",
            "lib.rs",
            "a-very-long-file-name.rs",
        ]
        .iter()
        .enumerate()
        .map(|(i, t)| crate::scene::WinTab {
            id: 100 + i as u64,
            title: (*t).into(),
            active: i == 0,
        })
        .collect();
    }
    scene
}

/// Dev fixture: the changes window minimised to its tab.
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
    use crate::scene::{PlanState as P, PlanStep};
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
                        Item::ToolGroup(crate::scene::ToolGroup { open: true, ..g })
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

/// The approval card of an edit: its change as a few rows.
fn edit_card() -> Item {
    let Item::Permission(mut p) = perm_card() else {
        unreachable!()
    };
    p.title = "Allow Claude to edit this file?".into();
    p.command = "src/settings.rs".into();
    p.preview = crate::derive::unified(
        "pub timeout: u64,",
        "/// Seconds before denying.\npub timeout: u64,\npub per_tool: HashMap<String, u64>,",
    );
    Item::Permission(p)
}

/// A fold of file edits: closed "Edited 2 files +34 −6", or one still running.
fn edit_group(running: bool, open: bool) -> Item {
    use crate::scene::{ToolRow, ToolState};
    let row = |verb: &str, target: &str, stat: &str, index, state| ToolRow {
        verb: verb.into(),
        target: target.into(),
        stat: Some(stat.into()),
        time: None,
        state,
        index,
        opens: false,
    };
    let last = if running {
        ToolState::Running
    } else {
        ToolState::Done
    };
    Item::ToolGroup(crate::scene::ToolGroup {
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
    Item::User(paragraph(vec![s(t)]))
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
        id,
        section: Some(section),
        kind,
        title: title.into(),
        meta,
        status,
        turn_time: None,
        folded: true,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: None,
        rect,
        body: Body::Empty,
    }
}

fn dl(number: u32, text: &str, kind: DiffKind) -> DiffLine {
    DiffLine {
        number,
        text: text.into(),
        kind,
    }
}

fn canvas_1() -> Scene {
    let sec = |id, label: &str, count, rect| Section {
        id,
        label: label.into(),
        count,
        detail: None,
        dot: Dot::None,
        label_inset: 0.0,
        rect,
    };
    let crumb = |text: &str, mono, current| Crumb {
        text: text.into(),
        mono,
        current,
    };

    let main_items = vec![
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
        // The three collapsed margin icons: file, diff, terminal.
        asst(
            vec![s(
                "Each pending request now gets a deadline. If you haven't answered when it passes, the daemon writes a deny back to Claude and the turn carries on.",
            )],
            vec![
                att(WinKind::File, None, false),
                att(WinKind::Diff, None, false),
                att(WinKind::Terminal, None, false),
            ],
        ),
        user("Make the timeout configurable, up to 120 seconds."),
        asst(
            vec![
                s("Added "),
                c("permission.timeout"),
                s(" to settings, clamped to 10–120 s. I'd like to run clippy before finishing."),
            ],
            vec![att(WinKind::Diff, Some(7), true)],
        ),
        perm_card(),
    ];

    let main = Win {
        id: 1,
        section: Some(3),
        kind: WinKind::Thread,
        title: "Permission timeouts".into(),
        meta: None,
        status: TabStatus::Waiting,
        turn_time: None,
        folded: false,
        stack: None,
        dimmed: false,
        // As live: a thread that waits on a card shows the whole card (its four options wrap).
        scroll_end: true,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: None,
        rect: r(382.0, 124.0, 511.0, 773.0),
        body: Body::Thread {
            items: main_items,
            composer: main_composer(),
        },
    };

    let survive = Win {
        id: 2,
        section: Some(4),
        kind: WinKind::Thread,
        title: "Survive a daemon restart".into(),
        meta: None,
        status: TabStatus::Idle("1 h ago".into()),
        turn_time: None,
        folded: false,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: None,
        rect: r(960.0, 121.0, 588.0, 186.0),
        body: Body::Thread {
            items: vec![
                user("Is that worth doing for v0?"),
                asst(
                    vec![s(
                        "Probably not. Restarts mid-request are rare and a denied request is easy to retry. I'd note it as a known limitation.",
                    )],
                    vec![],
                ),
            ],
            composer: compact("Reply on restart"),
        },
    };

    let per_tool = Win {
        id: 3,
        section: Some(4),
        kind: WinKind::Thread,
        title: "Per-tool timeouts".into(),
        meta: None,
        status: TabStatus::Writing,
        // Not in the mockup: a live turn shows its seconds after the pill.
        turn_time: Some("12s".into()),
        folded: false,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: None,
        rect: r(960.0, 338.0, 588.0, 187.0),
        body: Body::Thread {
            items: vec![
                // Scrolled: the top of this message is cut off in the mockup.
                asst(
                    vec![s(
                        "control_request already carries the tool name, so each pending entry can look up its own deadline. I'd keep one default and let a few tools override it.",
                    )],
                    vec![],
                ),
                tool("Edit", "src/settings.rs", Some("+22 −4")),
                Item::Assistant {
                    blocks: paragraph(vec![
                        s("Adding a "),
                        c("per_tool"),
                        s(
                            " map to PermissionSettings. A tool that isn't listed falls back to the default",
                        ),
                    ]),
                    attachments: vec![],
                    streaming: true,
                },
            ],
            composer: compact("Reply on per-tool"),
        },
    };

    let diff = Win {
        id: 7,
        section: Some(5),
        kind: WinKind::Diff,
        title: "settings.rs".into(),
        meta: Some("+18 −2".into()),
        status: TabStatus::None,
        turn_time: None,
        folded: false,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: None,
        rect: r(960.0, 624.0, 583.0, 171.0),
        body: Body::Diff {
            before: vec![
                dl(12, "pub struct PermissionSettings {", DiffKind::Context),
                dl(13, "    pub enabled: bool,", DiffKind::Context),
                dl(14, "}", DiffKind::Context),
            ],
            after: vec![
                dl(12, "pub struct PermissionSettings {", DiffKind::Context),
                dl(13, "    pub enabled: bool,", DiffKind::Context),
                dl(14, "    /// Seconds before denying.", DiffKind::Added),
                dl(15, "    pub timeout: u64,", DiffKind::Added),
                dl(16, "}", DiffKind::Context),
            ],
        },
    };

    let windows = vec![
        folded(
            4,
            1,
            WinKind::Pdf,
            "design-v0.pdf",
            "p. 4",
            Dot::None,
            r(110.0, 119.0, 221.0, 64.0),
        ),
        folded(
            5,
            1,
            WinKind::File,
            "Files",
            "3 changed",
            Dot::None,
            r(110.0, 191.0, 221.0, 64.0),
        ),
        folded(
            8,
            2,
            WinKind::Thread,
            ":set modal",
            "merged",
            Dot::Done,
            r(110.0, 324.0, 221.0, 64.0),
        ),
        folded(
            9,
            2,
            WinKind::Thread,
            "Hot-reload",
            "merged",
            Dot::Done,
            r(110.0, 396.0, 221.0, 64.0),
        ),
        folded(
            10,
            2,
            WinKind::Thread,
            "Fork storage",
            "done",
            Dot::Done,
            r(110.0, 468.0, 221.0, 64.0),
        ),
        folded(
            11,
            2,
            WinKind::Thread,
            "Tidy tree",
            "idle",
            Dot::Idle,
            r(110.0, 540.0, 221.0, 64.0),
        ),
        main,
        survive,
        per_tool,
        diff,
    ];

    let branch = |from_item, to_win| Link {
        kind: LinkKind::Branch,
        from_win: 1,
        from_item,
        from_attachment: None,
        to_win,
    };

    Scene {
        crumb: vec![
            crumb("clerse", false, false),
            crumb("Permission timeouts", false, true),
            crumb("main", true, false),
        ],
        sections: vec![
            sec(1, "Context", Some(2), r(96.0, 104.0, 249.0, 176.0)),
            sec(2, "Parked", Some(4), r(96.0, 311.0, 249.0, 304.0)),
            sec(3, "Main thread", None, r(364.0, 104.0, 547.0, 828.0)),
            sec(4, "Branches", Some(2), r(945.0, 104.0, 613.0, 444.0)),
            sec(5, "Changes", Some(1), r(945.0, 600.0, 613.0, 204.0)),
        ],
        windows,
        links: vec![
            // Lines leave the main window level with the top of these messages.
            // Order matters to the router: links that could take any lane keep this order, nearest the
            // source first. The mockup runs the attachment line between the two branch lines.
            branch(1, 2),
            Link {
                kind: LinkKind::Attachment,
                from_win: 1,
                from_item: 5,
                from_attachment: Some(0),
                to_win: 7,
            },
            branch(3, 3),
        ],
        selected: Some(1),
        zoom_percent: 72,
        inbox: 1,
        minimap: true,
        sample_data: true,
        focus: false,
    }
}

pub(crate) fn perm_card() -> Item {
    let opt = |key: &str, label: &str, primary| PermOption {
        key: key.into(),
        label: label.into(),
        primary,
    };
    Item::Permission(PermissionCard {
        title: "Allow Claude to run this command?".into(),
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
        id,
        section: Some(section),
        kind,
        title: title.into(),
        meta,
        status,
        turn_time: None,
        folded: false,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: None,
        rect,
        body,
    }
}

fn thread(items: Vec<Item>, composer: Composer) -> Body {
    Body::Thread { items, composer }
}

fn tool(verb: &str, target: &str, stat: Option<&str>) -> Item {
    Item::Tool(crate::scene::ToolRow {
        verb: verb.into(),
        target: target.into(),
        stat: stat.map(Into::into),
        time: None,
        state: crate::scene::ToolState::Done,
        index: 0,
        opens: false,
    })
}

/// "Read 2 files · 1 search": a folded run of reads, as under a reply that looked around first.
fn tool_group() -> Item {
    let row = |verb: &str, target: &str, index| crate::scene::ToolRow {
        verb: verb.into(),
        target: target.into(),
        stat: None,
        time: Some("0.2s".into()),
        state: crate::scene::ToolState::Done,
        index,
        opens: false,
    };
    Item::ToolGroup(crate::scene::ToolGroup {
        lead: "Read 2 files".into(),
        rest: "\u{b7} 1 search".into(),
        stat: None,
        state: crate::scene::ToolState::Done,
        rows: vec![
            row("Read", "src/permissions.rs", 0),
            row("Search", "per_tool", 1),
            row("Read", "src/settings.rs", 2),
        ],
        open: false,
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

/// Folder canvas: main thread, a stack of experiment folders, branches, Ideas, Context.
fn canvas_2() -> Scene {
    let main = win(
        1,
        1,
        WinKind::Thread,
        "Permission timeouts",
        Some("4 min ago"),
        Dot::Waiting,
        r(114.0, 124.0, 503.0, 774.0),
        thread(main_items(closed_icons(), true), main_composer()),
    );
    // Back to front. Animate and Force are covered by Tidy tree in the mockup; their bodies
    // are plausible filler (only the tabs show), Tidy tree's text is read from the PNG.
    let stack = |w: Win| Win {
        stack: Some(1),
        ..w
    };
    let animate = stack(win(
        2,
        2,
        WinKind::Thread,
        "Animate re-layout",
        Some("2 h ago"),
        Dot::Idle,
        r(686.0, 156.0, 466.0, 380.0),
        // Behind the front window of the stack: only its tab shows in canvas-2, so no body text.
        Body::Empty,
    ));
    let force = stack(win(
        3,
        2,
        WinKind::Thread,
        "Force layout",
        Some("3 h ago"),
        Dot::Idle,
        r(686.0, 196.0, 466.0, 340.0),
        Body::Empty,
    ));
    let tidy = stack(win(
        4,
        2,
        WinKind::Thread,
        "Tidy tree",
        None,
        Dot::Running,
        r(686.0, 232.0, 466.0, 304.0),
        thread(
            vec![
                user("Lay the tree out with Reingold–Tilford and keep the main line straight."),
                asst(
                    vec![
                        s("Done in "),
                        c("layout/tidy.rs"),
                        s(
                            ": one contour walk, O(n). Main-line children stay on their parent's row and branches pack below.",
                        ),
                    ],
                    vec![],
                ),
                tool("Run", "cargo test layout", Some("9 passed")),
            ],
            compact("Reply on tidy-tree"),
        ),
    ));
    let per_tool = win(
        5,
        3,
        WinKind::Thread,
        "Per-tool timeouts",
        Some("writing"),
        Dot::Running,
        r(686.0, 616.0, 467.0, 210.0),
        thread(per_tool_items(false), compact("Reply on per-tool")),
    );
    let mut windows = vec![main, animate, force, tidy, per_tool];
    windows.push(folded(
        6,
        3,
        WinKind::Thread,
        "Survive a daemon restart",
        "1 h ago",
        Dot::Idle,
        r(686.0, 846.0, 466.0, 64.0),
    ));
    let ideas = [
        (7, ":set modal", "", Dot::Idle),
        (9, "Fork storage", "", Dot::Idle),
        (11, "Mem0", "", Dot::Idle),
    ];
    let ideas_r = [
        (8, "Hot-reload", "", Dot::Idle),
        (10, "Codex", "", Dot::Idle),
        (12, "gix worktrees", "", Dot::Idle),
    ];
    for (rows, x, w) in [(&ideas, 1214.0, 162.0), (&ideas_r, 1386.0, 159.0)] {
        windows.extend(folded_col(4, WinKind::Thread, x, 118.0, w, 72.0, rows));
    }
    windows.push(folded(
        13,
        5,
        WinKind::Pdf,
        "design-v0.pdf",
        "p. 4",
        Dot::None,
        r(1214.0, 382.0, 331.0, 64.0),
    ));
    windows.push(folded(
        14,
        5,
        WinKind::File,
        "Files",
        "3 changed",
        Dot::None,
        r(1214.0, 454.0, 331.0, 64.0),
    ));
    scene(
        crumbs("Permission timeouts", "main"),
        vec![
            sec(1, "Main thread", None, r(96.0, 104.0, 540.0, 828.0)),
            sec(
                2,
                "Layout experiments",
                Some(3),
                r(670.0, 104.0, 498.0, 452.0),
            ),
            sec(3, "Branches", Some(2), r(670.0, 602.0, 498.0, 314.0)),
            sec(4, "Ideas", Some(6), r(1200.0, 104.0, 360.0, 238.0)),
            sec(5, "Context", Some(2), r(1200.0, 366.0, 360.0, 160.0)),
        ],
        windows,
        // Lines leave the main window level with the top of these replies.
        vec![branch(1, 1, 4), branch(1, 3, 5)],
    )
}

/// A board card: title tab plus the latest text and a status footer.
#[allow(clippy::too_many_arguments)]
fn card(
    id: WinId,
    section: SectionId,
    title: &str,
    dot: Dot,
    rect: Rect,
    spans: Vec<Span>,
    streaming: bool,
    foot: (&str, Option<&str>, Option<&str>, Option<&str>),
) -> Win {
    win(
        id,
        section,
        WinKind::Thread,
        title,
        None,
        dot,
        rect,
        Body::Summary {
            spans,
            streaming,
            meta: foot.0.into(),
            note: foot.1.map(Into::into),
            added: foot.2.map(Into::into),
            removed: foot.3.map(Into::into),
        },
    )
}

/// Board by state: Waiting on you / Running / Exploring / Done.
fn canvas_3() -> Scene {
    let mut windows = vec![
        win(
            1,
            1,
            WinKind::Thread,
            "Permission timeouts",
            Some("4 min ago"),
            Dot::Waiting,
            r(110.0, 124.0, 475.0, 774.0),
            thread(main_items(closed_icons(), true), main_composer()),
        ),
        card(
            2,
            2,
            "Per-tool timeouts",
            Dot::Running,
            r(636.0, 116.0, 284.0, 144.0),
            vec![
                s("Adding a "),
                c("per_tool"),
                s(" map to PermissionSettings. A tool that isn't listed falls back to the default"),
            ],
            true,
            ("writing", None, Some("+22"), Some("−4")),
        ),
        card(
            3,
            2,
            "Tidy tree layout",
            Dot::Running,
            r(636.0, 306.0, 284.0, 123.0),
            vec![
                s("Running "),
                c("cargo test layout"),
                s(" after the contour walk change."),
            ],
            false,
            ("running 0:48", None, Some("+188"), Some("−22")),
        ),
        card(
            4,
            3,
            "Survive a daemon restart",
            Dot::Idle,
            r(968.0, 116.0, 284.0, 144.0),
            vec![s(
                "Probably not worth it for v0. Restarts mid-request are rare and a denied request is easy to retry.",
            )],
            false,
            ("1 h ago", Some("4 messages"), None, None),
        ),
        card(
            5,
            3,
            "Force-directed layout",
            Dot::Idle,
            r(968.0, 316.0, 284.0, 124.0),
            vec![s(
                "Barnes–Hut repulsion plus edge springs. Settles in about 40 ticks.",
            )],
            false,
            ("3 h ago", None, Some("+241"), Some("−9")),
        ),
        folded(
            6,
            3,
            WinKind::Thread,
            "Codex adapter",
            "yesterday",
            Dot::Idle,
            r(968.0, 498.0, 284.0, 64.0),
        ),
    ];
    windows.extend(folded_col(
        4,
        WinKind::Thread,
        1302.0,
        118.0,
        243.0,
        72.0,
        &[
            (7, ":set modal", "merged", Dot::Done),
            (8, "Hot-reload settings", "merged", Dot::Done),
            (9, "Fork storage", "done", Dot::Done),
            (10, "gpui-flow spike", "done", Dot::Done),
        ],
    ));
    scene(
        vec![
            crumb("clerse", false, false),
            crumb("All threads", false, true),
            crumb("by state", true, false),
        ],
        vec![
            Section {
                dot: Dot::Waiting,
                ..sec(1, "Waiting on you", Some(1), r(96.0, 104.0, 504.0, 828.0))
            },
            sec(2, "Running", Some(2), r(624.0, 104.0, 308.0, 828.0)),
            sec(3, "Exploring", Some(3), r(956.0, 104.0, 308.0, 828.0)),
            sec(4, "Done", Some(4), r(1288.0, 104.0, 272.0, 688.0)),
        ],
        windows,
        vec![],
    )
}

fn diff_body(before: Vec<DiffLine>, after: Vec<DiffLine>) -> Body {
    Body::Diff { before, after }
}

/// Lanes: main on top, per-tool and restart lanes below; gutter lines on the left.
fn canvas_4() -> Scene {
    use DiffKind::*;
    let main = win(
        1,
        1,
        WinKind::Thread,
        "Permission timeouts",
        Some("4 min ago"),
        Dot::Waiting,
        r(150.0, 110.0, 599.0, 460.0),
        thread(
            main_items(
                vec![
                    att(WinKind::File, None, false),
                    att(WinKind::Diff, Some(2), true),
                    att(WinKind::Terminal, Some(3), true),
                ],
                false,
            ),
            main_composer(),
        ),
    );
    // The mockup shows this thread scrolled to its last messages, with a scrollbar thumb.
    let main = Win {
        scroll_end: true,
        picked: false,
        linked: false,
        tabs: vec![],
        ..main
    };
    let ipc = win(
        2,
        1,
        WinKind::Diff,
        "ipc.rs",
        Some("+24 −3"),
        Dot::None,
        r(800.0, 118.0, 560.0, 192.0),
        diff_body(
            vec![
                dl(110, "match ev {", Context),
                dl(111, "    ControlRequest(r) => {", Context),
                dl(112, "        deny(&r.id).await?;", Removed),
                dl(113, "    }", Context),
            ],
            vec![
                dl(110, "match ev {", Context),
                dl(111, "    ControlRequest(r) => {", Context),
                dl(112, "        emit(&tx, &r).await;", Added),
                dl(113, "        let rx = open(r);", Added),
                dl(114, "        spawn(decide(rx));", Added),
                dl(115, "    }", Context),
            ],
        ),
    );
    let term = Win {
        folded: true,
        body: Body::Empty,
        ..win(
            3,
            1,
            WinKind::Terminal,
            "cargo test permissions",
            Some("12 passed"),
            Dot::None,
            r(800.0, 340.0, 560.0, 46.0),
            Body::Empty,
        )
    };
    let per_tool = win(
        4,
        2,
        WinKind::Thread,
        "Per-tool timeouts",
        Some("writing"),
        Dot::Running,
        r(150.0, 636.0, 531.0, 146.0),
        thread(per_tool_items(false), compact("Reply on per-tool")),
    );
    // The mockup draws this lane's window about 10% smaller than a normal side window.
    let per_tool = Win {
        scale: 0.9,
        ..per_tool
    };
    let settings = win(
        5,
        2,
        WinKind::Diff,
        "settings.rs",
        Some("+22 −4"),
        Dot::None,
        r(800.0, 632.0, 560.0, 132.0),
        diff_body(
            vec![
                dl(15, "    pub timeout: u64,", Context),
                dl(16, "}", Context),
            ],
            vec![
                dl(15, "    pub timeout: u64,", Context),
                dl(16, "    pub per_tool: HashMap<String, u64>,", Added),
                dl(17, "}", Context),
            ],
        ),
    );
    let restart = folded(
        6,
        3,
        WinKind::Thread,
        "Survive a daemon restart",
        "1 h ago",
        Dot::Idle,
        r(150.0, 852.0, 379.0, 64.0),
    );
    let lane = |id, label: &str, detail: Option<&str>, rect| Section {
        detail: detail.map(Into::into),
        // Lane labels start at x 142 in the mockup, clear of the gutter lines at 112 and 126.
        label_inset: 40.0,
        ..sec(id, label, None, rect)
    };
    scene(
        crumbs("Permission timeouts", "main"),
        vec![
            lane(1, "main", None, r(96.0, 104.0, 1464.0, 480.0)),
            lane(
                2,
                "per-tool",
                Some("from turn 2"),
                r(96.0, 620.0, 1464.0, 184.0),
            ),
            lane(
                3,
                "restart",
                Some("from turn 1"),
                r(96.0, 840.0, 452.0, 98.0),
            ),
        ],
        vec![main, ipc, term, per_tool, settings, restart],
        vec![
            // Branch lines leave the main window's left side at turns 1 and 2.
            branch(1, 1, 6),
            branch(1, 3, 4),
            attach(1, 3, Some(1), 2),
            attach(1, 3, Some(2), 3),
            // From the Edit tool line.
            attach(4, 1, None, 5),
        ],
    )
}

/// Focus stage: the main thread centred at full size, everything else dimmed.
fn canvas_5() -> Scene {
    let dim = |w: Win| Win { dimmed: true, ..w };
    let mut windows = vec![win(
        1,
        3,
        WinKind::Thread,
        "Permission timeouts",
        Some("4 min ago"),
        Dot::Waiting,
        r(418.0, 128.0, 751.0, 768.0),
        thread(main_items(closed_icons(), true), main_composer()),
    )];
    windows.push(dim(win(
        2,
        4,
        WinKind::Thread,
        "Survive a daemon restart",
        None,
        Dot::Idle,
        r(1250.0, 128.0, 294.0, 224.0),
        thread(survive_items(true), compact("Reply on restart")),
    )));
    // Mockup: the dimmed branch windows keep their frame size but their content is ~0.62 scale.
    windows[1].scale = 0.62;
    windows.push(dim(win(
        3,
        4,
        WinKind::Thread,
        "Per-tool timeouts",
        None,
        Dot::Running,
        r(1250.0, 392.0, 294.0, 224.0),
        thread(per_tool_items(true), compact("Reply on per-tool")),
    )));
    windows[2].scale = 0.62;
    windows.extend(
        folded_col(
            1,
            WinKind::Pdf,
            110.0,
            118.0,
            226.0,
            72.0,
            &[(4, "design-v0.pdf", "p. 4", Dot::None)],
        )
        .into_iter()
        .chain(folded_col(
            1,
            WinKind::File,
            110.0,
            190.0,
            226.0,
            72.0,
            &[(5, "Files", "3 changed", Dot::None)],
        ))
        .chain(folded_col(
            2,
            WinKind::Thread,
            110.0,
            324.0,
            226.0,
            72.0,
            &[
                (6, ":set modal", "merged", Dot::Done),
                (7, "Hot-reload", "merged", Dot::Done),
                (8, "Fork storage", "done", Dot::Done),
                (9, "Tidy tree", "idle", Dot::Idle),
            ],
        ))
        .map(dim),
    );
    let mut sc = scene(
        crumbs("Permission timeouts", "focus"),
        vec![
            sec(1, "Context", Some(2), r(96.0, 104.0, 254.0, 176.0)),
            sec(2, "Parked", Some(4), r(96.0, 310.0, 254.0, 304.0)),
            sec(3, "Focus", None, r(386.0, 104.0, 815.0, 812.0)),
            sec(4, "Branches", Some(2), r(1236.0, 104.0, 324.0, 600.0)),
        ],
        windows,
        vec![branch(1, 1, 2), branch(1, 3, 3)],
    );
    sc.zoom_percent = 100;
    sc.focus = true;
    sc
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
        for n in [
            "canvas-1",
            "reading-1",
            "reading-2",
            "gallery",
            "gallery-menu",
        ] {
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
