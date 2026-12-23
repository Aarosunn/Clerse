//! The key reducer: moves, archive, open, undo and text edits (filter, why, model). Waiting's
//! own keys are in [`waiting`](super::waiting).

use super::*;
use crate::chat::text_pos::prev_boundary;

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
    // A deny reason belongs to its request: if that request left (timed out, answered on the
    // canvas) the box ends and its text is dropped. A key typed for the box (text, Enter) is
    // spent on it, so it never answers the request that slid into the row; any other key acts
    // on Waiting as shown.
    if st.editing == Editing::Why && Ctx::new(live, st).exact().is_none() {
        st.editing = Editing::None;
        st.text.clear();
        pin(st, live);
        if typed(key) || key == "enter" {
            return None;
        }
    }
    if st.editing == Editing::Spill {
        waiting::spill_key(st, live, key);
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
    match st.layer {
        Layer::Settings => return settings_key(st, live, key),
        Layer::Waiting => return waiting_key(st, live, key),
        Layer::None => {}
    }
    // `d d`, `< <` and `> >` need their two presses in a row.
    let armed = st.armed.take();
    // The keys sheet is modal: only `?` and Esc close it (menu.js 1044). A `?` typed in a field
    // went to the field above.
    if st.keys {
        if matches!(key, "?" | "escape") {
            st.keys = false;
        }
        return None;
    }
    if key == "?" {
        st.keys = true;
        return None;
    }
    if side_keys(st)
        && let Some(out) = side_key(st, live, key, armed)
    {
        return out;
    }
    let out = match key {
        "u" | "ctrl-r" => undo_key(st, live, key, true),
        // `/` always starts an empty filter (menu.js); a click on the box keeps the text.
        "/" => {
            st.editing = Editing::Filter;
            st.filter = Some(String::new());
            None
        }
        "escape" => {
            escape(st, live);
            None
        }
        "tab" => Some(Action::Close),
        "ctrl-n" => Some(Action::AddByPath),
        // With no sheet up only (menu.js: `[` only with no overlay; Waiting is one).
        "[" => {
            toggle(st);
            None
        }
        // ctrl-h: the sidebar has the keys, on the row it was on (or the location's); ctrl-l:
        // the list. Under a sheet the sidebar takes no keys (menu.js: an overlay).
        "ctrl-h" => {
            st.zone = Zone::Side;
            None
        }
        "ctrl-l" => {
            st.zone = Zone::List;
            None
        }
        // `dd`: archive the marked canvases, else the cursor's (never a delete). Not in Archive:
        // there both d's do nothing (menu.js: no key restores; a send in it will, H5).
        "d" if marking(st) && armed == Some('d') => archive_targets(st, live),
        "d" if marking(st) => {
            st.armed = Some('d');
            None
        }
        // Marking: `space` marks, `v` a range, `x` cuts, `p` pastes into the
        // collection on screen (Recent says where a paste goes).
        " " | "space" if marking(st) => {
            toggle_mark(st, live);
            None
        }
        "v" if marking(st) => {
            range_key(st, live);
            None
        }
        "x" if marking(st) => {
            cut_targets(st, live);
            None
        }
        "p" if marking(st) => match location(live, st) {
            HomeView::Collection(c) => paste(st, live, c),
            _ => {
                st.say("Paste goes into a collection: ctrl h, pick one, p");
                None
            }
        },
        "j" | "down" => {
            step(st, live, 1);
            None
        }
        "k" | "up" => {
            step(st, live, -1);
            None
        }
        "enter" | "c" => open(st, live),
        _ => None,
    };
    // A new Hub action voids the redo of a taken-back Waiting answer (as it voids the stack's).
    if matches!(out, Some(Action::Do { .. })) {
        st.unheld = None;
    }
    out
}

