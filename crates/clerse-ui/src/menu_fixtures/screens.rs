//! The menu mockup screens: workspaces, Home, Organize, palette, inbox, settings.

use super::*;

// ---- workspaces (menu-1, menu-4) --------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn ws(
    name: &str,
    collection: &str,
    threads: u32,
    agent: &str,
    last: &str,
    status: Option<(Dot, &str)>,
) -> WsRow {
    WsRow {
        name: s(name),
        collection: s(collection),
        threads,
        agent: s(agent),
        last_active: s(last),
        status: status.map(|(d, w)| (d, s(w))),
        marked: false,
        cursor: false,
    }
}

/// The 13 workspaces, most recently active first. menu-1 shows the first 12 (the card cuts the
/// list); the 13th is menu-4's last row.
fn workspaces() -> Vec<WsRow> {
    let cc = "Claude Code";
    let cx = "Codex CLI";
    vec![
        ws(
            "clerse",
            "Clerse",
            16,
            cc,
            "4 min ago",
            Some((Dot::Waiting, "waiting on you")),
        ),
        ws(
            "quickshell-bar",
            "Desktop",
            5,
            cx,
            "12 min ago",
            Some((Dot::Running, "running")),
        ),
        ws(
            "eecs482-p3-pager",
            "School",
            7,
            cc,
            "20 min ago",
            Some((Dot::Running, "running")),
        ),
        ws("nvim-config", "Desktop", 3, cc, "1 h ago", None),
        ws("dotfiles", "Desktop", 9, cc, "3 h ago", None),
        ws("eecs482-p4-fs", "Unsorted", 2, cc, "today 9:12", None),
        ws("optiver-oa-prep", "Career", 5, cc, "yesterday", None),
        ws("qt-rust-bridge", "Learning", 4, cx, "yesterday", None),
        ws("gpui-playground", "Clerse", 4, cc, "2 days ago", None),
        ws("linalg-notes", "Unsorted", 1, cc, "Nov 25", None),
        ws("gitoxide-worktrees", "Learning", 6, cc, "Nov 24", None),
        ws("class-planner", "Unsorted", 3, cx, "Nov 20", None),
        ws("cpp-hotpath-ports", "Clerse", 8, cc, "Nov 19", None),
    ]
}

fn table(checkbox: bool, groups: Vec<WsGroup>) -> WsTable {
    let col = |n: &str| Column { name: s(n) };
    WsTable {
        columns: ["Name", "Collection", "Chats", "Last active", "Status"]
            .iter()
            .map(|n| col(n))
            .collect(),
        sorted: 3,
        asc: false,
        checkbox,
        groups,
    }
}

fn pickup(
    workspace: &str,
    collection: &str,
    dot: Dot,
    title: &str,
    body: Vec<Span>,
    status: &str,
    time: &str,
) -> Pickup {
    Pickup {
        workspace: s(workspace),
        collection: s(collection),
        dot,
        title: s(title),
        body,
        status: s(status),
        time: s(time),
    }
}

pub(super) fn home() -> Home {
    let mut rows = workspaces();
    rows[0].cursor = true;
    Home {
        title: s("Home"),
        filters: ["Status", "Agent"].iter().map(|n| dropdown(n)).collect(),
        menu: None,
        pickup_label: s("Suggested"),
        pickups_open: true,
        pickups: vec![
            pickup(
                "clerse",
                "Clerse",
                Dot::Waiting,
                "Permission timeouts",
                vec![
                    t("Wants to run "),
                    c("cargo clippy"),
                    t(" before it finishes. Settings change is done."),
                ],
                "Waiting on you",
                "41 s left",
            ),
            pickup(
                "eecs482-p3-pager",
                "School",
                Dot::Running,
                "Clock algorithm",
                vec![t(
                    "Second-chance clock over resident pages. make test is running, 11 of 14 passing.",
                )],
                "Running",
                "0:48",
            ),
            pickup(
                "quickshell-bar",
                "Desktop",
                Dot::Running,
                "Battery widget",
                vec![t(
                    "Reading UPower over D-Bus so the bar updates without polling.",
                )],
                "Running in Codex CLI",
                "0:52",
            ),
        ],
        table_head: head("All workspaces", 13),
        table: table(false, vec![WsGroup { header: None, rows }]),
    }
}

fn thread(dot: Dot, name: &str, right: &str) -> ThreadRow {
    ThreadRow {
        dot,
        agent: s("Claude Code"),
        name: s(name),
        note: None,
        right: s(right),
        cursor: false,
    }
}

pub(super) fn workspace_card() -> WorkspaceCard {
    WorkspaceCard {
        title: s("clerse"),
        path: s("~/code/clerse"),
        tabs: tabs(&["Details", "Activity"]),
        recent_head: head("Recent chats", 16),
        recent: vec![
            thread(Dot::Waiting, "Permission timeouts", "waiting"),
            thread(Dot::Running, "Per-tool timeouts", "writing"),
            thread(Dot::Idle, "Survive a daemon restart", "1 h"),
            thread(Dot::Idle, "Permission bridge", "3 h"),
            thread(Dot::Idle, "Fork primitive", "1 d"),
        ],
        details: vec![
            kv("Collection", "Clerse", false),
            kv("Agent", "Claude Code, Opus 5.5", false),
            kv("Chats", "16, with 3 branches open", false),
            kv("Files", "23 attached", false),
            kv("Last opened", "4 min ago", false),
            kv("Created", "Nov 2", false),
        ],
        latest_head: head("Latest files", 23),
        latest: vec![
            file(Glyph::Diff, "ipc.rs", None, RowMeta::Delta(38, 12)),
            file(Glyph::Diff, "settings.rs", None, RowMeta::Delta(22, 4)),
            file(
                Glyph::Terminal,
                "cargo test",
                None,
                RowMeta::Text(s("14 passed")),
            ),
            file(
                Glyph::FileText,
                "design-v0.pdf",
                None,
                RowMeta::Text(s("12 pages")),
            ),
        ],
        footer: vec![
            btn("↵", "Open", BtnStyle::Raised),
            btn("c", "Canvas", BtnStyle::Ghost),
            btn("r", "Reader", BtnStyle::Ghost),
        ],
    }
}

