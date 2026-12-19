//! Views (V010-SPEC 4): the daemon's `View`s drawn as canvas windows, and the calls the View
//! actions send. Pure: no gpui. A View is one window with tabs; the daemon stores its tabs,
//! state and link, the canvas layout stores where it sits (`placement`), and which tab it shows
//! is UI state (`UiState::view_tab`). Answers and `view_updated` events update `Model::views`,
//! so nothing here changes local state optimistically.

use std::collections::HashMap;

use clerse_protocol::{Call, Node, NodeId, View, ViewId, ViewKind, ViewState, ViewTab};

mod note;
pub use note::{
    NOTE_NAME_MAX, NoteSaves, SAVE_AFTER_MS, apply_note_edits, note_name, note_text_call,
};

use crate::canvas::scene::{Body, Rect, WinId, WinKind};
use crate::derive::{attach_kind, attachment_window, file_name, str_of};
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
    tab_window_with(model, tab, image_bytes)
}

/// Like [`tab_window`], but caches decoded image bytes by `(ViewId, tab)` and content fingerprint
/// so `derive()` does not base64-decode on every tick or streaming chunk.
pub fn tab_window_cached(
    model: &Model,
    key: (ViewId, usize),
    tab: &ViewTab,
    cache: &ImageCache,
) -> (WinKind, Option<String>, Body) {
    tab_window_with(model, tab, |t| cache.decode(key, t, model.views_rev))
}

fn tab_window_with(
    model: &Model,
    tab: &ViewTab,
    decode: impl FnOnce(&ViewTab) -> Option<(String, std::sync::Arc<[u8]>)>,
) -> (WinKind, Option<String>, Body) {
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
        ViewKind::Note => (
            WinKind::Note,
            None,
            Body::Note {
                text: tab.text.clone().unwrap_or_default(),
            },
        ),
        ViewKind::File => text(WinKind::File, tab.path.clone()),
        ViewKind::Image => match decode(tab) {
            Some((media_type, bytes)) => (
                WinKind::File,
                None,
                Body::Image {
                    name: tab.title.clone(),
                    media_type,
                    bytes: bytes.into(),
                },
            ),
            None => (
                WinKind::File,
                None,
                Body::Terminal {
                    lines: vec!["image could not be read".into()],
                    footer: tab.path.clone(),
                },
            ),
        },
        ViewKind::Progress => (WinKind::Note, None, Body::Empty),
        _ => text(WinKind::File, None),
    }
}

/// An image tab's type and decoded bytes; `None` when it holds none or they are not base64.
fn image_bytes(tab: &ViewTab) -> Option<(String, std::sync::Arc<[u8]>)> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(tab.data.as_deref()?)
        .ok()?;
    Some((tab.media_type.clone()?, bytes.into()))
}

#[derive(Debug, Clone)]
struct CachedImage {
    media_type: String,
    /// Where the base64 string lives in the model, its length, and the model's `views_rev` when
    /// it was last checked: while all three are unchanged the string is the one decoded, so a
    /// derive reads none of it. The address alone is not enough: a freed string's place can go
    /// to the next one (same length, other content).
    data_addr: usize,
    views_rev: u64,
    data_len: usize,
    data_hash: u64,
    bytes: std::sync::Arc<[u8]>,
}

/// Decoded image bytes cached by `(ViewId, tab)` and content fingerprint so `derive()` decodes
/// each image once and `Arc::ptr_eq` survives window state changes (select, drag, resize, hover).
#[derive(Debug, Default)]
pub struct ImageCache {
    entries: std::cell::RefCell<HashMap<(ViewId, usize), CachedImage>>,
    /// The keys looked up since the last [`sweep`](Self::sweep).
    visited: std::cell::RefCell<std::collections::HashSet<(ViewId, usize)>>,
    #[cfg(test)]
    decodes: std::cell::Cell<usize>,
    #[cfg(test)]
    hashes: std::cell::Cell<usize>,
}

impl Clone for ImageCache {
    fn clone(&self) -> Self {
        Self {
            entries: std::cell::RefCell::new(self.entries.borrow().clone()),
            visited: std::cell::RefCell::new(self.visited.borrow().clone()),
            #[cfg(test)]
            decodes: std::cell::Cell::new(self.decodes.get()),
            #[cfg(test)]
            hashes: std::cell::Cell::new(self.hashes.get()),
        }
    }
}