/// The list's `?` sheet (menu.js `HUB_KEYS`, verbatim).
pub(super) fn list_keys() -> KeysSheet {
    let group = |title: &str, rows: &[(&str, &str)]| KeyGroup {
        title: s(title),
        rows: rows.iter().map(|(k, d)| (s(k), s(d))).collect(),
    };
    KeysSheet {
        title: s("Keys"),
        groups: vec![
            group(
                "Keys here",
                &[
                    ("j k", "Move"),
                    ("↵", "Open"),
                    ("/", "Filter"),
                    ("space", "Mark or unmark"),
                    ("v", "Mark a range"),
                    ("x", "Cut the marked canvases"),
                    ("p", "Paste into this collection"),
                    ("d d", "Archive"),
                    ("[", "Sidebar"),
                    ("ctrl h", "Focus the sidebar"),
                    ("ctrl l", "Focus the list"),
                ],
            ),
            group(
                "On a collection",
                &[
                    ("p", "Paste the cut canvases here"),
                    ("d d", "Delete (canvases go to Inbox)"),
                    ("< <", "Move up"),
                    ("> >", "Move down"),
                    ("drag", "Drop canvases here"),
                ],
            ),
            group(
                "Everywhere",
                &[
                    ("u", "Undo"),
                    ("ctrl r", "Redo"),
                    ("?", "Show or hide these keys"),
                    ("esc", "Clear marks, close the filter"),
                ],
            ),
        ],
    }
}

/// `u` / `ctrl-r`. A held Waiting answer is the newest Hub action: `u` takes it back before
/// anything on the Hub's stack (and selects its request again), `ctrl-r` holds it again.
/// Only an answer whose request still waits counts: one whose request left (answered on the
/// canvas, timed out) would never be sent, so `u` drops it quietly and looks further back.
/// Either way the selection ends on the request Waiting shows, so the next decision key
/// answers that one.
///
/// Over Waiting (`stack` false) the keys act only on its held answers: with none, they say
/// so and never reach the Hub's stack, whose steps (restoring a removed always-allow rule)
/// are not Waiting's to take back unseen. The list and Settings pass `stack` true.
pub(super) fn undo_key(st: &mut MenuState, live: &Live, key: &str, stack: bool) -> Option<Action> {
    let alive = |h: &Held| {
        live.pending
            .iter()
            .any(|r| r.request_id == h.request.request_id)
    };
    if key == "u" {
        let h = loop {
            match st.held.pop() {
                Some(h) if alive(&h) => break h,
                Some(_) => continue,
                None if stack => return Some(Action::Undo),
                None => {
                    st.say("Nothing to undo");
                    return None;
                }
            }
        };
        st.say(format!(
            "undid {}: {}",
            h.word.to_lowercase(),
            name(&h.request, live.home.as_deref())
        ));
        st.request = Some(h.request.request_id.clone());
        st.unheld = Some(h);
        pin(st, live);
        return None;
    }
    match st.unheld.take() {
        Some(mut h) if alive(&h) => {
            st.say(format!(
                "redid {}: {}",
                h.word.to_lowercase(),
                name(&h.request, live.home.as_deref())
            ));
            // It leaves the list again: the request after it slides into its row (as `leave`).
            let row = Ctx::new(live, st)
                .pending()
                .iter()
                .position(|r| r.request_id == h.request.request_id);
            h.ticks = HOLD_TICKS;
            st.held.push(h);
            st.row = row.unwrap_or(st.row);
            pin(st, live);
            None
        }
        _ if stack => Some(Action::Redo),
        _ => {
            st.say("Nothing to redo");
            None
        }
    }
}

/// Where the list's marking keys and `dd` work: Recent or a collection, with no sheet up.
/// Archive takes none of them (menu.js: no marking or moving there).
pub(super) fn marking(st: &MenuState) -> bool {
    st.layer == Layer::None && st.home_view != HomeView::Archive
}

