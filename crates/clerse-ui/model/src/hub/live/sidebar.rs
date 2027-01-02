use super::*;
use crate::state::NoDaemon;

pub(super) fn location(live: &Live, st: &MenuState) -> HomeView {
    match st.home_view {
        HomeView::Collection(id) if !live.collections.iter().any(|c| c.id == id) => {
            HomeView::Recent
        }
        v => v,
    }
}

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

pub(super) fn icons(st: &MenuState) -> bool {
    st.sidebar_collapsed || st.narrow && !st.wide_anyway
}

pub(super) fn toggle(st: &mut MenuState) {
    if icons(st) {
        st.sidebar_collapsed = false;
        st.wide_anyway = st.narrow;
    } else {
        st.sidebar_collapsed = true;
        st.wide_anyway = false;
    }
}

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

pub(super) fn side_keys(st: &MenuState) -> bool {
    st.zone == Zone::Side && st.layer == Layer::None
}

pub(super) fn side_focus(live: &Live, st: &MenuState) -> SideFocus {
    st.side
        .filter(|f| items(live).contains(f))
        .unwrap_or_else(|| SideFocus::View(location(live, st)))
}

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
        "enter" => {
            st.zone = Zone::List;
            st.side = Some(at);
            activate(st, live, at)
        }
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
        "p" => match collection {
            Some(id) => paste(st, live, id),
            None => {
                st.say("Paste goes into a collection");
                None
            }
        },
        "/" | " " | "space" | "v" | "x" => None,
        _ => return None,
    })
}

pub(super) fn on_first(st: &mut MenuState, live: &Live) {
    if st.ws.is_none() {
        st.ws = Ctx::new(live, st).ws().map(|w| w.p.id);
    }
}

pub(super) fn activate(st: &mut MenuState, live: &Live, item: SideFocus) -> Option<Action> {
    match item {
        SideFocus::New => {
            open_field(st, Editing::Project);
            None
        }
        SideFocus::View(v) => {
            go(st, live);
            st.home_view = v;
            st.ws = None;
            on_first(st, live);
            None
        }
        SideFocus::AddCollection => {
            open_field(st, Editing::Collection);
            None
        }
        SideFocus::Waiting => {
            open_waiting(st, live);
            None
        }
        SideFocus::Canvas => {
            if live.nodes.on_canvas.is_none() {
                st.say("No canvas yet: + New adds one");
                return None;
            }
            Some(Action::Close)
        }
        SideFocus::Daemon => {
            open_settings(st, Some(Section::Daemon));
            None
        }
    }
}

fn open_field(st: &mut MenuState, field: Editing) {
    if icons(st) {
        toggle(st);
    }
    if st.editing != field {
        st.editing = field;
        let mut back = st.names_back.extract_if(.., |(of, _)| *of == field);
        st.text = back.next().map_or_default(|(_, name)| name);
    }
}

pub fn name_refused(st: &mut MenuState, field: Editing, name: &str, shows: bool) {
    st.names_back.retain(|(of, _)| *of != field);
    st.names_back.push((field, name.into()));
    if shows && st.layer == Layer::None && st.editing == Editing::None {
        open_field(st, field);
    }
}

pub(super) fn add(st: &mut MenuState, live: &Live) -> Option<Action> {
    let name = std::mem::take(&mut st.text).trim().to_string();
    if name.is_empty() {
        return None;
    }
    if live.collections.iter().any(|c| c.name == name) {
        st.say("A collection already has that name");
        name_refused(st, Editing::Collection, &name, true);
        return None;
    }
    Some(Action::Send(Box::new(Call::CollectionAdd { name })))
}

pub(super) fn daemon_state(live: &Live) -> (&'static str, &'static str) {
    match live.unreachable.as_deref() {
        _ if live.connected => ("Daemon running", "Running"),
        None | Some(NoDaemon::Down(_)) => ("Daemon stopped", "Stopped"),
        Some(NoDaemon::Starting(_)) => ("Daemon starting", "Starting"),
        Some(NoDaemon::Far { .. }) => ("Not connected", "Not connected"),
        Some(NoDaemon::PutAside(_) | NoDaemon::Locked(_)) => ("Daemon running", "Running"),
        Some(_) => ("Other version runs", "Other version runs"),
    }
}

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

pub(super) fn canvases(n: usize) -> String {
    if n == 1 {
        s("1 canvas")
    } else {
        format!("{n} canvases")
    }
}

fn delete(st: &mut MenuState, live: &Live, id: CollectionId) -> Option<Action> {
    let c = live.collections.iter().find(|c| c.id == id)?;
    if c.id == INBOX {
        st.say("Inbox can't be deleted");
        return None;
    }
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

pub fn collection_refused(st: &mut MenuState, id: CollectionId) {
    if let Some(d) = st.deleting.take_if(|d| d.id == id)
        && st.side == d.focus
    {
        st.side = Some(SideFocus::View(HomeView::Collection(id)));
    }
}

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
    let waiting = cx.pending().len();
    Sidebar {
        new_label: s("New"),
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
        name_field: match st.editing {
            Editing::Project => Some(SideItem::New),
            Editing::Collection => Some(SideItem::AddCollection),
            _ => None,
        }
        .map(|under| SideField {
            under,
            typed: st.text.clone(),
        }),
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
        canvas_off: live.nodes.on_canvas.is_none(),
        canvas_works: cx.all.iter().find_map(|w| match w.busy {
            Some(ctx::Busy::Helpers(helpers)) => Some(helpers),
            _ => None,
        }),
        collapsed: st.sidebar_collapsed,
        wide_anyway: st.wide_anyway,
        focus: focus_item(live, st),
        daemon: s(daemon_state(live).0),
        daemon_detail: daemon_counts(cx),
    }
}
