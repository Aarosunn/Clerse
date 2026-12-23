//! Views: the daemon's `View`s drawn as cards, and the calls the View actions
//! send. Pure: no gpui. A View holds one item; the daemon stores it with its state and link,
//! and the canvas layout stores where the card sits (`placement`). Answers and `view_updated`
//! events update `Model::views`, so nothing here changes local state optimistically.

use crate::state::IdMap;
use std::collections::HashMap;

use clerse_protocol::{Call, Node, NodeId, ToolCall, View, ViewId, ViewItem, ViewKind, ViewState};

mod bodies;
pub mod highlight;
mod note;
pub mod panel;
pub mod place;
pub use bodies::Bodies;
pub use note::{
    NOTE_NAME_MAX, NoteSaves, SAVE_AFTER_MS, apply_note_edits, note_name, note_name_after,
    note_text_call,
};

use crate::btw::root_of;
use crate::canvas::scene::{Body, CodeLang, Rect, Want, WinId, WinKind};
use crate::canvas::section::Drawn;
use crate::canvas::views_window;
use crate::derive::{attach_kind, attachment_window, file_name, kept_in, str_of};
use crate::state::Model;
use crate::terminal_text::shown;

/// Window ids of Views carry this bit (thread windows are node ids; pinned files use bit 61).
const VIEW_TAG: u64 = 1 << 60;
const LOW: u64 = u32::MAX as u64;

/// The window of View `id`.
pub fn view_win(id: ViewId) -> WinId {
    VIEW_TAG | (id as u64 & LOW)
}

/// The View a window id shows (not a tab id).
pub fn view_of_win(w: WinId) -> Option<ViewId> {
    (w & !LOW == VIEW_TAG).then_some((w & LOW) as ViewId)
}

/// Whether a View has a card: an open one. A minimised card has left; the Views list brings it
/// back.
pub fn drawn(v: &View) -> bool {
    v.state == ViewState::Open
}

/// Whether a View is a card that rests in its Views window: minimised or hidden, not loose.
pub fn resting(v: &View) -> bool {
    matches!(v.state, ViewState::Minimised | ViewState::Hidden) && v.place.is_none()
}

/// About how many tokens View `v` adds to its linked chat's next turn (UX `vwTokens`): its text
/// over 4 plus 12 for the header; an image about 400; an empty note nothing.
pub fn view_tokens(model: &Model, v: &View) -> u64 {
    let item = &v.item;
    if item.kind == ViewKind::Image {
        return if item.data.is_some() { 400 } else { 0 };
    }
    let text = (item.text.clone())
        .or_else(|| match tool_of(model, item) {
            Some((n, t)) => n.content.tools[t].result.clone(),
            None => v.call.as_ref()?.result.clone(),
        })
        .unwrap_or_default();
    if item.kind == ViewKind::Note && text.trim().is_empty() {
        return 0;
    }
    (text.len() as u64).div_ceil(4) + 12
}

/// The Views linked to chat `chat` that are still around, with their token estimates (the
/// context popup's "View (linked)" row).
pub fn linked_tokens(model: &Model, chat: NodeId) -> Vec<(String, u64)> {
    (model.views.iter())
        .filter(|v| v.linked_id == Some(chat) && v.state != ViewState::Closed)
        .map(|v| (v.item.title.clone(), view_tokens(model, v)))
        .filter(|(_, t)| *t > 0)
        .collect()
}

/// The tool call an item refers to: its node and the tool's index in `content.tools`.
pub fn tool_of<'a>(model: &'a Model, item: &ViewItem) -> Option<(&'a Node, usize)> {
    let n = &model.nodes[model.index_of(item.node_id?)?];
    let id = item.tool_use_id.as_deref()?;
    let t = n.content.tools.iter().position(|t| t.id == id)?;
    Some((n, t))
}

/// The tool calls an item shows: the one it refers to, with the other edits its diff takes in.
/// `call` stands for it once its message is gone (`View::call`); with neither, `None`.
fn uses_of<'a>(
    model: &'a Model,
    item: &ViewItem,
    call: Option<&'a ToolCall>,
) -> Option<Vec<&'a ToolCall>> {
    match tool_of(model, item) {
        Some((n, t)) => {
            let uses = n.content.diff_of(t);
            Some(uses.iter().map(|&i| &n.content.tools[i]).collect())
        }
        None => call.map(|c| vec![c]),
    }
}

