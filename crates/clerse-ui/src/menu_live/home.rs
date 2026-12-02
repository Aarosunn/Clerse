//! Home: the shell, workspace rows and cards, pickups, chips and decided rows.

use super::*;

pub(super) fn screen(cx: &Ctx, cur: bool) -> Screen {
    let n = |len: usize, i: Option<usize>| match i {
        Some(i) if len > 0 => format!("{} of {len}", i + 1),
        _ => plural(len, "item"),
    };
    let (main, side, current, status) = match cx.s.screen {
        MenuScreen::Home => {
            let pos = cx.sel.and_then(|i| cx.shown.iter().position(|&j| j == i));
            (
                Main::Home(home(cx, cur && !cx.s.chats)),
                cx.ws()
                    .map(|w| Side::Workspace(workspace_card(cx, w, cur && cx.s.chats))),
                Current::Home,
                StatusLine {
                    location: s(cx.s.home_view.label()),
                    position: n(cx.shown.len(), pos),
                    extra: cx.s.toast.clone().unwrap_or_else(|| cx.s.ui.sort_label()),
                    hints: home_hints(cx.s),
                },
            )
        }
        MenuScreen::Inbox => {
            let p = cx.pending();
            let r = cx.request();
            let pos = r.and_then(|r| p.iter().position(|x| x.request_id == r.request_id));
            (
                Main::Inbox(inbox(cx, &p, r, cur)),
                r.map(|r| Side::Request(request_pane(cx, r))),
                Current::Inbox,
                StatusLine {
                    location: s("Waiting on you"),
                    position: n(p.len(), pos),
                    extra: cx
                        .s
                        .toast
                        .clone()
                        .unwrap_or_else(|| s("Sorted by time left")),
                    // The mockup's three (misc-6): with more, the hints ran into "Sorted by time
                    // left" at 1600 px. `N` keeps its keycap on the request pane's button.
                    hints: vec![
                        hint("j k", "move"),
                        hint("y a n", "decide"),
                        hint("↵", "open"),
                    ],
                },
            )
        }
    };
    Screen {
        shell: shell(cx, current, status),
        main,
        side,
        side_open: !cx.s.details_collapsed,
    }
}

/// Home's footer keys: the chat list's own while it has the cursor.
pub(super) fn home_hints(st: &MenuState) -> Vec<Hint> {
    if st.home_view == HomeView::Trash && !st.chats {
        return vec![
            hint("j k", "move"),
            hint("↵", "restore"),
            hint("u", "undo"),
            hint("/", "search"),
        ];
    }
    if st.chats {
        return vec![
            hint("j k", "move"),
            hint("↵", "open"),
            hint("* z", "star archive"),
            hint("d d", "trash"),
            hint("h", "back"),
        ];
    }
    vec![
        hint("j k", "move"),
        hint("↵", "open"),
        hint("l", "chats"),
        hint("* z m", "star archive collection"),
        hint("d d", "trash"),
        hint("u", "undo"),
        hint("/", "search"),
        hint("f", "filter"),
    ]
}

/// The sidebar row drawn as the grey pill.
#[derive(PartialEq)]
pub(super) enum Current {
    Home,
    Inbox,
    Ws(ProjectId),
}

