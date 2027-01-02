use super::*;
use crate::chat::text_pos::prev_boundary;

pub(super) fn moved<T: PartialEq + Clone>(ids: &[T], cur: Option<&T>, d: isize) -> Option<T> {
    let last = ids.len().checked_sub(1)? as isize;
    let i = cur
        .and_then(|c| ids.iter().position(|x| x == c))
        .unwrap_or(0) as isize;
    Some(ids[(i + d).clamp(0, last) as usize].clone())
}

pub fn key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    let mouse = std::mem::replace(&mut st.mouse, false);
    if st.layer == Layer::Settings && !st.sheet.keys && matches!(key, "ctrl-h" | "ctrl-l") {
        let sends = match st.editing {
            Editing::Limit(limit) => finish_limit(st, live, limit),
            _ => None,
        };
        focus_sheet(st, key == "ctrl-l");
        return sends;
    }
    if st.editing == Editing::Spill {
        waiting::spill_key(st, live, key);
        return None;
    }
    if st.editing != Editing::None {
        let out = edit_key(st, live, key);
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
    let armed = st.armed.take();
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
        "[" => {
            toggle(st);
            None
        }
        "ctrl-h" => {
            st.zone = Zone::Side;
            None
        }
        "ctrl-l" => {
            st.zone = Zone::List;
            None
        }
        "d" if marking(st) && armed == Some('d') => archive_targets(st, live),
        "d" if marking(st) => {
            st.armed = Some('d');
            None
        }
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
    if matches!(out, Some(Action::Do { .. })) {
        st.unheld = None;
    }
    out
}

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
            let row = Ctx::new(live, st)
                .pending()
                .iter()
                .position(|w| w.id() == h.request.request_id);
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

pub(super) fn marking(st: &MenuState) -> bool {
    st.layer == Layer::None && st.home_view != HomeView::Archive
}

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

pub(super) fn pin(st: &mut MenuState, live: &Live) {
    let cx = Ctx::new(live, st);
    let id = cx.request().map(Wait::id);
    let row = (id.as_ref()).and_then(|id| cx.pending().iter().position(|w| w.id() == *id));
    drop(cx);
    st.request = id;
    st.row = row.unwrap_or(0);
}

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
    Action::Send(Box::new(Call::PermissionRespond {
        request_id: r.request_id.clone(),
        decision,
        updated_input: None,
        message,
    }))
}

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
        call: *call,
        word,
        ticks: HOLD_TICKS,
    }
}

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

fn field_text(st: &mut MenuState, field: Editing) -> &mut String {
    match field {
        Editing::Filter => st.filter.get_or_insert_default(),
        Editing::NewAccount(f) => st.sheet.adding.get_or_insert_default().typing(f),
        Editing::Limit(limit) => st.sheet.agents.typing(limit),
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
                Editing::Limit(limit) => st.sheet.agents.forget_typed(limit),
                _ => st.text.clear(),
            }
            None
        }
        "down" if field == Editing::Filter => {
            st.editing = Editing::None;
            None
        }
        "enter" => {
            st.editing = Editing::None;
            match field {
                Editing::Filter => None,
                Editing::Why => deny_why(st, live),
                Editing::Project => Some(added::begin_create(st, live)),
                Editing::Collection => add(st, live),
                Editing::Account(id) => rename_account(st, live, id),
                Editing::Limit(limit) => enter_limit(st, live, limit),
                Editing::NewAccount(on) => {
                    st.editing = Editing::NewAccount(AccountField::Folder);
                    (on == AccountField::Folder).then(|| add_account(st))?
                }
                Editing::None | Editing::Spill => None,
            }
        }
        k if !typed(k) => None,
        k => {
            let text = field_text(st, field);
            type_into(text, k);
            if let Editing::Limit(_) = field
                && let Some((end, _)) = text.char_indices().nth(LIMIT_LETTERS)
            {
                text.truncate(end);
            }
            None
        }
    }
}

pub(super) fn type_into(text: &mut String, key: &str) {
    match key {
        "backspace" => {
            text.truncate(prev_boundary(text, text.len()));
        }
        "space" => text.push(' '),
        k => text.push_str(k),
    }
}

pub(super) fn typed(key: &str) -> bool {
    matches!(key, "backspace" | "space") || key.chars().count() == 1 || !key.is_ascii()
}
