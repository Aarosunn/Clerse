//! Views (V010-SPEC 4): the daemon's `View`s drawn as canvas windows, and the calls the View
//! actions send. Pure: no gpui. A View is one window with tabs; the daemon stores its tabs,
//! state and link, the canvas layout stores where it sits (`placement`), and which tab it shows
//! is UI state (`UiState::view_tab`). Answers and `view_updated` events update `Model::views`,
//! so nothing here changes local state optimistically.

use clerse_protocol::{Call, Node, NodeId, View, ViewId, ViewKind, ViewState, ViewTab};

use crate::derive::{attach_kind, attachment_window, file_name, str_of};
use crate::scene::{Body, Rect, WinId, WinKind};
use crate::state::Model;

/// Window ids of Views carry this bit (thread windows are node ids; pinned files use bit 61).
const VIEW_TAG: u64 = 1 << 60;
const LOW: u64 = 0xFFFF_FFFF;

/// The window of View `id`.
pub fn view_win(id: ViewId) -> WinId {
    VIEW_TAG | (id as u64 & LOW)
}

/// The View a window id shows (not a tab id).
pub fn view_of_win(w: WinId) -> Option<ViewId> {
    (w & !LOW == VIEW_TAG).then_some((w & LOW) as ViewId)
}

/// The id of tab `i` of View `view` (its chip in the strip).
pub fn tab_id(view: ViewId, i: usize) -> WinId {
    view_win(view) | ((i as u64 + 1) << 32)
}

/// (View, tab index) of a tab id.
pub fn tab_of(id: WinId) -> Option<(ViewId, usize)> {
    let i = (id >> 32) & 0xFFFF;
    (id & VIEW_TAG != 0 && id >> 48 == VIEW_TAG >> 48 && i > 0)
        .then(|| ((id & LOW) as ViewId, i as usize - 1))
}

/// A View that has a window on the canvas: open or minimised, with something in it.
pub fn drawn(v: &View) -> bool {
    matches!(v.state, ViewState::Open | ViewState::Minimised) && !v.tabs.is_empty()
}

/// The tool call a tab refers to: its node and the tool's index in `content.tools`.
pub fn tool_of<'a>(model: &'a Model, tab: &ViewTab) -> Option<(&'a Node, usize)> {
    let n = &model.nodes[model.index_of(tab.node_id?)?];
    let id = tab.tool_use_id.as_deref()?;
    let t = n.content.tools.iter().position(|t| t.id == id)?;
    Some((n, t))
}

/// What a tab shows: the window kind, a meta word ("+3 −1") and the body.
pub fn tab_window(model: &Model, tab: &ViewTab) -> (WinKind, Option<String>, Body) {
    let lines = |s: &str| s.lines().map(str::to_string).collect::<Vec<_>>();
    let text = |kind, footer: Option<String>| {
        (
            kind,
            None,
            Body::Terminal {
                lines: lines(tab.text.as_deref().unwrap_or("")),
                footer,
            },
        )
    };
    match tab.kind {
        ViewKind::Diff | ViewKind::File | ViewKind::Output if tab.tool_use_id.is_some() => {
            match tool_of(model, tab) {
                Some((n, t)) => {
                    let w = attachment_window(0, &n.content.tools[t], ZERO);
                    (w.kind, w.meta, w.body)
                }
                None => (
                    WinKind::File,
                    None,
                    Body::Terminal {
                        lines: vec!["gone: the message that made it was deleted".into()],
                        footer: None,
                    },
                ),
            }
        }
        ViewKind::Note => text(WinKind::Note, None),
        ViewKind::File => text(WinKind::File, tab.path.clone()),
        // ponytail: an image tab shows its type, not the picture; draw it once users add images.
        ViewKind::Image => (
            WinKind::File,
            None,
            Body::Terminal {
                lines: vec![format!(
                    "image ({})",
                    tab.media_type.as_deref().unwrap_or("unknown type")
                )],
                footer: tab.path.clone(),
            },
        ),
        ViewKind::Progress => (WinKind::Note, None, Body::Empty),
        _ => text(WinKind::File, None),
    }
}

const ZERO: Rect = Rect {
    x: 0.,
    y: 0.,
    w: 0.,
    h: 0.,
};

