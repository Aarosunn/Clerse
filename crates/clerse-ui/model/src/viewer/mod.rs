use crate::state::IdMap;
use std::collections::HashMap;

use clerse_protocol::{
    AttachmentRef, Call, Card, CardKind, FilePatch, Node, NodeId, NodeStatus, PatchCut, ToolCall,
    ToolOutput, View, ViewId, ViewItem, ViewKind, ViewState,
};

mod bodies;
pub mod copy_folder;
pub mod docked;
pub mod far;
pub mod highlight;
pub mod lines;
mod note;
pub mod on_disk;
pub mod panel;
pub mod place;
mod rights;
pub use bodies::Bodies;
pub use note::{NoteSaves, SAVE_AFTER_MS, apply_note_edits, note_name, note_name_after};

use crate::canvas::changes::CopyChanges;
use crate::canvas::scene::{Body, CodeLang, Rect, Want, WinId, WinKind};
use crate::canvas::section::Drawn;
use crate::canvas::views_window;
use crate::derive::{attach_kind, attachment_window, file_name, is_whole_file, kept_in, str_of};
use crate::state::copy_cards::copy_shown_in;
use crate::state::far_files::{self, FarLine};
use crate::state::root_of;
use crate::state::{FileAt, Model};
use crate::terminal_text::shown;

const VIEW_TAG: u64 = 1 << 60;
const TERMINAL_TAG: u64 = 1 << 61;
const LOW: u64 = u32::MAX as u64;

pub fn view_win(id: ViewId) -> WinId {
    VIEW_TAG | (id as u64 & LOW)
}

pub fn card_win(card: Card) -> WinId {
    match card {
        Card::View(id) => view_win(id),
        Card::Terminal { terminal } => TERMINAL_TAG | (terminal as u64 & LOW),
    }
}

pub fn view_of_win(w: WinId) -> Option<ViewId> {
    (w & !LOW == VIEW_TAG).then_some((w & LOW) as ViewId)
}

pub fn drawn(v: &View) -> bool {
    v.state == ViewState::Open
}

pub fn resting(v: &View) -> bool {
    matches!(v.state, ViewState::Minimised | ViewState::Hidden) && v.place.is_none()
}

pub fn view_tokens(model: &Model, v: &View) -> u64 {
    let item = &v.item;
    if copy_shown_in(item).is_some() {
        return 0;
    }
    if item.kind == ViewKind::Image {
        return if item.data.is_some() || is_not_read_yet(item) {
            400
        } else {
            0
        };
    }
    let tokens = |bytes: usize| (bytes as u64).div_ceil(4) + 12;
    if let Some(t) = model.docked_files.counted(v.id) {
        return if t.is_empty() { 0 } else { tokens(t.len()) };
    }
    let text = (item.text.clone())
        .or_else(|| match tool_of(model, item) {
            Some((n, t)) => n.content.tools[t].result.clone(),
            None => {
                let shown = |c: &&ToolCall| Some(&c.id) == item.tool_use_id.as_ref();
                v.calls.iter().find(shown)?.result.clone()
            }
        })
        .unwrap_or_default();
    if item.kind == ViewKind::Note && text.trim().is_empty() {
        return 0;
    }
    tokens(text.len())
}

pub(crate) fn is_docked(v: &View) -> bool {
    v.linked_id.is_some() && v.state != ViewState::Closed
}

pub(crate) fn is_docked_on(path: &[&Node], v: &View) -> bool {
    let on = |id| (path.iter()).any(|n| n.id == id || n.content.resend_of == Some(id));
    is_docked(v) && v.linked_id.is_some_and(on)
}

pub(crate) fn path_up<'a>(node: impl Fn(NodeId) -> Option<&'a Node>, tip: NodeId) -> Vec<&'a Node> {
    std::iter::successors(node(tip), |n| node(n.parent_id?)).collect()
}

