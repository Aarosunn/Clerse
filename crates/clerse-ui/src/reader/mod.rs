//! What the Reader view shows (reading-1, reading-2). Pure data, no gpui; coordinates are CSS px
//! of the 1600x1000 screen, measured from the mockups. Reuses `scene` types where they fit.
//!
//! Live (V010-SPEC 8, read mode): the selected chat's replies in the centre; left the btw items
//! and note Views, right its branches and the other Views, each next to the reply it belongs to.
//! Views and branches are the canvas's own windows (`SideBody::Window`), so they look and
//! behave as outside. Reading a branch is selecting it: its turns fill the centre under a
//! "from turn N of <parent>" header (`ThreadPane::from`).

use std::collections::HashMap;

use clerse_protocol::NodeId;

use crate::derive::{UiState, derive};
use crate::scene::{
    Body, Composer, Crumb, Dot, Item, Rect, StackId, TabStatus, Win, WinId, WinKind,
};
use crate::state::Model;

/// Gap between stacked side items (measured: 16 px in both mockups).
pub const SIDE_GAP: f32 = 16.0;

/// Which view the rail switch shows as active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailView {
    Canvas,
    Reader,
}

/// Kind of a side item and of a margin icon. (`scene::WinKind` has no Btw.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideKind {
    /// "btw" side chat.
    Btw,
    /// A daemon View (V010 §4), drawn as its canvas window.
    View,
    /// A branch off a reply of this thread, drawn as its small canvas window.
    Branch,
}

/// Small icon in the message margin. `open` = drawn lit: its side item is the open one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarginIcon {
    pub kind: SideKind,
    pub open: bool,
    /// Centre y of the icon, screen px (x is `ThreadPane::margin_x`).
    pub y: f32,
}

/// One message in the centre column.
#[derive(Debug, Clone, PartialEq)]
pub struct ReaderItem {
    /// `Item::Assistant::attachments` stays empty; the icons live in `icons`.
    pub item: Item,
    /// The node this message belongs to (live). Keys UI state that must survive index shifts.
    pub node: Option<clerse_protocol::NodeId>,
    /// Measured text/bubble rect; its `y` is the anchor side items line up with.
    pub rect: Rect,
    pub icons: Vec<MarginIcon>,
}

/// The row under the tab: "main  started yesterday  4 files changed  ● Waiting on you".
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadMeta {
    pub branch: String,
    pub started: String,
    pub files_changed: String,
    pub dot: Dot,
    pub status: String,
}

/// Glyph in the tab row, right of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    /// Two linked boxes (the canvas glyph).
    Canvas,
    /// Diagonal expand arrows (read mode: the chat is expanded; a click un-expands).
    Expand,
    /// The window's minimise dash.
    Minimise,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowControl {
    pub kind: ControlKind,
    /// Centre.
    pub x: f32,
    pub y: f32,
}

/// A branch read in the centre: where it leaves its parent (V010 §8).
#[derive(Debug, Clone, PartialEq)]
pub struct BranchFrom {
    /// The parent's turn it leaves from, counted from the parent's first message (1-based).
    pub turn: usize,
    /// The parent chat's or branch's title.
    pub parent: String,
    /// The reply it leaves from: Esc (or the header) goes back to it.
    pub node: NodeId,
}

/// The centre thread.
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadPane {
    pub title: String,
    /// The solid folder tab holding the title.
    pub tab: Rect,
    /// The body below the tab.
    pub rect: Rect,
    /// Centre y of the meta row.
    pub meta_y: f32,
    pub meta: ThreadMeta,
    pub controls: Vec<WindowControl>,
    pub items: Vec<ReaderItem>,
    /// Set while a branch is read.
    pub from: Option<BranchFrom>,
    /// Centre x of the margin icons.
    pub margin_x: f32,
    pub composer: Composer,
    pub composer_rect: Rect,
}

/// "e narrow".
#[derive(Debug, Clone, PartialEq)]
pub struct KeyHint {
    pub key: String,
    pub label: String,
}

/// Scrollbar thumb: 4 px wide at `x`, from `y` for `h`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thumb {
    pub x: f32,
    pub y: f32,
    pub h: f32,
}

/// "Changes  3 files, +138 −8" above a run of items (reading-2).
#[derive(Debug, Clone, PartialEq)]
pub struct GroupLabel {
    pub label: String,
    pub detail: String,
    /// Left x and centre y, screen px.
    pub x: f32,
    pub y: f32,
}

/// Items between two group labels. reading-1 has one group without a label.
#[derive(Debug, Clone, PartialEq)]
pub struct SideGroup {
    pub label: Option<GroupLabel>,
    pub items: Vec<SideItem>,
}