/// A tab for tool `t` of `n` (an edit, a command, a read), referenced, not copied.
pub fn tab_for_tool(n: &Node, t: usize) -> Option<ViewTab> {
    let tc = n.content.tools.get(t)?;
    let kind = match attach_kind(&tc.name)? {
        WinKind::Diff => ViewKind::Diff,
        WinKind::Terminal => ViewKind::Output,
        _ => ViewKind::File,
    };
    let path = Some(str_of(&tc.input, "file_path")).filter(|p| !p.is_empty());
    let title = match kind {
        ViewKind::Output => str_of(&tc.input, "command"),
        _ => file_name(path.as_deref().unwrap_or(&tc.name)),
    };
    Some(ViewTab {
        kind,
        title: cut(&title, 200),
        node_id: Some(n.id),
        tool_use_id: Some(tc.id.clone()),
        path,
        text: None,
        media_type: None,
        data: None,
    })
}

/// A strip chip's title in a View `view_w` wide with `n` tabs: whole when it fits, else cut to
/// end in "…". Room = the widest chip's, or the chip's share of the strip (8 px padding each
/// side, 4 px gaps), less the chip's 10 px padding each side. Widths are `fit::est_text`
/// estimates, which err wide, so a cut title never overflows its chip.
pub fn chip_title(title: &str, n: usize, view_w: f32) -> String {
    use clerse_theme::tokens::{TYPE_LABEL, VIEW_CHIP_MAX_W};
    let n = n.max(1) as f32;
    let share = (view_w - 16. - 4. * (n - 1.)) / n;
    let room = (VIEW_CHIP_MAX_W.min(share) - 20.).max(16.);
    if crate::views::fit::est_text(title, TYPE_LABEL) <= room {
        return title.to_string();
    }
    let keep = ((room / (TYPE_LABEL * 0.5)) as usize).saturating_sub(1);
    let mut s: String = title
        .chars()
        .take(keep)
        .collect::<String>()
        .trim_end()
        .into();
    s.push('…');
    s
}

/// At most `max` characters, no control characters (the daemon refuses longer titles).
fn cut(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// The chat (root node) of node `id`.
pub fn root(model: &Model, mut id: NodeId) -> NodeId {
    while let Some(p) = model.index_of(id).and_then(|i| model.nodes[i].parent_id) {
        id = p;
    }
    id
}

/// The View and tab holding tool `t` of node `node`, if any View has it.
pub fn find_tool(model: &Model, node: NodeId, t: usize) -> Option<(ViewId, usize)> {
    let n = &model.nodes[model.index_of(node)?];
    let id = &n.content.tools.get(t)?.id;
    model.views.iter().find_map(|v| {
        v.tabs
            .iter()
            .position(|x| x.node_id == Some(node) && x.tool_use_id.as_ref() == Some(id))
            .map(|i| (v.id, i))
    })
}

/// A click on a tool line (V010-SPEC 4): its content opens as a tab. A View that has it shows
/// it (and opens again if it was not open); else it joins the chat's newest open View, else it
/// is a new View (placed top right of its chat). Returns the calls and the tab to show, when
/// it is known before the answer.
pub fn open_tool(model: &Model, node: NodeId, t: usize) -> (Vec<Call>, Option<(ViewId, usize)>) {
    if let Some((id, i)) = find_tool(model, node, t) {
        let v = model.views.iter().find(|v| v.id == id);
        let calls = match v.map(|v| v.state) {
            Some(ViewState::Open) => vec![],
            _ => vec![state_call(id, ViewState::Open)],
        };
        return (calls, Some((id, i)));
    }
    let (Some(project_id), Some(tab)) = (
        model.project,
        model
            .index_of(node)
            .and_then(|i| tab_for_tool(&model.nodes[i], t)),
    ) else {
        return (vec![], None);
    };
    let chat = root(model, node);
    let target = model.views.iter().rev().find(|v| {
        v.state == ViewState::Open
            && v.tabs.len() < MAX_TABS
            && v.node_id.is_some_and(|n| root(model, n) == chat)
    });
    match target {
        Some(v) => {
            let mut tabs = v.tabs.clone();
            tabs.push(tab);
            let at = tabs.len() - 1;
            (vec![tabs_call(v.id, tabs)], Some((v.id, at)))
        }
        None => (
            vec![Call::ViewCreate {
                project_id,
                node_id: Some(node),
                linked_id: None,
                state: ViewState::Open,
                tabs: vec![tab],
            }],
            None,
        ),
    }
}

/// The daemon's cap on tabs per View.
const MAX_TABS: usize = 32;

pub fn state_call(view_id: ViewId, state: ViewState) -> Call {
    Call::ViewUpdate {
        view_id,
        state: Some(state),
        tabs: None,
        linked_id: None,
        unlink: false,
    }
}

fn tabs_call(view_id: ViewId, tabs: Vec<ViewTab>) -> Call {
    Call::ViewUpdate {
        view_id,
        state: None,
        tabs: Some(tabs),
        linked_id: None,
        unlink: false,
    }
}

/// The chat or branch window closest to a View's rect (V010 §4 "Link": a click on an
/// unlinked chain links to it): point-to-rect distance from the View's upper middle.
pub fn closest(view: Rect, windows: &[crate::scene::Win]) -> Option<WinId> {
    let (cx, cy) = (view.x + view.w / 2., view.y + view.h.min(200.) / 2.);
    let dist = |r: &Rect| {
        let dx = (r.x - cx).max(cx - (r.x + r.w)).max(0.);
        let dy = (r.y - cy).max(cy - (r.y + r.h)).max(0.);
        dx.hypot(dy)
    };
    windows
        .iter()
        .filter(|w| w.kind == WinKind::Thread && !w.folded && w.id != crate::derive::EMPTY_WIN)
        .min_by(|a, b| dist(&a.rect).total_cmp(&dist(&b.rect)))
        .map(|w| w.id)
}

/// A View's chain: a linked View unlinks; an unlinked one links to `to` (the closest chat).
pub fn toggle_link(model: &Model, id: ViewId, to: Option<NodeId>) -> Vec<Call> {
    let Some(v) = model.views.iter().find(|v| v.id == id) else {
        return vec![];
    };
    let (linked_id, unlink) = match (v.linked_id, to) {
        (Some(_), _) => (None, true),
        (None, Some(n)) => (Some(n), false),
        (None, None) => return vec![],
    };
    vec![Call::ViewUpdate {
        view_id: id,
        state: None,
        tabs: None,
        linked_id,
        unlink,
    }]
}

/// One row of a chat's collection panel (V010 §4): a View of that chat in any state.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionRow {
    pub view: ViewId,
    /// Its first tab's title, and how many more it holds ("a.rs +2").
    pub name: String,
    pub state: ViewState,
}

