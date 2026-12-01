//! menu-1..4 and misc-5..7 as data, transcribed from design/menu/*.png and design/misc/*.png.
//! The shell and the workspace rows are built once; each screen applies its own differences
//! (current sidebar row, view switch, status line) on top.

use crate::menu::*;
use crate::scene::{Dot, Span};

pub fn load(name: &str) -> Option<MenuScene> {
    // "<name>-collapsed": the same screen with the sidebar collapsed (shots; not in the gallery).
    // "<name>-details-closed": the side card collapsed to its strip.
    if let Some(base) = name.strip_suffix("-details-closed") {
        let mut sc = load(base)?;
        sc.screen.as_mut()?.side_open = false;
        return Some(sc);
    }
    if let Some(base) = name.strip_suffix("-collapsed") {
        let mut sc = load(base)?;
        sc.screen.as_mut()?.shell.sidebar.collapsed = true;
        return Some(sc);
    }
    let screen = |shell, main, side| MenuScene {
        backdrop: Backdrop::None,
        screen: Some(Screen {
            shell,
            main,
            side,
            side_open: true,
        }),
        overlay: None,
    };
    let overlay = |backdrop, o| MenuScene {
        backdrop,
        screen: None,
        overlay: Some(o),
    };
    Some(match name {
        "menu-1" => screen(
            shell(
                Some("Home"),
                status("Home", "1 of 13", "Sorted by last active", &MENU1_HINTS),
            ),
            Main::Home(home()),
            Some(Side::Workspace(workspace_card())),
        ),
        "menu-4" => screen(
            shell(
                Some("Home"),
                status(
                    "3 marked",
                    "Moving to a collection",
                    "",
                    &[
                        ("space", "mark"),
                        ("v", "range"),
                        ("m", "move"),
                        ("esc", "clear"),
                    ],
                ),
            ),
            Main::Organize(organize()),
            Some(Side::Move(move_panel())),
        ),
        "misc-5" => overlay(Backdrop::Canvas1, Overlay::Palette(palette())),
        "misc-6" => {
            let mut sh = shell(
                Some("Waiting on you"),
                status(
                    "Waiting on you",
                    "1 of 4",
                    "Sorted by time left",
                    &[("j k", "move"), ("y a n", "decide"), ("↵", "open")],
                ),
            );
            // The inbox shows 4 where the other screens show 1.
            if let Some(n) = sh
                .sidebar
                .nav
                .iter_mut()
                .find(|n| n.label == "Waiting on you")
            {
                n.count = Some(4);
            }
            screen(sh, Main::Inbox(inbox()), Some(Side::Request(request())))
        }
        "misc-7" => overlay(Backdrop::Menu1, Overlay::Settings(Box::new(settings()))),
        _ => return None,
    })
}

// ---- small constructors -----------------------------------------------------------------------

fn s(x: &str) -> String {
    x.to_string()
}

fn t(x: &str) -> Span {
    Span::plain(x)
}

fn c(x: &str) -> Span {
    Span::plain(x).code()
}

fn btn(key: &str, label: &str, style: BtnStyle) -> Btn {
    Btn {
        key: s(key),
        label: s(label),
        style,
    }
}

fn hint(keys: &str, label: &str) -> Hint {
    Hint {
        keys: s(keys),
        label: s(label),
    }
}

fn head(label: &str, count: u32) -> Head {
    Head {
        label: s(label),
        count: Some(count),
        unit: None,
    }
}

fn head_unit(label: &str, count: u32, unit: &str) -> Head {
    Head {
        unit: Some(s(unit)),
        ..head(label, count)
    }
}

fn chip(label: &str) -> Chip {
    Chip {
        label: s(label),
        count: None,
        glyph: None,
        dropdown: false,
        selected: false,
    }
}

fn dropdown(label: &str) -> Chip {
    Chip {
        dropdown: true,
        ..chip(label)
    }
}

fn counted(label: &str, count: u32, glyph: Option<Glyph>, selected: bool) -> Chip {
    Chip {
        count: Some(count),
        glyph,
        selected,
        ..chip(label)
    }
}

fn kv(key: &str, value: &str, mono: bool) -> Kv {
    Kv {
        key: s(key),
        value: s(value),
        mono,
    }
}

fn tabs(items: &[&str]) -> Tabs {
    Tabs {
        items: items.iter().map(|i| s(i)).collect(),
        selected: 0,
    }
}

fn file(glyph: Glyph, name: &str, hint: Option<&str>, meta: RowMeta) -> FileRow {
    FileRow {
        glyph,
        name: s(name),
        hint: hint.map(s),
        meta,
    }
}

fn nav(glyph: Glyph, label: &str, count: Option<u32>) -> NavRow {
    NavRow {
        glyph,
        label: s(label),
        count,
        alert: false,
        current: false,
    }
}

