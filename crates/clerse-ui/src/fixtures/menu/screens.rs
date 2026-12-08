//! The menu mockup screens: workspaces, Home, inbox, settings.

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

// ---- misc-6: inbox --------------------------------------------------------------------------------

fn pending(glyph: Glyph, command: &str, sub: &str, left: &str) -> PendingRow {
    PendingRow {
        glyph,
        command: s(command),
        sub: s(sub),
        left: s(left),
        cursor: false,
    }
}

fn decided(v: Verdict, word: &str, command: &str, workspace: Option<&str>, time: &str) -> Decided {
    Decided {
        verdict: v,
        word: s(word),
        command: s(command),
        workspace: workspace.map(s),
        time: s(time),
    }
}

pub(super) fn inbox() -> Inbox {
    use Verdict::*;
    let mut first = pending(
        Glyph::Terminal,
        "cargo clippy -p clerse-daemon -- -D warnings",
        "clerse / Permission timeouts, Claude Code",
        "0:41",
    );
    first.cursor = true;
    Inbox {
        head: head("Waiting on you", 4),
        filters: vec![
            counted("All", 4, None, true),
            counted("Commands", 2, Some(Glyph::Terminal), false),
            counted("Edits", 1, Some(Glyph::Diff), false),
            counted("Network", 1, Some(Glyph::Search), false),
        ],
        pending_label: s("Pending"),
        pending: vec![
            first,
            pending(
                Glyph::Terminal,
                "valgrind --leak-check=full ./pager_test",
                "eecs482-p3-pager / Clock algorithm, Claude Code",
                "1:12",
            ),
            pending(
                Glyph::Diff,
                "Edit ~/.config/quickshell/shell.qml",
                "quickshell-bar / Battery widget, Codex CLI",
                "2:30",
            ),
            pending(
                Glyph::Search,
                "Fetch wiki.hyprland.org/Configuring/Binds",
                "dotfiles / Hypr keybinds, Claude Code",
                "4:05",
            ),
        ],
        decided_head: head("Decided today", 6),
        decided: vec![
            decided(
                Allowed,
                "Allowed once",
                "cargo test -p clerse-daemon",
                Some("clerse"),
                "10:21",
            ),
            decided(
                Rule,
                "Allowed by rule",
                "Edit src/settings.rs",
                Some("clerse"),
                "10:14",
            ),
            decided(
                Denied,
                "Timed out, denied",
                "rm -rf target/debug",
                Some("gpui-playground"),
                "9:47",
            ),
            decided(
                Allowed,
                "Allowed once",
                "make test",
                Some("eecs482-p3-pager"),
                "9:30",
            ),
            decided(
                Denied,
                "Denied",
                "cargo add refinery",
                Some("clerse"),
                "9:02",
            ),
            decided(
                Rule,
                "Allowed by rule",
                "git status",
                Some("dotfiles"),
                "8:55",
            ),
        ],
        decided_open: true,
        empty: None,
    }
}

pub(super) fn request() -> RequestPane {
    use Verdict::*;
    let rule = |glyph, spans| RuleRow { glyph, spans };
    RequestPane {
        path: vec![s("clerse"), s("Permission timeouts")],
        left: s("41 s left"),
        title: s("Allow Claude to run this command?"),
        // 41 s of the 60 s default timeout.
        fraction: 41.0 / 60.0,
        command: s("cargo clippy -p clerse-daemon -- -D warnings"),
        said_label: s("Claude said"),
        said: vec![
            t("Added "),
            c("permission.timeout"),
            t(
                " to settings, clamped to 10–120 s. Pending requests are denied when the deadline passes. I'd like to run clippy before finishing.",
            ),
        ],
        changes_head: head_unit("Changes in this chat", 2, "files"),
        changes: vec![
            file(
                Glyph::Diff,
                "crates/daemon/src/ipc.rs",
                None,
                RowMeta::Delta(38, 12),
            ),
            file(
                Glyph::Diff,
                "crates/daemon/src/settings.rs",
                None,
                RowMeta::Delta(9, 1),
            ),
        ],
        rules_label: s("Rules"),
        rules: vec![
            rule(
                Glyph::Check,
                vec![c("cargo test"), t(" is always allowed in clerse")],
            ),
            rule(
                Glyph::Info,
                vec![t("No rule for "), c("cargo clippy"), t(" yet")],
            ),
            rule(
                Glyph::Clock,
                vec![t("Denied automatically at 60 s, the default timeout")],
            ),
        ],
        buttons: vec![
            vec![
                btn("y", "Allow once", BtnStyle::Raised),
                btn("a", "Always allow cargo clippy", BtnStyle::Raised),
                btn("n", "Deny", BtnStyle::Ghost),
            ],
            vec![
                btn("N", "Deny and tell Claude why", BtnStyle::Ghost),
                btn("↵", "Open chat", BtnStyle::Ghost),
            ],
        ],
        earlier_head: head("Earlier in this chat", 3),
        earlier: vec![
            decided(
                Allowed,
                "allowed once",
                "cargo test -p clerse-daemon",
                None,
                "10:21",
            ),
            decided(
                Rule,
                "allowed by rule",
                "Edit src/settings.rs",
                None,
                "10:14",
            ),
            decided(Denied, "denied", "cargo add refinery", None, "9:02"),
        ],
        why: None,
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