pub(super) fn shell(cx: &Ctx, current: Current, status: StatusLine) -> Shell {
    let live = cx.live;
    let nav = |glyph, label: &str, count, alert, current| NavRow {
        glyph,
        label: s(label),
        count,
        alert,
        current,
    };
    let threads: usize = cx.all.iter().map(Ws::chat_count).sum();
    let filtering = cx.s.editing == Editing::Filter || !cx.s.filter.is_empty();
    Shell {
        top: TopBar {
            search_placeholder: if cx.s.editing == Editing::Collection {
                format!("collection: {}", cx.s.text)
            } else if filtering {
                format!("/{}", cx.s.filter)
            } else if cx.s.screen == MenuScreen::Inbox {
                s("Search requests")
            } else {
                format!("Search {}", cx.s.home_view.label())
            },
            search_key: s("/"),
            live: 0,
        },
        sidebar: Sidebar {
            new_label: s("New"),
            nav: {
                let view = cx.s.home_view;
                let count = |v: HomeView| {
                    let n = live.projects.iter().filter(|p| v.passes(p)).count() as u32;
                    (n > 0).then_some(n)
                };
                let here = |v: HomeView| current == Current::Home && view == v;
                vec![
                    nav(Glyph::Home, "Home", None, false, here(HomeView::All)),
                    nav(
                        Glyph::Star,
                        "Starred",
                        count(HomeView::Starred),
                        false,
                        here(HomeView::Starred),
                    ),
                    nav(
                        Glyph::Archive,
                        "Archive",
                        count(HomeView::Archive),
                        false,
                        here(HomeView::Archive),
                    ),
                    nav(
                        Glyph::Trash,
                        "Trash",
                        count(HomeView::Trash),
                        false,
                        here(HomeView::Trash),
                    ),
                ]
            },
            collections_header: s("Workspaces"),
            collections: cx
                .all
                .iter()
                .filter(|w| w.p.state == ItemState::Active)
                .map(|w| {
                    let on = current == Current::Ws(w.p.id);
                    nav(
                        if on { Glyph::FolderOpen } else { Glyph::Folder },
                        &w.p.name,
                        Some(w.chat_count() as u32),
                        false,
                        on,
                    )
                })
                .collect(),
            waiting: {
                let n = waiting(live, cx.s).count();
                nav(
                    Glyph::Alert,
                    "Waiting on you",
                    (n > 0).then_some(n as u32),
                    n > 0,
                    current == Current::Inbox,
                )
            },
            canvas_label: s("Canvas"),
            collapsed: cx.s.sidebar_collapsed,
            daemon: s(if live.connected {
                "Daemon running"
            } else {
                "Daemon not connected"
            }),
            daemon_detail: format!(
                "{}, {}",
                plural(cx.all.len(), "workspace"),
                plural(threads, "chat")
            ),
            note: String::new(),
        },
        status,
    }
}

pub(super) fn ws_row(cx: &Ctx, w: &Ws, cursor: bool) -> WsRow {
    WsRow {
        name: if w.p.starred {
            format!("★ {}", w.p.name)
        } else {
            w.p.name.clone()
        },
        collection: w.p.collection.clone().unwrap_or_else(|| s("—")),
        threads: w.chat_count() as u32,
        agent: s(AGENT),
        last_active: relative_time(w.last, cx.live.now_ms),
        status: match w.dot {
            Dot::Waiting => Some((Dot::Waiting, s("waiting on you"))),
            Dot::Running => Some((Dot::Running, s("running"))),
            _ => None,
        },
        marked: false,
        cursor,
    }
}

pub(super) fn home(cx: &Ctx, cur: bool) -> Home {
    let rows: Vec<WsRow> = cx
        .shown
        .iter()
        .map(|&i| ws_row(cx, &cx.all[i], cur && Some(i) == cx.sel))
        .collect();
    let ui = &cx.s.ui;
    let menu = match ui.open {
        Some((MenuKind::Filter(f), cursor)) => {
            Some((f, drop_menu(ui, MenuKind::Filter(f), cursor)))
        }
        _ => None,
    };
    Home {
        title: s(cx.s.home_view.label()),
        filters: (0..FILTERS.len())
            .map(|f| Chip {
                label: ui.chip_label(f),
                count: None,
                glyph: None,
                dropdown: true,
                selected: ui.filters[f] != 0,
            })
            .collect(),
        menu,
        pickup_label: s("Suggested"),
        pickups: pickups(cx),
        pickups_open: !cx.s.suggested_collapsed,
        table_head: head("All workspaces", rows.len()),
        table: WsTable {
            columns: ["Name", "Collection", "Chats", "Last active", "Status"]
                .iter()
                .map(|n| Column { name: s(n) })
                .collect(),
            sorted: ui.sort.0,
            asc: ui.sort.1,
            checkbox: false,
            groups: vec![WsGroup { header: None, rows }],
        },
    }
}