fn status(location: &str, position: &str, extra: &str, hints: &[(&str, &str)]) -> StatusLine {
    StatusLine {
        location: s(location),
        position: s(position),
        extra: s(extra),
        hints: hints.iter().map(|(k, l)| hint(k, l)).collect(),
    }
}

const MENU1_HINTS: [(&str, &str); 5] = [
    ("j k", "move"),
    ("↵", "open"),
    ("space", "mark"),
    ("i", "details"),
    ("/", "filter"),
];

// ---- shell ------------------------------------------------------------------------------------

/// The top bar and sidebar every menu screen shares. `current` is the label of the grey-pill row
/// (a nav row or a collection).
fn shell(current: Option<&str>, status: StatusLine) -> Shell {
    let mut waiting = nav(Glyph::Alert, "Waiting on you", Some(1));
    waiting.alert = true;
    let mut sidebar = Sidebar {
        new_label: s("New"),
        nav: vec![
            nav(Glyph::Home, "Home", None),
            nav(Glyph::Clock, "Recent", None),
            nav(Glyph::Star, "Starred", Some(3)),
            nav(Glyph::Running, "Running", Some(3)),
            nav(Glyph::Archive, "Archive", Some(4)),
            nav(Glyph::Trash, "Trash", None),
        ],
        collections_header: s("Collections"),
        collections: [
            ("Clerse", 3),
            ("Desktop", 3),
            ("School", 1),
            ("Career", 1),
            ("Learning", 2),
            ("Unsorted", 3),
        ]
        .iter()
        .map(|(n, k)| nav(Glyph::Folder, n, Some(*k)))
        .collect(),
        waiting,
        canvas_label: s("Canvas"),
        collapsed: false,
        daemon: s("Daemon running"),
        daemon_detail: s("13 workspaces, 81 chats"),
        note: s("sample data"),
    };
    for n in sidebar
        .nav
        .iter_mut()
        .chain(sidebar.collections.iter_mut())
        .chain(std::iter::once(&mut sidebar.waiting))
    {
        n.current = Some(n.label.as_str()) == current;
    }
    // The current collection's folder is drawn open.
    for n in sidebar.collections.iter_mut().filter(|n| n.current) {
        n.glyph = Glyph::FolderOpen;
    }
    Shell {
        top: TopBar {
            search_placeholder: s("Search workspaces, chats and files"),
            search_key: s("ctrl k"),
            live: 4,
        },
        sidebar,
        status,
    }
}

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

