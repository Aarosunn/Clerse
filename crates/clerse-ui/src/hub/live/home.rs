//! Home: the shell and the canvas rows.

use super::*;
use clerse_protocol::FIRST_ACCOUNT;

/// The Hub screen: the list of one location. `cur`: no sheet is up, so the list has the
/// cursor.
pub(super) fn screen(cx: &Ctx, cur: bool) -> Screen {
    let pos = cx.sel.and_then(|i| cx.shown.iter().position(|&j| j == i));
    // menu.js `status`: where you are, `n of m`, the extras (Range, marked, cut), and the one
    // `?` hint.
    let status = StatusLine {
        location: location_label(cx.live, cx.view),
        position: format!("{} of {}", pos.map_or(0, |i| i + 1), cx.shown.len()),
        extra: extras(cx),
        hints: vec![hint("?", "keys")],
    };
    Screen {
        shell: shell(cx, status),
        main: home(cx, cur),
    }
}

pub(super) fn shell(cx: &Ctx, status: StatusLine) -> Shell {
    Shell {
        top: TopBar {
            // "Search {location}" (menu.js `searchHint`) while no filter is open.
            search_placeholder: format!("Search {}", location_label(cx.live, cx.view)),
            filter: cx.s.filter.as_ref().map(|f| Filter {
                text: f.clone(),
                typing: cx.s.editing == Editing::Filter,
            }),
            search_key: None,
            live: 0,
        },
        sidebar: sidebar(cx),
        status,
    }
}

/// The status pill's word and clock (menu.js `pill`): `running 1:03` counts up from the turn's
/// start, `waiting 41 s` down to the request's deadline (never below 0), and
/// `waiting` alone when nothing counts.
pub(super) fn pill(busy: Busy, now_ms: i64) -> (Dot, String) {
    match busy {
        Busy::Waiting { deadline_ms } => (
            Dot::Waiting,
            deadline_ms.map_or("waiting".into(), |at| {
                format!("waiting {} s", parts::secs_until(at, now_ms))
            }),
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

/// The agents a workspace's replies came from, the newest reply's first, each once however many
/// accounts it has. A reply of an account not in the list names no agent.
pub fn agents_of(nodes: &[Node], accounts: &[Account]) -> Vec<Driver> {
    let mut newest: Vec<(Driver, (i64, NodeId))> = vec![];
    for n in nodes.iter().filter(|n| n.role == Role::Assistant) {
        let Some(a) = accounts.iter().find(|a| a.id == n.account_id) else {
            continue;
        };
        let at = (n.created_at, n.id);
        match newest.iter_mut().find(|(d, _)| *d == a.driver) {
            Some((_, t)) => *t = at.max(*t),
            None => newest.push((a.driver, at)),
        }
    }
    newest.sort_by_key(|&(_, at)| std::cmp::Reverse(at));
    newest.into_iter().map(|(d, _)| d).collect()
}

/// The agent of a workspace without a reply: the first account's.
fn first_agent(live: &Live) -> Driver {
    (live.accounts.iter())
        .find(|a| a.id == FIRST_ACCOUNT)
        .map_or(Driver::Claude, |a| a.driver)
}

/// The row of canvas `w`. `marked`: picked (a mark or the live range); `cut`: waiting for `p`.
pub(super) fn ws_row(cx: &Ctx, w: &Ws, cursor: bool, marked: bool, cut: bool) -> WsRow {
    let agents = cx.live.agents.get(&w.p.id).map_or(&[][..], Vec::as_slice);
    WsRow {
        id: w.p.id,
        name: w.p.name.clone(),
        agent: (agents.first().copied()).unwrap_or_else(|| first_agent(cx.live)),
        others: agents.iter().skip(1).copied().collect(),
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
        notice: no_daemon(cx).filter(|_| n > 0),
    }
}

/// Why there is no daemon to list the canvases.
fn no_daemon(cx: &Ctx) -> Option<Empty> {
    cx.live.unreachable.as_ref().map(|no| Empty {
        message: s(no.title()),
        sub: Some(no.why()),
        new_canvas: None,
        restart: no.button().map(s),
    })
}

/// Why the list is empty: no daemon to list the canvases; else (menu.js `homeScreen`, first match)
/// a collection with no canvas in it; no canvas at all (with the button that starts one); a filter that matches none; an empty
/// Recent or Archive.
fn empty(cx: &Ctx, collection: Option<&Collection>) -> Empty {
    let says = |message: String, sub: Option<&str>| Empty {
        message,
        sub: sub.map(s),
        new_canvas: None,
        restart: None,
    };
    if let Some(why) = no_daemon(cx) {
        return why;
    }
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