impl PartialEq for ImageCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl ImageCache {
    fn decode(
        &self,
        key: (ViewId, usize),
        tab: &ViewTab,
        views_rev: u64,
    ) -> Option<(String, std::sync::Arc<[u8]>)> {
        self.visited.borrow_mut().insert(key);
        let media_type = tab.media_type.as_deref()?;
        let data = tab.data.as_deref()?;
        let data_addr = data.as_ptr() as usize;
        if let Some(hit) = self.entries.borrow_mut().get_mut(&key)
            && hit.media_type == media_type
            && hit.data_len == data.len()
        {
            // Same string in place, and no View content came in since: no need to read it.
            // Otherwise (moved, or maybe replaced) it is compared by content once, then
            // remembered at its place.
            let same = hit.data_addr == data_addr && hit.views_rev == views_rev;
            if same || hit.data_hash == self.hash(data) {
                hit.data_addr = data_addr;
                hit.views_rev = views_rev;
                return Some((hit.media_type.clone(), std::sync::Arc::clone(&hit.bytes)));
            }
        }
        let data_hash = self.hash(data);
        let (mt, bytes) = image_bytes(tab)?;
        #[cfg(test)]
        self.decodes.set(self.decodes.get() + 1);
        self.entries.borrow_mut().insert(
            key,
            CachedImage {
                media_type: mt.clone(),
                data_addr,
                views_rev,
                data_len: data.len(),
                data_hash,
                bytes: std::sync::Arc::clone(&bytes),
            },
        );
        Some((mt, bytes))
    }

    /// Drop the entries nothing looked up since the last sweep (deleted Views, tabs that moved or
    /// were closed, another project's Views): a derive calls this once it has looked up every
    /// shown image.
    pub fn sweep(&self) {
        let visited = std::mem::take(&mut *self.visited.borrow_mut());
        self.entries.borrow_mut().retain(|k, _| visited.contains(k));
    }

    fn hash(&self, data: &str) -> u64 {
        #[cfg(test)]
        self.hashes.set(self.hashes.get() + 1);
        hash_str(data)
    }

    #[cfg(test)]
    pub fn cached(&self) -> usize {
        self.entries.borrow().len()
    }

    #[cfg(test)]
    pub fn decodes(&self) -> usize {
        self.decodes.get()
    }

    /// How many times image content was hashed.
    #[cfg(test)]
    pub fn hashes(&self) -> usize {
        self.hashes.get()
    }
}

fn hash_str(s: &str) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    h.write(s.as_bytes());
    h.finish()
}

/// Natural pixel dimensions `(width, height)` parsed from PNG, GIF, JPEG, or WebP headers.
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8-byte signature + IHDR length(4) + "IHDR"(4) + width(4) + height(4)
    if bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return (w > 0 && h > 0).then_some((w, h));
    }
    // GIF: "GIF87a" / "GIF89a" + width(2 LE) + height(2 LE)
    if bytes.len() >= 10 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        let w = u16::from_le_bytes(bytes[6..8].try_into().ok()?) as u32;
        let h = u16::from_le_bytes(bytes[8..10].try_into().ok()?) as u32;
        return (w > 0 && h > 0).then_some((w, h));
    }
    // WebP: "RIFF" + size(4) + "WEBP" + chunk("VP8 "|"VP8L"|"VP8X")
    if bytes.len() >= 30 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8 " => {
                let w = (u16::from_le_bytes(bytes[26..28].try_into().ok()?) & 0x3FFF) as u32;
                let h = (u16::from_le_bytes(bytes[28..30].try_into().ok()?) & 0x3FFF) as u32;
                return (w > 0 && h > 0).then_some((w, h));
            }
            b"VP8L" => {
                let bits = u32::from_le_bytes(bytes[21..25].try_into().ok()?);
                let w = (bits & 0x3FFF) + 1;
                let h = ((bits >> 14) & 0x3FFF) + 1;
                return Some((w, h));
            }
            b"VP8X" => {
                let w = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]) + 1;
                let h = u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]) + 1;
                return Some((w, h));
            }
            _ => {}
        }
    }
    // JPEG: SOI (FF D8) followed by markers until SOF0..SOF15 (excluding DHT/JPG/DAC).
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xFF {
                break;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if matches!(marker, 0xD8 | 0xD9 | 0x01 | 0xD0..=0xD7) {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if len < 2 || i + len > bytes.len() {
                break;
            }
            let is_sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
            if is_sof && len >= 7 {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                return (w > 0 && h > 0).then_some((w, h));
            }
            i += len;
        }
    }
    None
}