pub fn linked_tokens<'a>(
    model: &'a Model,
    node: impl Fn(NodeId) -> Option<&'a Node>,
    head: NodeId,
    tip: NodeId,
) -> u64 {
    if !model.views.iter().any(is_docked) {
        return 0;
    }
    let path = path_up(&node, tip);
    let window = path.iter().position(|n| n.id == head).unwrap_or(0);
    let cleared = node(head).and_then(|n| n.content.window_session_epoch);
    let said = path.iter().position(|n| n.status != NodeStatus::Draft);
    let session = &path[said.unwrap_or(path.len())..];
    let epoch = session.first().map(|n| n.content.session_epoch);
    let epoch = epoch.max(cleared);
    let of_it = |n: &&&Node| Some(n.content.session_epoch) == epoch;
    let session = &session[..session.iter().take_while(of_it).count()];

    let made_in = |of: &[&Node], id| of.iter().any(|n| n.id == id);
    let copy = |v: &View| {
        let read_at = v.item.node_id.filter(|_| v.item.kind == ViewKind::File);
        let asked = (session.windows(2))
            .take_while(|w| read_at != Some(w[0].id))
            .filter(|w| w[0].status != NodeStatus::Error);
        let mut sent = asked.flat_map(|w| &w[1].content.attachments);
        sent.find(|a| a.view_id == Some(v.id))
    };
    let has = |v: &View| {
        let by = v.item.node_id;
        let progress = v.item.kind == ViewKind::Progress;
        let as_written = || match v.item.kind {
            ViewKind::Figure => copy(v).is_none() && is_as_written(session, v),
            ViewKind::File => match file_text(model, v) {
                Some(text) => copy(v).is_none() && is_as_read(model, v, text),
                None => true,
            },
            _ => true,
        };
        by.is_some_and(|n| made_in(session, n)) && as_written()
            || progress
                && (by.or(v.node_id))
                    .is_some_and(|n| made_in(session, n) || made_in(&path[..=window], n))
            || copy(v).is_some_and(|a| is_copy(model, a, v))
    };
    (model.views.iter())
        .filter(|v| is_docked_on(&path, v) && !has(v))
        .map(|v| view_tokens(model, v))
        .sum()
}

fn is_as_written(session: &[&Node], v: &View) -> bool {
    let reply = session.iter().find(|n| Some(n.id) == v.item.node_id);
    reply.is_some_and(|n| v.item.is_as_written(&n.content))
}

fn file_text<'a>(model: &'a Model, v: &'a View) -> Option<&'a str> {
    let live = model.docked_files.counted(v.id);
    live.map(|t| &**t).or(v.item.text.as_deref())
}

fn read_of<'a>(model: &'a Model, v: &View) -> Option<(NodeId, &'a ToolCall)> {
    let reply = model.message(v.item.node_id?)?;
    let file = Some((ViewKind::File, Some(v.item.path.clone()?)));
    let gave_it = |t: &&ToolCall| !t.is_error && kind_and_path(t) == file;
    let read = reply.content.tools.iter().rev().find(gave_it)?;
    Some((reply.id, read))
}

fn is_as_read(model: &Model, v: &View, text: &str) -> bool {
    let Some((reply, read)) = read_of(model, v) else {
        return false;
    };
    let whole = model.whole_output(reply, &read.id).map(|w| &w.text);
    (whole.or(read.result.as_ref())).is_some_and(|read| is_whole_file(read, text))
}

pub(crate) fn cut_read_of_docked(model: &Model, v: &View) -> Option<(NodeId, String)> {
    if !is_docked(v) || on_disk::live_file(model, v).is_none() {
        return None;
    }
    let (reply, read) = read_of(model, v)?;
    read.has_more.then(|| (reply, read.id.clone()))
}

fn is_copy(model: &Model, a: &AttachmentRef, v: &View) -> bool {
    let title = &v.item.title;
    let named = if title.trim().is_empty() {
        a.name == format!("View {}", v.id)
    } else {
        a.name == *title
    };
    let live = model.docked_files.counted(v.id);
    if live.is_some_and(|live| v.item.text.as_deref() != Some(&**live)) {
        return false;
    }
    let size = match (&v.item.data, &v.item.text) {
        (Some(data), _) if v.item.kind == ViewKind::Image => {
            Some(data.trim_end_matches('=').len() * 3 / 4)
        }
        (_, Some(text)) if !text.is_empty() => Some(text.len()),
        (None, _) => v.item.data_bytes.map(|bytes| bytes as usize),
        _ => None,
    };
    let named = named || v.item.kind == ViewKind::Figure;
    named && size.is_none_or(|s| s as u64 == a.size)
}

pub fn tool_of<'a>(model: &'a Model, item: &ViewItem) -> Option<(&'a Node, usize)> {
    let n = model.message(item.node_id?)?;
    let id = item.tool_use_id.as_deref()?;
    let t = n.content.tools.iter().position(|t| t.id == id)?;
    Some((n, t))
}