/// Esc takes back one thing at a time (menu.js 1056): the live range (its rows
/// stay marked), then the marks and the cut together, then an open filter. It never leaves the
/// Hub (menu.js "v0: Esc never leaves the Hub list"); Tab does.
fn escape(st: &mut MenuState, live: &Live) {
    if st.range.is_some() {
        end_range(st, live);
    } else if has_picks(st, live) {
        st.marked.clear();
        st.cut.clear();
    } else if st.filter.is_some() {
        st.filter = None;
    }
}

/// Pin the request Waiting shows selected, so the next decision key answers that one.
pub(super) fn pin(st: &mut MenuState, live: &Live) {
    let cx = Ctx::new(live, st);
    let r = cx.request();
    let row = r.and_then(|r| {
        cx.pending()
            .iter()
            .position(|x| x.request_id == r.request_id)
    });
    let id = r.map(|r| r.request_id.clone());
    drop(cx);
    st.request = id;
    st.row = row.unwrap_or(0);
}

/// Show Home's list from the top, with the filter closed. A live range ends first, its rows
/// marked: it belongs to the list it was started in.
pub(super) fn go(st: &mut MenuState, live: &Live) {
    end_range(st, live);
    st.filter = None;
    st.row = 0;
}

pub(super) fn step(st: &mut MenuState, live: &Live, d: isize) {
    let cx = Ctx::new(live, st);
    let ids: Vec<ProjectId> = cx.shown.iter().map(|&i| cx.all[i].p.id).collect();
    let cur = cx.sel.map(|i| cx.all[i].p.id);
    let next = moved(&ids, cur.as_ref(), d);
    drop(cx);
    st.ws = next.or(st.ws);
}

/// Enter: the cursor canvas, on the canvas; at the chat the filter found it by.
pub(super) fn open(st: &mut MenuState, live: &Live) -> Option<Action> {
    let cx = Ctx::new(live, st);
    cx.ws().map(|w| Action::Open {
        project: w.p.id,
        node: cx.found_chat(w),
    })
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

/// Copied `text` goes into the field that has the keys, as one line. False: none has them.
pub fn paste_text(st: &mut MenuState, text: &str) -> bool {
    let line = text.trim().lines().collect::<Vec<_>>().join(" ");
    let line = line.chars().filter(|c| !c.is_control());
    match st.editing {
        Editing::None => return false,
        Editing::Spill => super::waiting::spill_paste(st, line),
        field => field_text(st, field).extend(line),
    }
    true
}

/// The text of the open `field`, to change.
fn field_text(st: &mut MenuState, field: Editing) -> &mut String {
    match field {
        Editing::Filter => st.filter.get_or_insert_default(),
        Editing::NewAccount(f) => st.sheet.adding.get_or_insert_default().typing(f),
        _ => &mut st.text,
    }
}

pub(super) fn edit_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    let field = st.editing;
    match key {
        "escape" => {
            st.editing = Editing::None;
            match field {
                Editing::Filter => st.filter = None,
                Editing::NewAccount(_) => st.sheet.adding = None,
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
                Editing::Why => deny_why(st, live),
                Editing::Collection => add(st, live),
                Editing::Account(id) => rename_account(st, live, id),
                // On to the folder; what is typed stays until the daemon has taken it.
                Editing::NewAccount(on) => {
                    st.editing = Editing::NewAccount(AccountField::Folder);
                    (on == AccountField::Folder).then(|| add_account(st))?
                }
                Editing::None | Editing::Spill => None,
            }
        }
        k if !typed(k) => None,
        k => {
            type_into(field_text(st, field), k);
            None
        }
    }
}

/// Key `key`, which is [`typed`], in `text`.
pub(super) fn type_into(text: &mut String, key: &str) {
    match key {
        "backspace" => {
            text.truncate(prev_boundary(text, text.len()));
        }
        "space" => text.push(' '),
        k => text.push_str(k),
    }
}

/// A key a text field takes as typing: a character (a single char, or a multi-codepoint
/// cluster: every key name is ASCII), space or backspace.
pub(super) fn typed(key: &str) -> bool {
    matches!(key, "backspace" | "space") || key.chars().count() == 1 || !key.is_ascii()
}
