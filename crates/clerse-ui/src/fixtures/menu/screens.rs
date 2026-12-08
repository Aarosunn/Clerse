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
        name: s(name),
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
    }
}

// ---- misc-7: settings -----------------------------------------------------------------------------

pub(super) fn settings() -> Settings {
    let page = |glyph, label: &str, current| NavRow {
        current,
        ..nav(glyph, label, None)
    };
    let pairs = |label: &str, rows: &[(&str, &str)], add: &str| PairList {
        label: s(label),
        rows: rows.iter().map(|(a, b)| (s(a), s(b))).collect(),
        add: s(add),
    };
    let toggle = |label: &str, on| Toggle {
        label: s(label),
        on,
    };
    Settings {
        search_placeholder: s("Search settings"),
        nav: vec![
            page(Glyph::Gear, "General", false),
            page(Glyph::Message, "Agents and models", false),
            page(Glyph::Alert, "Permissions", true),
            page(Glyph::List, "Keybinds", false),
            page(Glyph::Workflow, "Canvas", false),
            page(Glyph::Server, "Daemon", false),
            page(Glyph::PanelTop, "Appearance", false),
            page(Glyph::Info, "About", false),
        ],
        title: s("Permissions"),
        subtitle: s("How long Claude waits for you, and what it can do without asking."),
        empty: false,
        timeout: SliderSetting {
            label: s("Approval timeout"),
            description: s("A pending request is denied when time runs out. 10 to 120 s."),
            min: 10,
            max: 120,
            value: 60,
            unit: s("s"),
            focused: true,
        },
        when_passes: DropdownSetting {
            label: s("When the timeout passes"),
            description: s("What Claude is told about the request."),
            value: s("Deny and keep going"),
        },
        model: None,
        tool_timeouts: pairs(
            "Per-tool timeouts",
            &[
                ("Bash", "30 s"),
                ("Edit", "120 s"),
                ("Write", "120 s"),
                ("WebFetch", "45 s"),
            ],
            "Add a tool",
        ),
        always_allow: pairs(
            "Always allow",
            &[
                ("cargo test", "clerse"),
                ("make test", "eecs482-p3-pager"),
                ("git status", "all workspaces"),
                ("Edit src/**", "clerse"),
            ],
            "Add a rule",
        ),
        toggles: vec![
            toggle("Ask before edits outside the workspace", true),
            toggle("Ask before network access", true),
            toggle("Show waiting requests on the desktop bar", true),
            toggle("Deny pending requests when the daemon restarts", false),
        ],
        saved_to: s("~/.config/clerse/settings.toml"),
        hints: vec![
            hint("j k", "move"),
            hint("h l", "change"),
            hint("esc", "close"),
        ],
    }
}