fn home() -> Home {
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

fn workspace_card() -> WorkspaceCard {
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

// ---- menu-2: columns ----------------------------------------------------------------------------

fn organize() -> Organize {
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

fn move_panel() -> MovePanel {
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

fn palette() -> Palette {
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

fn pending(glyph: Glyph, command: &str, sub: &str, kind: &str, left: &str) -> PendingRow {
    PendingRow {
        glyph,
        command: s(command),
        sub: s(sub),
        kind: s(kind),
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

fn inbox() -> Inbox {
    use Verdict::*;
    let mut first = pending(
        Glyph::Terminal,
        "cargo clippy -p clerse-daemon -- -D warnings",
        "clerse / Permission timeouts, Claude Code",
        "Command",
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
        sort: dropdown("Time left"),
        pending_label: s("Pending"),
        pending: vec![
            first,
            pending(
                Glyph::Terminal,
                "valgrind --leak-check=full ./pager_test",
                "eecs482-p3-pager / Clock algorithm, Claude Code",
                "Command",
                "1:12",
            ),
            pending(
                Glyph::Diff,
                "Edit ~/.config/quickshell/shell.qml",
                "quickshell-bar / Battery widget, Codex CLI",
                "Edit",
                "2:30",
            ),
            pending(
                Glyph::Search,
                "Fetch wiki.hyprland.org/Configuring/Binds",
                "dotfiles / Hypr keybinds, Claude Code",
                "Network",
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
    }
}

fn request() -> RequestPane {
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

fn settings() -> Settings {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::all_names;

    const NAMES: [&str; 5] = ["menu-1", "menu-4", "misc-5", "misc-6", "misc-7"];

    fn scene(n: &str) -> MenuScene {
        load(n).unwrap_or_else(|| panic!("{n}"))
    }

    fn main_of(n: &str) -> Main {
        scene(n).screen.unwrap().main
    }

    #[test]
    fn all_five_validate_and_are_listed() {
        for n in NAMES {
            assert_eq!(scene(n).validate(), Ok(()), "{n}");
            assert!(all_names().contains(&n), "{n}");
        }
        assert!(load("menu-9").is_none());
    }

    #[test]
    fn the_cursor_is_the_one_the_mockup_shows() {
        for (n, want) in [
            ("menu-1", "clerse"),
            ("menu-4", "School"),
            ("misc-5", "Branch from this message"),
            ("misc-6", "cargo clippy -p clerse-daemon -- -D warnings"),
            ("misc-7", "Approval timeout"),
        ] {
            assert_eq!(scene(n).cursors(), [want], "{n}");
        }
    }

    #[test]
    fn overlays_name_their_backdrop() {
        assert_eq!(scene("misc-5").backdrop, Backdrop::Canvas1);
        assert_eq!(scene("misc-7").backdrop, Backdrop::Menu1);
        assert_eq!(scene("menu-1").backdrop, Backdrop::None);
    }

    #[test]
    fn thirteen_workspaces_in_both_tables() {
        let Main::Home(h) = main_of("menu-1") else {
            panic!()
        };
        assert_eq!(h.table.rows().count(), 13);
        assert_eq!(h.table_head.count, Some(13));
        let Main::Organize(o) = main_of("menu-4") else {
            panic!()
        };
        assert_eq!(o.table.rows().count(), 13);
        assert_eq!(
            h.table.rows().map(|r| &r.name).collect::<Vec<_>>(),
            o.table.rows().map(|r| &r.name).collect::<Vec<_>>()
        );
    }

    #[test]
    fn sidebar_collection_counts_match_the_workspace_table() {
        let sc = scene("menu-1");
        let Main::Home(h) = &sc.screen.as_ref().unwrap().main else {
            panic!()
        };
        for col in &sc.screen.as_ref().unwrap().shell.sidebar.collections {
            let n = h.table.rows().filter(|r| r.collection == col.label).count();
            assert_eq!(Some(n as u32), col.count, "{}", col.label);
        }
    }

    #[test]
    fn menu_4_marks_three_and_groups_6_5_2() {
        let Main::Organize(o) = main_of("menu-4") else {
            panic!()
        };
        let marked: Vec<_> = o
            .table
            .rows()
            .filter(|r| r.marked)
            .map(|r| &r.name)
            .collect();
        assert_eq!(marked, ["eecs482-p4-fs", "linalg-notes", "class-planner"]);
        assert_eq!(o.selection.count, 3);
        let sizes: Vec<_> = o.table.groups.iter().map(|g| g.rows.len()).collect();
        assert_eq!(sizes, [6, 5, 2]);
        // No table row is the cursor: the Move panel's School row is.
        assert!(o.table.rows().all(|r| !r.cursor));
    }

    #[test]
    fn move_panel_after_list_adds_up() {
        let sc = scene("menu-4");
        let Some(Side::Move(m)) = sc.screen.unwrap().side else {
            panic!()
        };
        let school = m.collections.iter().find(|c| c.name == "School").unwrap();
        let moving = m.after.iter().filter(|a| a.note == "moving in").count() as u32;
        assert_eq!(school.count + moving, m.after_head.count.unwrap());
    }

    #[test]
    fn palette_lists_nine_rows_for_nine_matches() {
        let Some(Overlay::Palette(p)) = scene("misc-5").overlay else {
            panic!()
        };
        assert_eq!(p.groups.iter().map(|g| g.rows.len()).sum::<usize>(), 9);
        assert_eq!(p.matches, 9);
        let attach = &p.groups[1].rows[1];
        assert_eq!(
            attach
                .label
                .get(attach.matched.unwrap().0..attach.matched.unwrap().1),
            Some("br")
        );
        assert_eq!(attach.matched, Some((16, 18)));
    }

    #[test]
    fn inbox_counts() {
        let Main::Inbox(i) = main_of("misc-6") else {
            panic!()
        };
        assert_eq!((i.pending.len(), i.decided.len()), (4, 6));
        let sc = scene("misc-6");
        let Some(Side::Request(r)) = sc.screen.unwrap().side else {
            panic!()
        };
        assert_eq!((r.changes.len(), r.earlier.len()), (2, 3));
        assert!((r.fraction - 0.683).abs() < 0.01);
    }

    #[test]
    fn settings_slider_sits_at_sixty() {
        let Some(Overlay::Settings(s)) = scene("misc-7").overlay else {
            panic!()
        };
        assert!((s.timeout.fraction() - 0.4545).abs() < 0.001);
        assert_eq!(s.toggles.iter().filter(|t| t.on).count(), 3);
    }

    #[test]
    fn validate_rejects_a_second_cursor() {
        let mut sc = scene("menu-1");
        let Some(Screen {
            main: Main::Home(h),
            ..
        }) = &mut sc.screen
        else {
            panic!()
        };
        h.table.groups[0].rows[1].cursor = true;
        assert!(sc.validate().is_err());
    }
}