/// Every View of the chat `root` (closed and hidden ones too), oldest first.
pub fn collection(model: &Model, root_id: NodeId) -> Vec<CollectionRow> {
    model
        .views
        .iter()
        .filter(|v| v.node_id.is_some_and(|n| root(model, n) == root_id))
        .map(|v| CollectionRow {
            view: v.id,
            name: match v.tabs.split_first() {
                Some((t, [])) => t.title.clone(),
                Some((t, rest)) => format!("{} +{}", t.title, rest.len()),
                None => "empty View".into(),
            },
            state: v.state,
        })
        .collect()
}

/// The word a collection row shows for a state.
pub fn state_word(s: ViewState) -> &'static str {
    match s {
        ViewState::Open => "open",
        ViewState::Minimised => "minimised",
        ViewState::Hidden => "hidden",
        ViewState::Closed => "closed",
        ViewState::Unknown => "unknown",
    }
}

/// The user's own progress items in a progress tab's text: one per line, `- [ ] step` or
/// `- [x] step` (a UI convention: the daemon stores the text and never sends a progress tab).
pub fn own_items(text: &str) -> Vec<(String, bool)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if let Some(t) = l.strip_prefix("- [x] ") {
                Some((t.to_string(), true))
            } else {
                l.strip_prefix("- [ ] ").map(|t| (t.to_string(), false))
            }
        })
        .collect()
}

fn items_text(items: &[(String, bool)]) -> String {
    items
        .iter()
        .map(|(t, d)| format!("- [{}] {t}\n", if *d { 'x' } else { ' ' }))
        .collect()
}

/// The progress tab of View `id` with its own items changed by `f`, as one `view.update`.
fn edit_items(model: &Model, id: ViewId, f: impl FnOnce(&mut Vec<(String, bool)>)) -> Vec<Call> {
    let Some(v) = model.views.iter().find(|v| v.id == id) else {
        return vec![];
    };
    let Some(i) = v.tabs.iter().position(|t| t.kind == ViewKind::Progress) else {
        return vec![];
    };
    let mut tabs = v.tabs.clone();
    let mut items = own_items(tabs[i].text.as_deref().unwrap_or(""));
    f(&mut items);
    tabs[i].text = Some(items_text(&items));
    vec![tabs_call(id, tabs)]
}

/// Tick or untick own item `i` of View `id`'s progress tab.
pub fn toggle_item(model: &Model, id: ViewId, i: usize) -> Vec<Call> {
    edit_items(model, id, |v| {
        if let Some(x) = v.get_mut(i) {
            x.1 = !x.1;
        }
    })
}