// ---- Organize (menu-2) ----------------------------------------------------------------------------

pub(super) fn organize() -> Organize {
    let mut rows = workspaces();
    for r in &mut rows {
        r.marked = ["eecs482-p4-fs", "linalg-notes", "class-planner"].contains(&r.name.as_str());
    }
    let mut it = rows.into_iter();
    let mut take = |n: usize| it.by_ref().take(n).collect::<Vec<_>>();
    let groups = vec![
        WsGroup {
            header: Some((s("Today"), 6)),
            rows: take(6),
        },
        WsGroup {
            header: Some((s("This week"), 5)),
            rows: take(5),
        },
        WsGroup {
            header: Some((s("Earlier"), 2)),
            rows: take(2),
        },
    ];
    Organize {
        selection: SelectionBar {
            count: 3,
            actions: vec![
                btn("m", "Move to", BtnStyle::Raised),
                btn("s", "Star", BtnStyle::Ghost),
                btn("a", "Archive", BtnStyle::Ghost),
                btn("d", "Move to trash", BtnStyle::Danger),
            ],
            trailing: hint("ctrl a", "Select all"),
        },
        head: head("All workspaces", 13),
        table: table(true, groups),
    }
}

pub(super) fn move_panel() -> MovePanel {
    let coll = |n: &str, k: u32, cursor: bool| CollectionRow {
        name: s(n),
        count: k,
        cursor,
    };
    let after = |n: &str, note: &str| AfterRow {
        name: s(n),
        note: s(note),
    };
    MovePanel {
        title: s("Move 3 workspaces"),
        items: [
            ("eecs482-p4-fs", "Unsorted"),
            ("linalg-notes", "Unsorted"),
            ("class-planner", "Unsorted"),
        ]
        .iter()
        .map(|(a, b)| (s(a), s(b)))
        .collect(),
        filter: Field {
            placeholder: s("Filter collections"),
            caret: true,
            key: s("esc"),
        },
        collections_label: s("Collections"),
        collections: vec![
            coll("School", 1, true),
            coll("Clerse", 3, false),
            coll("Desktop", 3, false),
            coll("Career", 1, false),
            coll("Learning", 2, false),
        ],
        new_collection: s("New collection"),
        after_head: head("School after the move", 4),
        after: vec![
            after("eecs482-p3-pager", "already here"),
            after("eecs482-p4-fs", "moving in"),
            after("linalg-notes", "moving in"),
            after("class-planner", "moving in"),
        ],
        footer: vec![
            btn("↵", "Move here", BtnStyle::Raised),
            btn("tab", "Open folder", BtnStyle::Ghost),
        ],
    }
}

// ---- misc-5: palette ------------------------------------------------------------------------------

/// A row whose label contains `typed`: the first case-insensitive occurrence is the match.
fn prow(glyph: Glyph, label: &str, hint: Option<&str>, keys: &[&str]) -> PaletteRow {
    let at = label.to_ascii_lowercase().find("br");
    PaletteRow {
        glyph,
        label: s(label),
        matched: at.map(|i| (i, i + 2)),
        hint: hint.map(s),
        keys: keys.iter().map(|k| s(k)).collect(),
        cursor: false,
    }
}

pub(super) fn palette() -> Palette {
    let group = |label: &str, rows: Vec<PaletteRow>| PaletteGroup {
        label: s(label),
        rows,
    };
    let mut first = prow(
        Glyph::Branch,
        "Branch from this message",
        Some("starts a new window beside it"),
        &["ctrl", "b"],
    );
    first.cursor = true;
    Palette {
        scope: s("Permission timeouts, turn 12"),
        typed: s("br"),
        esc: s("esc"),
        groups: vec![
            group(
                "Chat",
                vec![
                    first,
                    prow(
                        Glyph::Branch,
                        "Branch from an earlier turn",
                        Some("pick a turn"),
                        &[],
                    ),
                    prow(
                        Glyph::ChevronDown,
                        "Park branch: Survive a daemon restart",
                        Some("folds it into Parked"),
                        &["p"],
                    ),
                    prow(
                        Glyph::Workflow,
                        "Open branch map",
                        Some("16 chats"),
                        &["g", "b"],
                    ),
                ],
            ),
            group(
                "Attach",
                vec![
                    prow(
                        Glyph::FolderTree,
                        "Browse files and attach",
                        Some("opens the file tree"),
                        &["a"],
                    ),
                    prow(
                        Glyph::FileText,
                        "Attach PDF from browser downloads",
                        None,
                        &[],
                    ),
                ],
            ),
            group(
                "Claude Code",
                vec![
                    prow(
                        Glyph::Terminal,
                        "/review branch changes",
                        Some("slash command"),
                        &[],
                    ),
                    prow(
                        Glyph::Refresh,
                        "Rerun last command in a new branch",
                        Some("cargo test"),
                        &[],
                    ),
                ],
            ),
            group(
                "Model",
                vec![prow(
                    Glyph::Gear,
                    "Switch model for this branch",
                    Some("Opus 5.5"),
                    &["ctrl", "m"],
                )],
            ),
        ],
        hints: vec![
            hint("↵", "run"),
            hint("tab", "more options"),
            hint("ctrl k", "search everything"),
        ],
        matches: 9,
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
