//! The mock pieces the hand-built fixtures are made of: text spans, items, composers,
//! windows, sections, breadcrumbs and links.

use crate::canvas::scene::*;
use crate::markdown::paragraph;
use clerse_protocol::{Driver, PermissionMode};

/// The main chat of canvas-1 (its selected window).
pub(crate) fn main_chat(scene: &mut Scene) -> &mut Win {
    let main = scene.selected;
    let of = |w: &&mut Win| Some(w.id) == main;
    scene.windows.iter_mut().find(of).expect("a chat")
}

/// `scene` at the live app's zoom, its main chat with a mode and nothing running.
pub(crate) fn as_live(mut scene: Scene) -> Scene {
    scene.zoom_percent = 100;
    let w = main_chat(&mut scene);
    w.mode = Some((PermissionMode::Auto, Driver::Claude));
    w.status = TabStatus::Idle(String::new());
    scene
}

/// The approval card of an edit: its change as a few rows.
pub(crate) fn edit_card() -> Item {
    let Item::Permission(mut p) = perm_card() else {
        unreachable!()
    };
    p.title = "Claude wants to edit".into();
    p.command = "src/settings.rs".into();
    let new = "/// Seconds before denying.\npub timeout: u64,\npub per_tool: HashMap<String, u64>,";
    p.files = [AskFile {
        path: p.command.clone(),
        change: None,
        added: 3,
        removed: 1,
        rows: crate::derive::unified("pub timeout: u64,", new),
    }]
    .into();
    Item::Permission(p)
}