/// A scrollable column beside the thread.
#[derive(Debug, Clone, PartialEq)]
pub struct SideColumn {
    /// Drawn at `rect.x + 6`, centre y 113.
    pub label: String,
    /// The number after the label. May exceed what is visible (reading-2 right: 9 shown as 7).
    pub count: u32,
    pub hint: Option<KeyHint>,
    pub rect: Rect,
    /// Both mockups are scrolled to the top.
    pub scroll: f32,
    /// Derived from the measured thumb: `rect.h * track / thumb.h` (track 148..950).
    pub content_h: f32,
    pub thumb: Thumb,
    pub groups: Vec<SideGroup>,
}

/// One bubble in a btw chat.
#[derive(Debug, Clone, PartialEq)]
pub struct Bubble {
    pub from_user: bool,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SideBody {
    /// Folded, or a stack tab behind the front one.
    Hidden,
    /// A btw: question and answer, read-only (no "Ask on the side" box, V010 §8).
    Chat { bubbles: Vec<Bubble> },
    /// A View or branch window, as the canvas draws it.
    Window(Box<Win>),
}

/// One entry in a side column.
#[derive(Debug, Clone, PartialEq)]
pub struct SideItem {
    pub kind: SideKind,
    pub title: String,
    /// "p. 4", "+24 −3", "not in context", "needs approval", "made by Claude".
    pub meta: Option<String>,
    pub dot: Dot,
    pub open: bool,
    /// Whole item (tab and body), as visible; stack members share the stack's rect.
    pub rect: Rect,
    /// Index into `ThreadPane::items` it sits level with; None for context items.
    pub anchor: Option<usize>,
    pub stack: Option<StackId>,
    /// The tab in front (always true outside stacks).
    pub front: bool,
    /// Stack members only: this tab's own rect.
    pub tab: Option<Rect>,
    /// Stable identity (live items: "v<view>", "b<branch head>", "a<aside>"); fixtures use the
    /// title and anchor.
    pub id: Option<String>,
    pub body: SideBody,
}

/// One row of the read mode's collection panel (V010 §8 pinned button; G2's Views panel).
#[derive(Debug, Clone, PartialEq)]
pub struct PinRow {
    pub view: clerse_protocol::ViewId,
    pub name: String,
    pub state: &'static str,
    pub open: bool,
}

/// Everything one Reader screen shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ReaderScene {
    pub crumb: Vec<Crumb>,
    pub sample_data: bool,
    pub inbox: u32,
    pub view: RailView,
    pub thread: ThreadPane,
    pub left: SideColumn,
    pub right: SideColumn,
    /// The chat's Views for the collection panel, and whether it is open (`Model::collection_open`).
    pub pins: Vec<PinRow>,
    pub pins_open: bool,
}

fn inside(r: &Rect) -> bool {
    r.x >= 0.0 && r.y >= 0.0 && r.w > 0.0 && r.h > 0.0 && r.x + r.w <= 1600.0 && r.y + r.h <= 1000.0
}

impl ReaderScene {
    pub fn validate(&self) -> Result<(), String> {
        if self.thread.title.is_empty() {
            return Err("empty thread title".into());
        }
        let n = self.thread.items.len();
        for (name, r) in [
            ("thread tab", &self.thread.tab),
            ("thread", &self.thread.rect),
            ("composer", &self.thread.composer_rect),
            ("left column", &self.left.rect),
            ("right column", &self.right.rect),
        ] {
            if !inside(r) {
                return Err(format!("{name} rect outside the screen"));
            }
        }
        for it in &self.thread.items {
            if !inside(&it.rect) {
                return Err("thread item rect outside the screen".into());
            }
        }
        for col in [&self.left, &self.right] {
            if col.label.is_empty() {
                return Err("empty column label".into());
            }
            let mut stacks: Vec<(StackId, usize)> = vec![];
            for g in &col.groups {
                for it in &g.items {
                    if it.title.is_empty() {
                        return Err("empty side item title".into());
                    }
                    if !inside(&it.rect) || it.tab.as_ref().is_some_and(|t| !inside(t)) {
                        return Err(format!("side item {} rect outside the screen", it.title));
                    }
                    if it.anchor.is_some_and(|a| a >= n) {
                        return Err(format!("side item {} anchor out of range", it.title));
                    }
                    if let Some(k) = it.stack {
                        match stacks.iter_mut().find(|s| s.0 == k) {
                            Some(s) => s.1 += usize::from(it.front),
                            None => stacks.push((k, usize::from(it.front))),
                        }
                    } else if !it.front {
                        return Err(format!("unstacked item {} must be front", it.title));
                    }
                    if (it.front && it.open) != !matches!(it.body, SideBody::Hidden) {
                        return Err(format!("side item {}: body must match open", it.title));
                    }
                }
            }
            if let Some((k, c)) = stacks.iter().find(|s| s.1 != 1) {
                return Err(format!("stack {k} has {c} front tabs"));
            }
        }
        Ok(())
    }
}

mod layout;
mod scene;
pub use layout::*;
pub use scene::*;

#[cfg(test)]
mod tests;
