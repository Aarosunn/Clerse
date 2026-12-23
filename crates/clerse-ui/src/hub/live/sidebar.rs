//! The sidebar (menu.js `sidebarRaw`): its rows, the name field, collapse, keyboard
//! focus, and the collection keys (`< <` / `> >` move, `d d` deletes, `p` pastes the cut).
//!
//! Focus is held by item, not index ([`SideFocus`]), so it stays on a collection when the list
//! re-orders under it; [`focus_item`] turns it into the scene's row index.

use super::*;
use crate::state::NoDaemon;

/// Where Home is, as drawn: a collection that is not in the list (deleted, or the list has not
/// come yet) reads Recent.
pub(super) fn location(live: &Live, st: &MenuState) -> HomeView {
    match st.home_view {
        HomeView::Collection(id) if !live.collections.iter().any(|c| c.id == id) => {
            HomeView::Recent
        }
        v => v,
    }
}

/// The location's name: the title, the status bar and the search placeholder.
pub(super) fn location_label(live: &Live, v: HomeView) -> String {
    match v {
        HomeView::Recent => s("Recent"),
        HomeView::Archive => s("Archive"),
        HomeView::Collection(id) => live
            .collections
            .iter()
            .find(|c| c.id == id)
            .map_or_else(|| s("Recent"), |c| c.name.clone()),
    }
}

/// The sidebar is drawn as icons: the user collapsed it, or the window is narrow and the user did
/// not open it there.
pub(super) fn icons(st: &MenuState) -> bool {
    st.sidebar_collapsed || st.narrow && !st.wide_anyway
}

/// `[` and the chevron (menu.js `toggleSb`): icons open, labels collapse. Opened in a narrow
/// window it stays open there (`wide_anyway`) until collapsed again.
pub(super) fn toggle(st: &mut MenuState) {
    if icons(st) {
        st.sidebar_collapsed = false;
        st.wide_anyway = st.narrow;
    } else {
        st.sidebar_collapsed = true;
        st.wide_anyway = false;
    }
}

/// Every sidebar control, top to bottom (menu.js `sbItems`).
pub(super) fn items(live: &Live) -> Vec<SideFocus> {
    let mut v = vec![SideFocus::New];
    v.extend(HomeView::NAV.map(SideFocus::View));
    v.extend(
        live.collections
            .iter()
            .map(|c| SideFocus::View(HomeView::Collection(c.id))),
    );
    v.extend([
        SideFocus::AddCollection,
        SideFocus::Waiting,
        SideFocus::Canvas,
        SideFocus::Daemon,
    ]);
    v
}

/// The sidebar takes keys: it has the keyboard with no sheet up (menu.js: not under an
/// overlay, and Waiting is one).
pub(super) fn side_keys(st: &MenuState) -> bool {
    st.zone == Zone::Side && st.layer == Layer::None
}

/// The item the sidebar's keyboard is on: the one it was last on while that still exists, else
/// the row of the location (where ctrl-h starts).
pub(super) fn side_focus(live: &Live, st: &MenuState) -> SideFocus {
    st.side
        .filter(|f| items(live).contains(f))
        .unwrap_or_else(|| SideFocus::View(location(live, st)))
}

/// The focus mark as the scene draws it: only while the sidebar takes keys and the keyboard is in
/// use (menu.js `.kfoc`, gone after a pointer move).
pub(super) fn focus_item(live: &Live, st: &MenuState) -> Option<SideItem> {
    if !side_keys(st) || st.mouse {
        return None;
    }
    Some(match side_focus(live, st) {
        SideFocus::New => SideItem::New,
        SideFocus::View(HomeView::Recent) => SideItem::Nav(0),
        SideFocus::View(HomeView::Archive) => SideItem::Nav(1),
        SideFocus::View(HomeView::Collection(id)) => {
            SideItem::Collection(live.collections.iter().position(|c| c.id == id)?)
        }
        SideFocus::AddCollection => SideItem::AddCollection,
        SideFocus::Waiting => SideItem::Waiting,
        SideFocus::Canvas => SideItem::Canvas,
        SideFocus::Daemon => SideItem::Daemon,
    })
}