/// The rows of the open dropdown `kind`.
pub(super) fn drop_menu(ui: &MenuUi, kind: MenuKind, cursor: usize) -> DropMenu {
    DropMenu {
        rows: options(kind)
            .iter()
            .enumerate()
            .map(|(i, o)| (s(o), ui.chosen(kind) == Some(i)))
            .collect(),
        cursor,
    }
}

/// The three most recent threads, those waiting on you or running first. Home's search
/// filters them too (workspace or chat name), like the table (V010-SPEC 9).
pub(super) fn pickup_picks<'a>(cx: &'a Ctx) -> Vec<(&'a Ws<'a>, &'a Th<'a>)> {
    let f = if target_of(cx.s) == Target::Ws {
        cx.s.filter.as_str()
    } else {
        ""
    };
    // The page's own workspaces (the table's rows: Starred lists starred workspaces), and on
    // Home and Starred only live chats: a trashed or archived chat is not suggested there.
    let live_only = matches!(cx.s.home_view, HomeView::All | HomeView::Starred);
    let fits = |t: &Th| !live_only || t.state == ItemState::Active;
    let mut all: Vec<(&Ws, &Th)> = (cx.shown.iter())
        .map(|&i| &cx.all[i])
        .flat_map(|w| w.threads.iter().map(move |t| (w, t)))
        // Chats only, as the Hub counts them: a branch is not a card of its own.
        .filter(|(_, t)| t.is_chat() && fits(t))
        .filter(|(w, t)| hit(&format!("{} {}", w.p.name, t.title), f))
        .collect();
    all.sort_by_key(|(w, t)| (t.dot == Dot::Idle, -t.last, w.p.id, t.head));
    all.truncate(3);
    all
}

pub(super) fn pickups(cx: &Ctx) -> Vec<Pickup> {
    let now = cx.live.now_ms;
    pickup_picks(cx)
        .into_iter()
        .map(|(w, th)| {
            let body = match th.request {
                Some(r) => vec![t("Waiting for approval: "), c(&ask(r).command)],
                None => th
                    .reply()
                    .map(|r| markdown::excerpt(r, EXCERPT))
                    .unwrap_or_default(),
            };
            Pickup {
                workspace: w.p.name.clone(),
                collection: String::new(),
                dot: th.dot,
                title: th.title.clone(),
                body,
                status: s(status_word(th.dot)),
                time: match th.request {
                    Some(r) => format!("{} s left", secs_left(r, now)),
                    None => th.running_for(now).unwrap_or_else(|| short(th.last, now)),
                },
            }
        })
        .collect()
}

