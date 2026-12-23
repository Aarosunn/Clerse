//! The menu mockup screens: workspaces, Home, settings.

use super::*;

// ---- workspaces (menu-1) ----------------------------------------------------------------------

fn ws(
    name: &str,
    collection: &str,
    threads: u32,
    last: &str,
    status: Option<(Dot, &str)>,
) -> WsRow {
    WsRow {
        id: 0,
        name: s(name),
        agent: Default::default(),
        others: vec![],
        collection: s(collection),
        threads,
        last_active: s(last),
        status: status.map(|(d, w)| (d, s(w))),
        marked: false,
        cut: false,
        cursor: false,
    }
}

/// The 13 workspaces, most recently active first, in Recent's day groups (H3: the preview's
/// list; the pills as menu.js draws them on load).
fn workspaces() -> Vec<WsGroup> {
    let group = |label: &str, rows: Vec<WsRow>| WsGroup {
        header: Some((s(label), rows.len() as u32)),
        rows,
    };
    vec![
        group(
            "Today",
            vec![
                ws(
                    "clerse",
                    "Clerse",
                    16,
                    "4 min ago",
                    Some((Dot::Waiting, "waiting 30 s")),
                ),
                ws(
                    "quickshell-bar",
                    "Desktop",
                    5,
                    "12 min ago",
                    Some((Dot::Running, "running 1:03")),
                ),
                ws(
                    "eecs482-p3-pager",
                    "School",
                    7,
                    "20 min ago",
                    Some((Dot::Running, "running 0:59")),
                ),
                ws("nvim-config", "Desktop", 3, "1 h ago", None),
                ws("dotfiles", "Desktop", 9, "3 h ago", None),
                ws("eecs482-p4-fs", "Unsorted", 2, "today 9:12", None),
            ],
        ),
        group(
            "This week",
            vec![
                ws("optiver-oa-prep", "Career", 5, "yesterday", None),
                ws("qt-rust-bridge", "Learning", 4, "yesterday", None),
                ws("gpui-playground", "Clerse", 4, "2 days ago", None),
            ],
        ),
        group(
            "Earlier",
            vec![
                ws("linalg-notes", "Unsorted", 1, "Nov 25", None),
                ws("gitoxide-worktrees", "Learning", 6, "Nov 24", None),
                ws("class-planner", "Unsorted", 3, "Nov 20", None),
                ws("cpp-hotpath-ports", "Clerse", 8, "Nov 19", None),
            ],
        ),
    ]
}

pub(super) fn home() -> Home {
    let mut groups = workspaces();
    groups[0].rows[0].cursor = true;
    Home {
        title: s("Recent"),
        folder: false,
        table_head: head("All canvases", 13),
        table: WsTable {
            columns: ["Name", "Collection", "Chats", "Last active", "Status"]
                .iter()
                .map(|n| Column { name: s(n) })
                .collect(),
            collection: true,
            quiet: false,
            draggable: true,
            picked: 0,
            groups,
        },
        empty: None,
        notice: None,
    }
}

// ---- misc-7: settings -----------------------------------------------------------------------------

pub(super) fn settings() -> Settings {
    let section = |which, glyph, label: &str, current| {
        (
            which,
            NavRow {
                current,
                ..nav(glyph, label, None)
            },
        )
    };
    // menu.js `RULES`, newest first.
    let rules = [
        ("Bash", "clerse", "14:02"),
        ("Edit", "clerse", "13:40"),
        ("WebFetch", "dotfiles", "11:15"),
        ("Write", "clerse", "10:52"),
        ("Bash", "nvim-config", "10:31"),
        ("Edit", "quickshell-bar", "10:04"),
        ("WebSearch", "eecs482-p3-pager", "9:47"),
        ("Edit", "eecs482-p3-pager", "9:40"),
        ("Bash", "eecs482-p3-pager", "9:38"),
        ("Write", "dotfiles", "9:12"),
    ];
    let glyph = |tool| match tool {
        "Bash" => Glyph::Terminal,
        "Edit" | "Write" => Glyph::FileDiff,
        "WebFetch" => Glyph::BookOpen,
        _ => Glyph::Search,
    };
    Settings {
        nav: vec![
            section(Section::Daemon, Glyph::Server, "Daemon", false),
            section(Section::Permissions, Glyph::Alert, "Permissions", true),
            section(Section::Usage, Glyph::Gauge, "Usage", false),
            section(Section::Cost, Glyph::Coins, "Cost", false),
        ],
        title: s("Permissions"),
        subtitle: s("How long an agent waits, and what it can do without asking."),
        page: Page::Permissions(Box::new(Permissions {
            timeout: SliderSetting {
                label: s("Approval timeout"),
                description: s("10 to 120 s"),
                min: 10,
                max: 120,
                step: 5,
                value: 60,
                shown: 60,
                unit: s("s"),
                focused: true,
            },
            questions_wait: true,
            when_passes: DropdownSetting {
                label: s("When the timeout passes"),
                options: vec![
                    (
                        s("Deny and keep going"),
                        s("The agent carries on without it."),
                    ),
                    (
                        s("Deny and stop"),
                        s(
                            "The turn stops until you're back; if agents work, only the request is denied.",
                        ),
                    ),
                ],
                selected: 0,
                focused: false,
                open: None,
            },
            folders: vec![],
            rules: rules
                .iter()
                .zip(1..)
                .map(|(&(tool, project, since), id)| AllowedRow {
                    id,
                    glyph: glyph(tool),
                    tool: s(tool),
                    project: s(project),
                    since: s(since),
                    focused: false,
                    leaving: false,
                })
                .collect(),
        })),
    }
}