/// A fold of file edits: closed "Edited 2 files +34 −6", or one still running.
pub(crate) fn edit_group(running: bool, open: bool) -> Item {
    let row = |verb: &str, target: &str, stat: &str, index, state| ToolRow {
        index,
        state,
        ..tool_row(verb, target, Some(stat))
    };
    let last = if running {
        ToolState::Running
    } else {
        ToolState::Done
    };
    Item::ToolGroup(ToolGroup {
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
pub(crate) fn name_branches(windows: &mut [Win]) {
    for w in windows {
        let Body::Thread { composer, .. } = &w.body else {
            continue;
        };
        w.branch = match composer {
            Composer::Full { branch, .. } => Some(branch.clone()),
            Composer::Absent => None,
            Composer::Compact { placeholder } => {
                placeholder.strip_prefix("Reply on ").map(str::to_owned)
            }
        };
    }
}

pub(crate) fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

pub(crate) fn s(text: &str) -> Span {
    Span::plain(text)
}

pub(crate) fn c(text: &str) -> Span {
    Span::plain(text).code()
}

pub(crate) fn user(t: &str) -> Item {
    Item::user(paragraph(vec![s(t)]))
}

pub(crate) fn asst(spans: Vec<Span>, attachments: Vec<Attachment>) -> Item {
    Item::Assistant {
        blocks: paragraph(spans).into(),
        attachments,
        streaming: false,
        after: Default::default(),
    }
}

/// A reply of one plain paragraph.
pub(crate) fn say(text: &str) -> Item {
    asst(vec![s(text)], vec![])
}

pub(crate) fn att(kind: WinKind, opens: Option<WinId>, active: bool) -> Attachment {
    Attachment {
        kind,
        opens,
        active,
    }
}

pub(crate) fn compact(p: &str) -> Composer {
    Composer::Compact {
        placeholder: p.into(),
    }
}

/// The mockups give a tab a word and a dot; the scene wants a typed status for chats and a
/// plain word for everything else. Returns (meta, status). A chat whose mockup tab has a dot
/// but no word (board cards, the front tab of the canvas-2 stack, Ideas) gets no status: its
/// tab has no room for one, and a board card says it in its footer.
pub(crate) fn tab(kind: WinKind, meta: Option<&str>, dot: Dot) -> (Option<String>, TabStatus) {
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

pub(crate) fn folded(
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
        section: Some(section),
        meta,
        status,
        folded: true,
        pane: (kind == WinKind::Thread).then_some(crate::chat::pane::WindowKind::Branch),
        ..Win::new(id, kind, title, rect, Body::Empty)
    }
}

pub(crate) fn dl(number: u32, text: &str, kind: DiffKind) -> DiffLine {
    DiffLine {
        new_number: None,
        number,
        text: text.into(),
        kind,
    }
}

pub(crate) fn perm_card() -> Item {
    // The mockups show keys 1/2/3; the product keys are y / a / n (spec wins).
    Item::Permission(request(
        "Claude wants to run",
        "cargo clippy -p clerse-daemon -- -D warnings",
        &[
            ("y", "allow once"),
            ("a", "always allow Bash in this project"),
            ("n", "deny"),
            ("d", "defer"),
        ],
    ))
}

/// A card that waits for an answer: its `(key, answer)`s, the main one first.
pub(crate) fn request(title: &str, command: &str, answers: &[(&str, &str)]) -> PermissionCard {
    let option = |(i, (key, label)): (usize, &(&str, &str))| PermOption {
        key: (*key).into(),
        label: (*label).into(),
        short: None,
        tip: None,
        primary: i == 0,
        picked: None,
    };
    PermissionCard {
        request_id: String::new(),
        question: 0,
        active: true,
        title: title.into(),
        command: command.into(),
        whole: false,
        seconds_left: Some(41),
        options: answers.iter().enumerate().map(option).collect(),
        files: Default::default(),
        open: false,
        details: vec![],
    }
}

/// The daemon's breakdown for the sample chat: the UX page's own numbers (`ctxRows`).
pub(crate) fn sample_context() -> clerse_theme::components::ContextData {
    use clerse_protocol::{ContextCategory, ContextItem, ContextKind, ContextUsage};
    let cat = |id: &str, name: &str, tokens: u64, items: &[(&str, u64)]| ContextCategory {
        id: Some(id.into()),
        name: name.into(),
        tokens,
        kind: ContextKind::Used,
        items: items
            .iter()
            .map(|(n, t)| ContextItem {
                name: (*n).into(),
                tokens: *t,
            })
            .collect(),
    };
    let usage = ContextUsage {
        node_id: 0,
        captured_at: 0,
        model: "claude-opus-5-5".into(),
        total_tokens: 108_274,
        max_tokens: 1_000_000,
        auto_compact_threshold: None,
        categories: Some(vec![
            cat("messages", "Messages", 73_500, &[]),
            cat("system_tools", "System tools", 17_100, &[]),
            cat(
                "skills",
                "Skills",
                10_000,
                &[
                    ("superpowers:brainstorming", 2_100),
                    ("artifact-design", 3_400),
                    ("caveman", 1_800),
                    ("ponytail", 1_600),
                    ("14 more", 1_100),
                ],
            ),
            cat("system_prompt", "System prompt", 3_000, &[]),
            cat(
                "memory_files",
                "Memory files",
                2_700,
                &[
                    ("CLAUDE.md (project)", 1_400),
                    ("~/.claude/CLAUDE.md", 100),
                    ("RTK.md", 500),
                    ("memory/MEMORY.md", 700),
                ],
            ),
            cat("mcp_tools", "MCP instructions", 1_600, &[]),
            cat(
                "agents",
                "Agents",
                374,
                &[("Explore", 120), ("Plan", 98), ("general-purpose", 156)],
            ),
            ContextCategory {
                id: Some("autocompact_buffer".into()),
                name: "Autocompact buffer".into(),
                tokens: 33_000,
                kind: ContextKind::Buffer,
                items: vec![],
            },
        ]),
    };
    clerse_theme::components::ContextData {
        age: "2 min ago".into(),
        ..crate::derive::context_data(Some(&usage), Some(108_274), 0, 1_000_000, "Opus 5.5")
    }
}

pub(crate) fn main_composer() -> Composer {
    Composer::Full {
        branch: "main".into(),
        placeholder: "Reply, or press / for commands".into(),
        mode: "normal",
        context_tokens: "11.8k".into(),
        agents: 0,
        context_fill: 0.1,
        context_base: None,
        context: sample_context().into(),
        model: "Opus 5.5".into(),
        effort: String::new(),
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

pub(crate) fn closed_icons() -> Vec<Attachment> {
    vec![
        att(WinKind::File, None, false),
        att(WinKind::Diff, None, false),
        att(WinKind::Terminal, None, false),
    ]
}

/// A window with the common defaults: unfolded, not stacked, not dimmed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn win(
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
        section: Some(section),
        meta,
        status,
        pane: (kind == WinKind::Thread).then_some(crate::chat::pane::WindowKind::Branch),
        ..Win::new(id, kind, title, rect, body)
    }
}

pub(crate) fn thread(items: Vec<Item>, composer: Composer) -> Body {
    Body::Thread {
        items: items.into(),
        composer,
    }
}

pub(crate) fn tool(verb: &str, target: &str, stat: Option<&str>) -> Item {
    Item::Tool(tool_row(verb, target, stat))
}

/// The first tool of a reply, done.
pub(crate) fn tool_row(verb: &str, target: &str, stat: Option<&str>) -> ToolRow {
    ToolRow {
        verb: verb.into(),
        target: target.into(),
        stat: stat.map(Into::into),
        time: None,
        state: ToolState::Done,
        index: 0,
        opens: false,
        also: None,
        background: None,
    }
}

/// "Read 2 files · 1 search": a folded run of reads, as under a reply that looked around first.
pub(crate) fn tool_group() -> Item {
    let row = |verb: &str, target: &str, index| ToolRow {
        time: Some("0.2s".into()),
        index,
        ..tool_row(verb, target, None)
    };
    Item::ToolGroup(ToolGroup {
        lead: "Read 2 files".into(),
        rest: "\u{b7} 1 search".into(),
        stat: None,
        state: ToolState::Done,
        rows: vec![
            row("Read", "src/permissions.rs", 0),
            row("Search", "per_tool", 1),
            row("Read", "src/settings.rs", 2),
        ],
        open: false,
        warn: None,
    })
}

pub(crate) fn streaming(spans: Vec<Span>) -> Item {
    Item::Assistant {
        blocks: paragraph(spans).into(),
        attachments: vec![],
        streaming: true,
        after: Default::default(),
    }
}

/// The "Per-tool timeouts" branch thread. `ask` = its opening user message (scrolled out in 1/4).
pub(crate) fn per_tool_items(ask: bool) -> Vec<Item> {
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

pub(crate) fn survive_items(long: bool) -> Vec<Item> {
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

pub(crate) fn sec(id: SectionId, label: &str, count: Option<u32>, rect: Rect) -> Section {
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

pub(crate) fn crumb(text: &str, mono: bool, current: bool) -> Crumb {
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

pub(crate) fn branch(from_win: WinId, from_item: usize, to_win: WinId) -> Link {
    Link {
        kind: LinkKind::Branch,
        from_win,
        from_item,
        from_attachment: None,
        to_win,
    }
}

pub(crate) fn attach(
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
pub(crate) fn scene(
    crumb: Vec<Crumb>,
    sections: Vec<Section>,
    windows: Vec<Win>,
    links: Vec<Link>,
) -> Scene {
    Scene {
        crumb,
        sections,
        windows,
        links,
        selected: Some(1),
        views_lit: false,
        zoom_percent: 72,
        inbox: 1,
        minimap: true,
        sample_data: true,
        focus: false,
        expanded: None,
    }
}

/// Folded windows from `(id, title, meta, dot)` rows stacked down a column.
pub(crate) fn folded_col(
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