/// What a card shows: the window kind, a meta word ("+3 −1") and the body.
pub type Shown = (WinKind, Option<String>, Body);

/// What an item shows on a card.
#[cfg(test)]
pub fn item_window(model: &Model, item: &ViewItem) -> Shown {
    item_window_with(model, item, None, image_bytes)
}

/// `item_window` of View `v`, also of one whose branch is deleted (`View::call`). Caches decoded
/// image bytes by View and content fingerprint so `derive()` does not base64-decode on every tick
/// or streaming chunk.
pub fn view_window(model: &Model, v: &View, cache: &ImageCache) -> Shown {
    let decode = |t: &ViewItem| cache.decode(v.id, t, model.views_rev);
    item_window_with(model, &v.item, v.call.as_ref(), decode)
}

fn item_window_with(
    model: &Model,
    tab: &ViewItem,
    call: Option<&ToolCall>,
    decode: impl FnOnce(&ViewItem) -> Option<(String, std::sync::Arc<[u8]>)>,
) -> Shown {
    let lines = |s: &str| {
        shown(s)
            .lines()
            .map(str::to_string)
            .collect::<std::sync::Arc<[_]>>()
    };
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
            match uses_of(model, tab, call) {
                Some(uses) => {
                    let w = attachment_window(0, &uses, ZERO);
                    (w.kind, w.meta, w.body)
                }
                None => (
                    WinKind::File,
                    None,
                    Body::Terminal {
                        lines: ["gone: the message that made it was deleted".into()].into(),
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
        ViewKind::File => match &tab.text {
            Some(t) => (
                WinKind::File,
                None,
                Body::Code {
                    lang: CodeLang::of_path(tab.path.as_deref().unwrap_or(&tab.title)),
                    lines: lines(t),
                    first: 1,
                    footer: None,
                },
            ),
            None => (WinKind::File, None, Body::Blank { want: Want::File }),
        },
        ViewKind::Image if tab.data.is_none() => {
            (WinKind::File, None, Body::Blank { want: Want::Image })
        }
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
                    lines: ["image could not be read".into()].into(),
                    footer: tab.path.clone(),
                },
            ),
        },
        ViewKind::Progress | ViewKind::List => (WinKind::Note, None, Body::Empty),
        _ => text(WinKind::File, None),
    }
}

