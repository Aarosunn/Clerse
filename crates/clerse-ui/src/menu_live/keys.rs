//! The key reducer: moves, flags, open, decisions, edits and commands.

use super::*;

pub(super) fn moved<T: PartialEq + Clone>(ids: &[T], cur: Option<&T>, d: isize) -> Option<T> {
    let last = ids.len().checked_sub(1)? as isize;
    let i = cur
        .and_then(|c| ids.iter().position(|x| x == c))
        .unwrap_or(0) as isize;
    Some(ids[(i + d).clamp(0, last) as usize].clone())
}

/// One key press. Typed text goes to the active field (`Editing`); the caller does the IO.
pub fn key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    // An open dropdown owns the keys.
    if st.ui.open.is_some() {
        menu_key(st, key);
        return None;
    }
    if st.editing != Editing::None {
        return edit_key(st, live, key);
    }
    if st.layer == Layer::Settings {
        return settings_key(st, live, key);
    }
    st.toast = None;
    let was_d = std::mem::take(&mut st.pending_d);
    let out = match key {
        // A held inbox answer is the newest Hub action: `u` takes it back before anything on
        // the Hub's stack, `ctrl-r` holds it again.
        "u" => match st.held.pop() {
            Some(h) => {
                st.toast = Some(format!(
                    "undid {}: {}",
                    h.word.to_lowercase(),
                    ask(&h.request).row
                ));
                st.request = Some(h.request.request_id.clone());
                st.unheld = Some(h);
                None
            }
            None => Some(Action::Undo),
        },
        "ctrl-r" => match st.unheld.take() {
            Some(mut h)
                if live
                    .pending
                    .iter()
                    .any(|r| r.request_id == h.request.request_id) =>
            {
                st.toast = Some(format!(
                    "redid {}: {}",
                    h.word.to_lowercase(),
                    ask(&h.request).row
                ));
                h.ticks = HOLD_TICKS;
                st.held.push(h);
                None
            }
            _ => Some(Action::Redo),
        },
        ":" | "ctrl-k" => {
            st.layer = Layer::Palette;
            st.palette_only = false;
            st.editing = Editing::Palette;
            st.text.clear();
            st.row = 0;
            None
        }
        "/" => {
            st.editing = Editing::Filter;
            st.filter.clear();
            None
        }
        "escape" if !st.filter.is_empty() => {
            st.filter.clear();
            None
        }
        "escape" if st.chats => {
            st.chats = false;
            None
        }
        "escape" if st.screen != MenuScreen::Home => {
            go(st, MenuScreen::Home);
            None
        }
        "escape" | "tab" => Some(Action::Close),
        "ctrl-n" => Some(Action::Run(&["ctrl-n"])),
        "b" => {
            st.sidebar_collapsed = !st.sidebar_collapsed;
            None
        }
        // Only the screens with a collapsible side card (not the inbox's request pane).
        "p" if st.screen == MenuScreen::Home => {
            st.suggested_collapsed = !st.suggested_collapsed;
            None
        }
        "i" if st.screen == MenuScreen::Home => {
            st.details_collapsed = !st.details_collapsed;
            None
        }
        // Star, archive, trash (soft), collection: the workspace under the cursor, or in the chats
        // column the chat under it. Pressing archive or trash again restores.
        "*" if flaggable(st) => flag(st, live, Flag::Star),
        "z" if flaggable(st) => {
            remember_next(st, live);
            flag(st, live, Flag::Archive)
        }
        // `dd`: trash (soft; Trash empties later). In the Trash view it restores.
        "d" if flaggable(st) && was_d => {
            remember_next(st, live);
            flag(st, live, Flag::Trash)
        }
        "d" if flaggable(st) => {
            st.pending_d = true;
            None
        }
        "enter"
            if st.screen == MenuScreen::Home && st.home_view == HomeView::Trash && !st.chats =>
        {
            flag(st, live, Flag::Trash)
        }
        "m" if flaggable(st) && !st.chats => {
            let cx = Ctx::new(live, st);
            let (id, current) = cx.ws().map(|w| (w.p.id, w.p.collection.clone()))?;
            drop(cx);
            st.ws = Some(id);
            st.editing = Editing::Collection;
            st.text = current.unwrap_or_default();
            None
        }
        "v" if st.screen == MenuScreen::Home => {
            st.home_view = st.home_view.next();
            st.ws = None;
            st.row = 0;
            None
        }
        // Home's list: sort by the next column, reverse, open the Status filter.
        "s" if home_list(st) => {
            st.ui.apply(UiAction::SortNext);
            None
        }
        "S" if home_list(st) => {
            st.ui.apply(UiAction::SortFlip);
            None
        }
        "f" if st.screen == MenuScreen::Home => {
            st.ui.apply(UiAction::Open(MenuKind::Filter(STATUS)));
            None
        }
        "j" | "down" => {
            step(st, live, 1);
            None
        }
        "k" | "up" => {
            step(st, live, -1);
            None
        }
        "h" | "left" => {
            out(st);
            None
        }
        "l" | "right" => {
            into(st, live);
            None
        }
        "enter" | "c" => open(st, live, false),
        "r" => open(st, live, true),
        "y" | "a" | "n" | "N" if st.screen == MenuScreen::Inbox => decide(st, live, key),
        _ => None,
    };
    // A new Hub action voids the redo of a taken-back inbox answer (as it voids the stack's).
    if matches!(out, Some(Action::Do { .. })) {
        st.unheld = None;
    }
    out
}