/// A key while the sidebar has the keyboard (menu.js 1057: j k move, Enter opens and
/// hands the keys back, `< <` / `> >` / `d d` / `p` on a collection). `Some`: the sidebar took it (its
/// answer inside); `None`: the key works as on the list (`u`, Esc, ...). `armed` is the first
/// key of a doubled command pressed just before.
pub(super) fn side_key(
    st: &mut MenuState,
    live: &Live,
    key: &str,
    armed: Option<char>,
) -> Option<Option<Action>> {
    let at = side_focus(live, st);
    let collection = match at {
        SideFocus::View(HomeView::Collection(id)) => Some(id),
        _ => None,
    };
    Some(match key {
        "j" | "down" | "k" | "up" => {
            let d = if matches!(key, "j" | "down") { 1 } else { -1 };
            st.side = moved(&items(live), Some(&at), d);
            None
        }
        // Enter clicks the item and gives the list the keys.
        "enter" => {
            st.zone = Zone::List;
            st.side = Some(at);
            activate(st, live, at)
        }
        // Only a collection takes these; on any other row they do nothing (not the list's `dd`).
        "d" | "<" | ">" => {
            let c = key.chars().next().unwrap_or_default();
            let Some(id) = collection else {
                return Some(None);
            };
            if armed != Some(c) {
                st.armed = Some(c);
                return Some(None);
            }
            match c {
                'd' => delete(st, live, id),
                '<' => move_by(live, id, -1),
                _ => move_by(live, id, 1),
            }
        }
        // `p` pastes the cut into the focused collection; elsewhere it says where
        // a paste goes.
        "p" => match collection {
            Some(id) => paste(st, live, id),
            None => {
                st.say("Paste goes into a collection");
                None
            }
        },
        // The list's own keys do nothing here (menu.js).
        "/" | " " | "space" | "v" | "x" => None,
        _ => return None,
    })
}

/// The cursor is on a canvas, not on the first row: the first one shown now, if it had none. One that
/// comes to the top later does not get under it.
pub fn on_first(st: &mut MenuState, live: &Live) {
    if st.ws.is_none() {
        st.ws = Ctx::new(live, st).ws().map(|w| w.p.id);
    }
}

/// Carry out a sidebar item, for its click or Enter on it.
pub(super) fn activate(st: &mut MenuState, live: &Live, item: SideFocus) -> Option<Action> {
    match item {
        SideFocus::New => Some(Action::PickFolder),
        SideFocus::View(v) => {
            // First, so a live range ends over the list it was started in.
            go(st, live);
            st.home_view = v;
            st.ws = None;
            on_first(st, live);
            None
        }
        SideFocus::AddCollection => {
            open_field(st);
            None
        }
        SideFocus::Waiting => {
            open_waiting(st, live);
            None
        }
        SideFocus::Canvas => {
            if live.canvas.is_none() {
                st.say("No canvas yet: + New adds one");
                return None;
            }
            Some(Action::Close)
        }
        // The card opens Settings on its own section (menu.js `data-act="daemon"`).
        SideFocus::Daemon => {
            open_settings(st, Some(Section::Daemon));
            None
        }
    }
}

/// "New collection": the name field opens, the sidebar first if it shows icons (the field has no
/// room there).
pub(super) fn open_field(st: &mut MenuState) {
    if icons(st) {
        toggle(st);
    }
    if st.editing != Editing::Collection {
        st.editing = Editing::Collection;
        st.text = st.name_back.take().unwrap_or_default();
    }
}