fn uses_of<'a>(
    model: &'a Model,
    item: &ViewItem,
    calls: &'a [ToolCall],
) -> Option<Vec<&'a ToolCall>> {
    match tool_of(model, item) {
        Some((n, t)) => {
            let uses = n.content.diff_of(t);
            Some(uses.iter().map(|&i| &n.content.tools[i]).collect())
        }
        None => (!calls.is_empty()).then(|| calls.iter().collect()),
    }
}

pub fn cut_outputs(model: &Model, v: &View) -> Vec<(NodeId, String)> {
    let Some(node) = v.item.node_id else {
        return vec![];
    };
    let cut = |t: &&ToolCall| match v.item.kind {
        ViewKind::File | ViewKind::Output => {
            t.has_more && v.item.tool_use_id.as_ref() == Some(&t.id)
        }
        ViewKind::Diff => t.files.iter().any(rest_is_kept),
        _ => false,
    };
    let uses = uses_of(model, &v.item, &v.calls).unwrap_or_default();
    let cut = uses.into_iter().filter(cut);
    cut.map(|t| (node, t.id.clone())).collect()
}

fn rest_is_kept(f: &FilePatch) -> bool {
    matches!(f.cut, Some(PatchCut::FirstPart { kept: true, .. }))
}

fn whole_of<'a>(
    model: &'a Model,
    item: &ViewItem,
    t: &ToolCall,
) -> Option<&'a std::sync::Arc<ToolOutput>> {
    model.whole_output(item.node_id?, &t.id)
}

pub type Shown = (WinKind, Option<String>, Body);

#[cfg(test)]
pub fn item_window(model: &Model, item: &ViewItem) -> Shown {
    item_window_with(model, item, &[], image_bytes)
}

pub fn view_window(model: &Model, v: &View, cache: &ImageCache) -> Shown {
    let decode = |t: &ViewItem| cache.decode(v.id, t, model.views_rev);
    let mut shown = item_window_with(model, &v.item, &v.calls, decode);
    if let Body::Figure { takes_btw, .. } = &mut shown.2 {
        *takes_btw = model.figure_takes_btw(v);
    }
    shown
}

fn item_window_with(
    model: &Model,
    tab: &ViewItem,
    calls: &[ToolCall],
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
            match uses_of(model, tab, calls) {
                Some(uses) => {
                    let whole = |t: &ToolCall| whole_of(model, tab, t).map(AsRef::as_ref);
                    let w = attachment_window(0, &uses, whole, ZERO);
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
        ViewKind::Diff if copy_shown_in(tab).is_some() => {
            (WinKind::Diff, None, Body::Copy(CopyChanges::NOT_READ))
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
        ViewKind::Image if is_not_read_yet(tab) => (
            WinKind::File,
            None,
            Body::Terminal {
                lines: ["Loading\u{2026}".into()].into(),
                footer: tab.path.clone(),
            },
        ),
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
        ViewKind::Figure => (
            WinKind::Figure,
            None,
            Body::Figure {
                source: tab.text.clone().unwrap_or_default(),
                takes_btw: false,
            },
        ),
        ViewKind::Progress | ViewKind::List => (WinKind::Note, None, Body::Empty),
        _ => text(WinKind::File, None),
    }
}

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
    /// Address and length do not tell a string from another one that later takes the freed place;
    /// `views_rev` does.
    data_addr: usize,
    views_rev: u64,
    data_len: usize,
    data_hash: u64,
    bytes: std::sync::Arc<[u8]>,
}

#[derive(Debug, Default)]
pub struct ImageCache {
    entries: std::cell::RefCell<HashMap<ViewId, CachedImage>>,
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

pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    reader.with_guessed_format().ok()?.into_dimensions().ok()
}

pub fn image_bar_label(name: &str, size: Option<(u32, u32)>) -> String {
    match size {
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

fn kind_and_path(tc: &ToolCall) -> Option<(ViewKind, Option<String>)> {
    let kind = match attach_kind(tc.kind)? {
        WinKind::Diff => ViewKind::Diff,
        WinKind::Terminal => ViewKind::Output,
        _ => ViewKind::File,
    };
    let path = Some(str_of(&tc.input, "file_path")).filter(|p| !p.is_empty());
    Some((kind, path))
}

pub fn item_for_tool(n: &Node, t: usize) -> Option<ViewItem> {
    let tc = n.content.tools.get(t)?;
    let (kind, path) = kind_and_path(tc)?;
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
        versions: vec![],
        data_bytes: None,
    })
}

/// The daemon refuses control characters and a title over 200 characters (PROTOCOL.md,
/// `view.create`).
pub(crate) fn cut(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

pub fn find_tool(model: &Model, node: NodeId, t: usize) -> Option<ViewId> {
    let n = model.message(node)?;
    n.content.tools.get(t)?;
    holder(model, n, &n.content.diff_of(t)).map(|v| v.id)
}

pub fn holder<'a>(model: &'a Model, n: &Node, uses: &[usize]) -> Option<&'a View> {
    let is_its = |item: &ViewItem, tc: &ToolCall| match &item.tool_use_id {
        Some(id) => *id == tc.id,
        None if item.kind != ViewKind::File || item.path.is_none() => false,
        None => kind_and_path(tc) == Some((item.kind, item.path.clone())),
    };
    let made_from = |v: &View| {
        let mut calls = uses.iter().filter_map(|&t| n.content.tools.get(t));
        v.item.node_id == Some(n.id) && calls.any(|tc| is_its(&v.item, tc))
    };
    model.views.iter().rev().find(|v| made_from(v))
}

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
        model.message(node).and_then(|n| item_for_tool(n, t)),
    ) else {
        return vec![];
    };
    vec![create_call(project_id, model.in_chat(node), None, item)]
}