#[derive(Clone, Copy)]
pub(super) enum Flag {
    Star,
    Archive,
    Trash,
}

/// Where `*`, `z`, `D` and `m` act: Home's table (a workspace) and its chat list (a chat).
pub(super) fn flaggable(st: &MenuState) -> bool {
    st.screen == MenuScreen::Home
}

/// Before `dd` / `z` on a workspace: the row after it (or before, at the end) becomes the
/// cursor's fallback.
pub(super) fn remember_next(st: &mut MenuState, live: &Live) {
    if st.chats {
        return;
    }
    let cx = Ctx::new(live, st);
    let next = cx.sel.and_then(|sel| {
        let at = cx.shown.iter().position(|&i| i == sel)?;
        let n = cx
            .shown
            .get(at + 1)
            .or_else(|| cx.shown.get(at.checked_sub(1)?))?;
        Some(cx.all[*n].p.id)
    });
    let ws = cx.ws().map(|w| w.p.id);
    drop(cx);
    st.ws = ws;
    st.ws_next = next;
}

/// What toggling `f` sets: star flips; archive and trash go to that state, or back to active
/// when already there.
pub(super) fn toggled(
    f: Flag,
    starred: bool,
    state: ItemState,
) -> (Option<bool>, Option<ItemState>) {
    let flip = |to| Some(if state == to { ItemState::Active } else { to });
    match f {
        Flag::Star => (Some(!starred), None),
        Flag::Archive => (None, flip(ItemState::Archived)),
        Flag::Trash => (None, flip(ItemState::Trashed)),
    }
}

/// The words of an entry's label: "star" / "unstar", "archive" / "unarchive", "trash" /
/// "restore".
pub(super) fn flag_word(f: Flag, starred: bool, state: ItemState) -> &'static str {
    match f {
        Flag::Star if starred => "unstar",
        Flag::Star => "star",
        Flag::Archive if state == ItemState::Archived => "unarchive",
        Flag::Archive => "archive",
        Flag::Trash if state == ItemState::Trashed => "restore",
        Flag::Trash => "trash",
    }
}

