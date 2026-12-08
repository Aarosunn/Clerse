//! Home: the shell, workspace rows, and the inbox's chips and decided rows.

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
                Main::Home(home(cx, cur)),
                None,
                Current::Home,
                // menu.js `status`: where you are, `n of m`, the extras (Range, marked, cut),
                // and the one `?` hint.
                StatusLine {
                    location: location_label(cx.live, cx.view),
                    position: format!("{} of {}", pos.map_or(0, |i| i + 1), cx.shown.len()),
                    extra: extras(cx),
                    hints: vec![hint("?", "keys")],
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
                // The Waiting screen keeps its own status until H6 redraws it.
                StatusLine {
                    location: s("Waiting on you"),
                    position: n(p.len(), pos),
                    extra: s("Sorted by time left"),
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
    }
}

/// The sidebar row drawn as the grey pill.
#[derive(PartialEq)]
pub(super) enum Current {
    Home,
    Inbox,
}

pub(super) fn shell(cx: &Ctx, current: Current, status: StatusLine) -> Shell {
    Shell {
        top: TopBar {
            // "Search {location}" (menu.js `searchHint`) while no filter is open.
            search_placeholder: if cx.s.screen == MenuScreen::Inbox {
                s("Search requests")
            } else {
                format!("Search {}", location_label(cx.live, cx.view))
            },
            filter: cx.s.filter.as_ref().map(|f| Filter {
                text: f.clone(),
                typing: cx.s.editing == Editing::Filter,
            }),
            search_key: None,
            live: 0,
        },
        sidebar: sidebar(cx, &current),
        status,
    }
}

/// The status pill's word and clock (menu.js `pill`): `running 1:03` counts up from the turn's
/// start, `waiting 41 s` down to the request's deadline (never below 0).
pub(super) fn pill(busy: Busy, now_ms: i64) -> (Dot, String) {
    match busy {
        Busy::Waiting { deadline_ms } => (
            Dot::Waiting,
            format!("waiting {} s", parts::secs_until(deadline_ms, now_ms)),
        ),
        Busy::Running { since_ms } => (
            Dot::Running,
            format!(
                "running {}",
                when::clock(((now_ms - since_ms).max(0) / 1000) as u64)
            ),
        ),
    }
}

/// The row of canvas `w`. `marked`: picked (a mark or the live range); `cut`: waiting for `p`.
pub(super) fn ws_row(cx: &Ctx, w: &Ws, cursor: bool, marked: bool, cut: bool) -> WsRow {
    WsRow {
        name: w.p.name.clone(),
        // Named by the daemon's list; "—" until it has come (or for an id it does not have).
        collection: cx
            .live
            .collections
            .iter()
            .find(|c| c.id == w.p.collection_id)
            .map_or_else(|| s("—"), |c| c.name.clone()),
        threads: w.chat_count() as u32,
        last_active: when::last_active(w.last, cx.live.now_ms, &cx.live.tz),
        status: w.busy.map(|b| pill(b, cx.live.now_ms)),
        marked,
        cut,
        cursor,
    }
}

pub(super) fn home(cx: &Ctx, cur: bool) -> Home {
    let (picked, cut) = (cx.picked(), cx.cut_rows());
    let rows: Vec<(when::Group, WsRow)> = cx
        .shown
        .iter()
        .map(|&i| {
            let w = &cx.all[i];
            let row = ws_row(
                cx,
                w,
                cur && Some(i) == cx.sel,
                picked.contains(&i),
                cut.contains(&i),
            );
            (when::group(w.last, cx.live.now_ms, &cx.live.tz), row)
        })
        .collect();
    let n = rows.len();
    let collection = match cx.view {
        HomeView::Collection(id) => cx.live.collections.iter().find(|c| c.id == id),
        _ => None,
    };
    // Day groups only on Recent itself with no filter open, even an empty one (menu.js
    // `grouped`). The rows come newest first, so each group is one run of them.
    let grouped = cx.view == HomeView::Recent && cx.s.filter.is_none();
    let mut groups: Vec<WsGroup> = vec![];
    let mut last = None;
    for (g, r) in rows {
        if !grouped {
            match groups.first_mut() {
                Some(one) => one.rows.push(r),
                None => groups.push(WsGroup {
                    header: None,
                    rows: vec![r],
                }),
            }
            continue;
        }
        if last != Some(g) {
            last = Some(g);
            groups.push(WsGroup {
                header: Some((s(g.label()), 0)),
                rows: vec![],
            });
        }
        let at = groups.last_mut().expect("pushed above");
        at.rows.push(r);
        if let Some((_, count)) = &mut at.header {
            *count += 1;
        }
    }
    Home {
        title: location_label(cx.live, cx.view),
        folder: collection.is_some(),
        // menu.js `homeScreen`: the rows shown, after the filter.
        table_head: head(
            match cx.view {
                HomeView::Recent => "All canvases",
                HomeView::Archive => "Archive canvases",
                HomeView::Collection(_) => "Canvases",
            },
            n,
        ),
        table: WsTable {
            columns: COLUMNS.iter().map(|n| Column { name: s(n) }).collect(),
            collection: collection.is_none(),
            // The sidebar has the keyboard: the list's cursor goes quiet.
            quiet: focus_item(cx.live, cx.s).is_some(),
            draggable: drag::draggable(cx),
            picked: picked.len(),
            groups,
        },
        empty: (n == 0).then(|| empty(cx, collection)),
    }
}

/// Why the list is empty (menu.js `homeScreen`, first match): a collection with no canvas in
/// it; no canvas at all (with the button that starts one); a filter that matches none; an empty
/// Recent or Archive.
fn empty(cx: &Ctx, collection: Option<&Collection>) -> Empty {
    let says = |message: String, sub: Option<&str>| Empty {
        message,
        sub: sub.map(s),
        new_canvas: None,
    };
    let filtering = cx.s.filter.as_deref().is_some_and(|f| !f.is_empty());
    if let Some(c) = collection
        && !cx.live.projects.iter().any(|p| cx.view.passes(p))
    {
        return says(
            format!("No canvases in {}", c.name),
            Some("Select canvases in Recent with space and move them here."),
        );
    }
    if cx.view == HomeView::Recent && cx.live.projects.is_empty() {
        return Empty {
            new_canvas: Some(s("New canvas")),
            ..says(
                s("No canvases yet"),
                Some("Open a folder to start your first chat."),
            )
        };
    }
    match cx.view {
        _ if filtering => says(s("No canvases match"), None),
        HomeView::Archive => says(s("Nothing archived"), None),
        _ => says(s("No recent canvases"), None),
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
