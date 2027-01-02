use super::*;
use std::collections::HashSet;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct View {
    pub id: ViewId,
    pub project_id: ProjectId,
    /// The node (turn) it was made at; its chat is that node's root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    /// The chat or branch (its window's node) whose context gets this View before each message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_id: Option<NodeId>,
    pub state: ViewState,
    pub item: ViewItem,
    /// Where a loose View sits on the canvas. `None` = inside its chat's Views window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<ViewPlace>,
    /// The tool calls `item` shows, while the reply that made them is in no `node.list` (a deleted
    /// branch's, an agent's): the card keeps its content. Read from the DAG each time, never stored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<ToolCall>,
    /// What a `progress` item shows while no chat in `node.list` tells it. Never stored either.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan: Vec<PlanTask>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// In canvas units.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct ViewPlace {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Content is referenced where the DAG has it (`node_id` + `tool_use_id`) and stored otherwise. An item
/// with no content is an empty card. `path` is a label; only `file.read` opens it.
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_bytes: Option<u32>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    Diff,
    File,
    Output,
    Note,
    Image,
    Progress,
    /// A checklist the user keeps: `text` holds `- [ ] step` / `- [x] step` lines.
    List,
    Figure,
    #[serde(other)]
    Unknown,
}

/// Written whole by the client; the daemon only checks and stores it. Sections of chats that no
/// longer exist are kept as sent: the client skips them.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct CanvasLayout {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<Camera>,
    /// The first message of its window; kept as sent when that is gone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<NodeId>,
    /// One per chat whose section was arranged or moved; a chat without one gets the default.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SectionLayout>,
    /// Terminal windows that stand in no section.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub free: Vec<FreeWindow>,
    /// Terminals that stand in no window.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub free_cards: Vec<FreeCard>,
}

/// Tabs that share one place on the canvas.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FreeWindow {
    /// The client gives it, as it does those of `tabs`: each once among all free windows.
    pub id: ViewsWindowId,
    pub place: ViewPlace,
    #[serde(default)]
    pub minimised: bool,
    pub shown: ViewsWindowId,
    pub tabs: Vec<ViewsWindow>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct FreeCard {
    pub terminal: TerminalId,
    pub place: ViewPlace,
}

impl CanvasLayout {
    /// Each card has one place. Of several that list it, the sections of chats `first` keep it, then
    /// what stands free, then the other sections, each in their order.
    pub fn one_place(&mut self, first: &[NodeId]) {
        let (first, others): (Vec<_>, Vec<_>) =
            (self.sections.iter_mut()).partition(|s| first.contains(&s.root));
        let mut taken = HashSet::new();
        for s in first {
            leave_out(&mut s.windows, &mut taken);
        }
        for w in &mut self.free {
            leave_out(&mut w.tabs, &mut taken);
        }
        (self.free_cards).retain(|c| taken.insert(c.card()));
        for s in others {
            leave_out(&mut s.windows, &mut taken);
        }
    }

    pub fn swap(&mut self, a: NodeId, b: NodeId) {
        let CanvasLayout {
            camera: _,
            selected,
            sections,
            free: _,
            free_cards: _,
        } = self;
        if let Some(id) = selected {
            swap_id(id, a, b);
        }
        for section in sections {
            section.swap(a, b);
        }
    }
}

fn leave_out(windows: &mut [ViewsWindow], taken: &mut HashSet<Card>) {
    for w in windows.iter_mut() {
        w.cards.retain(|c| !taken.contains(c));
    }
    taken.extend(windows.iter().flat_map(|w| w.cards.iter().copied()));
}

fn swap_id(id: &mut NodeId, a: NodeId, b: NodeId) {
    *id = match *id {
        id if id == a => b,
        id if id == b => a,
        id => id,
    };
}

impl FreeCard {
    pub fn card(self) -> Card {
        Card::Terminal {
            terminal: self.terminal,
        }
    }
}

/// The box that tiles one chat with its windows (ADR 0028), in canvas units: the left column with the
/// chat on top ([`SectionLayout::col`]) and the tiles right of it ([`SectionLayout::tree`]).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SectionLayout {
    pub root: NodeId,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub chat_w: f64,
    /// The left column: the chat is its top tile, full width; what is stacked stands below it.
    #[serde(default = "chat_alone")]
    pub col: TileTree<SectionTile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<TileTree<SectionTile>>,
    /// Each tile's own width: the one it opened with or was given by hand. What is drawn follows
    /// from these and `w`. A tile that left keeps its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub widths: Vec<TileWidth>,
    /// Where tiles that left (minimised, closed) go when they come back; the last to leave is last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<AwayTile<SectionTile>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<ViewsWindow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stacks: Vec<ViewsStack>,
}