/// Add an own item to View `id`'s progress tab.
pub fn add_item(model: &Model, id: ViewId, text: &str) -> Vec<Call> {
    let t: String = text.chars().filter(|c| !c.is_control()).collect();
    edit_items(model, id, |v| v.push((t.trim().to_string(), false)))
}

/// The progress tab's body: the plan at the chat's newest node, and the own items.
pub fn progress_body(model: &Model, v: &View, tab: &ViewTab) -> Body {
    // Was a root walk per node per derive: O(nodes x depth x nodes) on long chats.
    let tip = v.node_id.and_then(|n| model.chat_newest(root(model, n)));
    Body::Progress {
        plan: tip
            .and_then(|t| model.plan_at(t))
            .map(crate::derive::plan_steps)
            .unwrap_or_default(),
        mine: own_items(tab.text.as_deref().unwrap_or("")),
    }
}

/// The Add drawer's Progress row (V010 §4: ONE shared progress tab per chat): show the chat's
/// progress tab if a View has it, else a new View holding it, made at `node`.
pub fn open_progress(model: &Model, node: NodeId) -> (Vec<Call>, Option<(ViewId, usize)>) {
    let chat = root(model, node);
    let has = model.views.iter().find_map(|v| {
        let i = v.tabs.iter().position(|t| t.kind == ViewKind::Progress)?;
        v.node_id
            .is_some_and(|n| root(model, n) == chat)
            .then_some((v, i))
    });
    if let Some((v, i)) = has {
        let calls = match v.state {
            ViewState::Open => vec![],
            _ => vec![state_call(v.id, ViewState::Open)],
        };
        return (calls, Some((v.id, i)));
    }
    let Some(project_id) = model.project else {
        return (vec![], None);
    };
    let tab = ViewTab {
        kind: ViewKind::Progress,
        title: "progress".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(String::new()),
        media_type: None,
        data: None,
    };
    (
        vec![Call::ViewCreate {
            project_id,
            node_id: Some(node),
            linked_id: None,
            state: ViewState::Open,
            tabs: vec![tab],
        }],
        None,
    )
}

/// A View's `-` or its folded tab: minimise it, or bring it back.
pub fn toggle_min(model: &Model, id: ViewId) -> Vec<Call> {
    let Some(v) = model.views.iter().find(|v| v.id == id) else {
        return vec![];
    };
    let to = if v.state == ViewState::Minimised {
        ViewState::Open
    } else {
        ViewState::Minimised
    };
    vec![state_call(id, to)]
}

/// Set a View's state as an undoable step (close from its x, open from the collection panel).
pub fn set_state(model: &mut Model, id: ViewId, to: ViewState, label: &str) -> Vec<Call> {
    let Some(from) = model.views.iter().find(|v| v.id == id).map(|v| v.state) else {
        return vec![];
    };
    if from == to {
        return vec![];
    }
    let call = |state, linked_id, unlink| Call::ViewUpdate {
        view_id: id,
        state: Some(state),
        tabs: None,
        linked_id,
        unlink,
    };
    // Closed = unlinked: the daemon sends every linked View as context whatever its state, and
    // nothing on the canvas would show the link. The undo links it again.
    let linked = model
        .views
        .iter()
        .find(|v| v.id == id)
        .and_then(|v| v.linked_id)
        .filter(|_| to == ViewState::Closed);
    let undo = call(from, linked, false);
    let redo = call(to, None, linked.is_some());
    model.act(label, vec![undo], vec![redo])
}

/// Tab `i` of View `from` dropped onto View `to`: it moves there (one undo step). A View left
/// with no tab is deleted (soft; the undo restores it).
pub fn move_tab(model: &mut Model, from: ViewId, i: usize, to: ViewId) -> Vec<Call> {
    let get = |id| model.views.iter().find(|v| v.id == id).cloned();
    let (Some(a), Some(b)) = (get(from), get(to)) else {
        return vec![];
    };
    if from == to || i >= a.tabs.len() || b.tabs.len() >= MAX_TABS {
        return vec![];
    }
    let mut rest = a.tabs.clone();
    let tab = rest.remove(i);
    let mut joined = b.tabs.clone();
    joined.push(tab);
    let (mut undo, mut redo) = (
        vec![tabs_call(to, b.tabs.clone())],
        vec![tabs_call(to, joined)],
    );
    if rest.is_empty() {
        // The restore brings the stored tabs back; the update after it gives the tab as it is
        // at undo time (`rebase_tabs`).
        undo.push(Call::ViewRestore { view_id: from });
        undo.push(tabs_call(from, a.tabs.clone()));
        redo.push(Call::ViewDelete { view_id: from });
    } else {
        undo.push(tabs_call(from, a.tabs.clone()));
        redo.push(tabs_call(from, rest));
    }
    model.act("move tab", undo, redo)
}