/// `.tv-bar` metadata label: `name · W×H` when dimensions are known, else `name`.
pub fn image_bar_label(name: &str, bytes: &[u8]) -> String {
    match image_dimensions(bytes) {
        Some((w, h)) => format!("{name} · {w}×{h}"),
        None => name.to_string(),
    }
}

/// Replace the image tab (`view`, `tab`) with the image file at `path`: one undo step. Asked
/// again once the file is picked, so the tab may have changed since the click: it must still be
/// an image.
pub fn replace_image_tab(
    model: &mut Model,
    view: ViewId,
    tab: usize,
    path: &std::path::Path,
) -> Result<Vec<Call>, String> {
    let v = model
        .views
        .iter()
        .find(|v| v.id == view)
        .ok_or("view not found")?;
    if v.tabs.get(tab).is_none_or(|t| t.kind != ViewKind::Image) {
        return Err("that image tab is gone".into());
    }
    let a = crate::chat::attach::read_file(path)?;
    if a.kind != clerse_protocol::AttachmentKind::Image {
        return Err("pick an image file".into());
    }
    let old = v.tabs.clone();
    let mut tabs = old.clone();
    tabs[tab] = ViewTab {
        kind: ViewKind::Image,
        title: cut(&a.name, 200),
        node_id: None,
        tool_use_id: None,
        path: Some(path.display().to_string()),
        text: None,
        media_type: a.media_type,
        data: Some(a.data),
    };
    Ok(model.act(
        "replace image",
        vec![tabs_call(view, old)],
        vec![tabs_call(view, tabs)],
    ))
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
    if crate::canvas::fit::est_text(title, TYPE_LABEL) <= room {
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
pub fn closest(view: Rect, windows: &[crate::canvas::scene::Win]) -> Option<WinId> {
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

/// One row of a window's Views list (V010 §4): a View of that window in any state.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionRow {
    pub view: ViewId,
    /// Its first tab's title, and how many more it holds ("a.rs +2").
    pub name: String,
    pub state: ViewState,
}

/// The Views list of window `owner` (a chat or a branch; artifact `libFill`), oldest first: the
/// Views made at one of its turns, in whatever state (open, minimised, hidden, closed). A list
/// follows where a View was MADE (`node_id`), not what it is linked to now: a View made from a
/// tool click is unlinked from the start, and closing unlinks the rest. A branch's Views are not
/// its chat's, and a View made from the Add menu (`node_id: None`) is no window's.
pub fn collection(
    model: &Model,
    win_of_node: &HashMap<NodeId, WinId>,
    owner: WinId,
) -> Vec<CollectionRow> {
    model
        .views
        .iter()
        .filter(|v| v.node_id.and_then(|n| win_of_node.get(&n)) == Some(&owner))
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

/// Add an own item to View `id`'s progress tab: control characters are dropped, ends are
/// trimmed, and a blank line does nothing.
pub fn add_item(model: &Model, id: ViewId, text: &str) -> Vec<Call> {
    let t: String = text.chars().filter(|c| !c.is_control()).collect();
    let t = t.trim();
    if t.is_empty() {
        return vec![];
    }
    edit_items(model, id, |v| v.push((t.to_string(), false)))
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

/// The progress tab's title: `progress done/total` across Claude's plan and the user's own
/// items, or plain `progress` when both are empty (artifact `planRender` / `named`).
pub fn progress_title(model: &Model, v: &View, tab: &ViewTab) -> String {
    let Body::Progress { plan, mine } = progress_body(model, v, tab) else {
        return "progress".into();
    };
    let total = plan.len() + mine.len();
    if total == 0 {
        return "progress".into();
    }
    let done = plan
        .iter()
        .filter(|s| s.state == crate::canvas::scene::PlanState::Done)
        .count()
        + mine.iter().filter(|(_, d)| *d).count();
    format!("progress {done}/{total}")
}

/// Whether any drawn View of `node`'s chat holds a Progress tab: while it does, the chat's
/// plan card steps aside (artifact `planPinned`).
pub fn plan_pinned(model: &Model, node: NodeId) -> bool {
    let chat = root(model, node);
    model.views.iter().any(|v| {
        drawn(v)
            && v.node_id.is_some_and(|n| root(model, n) == chat)
            && v.tabs.iter().any(|t| t.kind == ViewKind::Progress)
    })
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

/// A tab's x (artifact `vwCloseTab`): tab `i` leaves View `id`, one undo step that puts it back
/// where it was. A View's only tab closes the View instead (`vwClose`; `u` reopens it).
pub fn close_tab(model: &mut Model, id: ViewId, i: usize) -> Vec<Call> {
    let Some(v) = model.views.iter().find(|v| v.id == id) else {
        return vec![];
    };
    if i >= v.tabs.len() {
        return vec![];
    }
    if v.tabs.len() == 1 {
        return set_state(model, id, ViewState::Closed, "close view");
    }
    let old = v.tabs.clone();
    let mut rest = old.clone();
    rest.remove(i);
    model.act(
        "close tab",
        vec![tabs_call(id, old)],
        vec![tabs_call(id, rest)],
    )
}

/// The tab a View shows after its tab `closed` goes, from `cur` with `left` tabs left (artifact
/// `vwTabOut`): the same tab when an earlier one went, else the same index or the new last.
pub fn shown_after_close(cur: usize, closed: usize, left: usize) -> usize {
    if closed < cur {
        cur - 1
    } else {
        cur.min(left.saturating_sub(1))
    }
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
/// path and title, in the Views the step touches; an image tab keeps the step's), and tabs that joined the View since and are in
/// none of the lists stay, so undoing a tab move puts the tab back without losing what was typed
/// into it. `other_way` is the step's calls the other way round: tabs only they hold (the image
/// a replace put in) belong to the step too, so they are swapped out, not kept as joined.
pub fn rebase_tabs(model: &Model, mut calls: Vec<Call>, other_way: &[Call]) -> Vec<Call> {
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
    let known: Vec<ViewTab> = calls
        .iter()
        .chain(other_way)
        .filter_map(lists)
        .flatten()
        .collect();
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
        // An image tab changes only by a replace, itself a step: the list's picture is the
        // step's own (a replace with the same file has the same key, other bytes).
        for t in tabs.iter_mut().filter(|t| t.kind != ViewKind::Image) {
            if let Some(n) = now(t) {
                *t = n;
            }
        }
        if let Some(v) = model.views.iter().find(|v| v.id == *view_id) {
            let joined = v
                .tabs
                .iter()
                .filter(|t| !known.iter().any(|s| key(s) == key(t)));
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
    let a = crate::chat::attach::read_file(path)?;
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

/// The Add menu's Note row: an empty note in a View of its own at `node` (the live selection;
/// a View with no chat is never drawn). Unlinked, like every View made from the menu.
pub fn note_view(model: &Model, node: Option<NodeId>) -> Result<Vec<Call>, String> {
    empty_note(model, node, None)
}

/// The composer `+` menu's New note: the same empty note, made at `node`, linked to the chat or
/// branch it was made from (owner 2026-12-07: a View made from a chat is linked), so its tabs
/// go with the next message. `head`: that window's head node, which a View's chain links to (as
/// [`toggle_link`]'s), not the selected message.
pub fn linked_note_view(
    model: &Model,
    node: Option<NodeId>,
    head: Option<NodeId>,
) -> Result<Vec<Call>, String> {
    empty_note(model, node, head.or(node))
}

/// An empty note View made at `node`, linked to `linked_id` (`None`: unlinked).
fn empty_note(
    model: &Model,
    node: Option<NodeId>,
    linked_id: Option<NodeId>,
) -> Result<Vec<Call>, String> {
    let project_id = model.project.ok_or("add a project first")?;
    let node = node.ok_or("open a chat first: a View belongs to a chat")?;
    Ok(vec![Call::ViewCreate {
        project_id,
        node_id: Some(node),
        linked_id,
        state: ViewState::Open,
        tabs: vec![ViewTab {
            kind: ViewKind::Note,
            title: "note".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some(String::new()),
            media_type: None,
            data: None,
        }],
    }])
}

/// A note View holding `text`, made from reply `reply` (M23): unlinked, at that reply's node,
/// titled with the text's first line. The reply itself is the caller's to hide.
pub fn reply_note(model: &Model, reply: NodeId, text: &str) -> Result<Vec<Call>, String> {
    let project_id = model.project.ok_or("add a project first")?;
    let title: String = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("note")
        .trim()
        .chars()
        .take(40)
        .collect();
    Ok(vec![Call::ViewCreate {
        project_id,
        node_id: Some(reply),
        linked_id: None,
        state: ViewState::Open,
        tabs: vec![ViewTab {
            kind: ViewKind::Note,
            title,
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some(text.to_string()),
            media_type: None,
            data: None,
        }],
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
mod tests;