impl SectionLayout {
    fn swap(&mut self, a: NodeId, b: NodeId) {
        let SectionLayout {
            root,
            x: _,
            y: _,
            w: _,
            h: _,
            chat_w: _,
            col,
            tree,
            widths,
            away,
            windows: _,
            stacks: _,
        } = self;
        swap_id(root, a, b);
        let mut tiles = col.leaves_mut();
        tiles.extend(tree.iter_mut().flat_map(TileTree::leaves_mut));
        tiles.extend(widths.iter_mut().map(|width| &mut width.tile));
        for left in away {
            tiles.push(&mut left.tile);
            tiles.extend(&mut left.beside);
        }
        for tile in tiles {
            match tile {
                SectionTile::Branch(id) | SectionTile::Agents(id) | SectionTile::Shells(id) => {
                    swap_id(id, a, b);
                }
                SectionTile::Chat | SectionTile::Views(_) => {}
            }
        }
    }
}

fn chat_alone() -> TileTree<SectionTile> {
    TileTree::Leaf(SectionTile::Chat)
}

/// Names a Views window within its section; the client gives it.
pub type ViewsWindowId = i64;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SectionTile {
    /// The section's chat: the top of the left column, always.
    Chat,
    /// By the node it starts at.
    Branch(NodeId),
    /// A Views window. Of a stack only the window it shows is a tile.
    Views(ViewsWindowId),
    /// Of the chat or branch that starts at this node.
    Agents(NodeId),
    /// Of the chat or branch that starts at this node.
    Shells(NodeId),
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct TileWidth {
    pub tile: SectionTile,
    pub w: f64,
}

/// It shows while it has an open card or was opened empty. It holds Views or terminals, never both.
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
    pub minimised: bool,
    /// The higher, the later it was used: a new View goes to the window used last.
    pub used: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<Card>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tree: Option<TileTree<Card>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<AwayTile<Card>>,
}

impl ViewsWindow {
    fn names(&self) -> impl Iterator<Item = Card> + '_ {
        let tiled = self.tree.iter().flat_map(TileTree::leaves);
        let left = (self.away.iter()).flat_map(|a| a.beside.iter().chain([&a.tile]));
        self.cards.iter().chain(tiled).chain(left).copied()
    }

    /// One opened by hand waits for Views. `None`: nothing is left in it that says.
    pub fn kind(&self) -> Option<CardKind> {
        let waits = self.empty.then_some(CardKind::View);
        self.names().next().map(Card::kind).or(waits)
    }

    pub fn is_mixed(&self) -> bool {
        self.names().any(|c| Some(c.kind()) != self.kind())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CardKind {
    View,
    Terminal,
}

/// View 3 and terminal 3 are two things: compare and key cards, never their numbers.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(untagged)]
pub enum Card {
    /// Its bare number, as before there were terminals.
    View(ViewId),
    Terminal {
        terminal: TerminalId,
    },
}

impl Card {
    pub fn kind(self) -> CardKind {
        match self {
            Card::View(_) => CardKind::View,
            Card::Terminal { .. } => CardKind::Terminal,
        }
    }

    pub fn view(self) -> Option<ViewId> {
        match self {
            Card::View(id) => Some(id),
            Card::Terminal { .. } => None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ViewsStack {
    pub tabs: Vec<ViewsWindowId>,
    pub shown: ViewsWindowId,
}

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
    pub fn chat_on_top(&self) -> bool {
        match self {
            TileTree::Leaf(t) => *t == SectionTile::Chat,
            TileTree::Split(s) => s.dir == SplitDir::Column && s.a.chat_on_top(),
        }
    }
}

impl<T> TileTree<T> {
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

    fn leaves_mut(&mut self) -> Vec<&mut T> {
        match self {
            TileTree::Leaf(t) => vec![t],
            TileTree::Split(s) => {
                let mut out = s.a.leaves_mut();
                out.extend(s.b.leaves_mut());
                out
            }
        }
    }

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

/// The canvas point at the window's top-left; `zoom` above 0.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ViewState {
    #[default]
    Open,
    Minimised,
    Hidden,
    Closed,
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests;