/// The daemon refused `name` for a new collection (the toast says why): its field opens again with
/// it, now if the Hub's list `shows` and no other field has the keys.
pub fn name_refused(st: &mut MenuState, name: &str, shows: bool) {
    st.name_back = Some(name.into());
    if shows && st.layer == Layer::None && st.editing == Editing::None {
        open_field(st);
    }
}

/// Enter in the name field: add the collection, last. Nothing is sent for an empty name, nor for
/// one the list already has: that one stays in its field, and the toast says why.
pub(super) fn add(st: &mut MenuState, live: &Live) -> Option<Action> {
    let name = std::mem::take(&mut st.text).trim().to_string();
    if name.is_empty() {
        return None;
    }
    if live.collections.iter().any(|c| c.name == name) {
        st.say("A collection already has that name");
        name_refused(st, &name, true);
        return None;
    }
    Some(Action::Send(Call::CollectionAdd { name }))
}

/// What the daemon does, on the sidebar's card and in the settings.
pub(super) fn daemon_state(live: &Live) -> (&'static str, &'static str) {
    match &live.unreachable {
        _ if live.connected => ("Daemon running", "Running"),
        None | Some(NoDaemon::Down(_)) => ("Daemon stopped", "Stopped"),
        Some(NoDaemon::Starting(_)) => ("Daemon starting", "Starting"),
        Some(NoDaemon::PutAside(_)) => ("Daemon running", "Running"),
        // One runs, but this window does not go on with it.
        Some(_) => ("Other version runs", "Other version runs"),
    }
}

/// "13 canvases, 81 chats": the daemon card's detail line and the Daemon page's count row. Canvases
/// that are not archived; chats in every workspace.
pub(super) fn daemon_counts(cx: &Ctx) -> String {
    let active = cx
        .live
        .projects
        .iter()
        .filter(|p| p.state.is_active())
        .count();
    let chats: usize = cx.all.iter().map(Ws::chat_count).sum();
    format!("{}, {}", canvases(active), plural(chats, "chat", "chats"))
}

/// "3 canvases", "1 canvas".
pub(super) fn canvases(n: usize) -> String {
    if n == 1 {
        s("1 canvas")
    } else {
        format!("{n} canvases")
    }
}

/// `d d` on a collection: delete it (soft), its workspaces go to the Inbox; the undo restores it
/// with them. The Inbox refuses with a toast.
///
/// The focus moves to the row that takes its place at once (menu.js keeps the index); the toast
/// and Home's switch to Recent wait for the daemon's answer ([`collection_deleted`]), and a
/// refusal puts the focus back ([`collection_refused`]). The undo's workspaces are this client's
/// view of the collection until the answer replaces them with the ones the daemon moved
/// (`Model::on_response`), so a `u` before the answer still brings them back.
fn delete(st: &mut MenuState, live: &Live, id: CollectionId) -> Option<Action> {
    let c = live.collections.iter().find(|c| c.id == id)?;
    if c.id == INBOX {
        st.say("Inbox can't be deleted");
        return None;
    }
    // Archived ones too: the daemon moves every workspace the collection holds.
    let mut held: Vec<ProjectId> = live
        .projects
        .iter()
        .filter(|p| p.collection_id == id)
        .map(|p| p.id)
        .collect();
    held.sort_unstable();
    let all = items(live);
    let at = all
        .iter()
        .position(|f| *f == SideFocus::View(HomeView::Collection(id)))?;
    st.side = all.get(at + 1).copied();
    st.deleting = Some(Deleting {
        id,
        name: c.name.clone(),
        focus: st.side,
    });
    Some(Action::Do {
        label: format!("delete collection {}", c.name),
        undo: vec![Call::CollectionRestore {
            collection_id: id,
            project_ids: held,
        }],
        redo: vec![Call::CollectionDelete { collection_id: id }],
    })
}