/// An undo / redo step's `view.update {tabs}` calls hold whole tab lists from when the step was
/// made; tab changes that are not steps (own progress items, a tool tab joining a View) happen in
/// between. Each tab in such a list takes its current content (matched by kind, node, tool call,
/// path and title, in the Views the step touches), and tabs that joined the View since and are in none of the lists stay, so
/// undoing a tab move puts the tab back without losing what was typed into it.
pub fn rebase_tabs(model: &Model, mut calls: Vec<Call>) -> Vec<Call> {
    type Key<'a> = (
        ViewKind,
        Option<NodeId>,
        Option<&'a str>,
        Option<&'a str>,
        &'a str,
    );
    fn key(t: &ViewTab) -> Key<'_> {
        let (u, p) = (t.tool_use_id.as_deref(), t.path.as_deref());
        (t.kind, t.node_id, u, p, &t.title)
    }
    let lists = |c: &Call| match c {
        Call::ViewUpdate {
            tabs: Some(tabs), ..
        } => Some(tabs.clone()),
        _ => None,
    };
    let stored: Vec<ViewTab> = calls.iter().filter_map(lists).flatten().collect();
    // Only the Views this step touches: another chat's progress tab, or a note with the same
    // title elsewhere, has the same key.
    let touched: Vec<ViewId> = calls
        .iter()
        .filter_map(|c| match c {
            Call::ViewUpdate { view_id, .. } => Some(*view_id),
            _ => None,
        })
        .collect();
    let now = |t: &ViewTab| {
        model
            .views
            .iter()
            .filter(|v| touched.contains(&v.id))
            .flat_map(|v| &v.tabs)
            .find(|n| key(n) == key(t))
            .cloned()
    };
    for c in &mut calls {
        let Call::ViewUpdate {
            view_id,
            tabs: Some(tabs),
            ..
        } = c
        else {
            continue;
        };
        for t in tabs.iter_mut() {
            if let Some(n) = now(t) {
                *t = n;
            }
        }
        if let Some(v) = model.views.iter().find(|v| v.id == *view_id) {
            let joined = v
                .tabs
                .iter()
                .filter(|t| !stored.iter().any(|s| key(s) == key(t)));
            tabs.extend(joined.cloned());
        }
    }
    calls
}

/// The Add drawer's Image / File rows: a View holding the file the user picked, at `node` (the
/// live selection; a View with no chat is never drawn, so none is made). The client reads the
/// bytes (the daemon never opens a user path), with the attachment limits.
pub fn user_file_view(
    model: &Model,
    node: Option<NodeId>,
    path: &std::path::Path,
) -> Result<Vec<Call>, String> {
    let project_id = model.project.ok_or("add a project first")?;
    let node = node.ok_or("open a chat first: a View belongs to a chat")?;
    let a = crate::attach::read_file(path)?;
    let mut tab = ViewTab {
        kind: ViewKind::File,
        title: cut(&a.name, 200),
        node_id: None,
        tool_use_id: None,
        path: Some(path.display().to_string()),
        text: None,
        media_type: None,
        data: None,
    };
    if a.kind == clerse_protocol::AttachmentKind::Image {
        tab.kind = ViewKind::Image;
        tab.media_type = a.media_type;
        tab.data = Some(a.data);
    } else {
        tab.text = Some(a.data);
    }
    Ok(vec![Call::ViewCreate {
        project_id,
        node_id: Some(node),
        linked_id: None,
        state: ViewState::Open,
        tabs: vec![tab],
    }])
}