pub(crate) fn create_call(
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
        seen: None,
    }
}

pub fn item_call(view_id: ViewId, item: ViewItem) -> Call {
    Call::ViewUpdate {
        view_id,
        state: None,
        item: Some(item),
        linked_id: None,
        unlink: false,
        place: None,
        tile: false,
        seen: None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CollectionRow {
    pub view: ViewId,
    pub name: String,
    pub state: ViewState,
    pub place: Option<String>,
    pub asleep: bool,
}

impl CollectionRow {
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

pub fn abroad(model: &Model, sections: &[Drawn], v: ViewId, owner: WinId) -> Option<NodeId> {
    let win = owner as NodeId;
    let home = (sections.iter())
        .find(|s| s.layout.root == win || s.open.branches.contains(&win))
        .map(|s| s.layout.root)?;
    let drawn =
        (sections.iter()).find(|s| views_window::of_card(&s.layout, Card::View(v)).is_some());
    let stored = || {
        let chat = kept_in(model.layout.as_ref(), v)?;
        model.closed_roots().contains(&chat).then_some(chat)
    };
    let at = drawn.map(|s| s.layout.root).or_else(stored)?;
    (at != home).then_some(at)
}

pub fn chat_name(model: &Model, chat: NodeId) -> String {
    let node = model.index_of(chat).map(|i| &model.nodes[i]);
    node.map_or_default(crate::derive::branch_name)
}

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
        let here =
            section.is_some_and(|s| views_window::of_card(&s.layout, Card::View(v.id)).is_some());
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
            .find_map(|s| Some((s, views_window::of_card(&s.layout, Card::View(v.id))?)))?;
        views_window::live(w, &s.open).then_some((s, w))
    };
    (model.views.iter().filter(|v| mine(v)))
        .map(|v| {
            let at = window(v).filter(|_| v.state != ViewState::Closed && v.place.is_none());
            let several = |s: &Drawn| {
                let living = |w: &&clerse_protocol::ViewsWindow| {
                    views_window::live(w, &s.open) && views_window::kind(w) == CardKind::View
                };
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

pub fn state_word(s: ViewState) -> &'static str {
    match s {
        ViewState::Open => "open",
        ViewState::Minimised => "minimised",
        ViewState::Hidden => "hidden",
        ViewState::Closed => "closed",
        ViewState::Unknown => "unknown",
    }
}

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

pub fn toggle_item(model: &mut Model, id: ViewId, i: usize) -> Vec<Call> {
    edit_items(model, id, |v| {
        if let Some(x) = v.get_mut(i) {
            x.1 = !x.1;
        }
    })
}

pub fn add_item(model: &mut Model, id: ViewId, text: &str) -> Vec<Call> {
    let t: String = text.chars().filter(|c| !c.is_control()).collect();
    let t = t.trim();
    if t.is_empty() {
        return vec![];
    }
    edit_items(model, id, |v| v.push((t.to_string(), false)))
}

pub fn progress_body(model: &Model, v: &View) -> Body {
    let chat = (v.node_id)
        .filter(|_| v.item.node_id.is_none())
        .and_then(|n| model.root_of(n));
    let plan = match chat {
        _ if v.item.kind != ViewKind::Progress => None,
        Some(chat) => (model.newest_reply_in_chat(chat)).and_then(|newest| model.plan_at(newest)),
        None => Some(v.plan.as_slice()),
    };
    Body::Progress {
        plan: plan.map_or_default(crate::derive::plan_steps),
        mine: own_items(v.item.text.as_deref().unwrap_or("")),
    }
}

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

fn progress_cards_of_chat(model: &Model, node: NodeId) -> impl Iterator<Item = &View> {
    let chat = root_of(model, node);
    model.views.iter().filter(move |v| {
        v.item.kind == ViewKind::Progress
            && v.item.node_id.is_none()
            && v.node_id.is_some_and(|n| root_of(model, n) == chat)
    })
}

pub fn plan_pinned(model: &Model, node: NodeId) -> bool {
    progress_cards_of_chat(model, node)
        .any(|v| matches!(v.state, ViewState::Open | ViewState::Minimised))
}

pub fn open_progress(model: &Model, node: NodeId) -> (Vec<Call>, Option<ViewId>) {
    if let Some(v) = progress_cards_of_chat(model, node).next() {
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
        versions: vec![],
        data_bytes: None,
    };
    (vec![create_call(project_id, node, None, item)], None)
}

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
        seen: None,
    };
    // The daemon sends every linked View along, whatever its state (PROTOCOL.md, "Linked Views").
    let linked = v.linked_id.filter(|_| to == ViewState::Closed);
    Some((
        call(v.state, linked, false),
        call(to, None, linked.is_some()),
    ))
}

pub fn set_state(model: &mut Model, id: ViewId, to: ViewState, label: &str) -> Vec<Call> {
    match state_step(model, id, to) {
        Some((undo, redo)) => model.act(label, vec![undo], vec![redo]),
        None => vec![],
    }
}

pub fn file_item(path: &std::path::Path) -> Result<ViewItem, String> {
    let a = crate::chat::attach::read_file(path)?;
    Ok(item_of_file(a, Some(path.display().to_string())))
}

/// A file the user picked or dropped on a card. The card of a far canvas does not name it: there
/// its path is that of another file or of none.
pub fn picked_item(path: &std::path::Path, is_far: bool) -> Result<ViewItem, String> {
    let mut item = file_item(path)?;
    if is_far {
        item.path = None;
        let size = item.data.as_ref().map_or(0, |data| data.len() / 4 * 3);
        if size > far_files::LARGEST as usize {
            return Err(too_large_for_a_far_card(&item.title));
        }
    }
    Ok(item)
}

fn too_large_for_a_far_card(name: &str) -> String {
    let kb = far_files::LARGEST / 1024;
    format!("{name} is over {kb} KB: a card on another machine takes no larger picture yet")
}

fn item_of_file(a: clerse_protocol::AttachmentInput, path: Option<String>) -> ViewItem {
    let mut item = ViewItem {
        kind: ViewKind::File,
        title: cut(&a.name, 200),
        node_id: None,
        tool_use_id: None,
        path,
        text: None,
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    if a.kind == clerse_protocol::AttachmentKind::Image {
        item.kind = ViewKind::Image;
        item.media_type = a.media_type;
        item.data = Some(a.data);
    } else {
        item.text = Some(a.data);
    }
    item
}

pub struct PinRead {
    file: FileAt,
    closed: Option<View>,
}

pub enum Pin {
    Read(Vec<PinRead>),
    Done(Vec<Call>),
}

pub fn plan_pin(model: &mut Model, paths: &[String], here: impl Fn(&View) -> bool) -> Pin {
    let Some(project) = model.project else {
        return Pin::Done(vec![]);
    };
    let mut pinned = vec![];
    let mut reads = vec![];
    let mut is_elsewhere = false;
    for path in paths {
        let is_file = |v: &&View| {
            matches!(v.item.kind, ViewKind::File | ViewKind::Image)
                && v.item.node_id.is_none()
                && v.item.path.as_ref() == Some(path)
        };
        let held = (model.views.iter())
            .filter(|v| is_file(v) && here(v))
            .max_by_key(|v| v.state != ViewState::Closed);
        match held {
            Some(v) if v.state != ViewState::Closed => {
                if !pinned.contains(&v.id) {
                    pinned.push(v.id);
                }
            }
            closed => match model.named_by_a_tool(project, path) {
                Ok(file) => reads.push(PinRead {
                    file,
                    closed: closed.cloned(),
                }),
                Err(_) => is_elsewhere = true,
            },
        }
    }
    if !reads.is_empty() {
        return Pin::Read(reads);
    }
    if is_elsewhere && pinned.is_empty() {
        model.set_error(model.file_is_elsewhere());
        return Pin::Done(vec![]);
    }
    let steps = pinned
        .iter()
        .filter_map(|&id| state_step(model, id, ViewState::Closed));
    let (undo, redo): (Vec<Call>, Vec<Call>) = steps.unzip();
    match redo.is_empty() {
        true => Pin::Done(vec![]),
        false => Pin::Done(model.act("close pinned files", undo, redo)),
    }
}

pub async fn read_pin(line: &FarLine, reads: Vec<PinRead>) -> Result<(PinRead, ViewItem), String> {
    let mut failed = String::new();
    for read in reads {
        let item = match &read.file {
            FileAt::Here(path) => file_item(path),
            FileAt::Far(file) => far::file_item(line, file).await,
        };
        match item {
            Ok(item) => return Ok((read, item)),
            Err(e) => failed = e,
        }
    }
    Err(failed)
}

pub fn pinned_read(
    model: &mut Model,
    project_id: clerse_protocol::ProjectId,
    node: NodeId,
    read: Result<(PinRead, ViewItem), String>,
) -> (Vec<Call>, Option<ViewId>) {
    let (read, mut item) = match read {
        Ok(read) => read,
        Err(e) => {
            model.set_error(e);
            return (vec![], None);
        }
    };
    let Some(v) = read.closed else {
        return (vec![create_call(project_id, node, None, item)], None);
    };
    item.title = v.item.title.clone();
    let mut call = item_call(v.id, item);
    if let Call::ViewUpdate { state, .. } = &mut call {
        *state = Some(ViewState::Open);
    }
    (vec![call], Some(v.id))
}

/// A picture that the daemon of another machine left out (`picture.read`).
pub(crate) fn is_not_read_yet(item: &ViewItem) -> bool {
    item.data.is_none() && item.data_bytes.is_some()
}

fn takes_file(v: &View) -> bool {
    v.item.kind == ViewKind::Image
        || (v.item.kind == ViewKind::File && v.item.text.is_none() && v.item.tool_use_id.is_none())
}

pub fn card_takes_file(model: &Model, view: ViewId) -> Result<(), String> {
    let v = (model.views.iter())
        .find(|v| v.id == view)
        .ok_or("that View is gone")?;
    if is_not_read_yet(&v.item) {
        return Err("the picture of that card is still loading".into());
    }
    match takes_file(v) {
        true => Ok(()),
        false => Err("that card holds something else".into()),
    }
}

pub fn fill_card_with(model: &mut Model, view: ViewId, new: ViewItem) -> Result<Vec<Call>, String> {
    card_takes_file(model, view)?;
    let v = (model.views.iter()).find(|v| v.id == view);
    let old = v.ok_or("that View is gone")?.item.clone();
    if old.kind == ViewKind::Image && new.kind != ViewKind::Image {
        return Err("pick an image file".into());
    }
    Ok(model.act(
        "fill card",
        vec![item_call(view, old)],
        vec![item_call(view, new)],
    ))
}

pub fn dropped_on_card(
    model: &mut Model,
    view: ViewId,
    paths: &[std::path::PathBuf],
    first: Result<ViewItem, String>,
) -> Result<Vec<Call>, String> {
    let calls = fill_card_with(model, view, first?)?;
    if let [path, _, ..] = paths
        && !calls.is_empty()
    {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = crate::derive::plain_line(&name.to_string_lossy());
        model.set_error(format!("a card holds one file: only {name} was taken"));
    }
    Ok(calls)
}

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
        versions: vec![],
        data_bytes: None,
    };
    Ok(vec![create_call(project_id, node, Some(chat), item)])
}

#[cfg(any(test, feature = "test-support"))]
pub fn note_view(model: &Model, node: Option<NodeId>) -> Result<Vec<Call>, String> {
    empty_note(model, node, None)
}

pub fn linked_note_view(
    model: &Model,
    node: Option<NodeId>,
    head: Option<NodeId>,
) -> Result<Vec<Call>, String> {
    empty_note(model, node, head.or(node))
}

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
        versions: vec![],
        data_bytes: None,
    };
    Ok(vec![create_call(project_id, node, linked_id, item)])
}

pub fn note_title(text: &str) -> String {
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("note")
        .trim()
        .chars()
        .take(40)
        .collect()
}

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
        versions: vec![],
        data_bytes: None,
    };
    Ok(vec![create_call(project_id, reply, None, item)])
}

#[cfg(test)]
mod tests;