pub(super) fn workspace_card(cx: &Ctx, w: &Ws, cur: bool) -> WorkspaceCard {
    let now = cx.live.now_ms;
    let chats = cx.chats();
    let at = cx.chat();
    let here = cx.live.current == Some(w.p.id);
    let closed = chats.iter().filter(|&&i| w.threads[i].off_canvas).count();
    let mut files: Vec<(&Node, &ToolCall)> = w.threads.iter().flat_map(|t| t.tools()).collect();
    files.sort_by_key(|(n, _)| -n.created_at);
    let agent = match cx.live.model.as_deref().filter(|m| !m.is_empty()) {
        Some(m) => format!("{AGENT}, {m}"),
        None => s(AGENT),
    };
    let kv = |k: &str, v: String, mono| Kv {
        key: s(k),
        value: v,
        mono,
    };
    WorkspaceCard {
        title: w.p.name.clone(),
        path: w.p.path.clone(),
        tabs: Tabs {
            items: vec![s("Details"), s("Activity")],
            selected: cx.s.ui.tab,
        },
        recent_head: head(
            if here {
                "Chats on this canvas"
            } else {
                "Chats"
            },
            chats.len(),
        ),
        recent: chats
            .iter()
            .map(|&i| {
                let th = &w.threads[i];
                ThreadRow {
                    dot: th.dot,
                    agent: s(AGENT),
                    name: if th.starred {
                        format!("★ {}", th.title)
                    } else {
                        th.title.clone()
                    },
                    note: th.off_canvas.then(|| s("closed")),
                    right: th.right(now),
                    cursor: cur && Some(i) == at,
                }
            })
            .collect(),
        details: vec![
            kv(
                "Collection",
                w.p.collection.clone().unwrap_or_else(|| s("—")),
                false,
            ),
            kv("Agent", agent, false),
            kv(
                "Chats",
                if here {
                    format!("{}, {closed} closed", chats.len())
                } else {
                    chats.len().to_string()
                },
                false,
            ),
            kv("Files", format!("{} attached", files.len()), false),
            kv("Last active", relative_time(w.last, now), false),
            kv("Created", relative_time(w.p.created_at, now), false),
        ],
        latest_head: head("Latest files", files.len()),
        latest: files.iter().take(4).map(|(_, t)| file_row(t)).collect(),
        footer: vec![
            btn("↵", "Open", BtnStyle::Raised),
            btn("c", "Canvas", BtnStyle::Ghost),
            btn("r", "Reader", BtnStyle::Ghost),
        ],
    }
}

/// The inbox chips after All: label, kind word, glyph. Only kinds with a waiting request show.
pub(super) const KINDS: [(&str, &str, Glyph); 5] = [
    ("Commands", "Command", Glyph::Terminal),
    ("Edits", "Edit", Glyph::Diff),
    ("Network", "Network", Glyph::Search),
    ("Questions", "Question", Glyph::Message),
    ("Other", "Other", Glyph::Info),
];

/// The chips the inbox draws: All, then the kinds that have a waiting request (their kind
/// word, None for All), in [`KINDS`] order. A chosen kind stays while nothing of it waits, so
/// its empty text can say so.
pub(super) fn chips(
    live: &Live,
    st: &MenuState,
) -> Vec<(&'static str, Option<&'static str>, Option<Glyph>)> {
    let mut v = vec![("All", None, None)];
    for (label, kind, g) in KINDS {
        let n = waiting(live, st).filter(|r| ask(r).kind == kind).count();
        if n > 0 || st.ikind == Some(kind) {
            v.push((label, Some(kind), Some(g)));
        }
    }
    v
}

/// Decided requests of the last day: the inbox's "Decided today".
// ponytail: a rolling 24 h, not the local calendar day (no time-zone data in the UI); the
// daemon's `since` is 0 and the list is cut here. Upgrade: local midnight from the OS offset.
pub(super) fn decided_today(live: &Live) -> impl Iterator<Item = &DecidedPermission> {
    let since = live.now_ms - 86_400_000;
    live.decided.iter().filter(move |d| d.resolved_at >= since)
}

/// A decided request as a row: verdict, word, command; `workspace` for the inbox list.
pub(super) fn decided_row(cx: &Ctx, d: &DecidedPermission, workspace: bool) -> Decided {
    let (verdict, word) = match d.outcome {
        PermissionOutcome::Allowed if d.reason.contains("always") => {
            (Verdict::Rule, "Allowed always")
        }
        PermissionOutcome::Allowed => (Verdict::Allowed, "Allowed once"),
        PermissionOutcome::TimedOut => (Verdict::Denied, "Timed out, denied"),
        _ => (Verdict::Denied, "Denied"),
    };
    Decided {
        verdict,
        word: s(word),
        command: ask(&d.request).row,
        workspace: workspace.then(|| {
            cx.all
                .iter()
                .find(|w| w.p.id == d.request.project_id)
                .map_or_else(
                    || format!("workspace {}", d.request.project_id),
                    |w| w.p.name.clone(),
                )
        }),
        time: short(d.resolved_at, cx.live.now_ms),
    }
}