/// `*`, `z`, `dd` on the cursor workspace, or on the chat in the chat list: an undoable
/// [`Action::Do`] whose undo puts back what was there. Trashing a chat also closes it on the
/// canvas (preview `trashChat`); its undo reopens it only if it was open.
pub(super) fn flag(st: &MenuState, live: &Live, f: Flag) -> Option<Action> {
    let cx = Ctx::new(live, st);
    let w = cx.ws()?;
    if st.chats {
        let th = &w.threads[cx.chat()?];
        let root = th.nodes.first().filter(|n| n.parent_id.is_none())?;
        let (was_starred, was) = (root.content.starred, root.content.state);
        let (starred, state) = toggled(f, was_starred, was);
        let chat = |starred, state| Call::ChatUpdate {
            node_id: root.id,
            title: None,
            description: None,
            by: Author::Owner,
            starred,
            collection: None,
            state,
        };
        let mut redo = vec![chat(starred, state)];
        let mut undo = vec![chat(starred.map(|_| was_starred), state.map(|_| was))];
        // Trashing a chat whose turn runs (in it or any of its branches) stops Claude first:
        // `turn.cancel` by any node of a chat stops that chat's turns. Undo does not restart it.
        if state == Some(ItemState::Trashed) && chat_running(live, w.p.id, root.id) {
            redo.insert(
                0,
                Call::TurnCancel {
                    node_id: Some(root.id),
                },
            );
        }
        if state == Some(ItemState::Trashed) && !root.content.off_canvas {
            redo.push(Call::ChatCanvas {
                node_id: root.id,
                off_canvas: true,
            });
            undo.push(Call::ChatCanvas {
                node_id: root.id,
                off_canvas: false,
            });
        }
        // Restore from the trash reopens it on the canvas (trash closed it).
        if was == ItemState::Trashed && state == Some(ItemState::Active) && root.content.off_canvas
        {
            redo.push(Call::ChatCanvas {
                node_id: root.id,
                off_canvas: false,
            });
            undo.push(Call::ChatCanvas {
                node_id: root.id,
                off_canvas: true,
            });
        }
        return Some(Action::Do {
            label: format!("{} {}", flag_word(f, was_starred, was), th.title),
            undo,
            redo,
        });
    }
    let (starred, state) = toggled(f, w.p.starred, w.p.state);
    let ws = |starred, state| Call::ProjectUpdate {
        project_id: w.p.id,
        starred,
        collection: None,
        state,
    };
    Some(Action::Do {
        label: format!("{} {}", flag_word(f, w.p.starred, w.p.state), w.p.name),
        undo: vec![ws(starred.map(|_| w.p.starred), state.map(|_| w.p.state))],
        redo: vec![ws(starred, state)],
    })
}

/// A turn streams somewhere in the chat rooted at `root` (its main line or a branch).
pub(super) fn chat_running(live: &Live, project: ProjectId, root: NodeId) -> bool {
    let Some(nodes) = live.nodes.get(&project) else {
        return false;
    };
    let parent: HashMap<NodeId, Option<NodeId>> =
        nodes.iter().map(|n| (n.id, n.parent_id)).collect();
    let root_of = |mut id: NodeId| {
        while let Some(Some(p)) = parent.get(&id) {
            id = *p;
        }
        id
    };
    nodes
        .iter()
        .any(|n| n.status == NodeStatus::Streaming && root_of(n.id) == root)
}

/// The workspace table is what `s` / `S` sort.
pub(super) fn home_list(st: &MenuState) -> bool {
    st.screen == MenuScreen::Home
}

/// Pin the request the inbox cursor shows, so the next decision key answers that one.
pub fn pin(st: &mut MenuState, live: &Live) {
    let id = Ctx::new(live, st).request().map(|r| r.request_id.clone());
    st.request = id;
}

pub(super) fn go(st: &mut MenuState, screen: MenuScreen) {
    st.screen = screen;
    st.filter.clear();
    st.row = 0;
    st.chats = false;
}

pub(super) fn step(st: &mut MenuState, live: &Live, d: isize) {
    let cx = Ctx::new(live, st);
    match st.screen {
        MenuScreen::Home if st.chats => {
            let heads: Vec<NodeId> = cx.ws().map_or(vec![], |w| {
                cx.chats().iter().map(|&i| w.threads[i].head).collect()
            });
            let cur = cx.ws().zip(cx.chat()).map(|(w, i)| w.threads[i].head);
            let next = moved(&heads, cur.as_ref(), d);
            drop(cx);
            st.thread = next.or(st.thread);
        }
        MenuScreen::Home => {
            let ids: Vec<ProjectId> = cx.shown.iter().map(|&i| cx.all[i].p.id).collect();
            let cur = cx.sel.map(|i| cx.all[i].p.id);
            let next = moved(&ids, cur.as_ref(), d);
            drop(cx);
            if next != st.ws {
                st.thread = None;
            }
            st.ws = next.or(st.ws);
        }
        MenuScreen::Inbox => {
            let ids: Vec<String> = cx.pending().iter().map(|r| r.request_id.clone()).collect();
            let cur = cx.request().map(|r| r.request_id.clone());
            drop(cx);
            st.request = moved(&ids, cur.as_ref(), d).or(st.request.take());
        }
    }
}

/// `h`: out of the chat list, back to the table.
pub(super) fn out(st: &mut MenuState) {
    st.chats = false;
}

/// `l`: Home's table → the cursor workspace's chat list (in the details card, which opens).
pub(super) fn into(st: &mut MenuState, live: &Live) {
    if st.screen != MenuScreen::Home || st.chats {
        return;
    }
    let cx = Ctx::new(live, st);
    let first = cx
        .ws()
        .zip(cx.chats().first().copied())
        .map(|(w, i)| (w.p.id, w.threads[i].head));
    drop(cx);
    if let Some((ws, head)) = first {
        st.ws = Some(ws);
        st.thread = Some(head);
        st.chats = true;
        st.details_collapsed = false;
    }
}

