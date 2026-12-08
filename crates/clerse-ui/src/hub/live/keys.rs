//! The key reducer: moves, archive, open, decisions and text edits (filter, why, model).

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
    // The keyboard is in use again: the sidebar's focus mark shows (menu.js `S.kbd`).
    let mouse = std::mem::replace(&mut st.mouse, false);
    // ctrl-h / ctrl-l move between the sheet's section list and its page whatever else is open.
    if st.layer == Layer::Settings && !st.sheet.keys && matches!(key, "ctrl-h" | "ctrl-l") {
        focus_sheet(st, key == "ctrl-l");
        return None;
    }
    // An open dropdown owns the keys.
    if st.ui.open.is_some() {
        menu_key(st, key);
        return None;
    }
    if st.editing != Editing::None {
        let out = edit_key(st, live, key);
        // Typing in a field leaves the page as drawn (menu.js does not redraw under a field);
        // the mark is back once the field closes.
        if st.editing != Editing::None {
            st.mouse = mouse;
        }
        return out;
    }
    if st.layer == Layer::Settings {
        return settings_key(st, live, key);
    }
    // `d d`, `< <` and `> >` need their two presses in a row.
    let armed = st.armed.take();
    if side_keys(st)
        && let Some(out) = side_key(st, live, key, armed)
    {
        return out;
    }
    let out = match key {
        // A held inbox answer is the newest Hub action: `u` takes it back before anything on
        // the Hub's stack, `ctrl-r` holds it again.
        "u" => match st.held.pop() {
            Some(h) => {
                st.say(format!(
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
                st.say(format!(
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
        // `/` always starts an empty filter (menu.js); a click on the box keeps the text.
        "/" => {
            st.editing = Editing::Filter;
            st.filter = Some(String::new());
            None
        }
        // Esc takes back one thing at a time (hub-spec 3): an open filter, then the inbox goes
        // back to Home. It never leaves the Hub (menu.js "v0: Esc never leaves the Hub list");
        // Tab does.
        "escape" if st.filter.is_some() => {
            st.filter = None;
            None
        }
        "escape" if st.screen != MenuScreen::Home => {
            go(st, MenuScreen::Home);
            None
        }
        "escape" => None,
        "tab" => Some(Action::Close),
        "ctrl-n" => Some(Action::AddByPath),
        // Home only, like ctrl-h (menu.js: `[` only with no overlay, and the inbox is one there).
        "[" if st.screen == MenuScreen::Home => {
            toggle(st);
            None
        }
        // ctrl-h: the sidebar has the keys, on the row it was on (or the location's); ctrl-l:
        // the list. Home only: over the inbox the sidebar takes no keys (menu.js: an overlay).
        "ctrl-h" if st.screen == MenuScreen::Home => {
            st.zone = Zone::Side;
            None
        }
        "ctrl-l" => {
            st.zone = Zone::List;
            None
        }
        // `dd`: archive the workspace under the cursor (never a delete). Not in Archive: there
        // both d's do nothing (menu.js: no key restores; a send in it will, H5).
        "d" if archivable(st) && armed == Some('d') => {
            remember_next(st, live);
            archive(st, live)
        }
        "d" if archivable(st) => {
            st.armed = Some('d');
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
        "enter" | "c" => open(st, live),
        "y" | "a" | "n" | "N" if st.screen == MenuScreen::Inbox => decide(st, live, key),
        _ => None,
    };
    // A new Hub action voids the redo of a taken-back inbox answer (as it voids the stack's).
    if matches!(out, Some(Action::Do { .. })) {
        st.unheld = None;
    }
    out
}

/// Where `dd` archives: Home's Recent list, or a collection's.
pub(super) fn archivable(st: &MenuState) -> bool {
    st.screen == MenuScreen::Home && st.home_view != HomeView::Archive
}

/// Before `dd` on a workspace: the row after it (or before, at the end) becomes the
/// cursor's fallback.
pub(super) fn remember_next(st: &mut MenuState, live: &Live) {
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

/// `dd` on the cursor workspace: an undoable [`Action::Do`] that archives it; the undo makes it
/// active again.
pub(super) fn archive(st: &MenuState, live: &Live) -> Option<Action> {
    let cx = Ctx::new(live, st);
    let w = cx.ws()?;
    let ws = |state| Call::ProjectUpdate {
        project_id: w.p.id,
        collection_id: None,
        state: Some(state),
    };
    Some(Action::Do {
        label: format!("archive {}", w.p.name),
        undo: vec![ws(w.p.state)],
        redo: vec![ws(ItemState::Archived)],
    })
}

/// Pin the request the inbox cursor shows, so the next decision key answers that one.
pub fn pin(st: &mut MenuState, live: &Live) {
    let id = Ctx::new(live, st).request().map(|r| r.request_id.clone());
    st.request = id;
}

pub(super) fn go(st: &mut MenuState, screen: MenuScreen) {
    st.screen = screen;
    st.filter = None;
    st.row = 0;
}

pub(super) fn step(st: &mut MenuState, live: &Live, d: isize) {
    let cx = Ctx::new(live, st);
    match st.screen {
        MenuScreen::Home => {
            let ids: Vec<ProjectId> = cx.shown.iter().map(|&i| cx.all[i].p.id).collect();
            let cur = cx.sel.map(|i| cx.all[i].p.id);
            let next = moved(&ids, cur.as_ref(), d);
            drop(cx);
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

/// Enter / c: the cursor workspace (its own canvas), or the request's chat, on the canvas.
pub(super) fn open(st: &mut MenuState, live: &Live) -> Option<Action> {
    let cx = Ctx::new(live, st);
    let to = |project, node| Some(Action::Open { project, node });
    match st.screen {
        MenuScreen::Home => cx.ws().and_then(|w| to(w.p.id, None)),
        MenuScreen::Inbox => cx.request().and_then(|r| to(r.project_id, Some(r.node_id))),
    }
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
    st.say(format!("{word}: {}, u undoes", ask(&held.request).row));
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
                Editing::Filter => st.filter = None,
                _ => st.text.clear(),
            }
            None
        }
        // Down in the filter hands the keys to the list, like Enter (menu.js `onKey`).
        "down" if field == Editing::Filter => {
            st.editing = Editing::None;
            None
        }
        "enter" => {
            st.editing = Editing::None;
            match field {
                Editing::Filter => None,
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
                    st.say(format!("Denied: {}, u undoes", ask(&held.request).row));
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
                Editing::Collection => add(st, live),
                Editing::None => None,
            }
        }
        k => {
            let text = if field == Editing::Filter {
                st.filter.get_or_insert_default()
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
            None
        }
    }
}