/// An image item's type and decoded bytes; `None` when it holds none or they are not base64.
fn image_bytes(tab: &ViewItem) -> Option<(String, std::sync::Arc<[u8]>)> {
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

/// Decoded image bytes cached by View and content fingerprint so `derive()` decodes
/// each image once and `Arc::ptr_eq` survives window state changes (select, drag, resize, hover).
#[derive(Debug, Default)]
pub struct ImageCache {
    entries: std::cell::RefCell<HashMap<ViewId, CachedImage>>,
    /// The keys looked up since the last [`sweep`](Self::sweep).
    visited: std::cell::RefCell<std::collections::HashSet<ViewId>>,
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
        key: ViewId,
        tab: &ViewItem,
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

    /// Drop the entries nothing looked up since the last sweep (deleted or closed Views, another project's Views): a derive calls this once it has looked up every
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

const ZERO: Rect = Rect {
    x: 0.,
    y: 0.,
    w: 0.,
    h: 0.,
};

/// The item for tool `t` of `n` (an edit, a command, a read), referenced, not copied.
pub fn item_for_tool(n: &Node, t: usize) -> Option<ViewItem> {
    let tc = n.content.tools.get(t)?;
    let kind = match attach_kind(tc.kind)? {
        WinKind::Diff => ViewKind::Diff,
        WinKind::Terminal => ViewKind::Output,
        _ => ViewKind::File,
    };
    let path = Some(str_of(&tc.input, "file_path")).filter(|p| !p.is_empty());
    let title = match kind {
        ViewKind::Output => shown(&str_of(&tc.input, "command")).into_owned(),
        _ => file_name(path.as_deref().unwrap_or(&tc.name)),
    };
    Some(ViewItem {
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

/// At most `max` characters, no control characters (the daemon refuses longer titles).
fn cut(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// The View showing tool `t` of node `node`, if one does: made from it, or from another edit of
/// the same diff.
pub fn find_tool(model: &Model, node: NodeId, t: usize) -> Option<ViewId> {
    let n = &model.nodes[model.index_of(node)?];
    n.content.tools.get(t)?;
    holder(model, n, &n.content.diff_of(t)).map(|v| v.id)
}

/// The View made from one of tool uses `uses` of node `n` (the newest).
pub fn holder<'a>(model: &'a Model, n: &Node, uses: &[usize]) -> Option<&'a View> {
    let made_from = |v: &View| {
        let id = v.item.tool_use_id.as_ref();
        let mut ids = uses.iter().filter_map(|&t| n.content.tools.get(t));
        v.item.node_id == Some(n.id) && ids.any(|t| Some(&t.id) == id)
    };
    model.views.iter().rev().find(|v| made_from(v))
}

/// A click on a tool line: its content opens as a card. The View that holds it
/// opens again if it was not open; else the daemon is asked for one (which hands back the
/// file's View, showing this edit, when there is one).
pub fn open_tool(model: &Model, node: NodeId, t: usize) -> Vec<Call> {
    if let Some(id) = find_tool(model, node, t) {
        let open = model
            .views
            .iter()
            .any(|v| v.id == id && v.state == ViewState::Open);
        return if open {
            vec![]
        } else {
            vec![state_call(id, ViewState::Open)]
        };
    }
    let (Some(project_id), Some(item)) = (
        model.project,
        model
            .index_of(node)
            .and_then(|i| item_for_tool(&model.nodes[i], t)),
    ) else {
        return vec![];
    };
    vec![create_call(project_id, node, None, item)]
}

fn create_call(
    project_id: clerse_protocol::ProjectId,
    node: NodeId,
    linked_id: Option<NodeId>,
    item: ViewItem,
) -> Call {
    Call::ViewCreate {
        project_id,
        node_id: Some(node),
        linked_id,
        state: ViewState::Open,
        item,
    }
}

pub fn state_call(view_id: ViewId, state: ViewState) -> Call {
    Call::ViewUpdate {
        view_id,
        state: Some(state),
        item: None,
        linked_id: None,
        unlink: false,
        place: None,
        tile: false,
    }
}

pub(crate) fn item_call(view_id: ViewId, item: ViewItem) -> Call {
    Call::ViewUpdate {
        view_id,
        state: None,
        item: Some(item),
        linked_id: None,
        unlink: false,
        place: None,
        tile: false,
    }
}

/// One row of a window's Views list: a View of that window in any state.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionRow {
    pub view: ViewId,
    /// Its item's title.
    pub name: String,
    pub state: ViewState,
    /// The chat whose section it stands in, when that is another one; else the Views window it is
    /// in, when its section has several.
    pub place: Option<String>,
    /// That window is minimised.
    pub asleep: bool,
}

impl CollectionRow {
    /// The row's second column: "Views 2 · open" (`libFill`).
    pub fn says(&self) -> String {
        let state = match self.asleep {
            true if self.state != ViewState::Closed => ViewState::Minimised,
            _ => self.state,
        };
        match &self.place {
            Some(w) => format!("{w} \u{b7} {}", state_word(state)),
            None => state_word(state).into(),
        }
    }
}

/// The chat in whose section View `v` stands, when that is not the section window `owner` is in:
/// one on the canvas, or a closed one.
pub fn abroad(model: &Model, sections: &[Drawn], v: ViewId, owner: WinId) -> Option<NodeId> {
    let win = owner as NodeId;
    let home = (sections.iter())
        .find(|s| s.layout.root == win || s.open.branches.contains(&win))
        .map(|s| s.layout.root)?;
    let drawn = (sections.iter()).find(|s| views_window::of_card(&s.layout, v).is_some());
    let stored = || {
        let chat = kept_in(model.layout.as_ref(), v)?;
        model.closed_roots().contains(&chat).then_some(chat)
    };
    let at = drawn.map(|s| s.layout.root).or_else(stored)?;
    (at != home).then_some(at)
}

/// The name of chat `chat` for a card that stands in its section.
pub fn chat_name(model: &Model, chat: NodeId) -> String {
    let node = model.index_of(chat).map(|i| &model.nodes[i]);
    node.map(crate::derive::branch_name).unwrap_or_default()
}

/// The Views list of window `owner` (artifact `vwList`), oldest first, in whatever state (open,
/// minimised, hidden, closed). A branch's has the Views made at one of its turns; its chat's has
/// those made in the chat and all that stand in its section: the branches' (those `/clear` cut
/// loose as well), another chat's, and those whose branch was deleted. A list follows where a View
/// was MADE (`node_id`), not what it is linked to now: a View made from a tool click is unlinked
/// from the start, and closing unlinks the rest. One made with no message (`node_id: None`) is no
/// window's.
pub fn collection(
    model: &Model,
    win_of_node: &IdMap<NodeId, WinId>,
    sections: &[Drawn],
    owner: WinId,
) -> Vec<CollectionRow> {
    let section = sections.iter().find(|s| s.layout.root as WinId == owner);
    let mine = |v: &View| {
        let Some(node) = v.node_id else {
            return false;
        };
        let here = section.is_some_and(|s| views_window::of_card(&s.layout, v.id).is_some());
        let made = |win: &WinId| {
            let root = model.root_of(node);
            let chat = root.and_then(|r| win_of_node.get(&r));
            let branch = |s: &Drawn| root.is_some_and(|r| s.open.branches.contains(&r));
            *win == owner || chat == Some(&owner) || section.is_some_and(branch)
        };
        here || win_of_node.get(&node).is_some_and(made)
    };
    let window = |v: &View| {
        let (s, w) = sections
            .iter()
            .find_map(|s| Some((s, views_window::of_card(&s.layout, v.id)?)))?;
        views_window::live(w, &s.open).then_some((s, w))
    };
    (model.views.iter().filter(|v| mine(v)))
        .map(|v| {
            let at = window(v).filter(|_| v.state != ViewState::Closed && v.place.is_none());
            let several = |s: &Drawn| {
                let living = |w: &&clerse_protocol::ViewsWindow| views_window::live(w, &s.open);
                s.layout.windows.iter().filter(living).count() > 1
            };
            let window = || (at.filter(|(s, _)| several(s))).map(|(_, w)| views_window::name(w));
            let other = abroad(model, sections, v.id, owner).map(|c| chat_name(model, c));
            CollectionRow {
                view: v.id,
                name: v.item.title.clone(),
                state: v.state,
                place: other.or_else(window),
                asleep: at.is_some_and(|(_, w)| w.minimised),
            }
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

/// The steps of `ours` and those that only `theirs` has; one is done if it is in either.
pub(crate) fn steps_of_both(ours: &str, theirs: &str) -> String {
    let mut all = own_items(ours);
    let mut open: Vec<usize> = (0..all.len()).collect();
    for (step, done) in own_items(theirs) {
        match open.iter().position(|&i| all[i].0 == step) {
            Some(at) => all[open.remove(at)].1 |= done,
            None => all.push((step, done)),
        }
    }
    items_text(&all)
}

/// The progress or list card `id` with its own steps changed by `f`, as one `view.update`. The
/// card shows it at once.
fn edit_items(
    model: &mut Model,
    id: ViewId,
    f: impl FnOnce(&mut Vec<(String, bool)>),
) -> Vec<Call> {
    let Some(v) = model.views.iter().find(|v| v.id == id) else {
        return vec![];
    };
    if !matches!(v.item.kind, ViewKind::Progress | ViewKind::List) {
        return vec![];
    }
    let mut item = v.item.clone();
    let mut items = own_items(item.text.as_deref().unwrap_or(""));
    f(&mut items);
    let text = items_text(&items);
    model.saving(id, &text);
    item.text = Some(text);
    if let Some(v) = model.views.iter_mut().find(|v| v.id == id) {
        v.item = item.clone();
    }
    vec![item_call(id, item)]
}

/// Tick or untick own item `i` of View `id`.
pub fn toggle_item(model: &mut Model, id: ViewId, i: usize) -> Vec<Call> {
    edit_items(model, id, |v| {
        if let Some(x) = v.get_mut(i) {
            x.1 = !x.1;
        }
    })
}

/// Add an own item to View `id`: control characters are dropped, ends are
/// trimmed, and a blank line does nothing.
pub fn add_item(model: &mut Model, id: ViewId, text: &str) -> Vec<Call> {
    let t: String = text.chars().filter(|c| !c.is_control()).collect();
    let t = t.trim();
    if t.is_empty() {
        return vec![];
    }
    edit_items(model, id, |v| v.push((t.to_string(), false)))
}

/// A progress or list card's body: the plan at the chat's newest node (progress only) and the
/// user's own steps.
pub fn progress_body(model: &Model, v: &View) -> Body {
    // Was a root walk per node per derive: O(nodes x depth x nodes) on long chats.
    let tip = v
        .node_id
        .filter(|_| v.item.kind == ViewKind::Progress)
        .and_then(|n| model.chat_newest(root_of(model, n)));
    Body::Progress {
        plan: tip
            .and_then(|t| model.plan_at(t))
            .map(crate::derive::plan_steps)
            .unwrap_or_default(),
        mine: own_items(v.item.text.as_deref().unwrap_or("")),
    }
}

/// A progress or list card's title: `progress done/total` across Claude's plan and the user's own
/// items, or plain `progress` when both are empty (artifact `planRender` / `named`).
pub fn progress_title(model: &Model, v: &View) -> String {
    let Body::Progress { plan, mine } = progress_body(model, v) else {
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

/// Whether an open or minimised progress card belongs to `node`'s chat: while one does, the
/// chat's plan card steps aside (artifact `planPinned`).
pub fn plan_pinned(model: &Model, node: NodeId) -> bool {
    let chat = root_of(model, node);
    model.views.iter().any(|v| {
        matches!(v.state, ViewState::Open | ViewState::Minimised)
            && v.item.kind == ViewKind::Progress
            && v.node_id.is_some_and(|n| root_of(model, n) == chat)
    })
}

/// The chat's ONE progress card: shown again when a View holds it, else a new View made at
/// `node`. The View is known at once only when it exists.
pub fn open_progress(model: &Model, node: NodeId) -> (Vec<Call>, Option<ViewId>) {
    let chat = root_of(model, node);
    let has = model.views.iter().find(|v| {
        v.item.kind == ViewKind::Progress && v.node_id.is_some_and(|n| root_of(model, n) == chat)
    });
    if let Some(v) = has {
        let calls = match v.state {
            ViewState::Open => vec![],
            _ => vec![state_call(v.id, ViewState::Open)],
        };
        return (calls, Some(v.id));
    }
    let Some(project_id) = model.project else {
        return (vec![], None);
    };
    let item = ViewItem {
        kind: ViewKind::Progress,
        title: "progress".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(String::new()),
        media_type: None,
        data: None,
    };
    (vec![create_call(project_id, node, None, item)], None)
}

/// The calls that take View `id` to state `to`, and back: (undo, redo); `None` when it is there.
pub fn state_step(model: &Model, id: ViewId, to: ViewState) -> Option<(Call, Call)> {
    let v = model.views.iter().find(|v| v.id == id)?;
    if v.state == to {
        return None;
    }
    let call = |state, linked_id, unlink| Call::ViewUpdate {
        view_id: id,
        state: Some(state),
        item: None,
        linked_id,
        unlink,
        place: None,
        tile: false,
    };
    // Closed = unlinked: the daemon sends every linked View as context whatever its state, and
    // nothing on the canvas would show the link. The undo links it again.
    let linked = v.linked_id.filter(|_| to == ViewState::Closed);
    Some((
        call(v.state, linked, false),
        call(to, None, linked.is_some()),
    ))
}

/// Set a View's state as an undoable step (close from its x, open from the collection panel).
pub fn set_state(model: &mut Model, id: ViewId, to: ViewState, label: &str) -> Vec<Call> {
    match state_step(model, id, to) {
        Some((undo, redo)) => model.act(label, vec![undo], vec![redo]),
        None => vec![],
    }
}

/// The item a picked or dropped file makes: an image holds its bytes, any other file its text.
/// The client reads it (the daemon never opens a user path), with the attachment limits.
fn file_item(path: &std::path::Path) -> Result<ViewItem, String> {
    let a = crate::chat::attach::read_file(path)?;
    let mut item = ViewItem {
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
        item.kind = ViewKind::Image;
        item.media_type = a.media_type;
        item.data = Some(a.data);
    } else {
        item.text = Some(a.data);
    }
    Ok(item)
}

/// Whether card `v` is one a file can be put in: an image card, or a file card with no content.
fn takes_file(v: &View) -> bool {
    v.item.kind == ViewKind::Image
        || (v.item.kind == ViewKind::File && v.item.text.is_none() && v.item.tool_use_id.is_none())
}

/// Put the file at `path` in card `view` (an empty card's Choose, a file dropped on it, an image
/// card's drop): one undo step. An image card only takes an image; an empty file card takes
/// anything and becomes an image or a file card.
pub fn fill_card(
    model: &mut Model,
    view: ViewId,
    path: &std::path::Path,
) -> Result<Vec<Call>, String> {
    let v = model
        .views
        .iter()
        .find(|v| v.id == view)
        .ok_or("that View is gone")?;
    if !takes_file(v) {
        return Err("that card holds something else".into());
    }
    let new = file_item(path)?;
    if v.item.kind == ViewKind::Image && new.kind != ViewKind::Image {
        return Err("pick an image file".into());
    }
    let old = v.item.clone();
    Ok(model.act(
        "fill card",
        vec![item_call(view, old)],
        vec![item_call(view, new)],
    ))
}

/// A row of a Views window's + menu (`kind`: "Note", "Image" or "File"): an empty View made at
/// chat `chat`'s newest turn, linked to the chat (a View made from a chat is linked: owner
/// 2026-12-07), so it tiles into the chat's Views window.
pub fn window_view(model: &Model, chat: NodeId, kind: &str) -> Result<Vec<Call>, String> {
    let project_id = model.project.ok_or("add a project first")?;
    let node = model.chat_newest(chat).unwrap_or(chat);
    let (kind, text) = match kind {
        "Note" => (ViewKind::Note, Some(String::new())),
        "Image" => (ViewKind::Image, None),
        "File" => (ViewKind::File, None),
        _ => return Err(format!("no View of kind {kind}")),
    };
    let title = match kind {
        ViewKind::Note => "note",
        ViewKind::Image => "image",
        _ => "file",
    };
    let item = ViewItem {
        kind,
        title: title.into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text,
        media_type: None,
        data: None,
    };
    Ok(vec![create_call(project_id, node, Some(chat), item)])
}

/// The Add menu's Note row: an empty note in a View of its own at `node` (the live selection;
/// a View with no chat is never drawn). Unlinked, like every View made from the menu.
#[cfg(test)]
pub fn note_view(model: &Model, node: Option<NodeId>) -> Result<Vec<Call>, String> {
    empty_note(model, node, None)
}

/// The composer `+` menu's New note: the same empty note, made at `node`, linked to the chat or
/// branch it was made from (owner 2026-12-07: a View made from a chat is linked), so it goes
/// with the next message. `head`: that window's head node, which a View's chain links to (as
/// a chain's), not the selected message.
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
    let item = ViewItem {
        kind: ViewKind::Note,
        title: "note".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(String::new()),
        media_type: None,
        data: None,
    };
    Ok(vec![create_call(project_id, node, linked_id, item)])
}

/// The name of a note made from `text`: its first line.
pub fn note_title(text: &str) -> String {
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("note")
        .trim()
        .chars()
        .take(40)
        .collect()
}

/// A note View holding `text`, made from reply `reply` (M23): unlinked, at that reply's node,
/// titled with the text's first line. The reply itself is the caller's to hide.
pub fn reply_note(model: &Model, reply: NodeId, text: &str) -> Result<Vec<Call>, String> {
    let project_id = model.project.ok_or("add a project first")?;
    let item = ViewItem {
        kind: ViewKind::Note,
        title: note_title(text),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(text.to_string()),
        media_type: None,
        data: None,
    };
    Ok(vec![create_call(project_id, reply, None, item)])
}

#[cfg(test)]
mod tests;
