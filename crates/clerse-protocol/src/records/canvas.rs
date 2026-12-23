//! Records of what is laid out on a canvas: Views, windows, sections and the camera.

use super::*;

/// A View: one thing to look at, a card (ADR 0011). Stored by the daemon so the
/// Views list and the cards survive restarts.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct View {
    pub id: ViewId,
    pub project_id: ProjectId,
    /// The node (turn) it was made at; its chat is that node's root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    /// The chat or branch (its window's node) whose context gets this View before each message
    /// (the link). `None` = unlinked: sends nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_id: Option<NodeId>,
    pub state: ViewState,
    pub item: ViewItem,
    /// Where a loose View sits on the canvas. `None` = inside its chat's Views window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<ViewPlace>,
    /// The tool call `item` shows, while the reply that made it is in a deleted branch and so in
    /// no `node.list`: the card keeps its content. Read from the DAG each time, never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<ToolCall>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A loose View's rect, in canvas units (`w` and `h` above 0).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct ViewPlace {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// What a View holds. Content is referenced where the DAG has it (`node_id` + `tool_use_id` for
/// a diff, output or Claude's file) and stored otherwise (`text` for a note, a list or a user's
/// file, `data` for an image). An image or file item with no content is an empty card, filled
/// later. The daemon never opens `path`; it is a label.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ViewItem {
    pub kind: ViewKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `image/png|jpeg|gif|webp`, with `data` (standard padded base64), as in [`AttachmentInput`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    Diff,
    File,
    Output,
    Note,
    Image,
    /// The chat's one progress card (the plan card's content comes from `plan.get`).
    Progress,
    /// A checklist the user keeps: `text` holds `- [ ] step` / `- [x] step` lines.
    List,
    /// A value this build does not know (a newer daemon). Never accepted on create/update.
    #[serde(other)]
    Unknown,
}

/// One project's canvas (each workspace has its own canvas): where the camera was
/// and where each window sits. Written whole by the client (`canvas.set`), read back with
/// `canvas.get`; the daemon only checks and stores it. Entries for windows that no longer exist
/// are kept as sent: the client skips them.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct CanvasLayout {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<Camera>,
    /// The chat or branch that was selected there: the first message of its window. One that is
    /// gone is kept as sent: the client looks for another.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<NodeId>,
    /// Legacy free-standing window placements (older clients wrote `chat`, `branch`, and `view`
    /// entries here). Loose Views now store their rect on [`View::place`], and tiled chats live
    /// in [`CanvasLayout::sections`].
    pub windows: Vec<WindowPlacement>,
    /// One per chat whose section was arranged or moved; a chat without one gets the default.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SectionLayout>,
}

impl CanvasLayout {
    /// Each View has its card in one section: of several that list it, the sections of chats
    /// `first` keep it, else the first one does.
    pub fn one_place(&mut self, first: &[NodeId]) {
        let mut order: Vec<&mut SectionLayout> = self.sections.iter_mut().collect();
        order.sort_by_key(|s| !first.contains(&s.root));
        let mut taken = std::collections::HashSet::new();
        for s in order {
            for w in &mut s.windows {
                w.cards.retain(|c| !taken.contains(c));
            }
            taken.extend(s.windows.iter().flat_map(|w| w.cards.iter().copied()));
        }
    }
}

/// A chat's section: the box on the canvas that tiles the chat, its open branches, its agents and
/// shells windows and its Views windows. Two split trees side by side: the left column with the
/// chat on top ([`SectionLayout::col`]) and the tiles right of it ([`SectionLayout::tree`]).
/// Canvas units.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SectionLayout {
    /// The chat's root node.
    pub root: NodeId,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Width of the left column as drawn.
    pub chat_w: f64,
    /// The left column: the chat is its top tile, full width; what is stacked stands below it.
    #[serde(default = "chat_alone")]
    pub col: TileTree<SectionTile>,
    /// The tiles right of the left column. `None`: there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<TileTree<SectionTile>>,
    /// Each tile's own width: the one it opened with or was given by hand. What is drawn follows
    /// from these and `w`. A tile that left keeps its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub widths: Vec<TileWidth>,
    /// Where tiles that left (minimised, closed) go when they come back; the last to leave is last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<AwayTile<SectionTile>>,
    /// The Views windows, in the order they were made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<ViewsWindow>,
    /// Views windows that share one place, a tab each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stacks: Vec<ViewsStack>,
}