/// Enter / c / r: the workspace (its own canvas) or the chat under the cursor, on the canvas or
/// in the reader.
pub(super) fn open(st: &mut MenuState, live: &Live, reader: bool) -> Option<Action> {
    let cx = Ctx::new(live, st);
    let to = |project, node| {
        Some(Action::Open {
            project,
            node,
            reader,
        })
    };
    match st.screen {
        MenuScreen::Home if st.chats => {
            let w = cx.ws()?;
            let th = &w.threads[cx.chat()?];
            to(w.p.id, Some(th.leaf()))
        }
        MenuScreen::Home => cx.ws().and_then(|w| to(w.p.id, None)),
        MenuScreen::Inbox => cx.request().and_then(|r| to(r.project_id, Some(r.node_id))),
    }
}

/// Opening a trashed workspace or chat from the Hub takes it out of the trash first (owner
/// decision, tour v3): the `project.update` / `chat.update` that make it active again. A chat
/// trash also closed on the canvas reopens through the Open itself (`Model::open_node`).
pub fn restore_on_open(live: &Live, project: ProjectId, node: Option<NodeId>) -> Vec<Call> {
    let mut calls = vec![];
    if live
        .projects
        .iter()
        .any(|p| p.id == project && p.state == ItemState::Trashed)
    {
        calls.push(Call::ProjectUpdate {
            project_id: project,
            starred: None,
            collection: None,
            state: Some(ItemState::Active),
        });
    }
    let nodes = live.nodes.get(&project).map_or(&[][..], Vec::as_slice);
    let parent = |id: NodeId| nodes.iter().find(|n| n.id == id);
    let mut root = node.and_then(parent);
    while let Some(p) = root.and_then(|n| n.parent_id).and_then(parent) {
        root = Some(p);
    }
    if let Some(r) = root.filter(|r| r.content.state == ItemState::Trashed) {
        calls.push(Call::ChatUpdate {
            node_id: r.id,
            title: None,
            description: None,
            by: Author::Owner,
            starred: None,
            collection: None,
            state: Some(ItemState::Active),
        });
    }
    calls
}

pub(super) fn respond(
    r: &PermissionRequest,
    decision: Decision,
    message: Option<String>,
) -> Action {
    Action::Send(Call::PermissionRespond {
        request_id: r.request_id.clone(),
        decision,
        updated_input: None,
        message,
    })
}

/// y / a / n / N on the inbox's cursor request. An AskUserQuestion is only declined here: its
/// answer needs an option picked on the canvas card.
pub(super) fn decide(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    let cx = Ctx::new(live, st);
    let Some(r) = cx.exact() else {
        // The pinned request is gone (resolved, timed out): pin the one now under the cursor and
        // answer nothing, so a key meant for one request never answers another.
        drop(cx);
        pin(st, live);
        return None;
    };
    let pending = cx.pending();
    // The cursor moves to the next request, since this one is about to resolve.
    let i = pending.iter().position(|x| x.request_id == r.request_id)?;
    let next = pending
        .get(i + 1)
        .or(i.checked_sub(1).and_then(|j| pending.get(j)))
        .map(|x| x.request_id.clone());
    let question = is_question(r);
    let (decision, word) = match key {
        "y" if !question => (Decision::Allow, "Allowed once"),
        "a" if !question => (Decision::AllowAlways, "Allowed always"),
        "n" => (Decision::Deny, "Denied"),
        "N" => {
            let id = r.request_id.clone();
            drop(cx);
            st.request = Some(id);
            st.editing = Editing::Why;
            st.text.clear();
            return None;
        }
        _ => return None,
    };
    let held = hold(r, decision, None, word);
    drop(cx);
    st.request = next;
    st.toast = Some(format!("{word}: {}, u undoes", ask(&held.request).row));
    st.held.push(held);
    st.unheld = None;
    None
}

/// A held answer to `r` (see [`Held`]).
pub(super) fn hold(
    r: &PermissionRequest,
    decision: Decision,
    message: Option<String>,
    word: &'static str,
) -> Held {
    let Action::Send(call) = respond(r, decision, message) else {
        unreachable!("respond makes a Send")
    };
    Held {
        request: r.clone(),
        call,
        word,
        ticks: HOLD_TICKS,
    }
}