/// The daemon deleted collection `id`, moving `moved` workspaces to the Inbox: the toast for the
/// `d d` that asked (menu.js's words), and Home leaves it for Recent. An answer no `d d` waits for
/// (a redo) says nothing of its own: the redo's toast stands.
pub fn collection_deleted(st: &mut MenuState, id: CollectionId, moved: usize) {
    if let Some(d) = st.deleting.take_if(|d| d.id == id) {
        let moved = match moved {
            0 => String::new(),
            n => format!(", {} moved to Inbox", canvases(n)),
        };
        st.say(format!("Deleted {}{moved} · u undoes", d.name));
    }
    if st.home_view == HomeView::Collection(id) {
        st.home_view = HomeView::Recent;
    }
}

/// The daemon refused to delete collection `id` (or it was never sent: offline): the focus goes
/// back on it, unless the keyboard moved on meanwhile. The caller says the error.
pub fn collection_refused(st: &mut MenuState, id: CollectionId) {
    if let Some(d) = st.deleting.take_if(|d| d.id == id)
        && st.side == d.focus
    {
        st.side = Some(SideFocus::View(HomeView::Collection(id)));
    }
}

/// `< <` / `> >`: the collection one place up or down. Refused silently for the Inbox, before it,
/// and past the end (the daemon would refuse them too).
fn move_by(live: &Live, id: CollectionId, d: isize) -> Option<Action> {
    let i = live.collections.iter().position(|c| c.id == id)?;
    let to = i.checked_add_signed(d)?;
    if i == 0 || to == 0 || to >= live.collections.len() {
        return None;
    }
    let mv = |to: usize| Call::CollectionMove {
        collection_id: id,
        to: to as u32,
    };
    Some(Action::Do {
        label: format!("move collection {}", live.collections[i].name),
        undo: vec![mv(i)],
        redo: vec![mv(to)],
    })
}

/// The sidebar as the scene draws it: the location's row is the grey pill.
pub(super) fn sidebar(cx: &Ctx) -> Sidebar {
    let (live, st) = (cx.live, cx.s);
    let row = |glyph, label: &str, count, current| NavRow {
        glyph,
        label: s(label),
        count,
        alert: false,
        current,
    };
    let here = |v: HomeView| cx.view == v;
    let archived = live
        .projects
        .iter()
        .filter(|p| HomeView::Archive.passes(p))
        .count();
    let waiting = waiting(live, st).count();
    Sidebar {
        new_label: s("New"),
        // Recent has no count; Archive counts the archived.
        nav: vec![
            row(Glyph::Clock, "Recent", None, here(HomeView::Recent)),
            row(
                Glyph::Archive,
                "Archive",
                (archived > 0).then_some(archived as u32),
                here(HomeView::Archive),
            ),
        ],
        collections_header: s("Collections"),
        // Each counts its workspaces that are not archived; 0 shows too, except on the Inbox
        // (menu.js `sidebarRaw`).
        collections: live
            .collections
            .iter()
            .map(|c| {
                let v = HomeView::Collection(c.id);
                let n = live.projects.iter().filter(|p| v.passes(p)).count();
                let count = (n > 0 || c.id != INBOX).then_some(n as u32);
                row(Glyph::Folder, &c.name, count, here(v))
            })
            .collect(),
        add_collection: s("New collection"),
        name_field: (st.editing == Editing::Collection).then(|| st.text.clone()),
        // Never the current row, not even with its sheet open. The badge counts
        // the requests still waiting (a held answer reads as decided).
        waiting: NavRow {
            alert: waiting > 0,
            ..row(
                Glyph::Alert,
                "Waiting",
                (waiting > 0).then_some(waiting as u32),
                false,
            )
        },
        canvas_label: s("Canvas"),
        canvas_off: live.canvas.is_none(),
        collapsed: st.sidebar_collapsed,
        wide_anyway: st.wide_anyway,
        focus: focus_item(live, st),
        daemon: s(daemon_state(live).0),
        daemon_detail: daemon_counts(cx),
    }
}