/// Tab `i` of View `from` torn off onto bare canvas: a new View of its own. A View's only tab
/// cannot be torn off (dragging it moves the View). Not undoable: the new View's id is known
/// only from the answer.
pub fn tear_off(model: &Model, from: ViewId, i: usize) -> Vec<Call> {
    let Some(a) = model.views.iter().find(|v| v.id == from) else {
        return vec![];
    };
    let Some(project_id) = model
        .project
        .filter(|_| a.tabs.len() > 1 && i < a.tabs.len())
    else {
        return vec![];
    };
    let mut rest = a.tabs.clone();
    let tab = rest.remove(i);
    vec![
        Call::ViewCreate {
            project_id,
            node_id: tab.node_id.or(a.node_id),
            linked_id: None,
            state: ViewState::Open,
            tabs: vec![tab],
        },
        tabs_call(from, rest),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{Event, NodeContent, NodeStatus, Role, ToolCall};
    use serde_json::json;

    fn model() -> Model {
        let mut m = Model::new("/w");
        m.project = Some(1);
        m.connected = true;
        let node = |id, parent, role, tools| clerse_protocol::Node {
            id,
            project_id: 1,
            parent_id: parent,
            role,
            status: NodeStatus::Done,
            content: NodeContent {
                tools,
                ..Default::default()
            },
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: 0,
        };
        let call = |id: &str, name: &str, input| ToolCall {
            id: id.into(),
            name: name.into(),
            input,
            result: Some("out".into()),
            ..Default::default()
        };
        m.apply(Event::NodeCreated {
            node: node(1, None, Role::User, vec![]),
        });
        m.apply(Event::NodeCreated {
            node: node(
                2,
                Some(1),
                Role::Assistant,
                vec![
                    call("a", "Read", json!({"file_path": "/w/a.rs"})),
                    call("b", "Bash", json!({"command": "ls"})),
                    call("c", "Grep", json!({"pattern": "x"})),
                ],
            ),
        });
        m
    }

    fn view(id: ViewId, state: ViewState, tabs: Vec<ViewTab>) -> View {
        View {
            id,
            project_id: 1,
            node_id: Some(2),
            linked_id: None,
            state,
            tabs,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn long_chip_titles_end_in_an_ellipsis_within_their_chip() {
        use crate::views::fit::est_text;
        use clerse_theme::tokens::{TYPE_LABEL, VIEW_CHIP_MAX_W};
        assert_eq!(chip_title("plan", 2, 460.), "plan");
        let long = "a long note title that will be cut with an ellipsis";
        let cut = chip_title(long, 2, 460.);
        assert!(cut.ends_with('…') && long.starts_with(cut.trim_end_matches('…')));
        assert!(est_text(&cut, TYPE_LABEL) <= VIEW_CHIP_MAX_W - 20.);
        // Many tabs share the strip: each title fits its chip's share.
        let cut = chip_title(long, 8, 460.);
        let share = (460. - 16. - 7. * 4.) / 8.;
        assert!(est_text(&cut, TYPE_LABEL) <= share - 20., "{cut}");
    }

    #[test]
    fn ids_round_trip_and_never_meet_node_or_pinned_ids() {
        assert_eq!(view_of_win(view_win(7)), Some(7));
        assert_eq!(tab_of(tab_id(7, 3)), Some((7, 3)));
        assert_eq!(view_of_win(tab_id(7, 3)), None, "a tab id is not a window");
        assert_eq!(tab_of(view_win(7)), None);
        assert_eq!(view_of_win(7), None, "a node id");
        assert_eq!(view_of_win(crate::derive::pinned_win(0)), None);
        // Run 6's Viewer ids (bit 62) in an old saved layout match nothing.
        assert_eq!(view_of_win((1 << 62) | (2 << 16)), None);
    }

    #[test]
    fn a_tool_click_creates_a_view_then_joins_it_then_shows_it() {
        let mut m = model();
        let (calls, show) = open_tool(&m, 2, 0);
        assert_eq!(show, None);
        let Call::ViewCreate { tabs, node_id, .. } = &calls[0] else {
            panic!("{calls:?}")
        };
        assert_eq!(*node_id, Some(2));
        assert_eq!(
            (tabs[0].kind, tabs[0].title.as_str()),
            (ViewKind::File, "a.rs")
        );
        assert_eq!(tabs[0].tool_use_id.as_deref(), Some("a"));
        assert!(open_tool(&m, 2, 2).0.is_empty(), "a Grep has no tab");
        m.apply(Event::ViewUpdated {
            view: view(5, ViewState::Open, tabs.clone()),
        });
        // A second tool of the chat joins its open View.
        let (calls, show) = open_tool(&m, 2, 1);
        assert_eq!(show, Some((5, 1)));
        let Call::ViewUpdate {
            view_id: 5,
            tabs: Some(t),
            ..
        } = &calls[0]
        else {
            panic!("{calls:?}")
        };
        assert_eq!(t[1].kind, ViewKind::Output);
        // A tool already in a closed View opens that View on its tab.
        m.apply(Event::ViewUpdated {
            view: view(5, ViewState::Closed, tabs.clone()),
        });
        let (calls, show) = open_tool(&m, 2, 0);
        assert_eq!(show, Some((5, 0)));
        assert_eq!(calls, vec![state_call(5, ViewState::Open)]);
    }

    #[test]
    fn moving_a_last_tab_deletes_its_view_and_undo_restores_it() {
        let mut m = model();
        let t = |n| tab_for_tool(&m.nodes[1], n).unwrap();
        let (a, b) = (t(0), t(1));
        m.apply(Event::ViewUpdated {
            view: view(5, ViewState::Open, vec![a.clone()]),
        });
        m.apply(Event::ViewUpdated {
            view: view(6, ViewState::Open, vec![b.clone()]),
        });
        let calls = move_tab(&mut m, 5, 0, 6);
        assert_eq!(
            calls,
            vec![
                tabs_call(6, vec![b.clone(), a.clone()]),
                Call::ViewDelete { view_id: 5 }
            ]
        );
        // The restored View gets its tab back as it is now (`rebase_tabs`), not as stored.
        assert_eq!(
            m.undo(),
            vec![
                tabs_call(6, vec![b]),
                Call::ViewRestore { view_id: 5 },
                tabs_call(5, vec![a])
            ]
        );
        assert!(tear_off(&m, 5, 0).is_empty(), "a lone tab is not torn off");
    }

    #[test]
    fn undoing_a_tab_move_keeps_what_changed_since() {
        let mut m = model();
        let t = |n| tab_for_tool(&m.nodes[1], n).unwrap();
        let (x, b) = (t(0), t(1));
        let progress = |text: &str| ViewTab {
            kind: ViewKind::Progress,
            title: "Progress".into(),
            node_id: Some(2),
            tool_use_id: None,
            path: None,
            text: Some(text.into()),
            media_type: None,
            data: None,
        };
        let mut tool = x.clone();
        tool.tool_use_id = Some("later".into());
        let up = |m: &mut Model, id, tabs| {
            m.apply(Event::ViewUpdated {
                view: view(id, ViewState::Open, tabs),
            })
        };
        // review-p4: another View with a tab of the same key (another chat's progress tab, a
        // note with the same title) must not lend its content to the undo.
        up(&mut m, 4, vec![progress("- [ ] another chat's\n")]);
        up(&mut m, 5, vec![x.clone(), progress("")]);
        up(&mut m, 6, vec![b.clone()]);
        move_tab(&mut m, 5, 1, 6);
        up(&mut m, 5, vec![x.clone()]);
        // Own items typed into the moved tab, and a tool tab that joined View 6, after the move.
        up(
            &mut m,
            6,
            vec![b.clone(), progress("- [ ] mine\n"), tool.clone()],
        );
        assert_eq!(
            m.undo(),
            vec![
                tabs_call(6, vec![b, tool]),
                tabs_call(5, vec![x, progress("- [ ] mine\n")])
            ]
        );
    }

    #[test]
    fn the_chain_links_to_the_closest_chat_and_unlinks() {
        use crate::scene::{TabStatus, Win};
        let win = |id, x: f32| Win {
            id,
            section: None,
            kind: WinKind::Thread,
            title: String::new(),
            meta: None,
            status: TabStatus::None,
            turn_time: None,
            folded: false,
            stack: None,
            dimmed: false,
            scroll_end: false,
            picked: false,
            linked: false,
            scale: 1.,
            branch: None,
            rect: Rect {
                x,
                y: 0.,
                w: 100.,
                h: 100.,
            },
            body: Body::Empty,
            tabs: vec![],
        };
        let view = Rect {
            x: 260.,
            y: 0.,
            w: 100.,
            h: 400.,
        };
        assert_eq!(closest(view, &[win(1, 0.), win(5, 140.)]), Some(5));
        let mut m = model();
        let a = tab_for_tool(&m.nodes[1], 0).unwrap();
        m.apply(Event::ViewUpdated {
            view: view_of(5, vec![a]),
        });
        let link = toggle_link(&m, 5, Some(1));
        assert!(matches!(
            &link[..],
            [Call::ViewUpdate {
                linked_id: Some(1),
                unlink: false,
                ..
            }]
        ));
        let mut v = m.views[0].clone();
        v.linked_id = Some(1);
        m.apply(Event::ViewUpdated { view: v });
        let un = toggle_link(&m, 5, Some(1));
        assert!(matches!(
            &un[..],
            [Call::ViewUpdate {
                linked_id: None,
                unlink: true,
                ..
            }]
        ));
    }

    fn view_of(id: ViewId, tabs: Vec<ViewTab>) -> View {
        view(id, ViewState::Open, tabs)
    }

    #[test]
    fn the_collection_lists_every_view_of_the_chat_with_its_state() {
        let mut m = model();
        let t = |n| tab_for_tool(&m.nodes[1], n).unwrap();
        let (a, b) = (t(0), t(1));
        m.apply(Event::ViewUpdated {
            view: view(5, ViewState::Closed, vec![a.clone(), b]),
        });
        m.apply(Event::ViewUpdated {
            view: view(6, ViewState::Minimised, vec![a]),
        });
        let rows = collection(&m, 1);
        let got: Vec<_> = rows
            .iter()
            .map(|r| (r.view, r.name.as_str(), state_word(r.state)))
            .collect();
        assert_eq!(got, [(5, "a.rs +1", "closed"), (6, "a.rs", "minimised")]);
        assert!(collection(&m, 99).is_empty(), "another chat");
    }

    #[test]
    fn progress_is_one_tab_per_chat_with_own_items_in_its_text() {
        let mut m = model();
        let (calls, _) = open_progress(&m, 2);
        let Call::ViewCreate { tabs, .. } = &calls[0] else {
            panic!("{calls:?}")
        };
        m.apply(Event::ViewUpdated {
            view: view(7, ViewState::Minimised, tabs.clone()),
        });
        assert_eq!(
            open_progress(&m, 1),
            (vec![state_call(7, ViewState::Open)], Some((7, 0))),
            "the chat's one progress tab comes back"
        );
        let add = add_item(&m, 7, "write docs");
        let Call::ViewUpdate { tabs: Some(t), .. } = &add[0] else {
            panic!()
        };
        assert_eq!(t[0].text.as_deref(), Some("- [ ] write docs\n"));
        m.apply(Event::ViewUpdated {
            view: view(7, ViewState::Open, t.clone()),
        });
        let tick = toggle_item(&m, 7, 0);
        let Call::ViewUpdate { tabs: Some(t), .. } = &tick[0] else {
            panic!()
        };
        assert_eq!(
            own_items(t[0].text.as_deref().unwrap()),
            [("write docs".to_string(), true)]
        );
    }

    #[test]
    fn a_picked_image_or_text_file_becomes_a_view_of_its_own() {
        let m = model();
        let dir = std::env::temp_dir().join(format!("clerse-viewer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (png, txt) = (dir.join("shot.png"), dir.join("notes.md"));
        std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
        std::fs::write(&txt, "# hi\n").unwrap();
        let tab = |path| match user_file_view(&m, Some(2), path).unwrap().as_slice() {
            [
                Call::ViewCreate {
                    project_id: 1,
                    node_id: Some(2),
                    linked_id: None,
                    state: ViewState::Open,
                    tabs,
                },
            ] => tabs[0].clone(),
            c => panic!("{c:?}"),
        };
        let i = tab(&png);
        assert_eq!((i.kind, i.title.as_str()), (ViewKind::Image, "shot.png"));
        assert_eq!(i.media_type.as_deref(), Some("image/png"));
        assert_eq!(i.data.as_deref(), Some("iVBORw=="));
        let f = tab(&txt);
        assert_eq!(
            (f.kind, f.text.as_deref()),
            (ViewKind::File, Some("# hi\n"))
        );
        assert_eq!(f.path, Some(txt.display().to_string()));
        assert!(user_file_view(&m, None, &dir.join("missing")).is_err());
        // review-p4: no chat on the canvas: a View with no chat is never drawn; say so instead.
        let e = user_file_view(&m, None, &txt).unwrap_err();
        assert!(e.contains("chat"), "{e}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn closing_is_undoable_and_minimise_toggles() {
        let mut m = model();
        let a = tab_for_tool(&m.nodes[1], 0).unwrap();
        m.apply(Event::ViewUpdated {
            view: view(5, ViewState::Open, vec![a]),
        });
        assert_eq!(toggle_min(&m, 5), vec![state_call(5, ViewState::Minimised)]);
        assert_eq!(
            set_state(&mut m, 5, ViewState::Closed, "close view"),
            vec![state_call(5, ViewState::Closed)]
        );
        assert_eq!(m.undo(), vec![state_call(5, ViewState::Open)]);
        // A linked View unlinks as it closes (its tabs stop going out as context); undo links it.
        let mut v = view(5, ViewState::Open, vec![]);
        v.linked_id = Some(2);
        m.apply(Event::ViewUpdated { view: v });
        let with = |state, linked_id, unlink| Call::ViewUpdate {
            view_id: 5,
            state: Some(state),
            tabs: None,
            linked_id,
            unlink,
        };
        assert_eq!(
            set_state(&mut m, 5, ViewState::Closed, "close view"),
            vec![with(ViewState::Closed, None, true)]
        );
        assert_eq!(m.undo(), vec![with(ViewState::Open, Some(2), false)]);
    }
}