pub(super) fn edit_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    let field = st.editing;
    match key {
        "escape" => {
            st.editing = Editing::None;
            match field {
                Editing::Filter => st.filter.clear(),
                Editing::Palette => {
                    st.layer = Layer::None;
                    st.text.clear();
                    // Opened over another surface: back there, not to a Hub never shown.
                    if std::mem::take(&mut st.palette_only) {
                        return Some(Action::Close);
                    }
                }
                _ => st.text.clear(),
            }
            None
        }
        "enter" => {
            st.editing = Editing::None;
            match field {
                Editing::Filter => None,
                Editing::Palette => run(st, live),
                Editing::Why => {
                    let msg = std::mem::take(&mut st.text).trim().to_string();
                    let cx = Ctx::new(live, st);
                    // Only the request the reason was typed for; if it resolved meanwhile, the
                    // reason is dropped rather than sent with another request.
                    let r = cx.exact()?;
                    let held = hold(
                        r,
                        Decision::Deny,
                        (!msg.is_empty()).then_some(msg),
                        "Denied",
                    );
                    drop(cx);
                    st.toast = Some(format!("Denied: {}, u undoes", ask(&held.request).row));
                    st.held.push(held);
                    st.unheld = None;
                    None
                }
                Editing::Model => {
                    let m = std::mem::take(&mut st.text).trim().to_string();
                    Some(Action::Send(Call::SettingsSet {
                        scope: s("global"),
                        key: s("model"),
                        value: if m.is_empty() { Value::Null } else { json!(m) },
                    }))
                }
                Editing::Collection => {
                    let c = std::mem::take(&mut st.text).trim().to_string();
                    let id = st.ws?;
                    let p = live.projects.iter().find(|p| p.id == id)?;
                    let before = p.collection.clone().unwrap_or_default();
                    if before == c {
                        return None;
                    }
                    let set = |c: String| Call::ProjectUpdate {
                        project_id: id,
                        starred: None,
                        collection: Some(c),
                        state: None,
                    };
                    Some(Action::Do {
                        label: format!(
                            "move {} to {}",
                            p.name,
                            if c.is_empty() { "no collection" } else { &c }
                        ),
                        undo: vec![set(before)],
                        redo: vec![set(c)],
                    })
                }
                Editing::None => None,
            }
        }
        "down" | "ctrl-n" if field == Editing::Palette => {
            st.row = (st.row + 1).min(matching(&st.text).len().saturating_sub(1));
            None
        }
        "up" | "ctrl-p" if field == Editing::Palette => {
            st.row = st.row.saturating_sub(1);
            None
        }
        k => {
            let text = if field == Editing::Filter {
                &mut st.filter
            } else {
                &mut st.text
            };
            match k {
                "backspace" => {
                    text.pop();
                }
                "space" => text.push(' '),
                // A single char or a multi-codepoint cluster: every key name is ASCII.
                k if k.chars().count() == 1 || !k.is_ascii() => text.push_str(k),
                _ => return None,
            }
            if field == Editing::Palette {
                st.row = 0;
            }
            None
        }
    }
}

/// Enter in the palette: the command under the cursor.
pub(super) fn run(st: &mut MenuState, live: &Live) -> Option<Action> {
    let found = matching(&st.text);
    let (c, _) = found.get(st.row.min(found.len().checked_sub(1)?))?;
    st.layer = Layer::None;
    st.palette_only = false;
    st.text.clear();
    st.row = 0;
    match c.cmd {
        Cmd::Canvas(keys) => Some(Action::Run(keys)),
        Cmd::Key(keys) => keys.first().and_then(|k| key(st, live, k)),
        Cmd::Screen(screen) => {
            go(st, screen);
            if screen == MenuScreen::Inbox {
                pin(st, live);
            }
            None
        }
        Cmd::List(k) => {
            if st.screen != MenuScreen::Home {
                go(st, MenuScreen::Home);
            }
            key(st, live, k)
        }
        Cmd::ModelList => {
            st.layer = Layer::Settings;
            st.row = 1;
            st.ui.apply(UiAction::Open(MenuKind::Model));
            None
        }
        Cmd::Settings | Cmd::Model => {
            st.layer = Layer::Settings;
            if c.cmd == Cmd::Model {
                st.row = 1;
                st.editing = Editing::Model;
                st.text = live.model.clone().unwrap_or_default();
            }
            None
        }
    }
}