fn chat_alone() -> TileTree<SectionTile> {
    TileTree::Leaf(SectionTile::Chat)
}

/// Names a Views window within its section; the client gives it.
pub type ViewsWindowId = i64;

/// A tile of a section.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SectionTile {
    /// The section's chat: the top of the left column, always.
    Chat,
    /// A branch window, by the node it starts at.
    Branch(NodeId),
    /// A Views window. Of a stack only the window it shows is a tile.
    Views(ViewsWindowId),
    /// The agents window of the chat or branch that starts at this node.
    Agents(NodeId),
    /// The shells window of the chat or branch that starts at this node.
    Shells(NodeId),
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct TileWidth {
    pub tile: SectionTile,
    pub w: f64,
}

/// A Views window of a section. It shows while it has an open View or was opened empty.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct ViewsWindow {
    pub id: ViewsWindowId,
    /// Its number while it lives ("Views", "Views 2", ...); 0: it has none.
    pub number: u32,
    /// The name the owner gave it; empty = "Views" with its number.
    pub name: String,
    /// Opened by hand, with no View in it yet.
    pub empty: bool,
    /// Minimised to a symbol; its Views stay in it.
    pub minimised: bool,
    /// The higher, the later it was used: a new View goes to the window used last.
    pub used: u64,
    /// The Views that belong to it, open or not.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<ViewId>,
    /// Its open Views, tiled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tree: Option<TileTree<ViewId>>,
    /// [`SectionLayout::away`] for its Views.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<AwayTile<ViewId>>,
}

/// Views windows in one place: its tabs in the order of the row, and the one that shows.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ViewsStack {
    pub tabs: Vec<ViewsWindowId>,
    pub shown: ViewsWindowId,
}

/// Tiles split like a tiling window manager splits them: a leaf is one tile, a split shares its
/// room between two subtrees.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum TileTree<T> {
    Leaf(T),
    Split(Box<TileSplit<T>>),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TileSplit<T> {
    pub dir: SplitDir,
    /// The first child's share of the room both have, between 0 and 1.
    pub share: f64,
    pub a: TileTree<T>,
    pub b: TileTree<T>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SplitDir {
    /// Side by side, `a` on the left.
    Row,
    /// Stacked, `a` on top.
    Column,
}

/// The place a tile left: beside which tiles, on which side of them, with what share.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AwayTile<T> {
    pub tile: T,
    /// Empty: it was the only tile of its tree.
    pub beside: Vec<T>,
    pub side: TileSide,
    /// The tile's own share of the split it left.
    pub share: f64,
    /// The last tile right of the chat: how wide the section was with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<SectionWas>,
}

/// A section's width, and the chat's own width then.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct SectionWas {
    pub w: f64,
    pub chat_w: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TileSide {
    Left,
    Right,
    Top,
    Bottom,
}

impl TileTree<SectionTile> {
    /// Of a chat's own column: the chat is its top tile, full width.
    pub fn chat_on_top(&self) -> bool {
        match self {
            TileTree::Leaf(t) => *t == SectionTile::Chat,
            TileTree::Split(s) => s.dir == SplitDir::Column && s.a.chat_on_top(),
        }
    }
}

impl<T> TileTree<T> {
    /// Its tiles, left to right and top to bottom.
    pub fn leaves(&self) -> Vec<&T> {
        match self {
            TileTree::Leaf(t) => vec![t],
            TileTree::Split(s) => {
                let mut out = s.a.leaves();
                out.extend(s.b.leaves());
                out
            }
        }
    }

    /// Every split's share.
    pub fn shares(&self) -> Vec<f64> {
        match self {
            TileTree::Leaf(_) => vec![],
            TileTree::Split(s) => {
                let mut out = s.a.shares();
                out.extend(s.b.shares());
                out.push(s.share);
                out
            }
        }
    }
}

/// The canvas camera: the canvas point at the window's top-left, and the zoom (> 0).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

/// A window's place on the canvas, in canvas units. `id` is the chat's root node (`chat`), the
/// node a branch window starts at (`branch`) or the `View` id (`view`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct WindowPlacement {
    pub kind: WindowKind,
    pub id: i64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    Chat,
    Branch,
    View,
    /// A value this build does not know (a newer client). Never accepted by `canvas.set`.
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ViewState {
    #[default]
    Open,
    Minimised,
    Hidden,
    Closed,
    /// A value this build does not know (a newer daemon). Never accepted on create/update.
    #[serde(other)]
    Unknown,
}
