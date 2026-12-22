//! Lucide icons (ISC, see `assets/icons/LICENSE`), embedded and served to gpui's `svg()` through [`Assets`].
//!
//! The app must be built with `Application::new().with_assets(clerse_theme::Assets)`, otherwise
//! `svg()` finds nothing and icons render blank.

use gpui::{AssetSource, Hsla, Rems, Result, SharedString, Styled, Svg, svg};
use std::borrow::Cow;

/// The vertical "clerse" label of the rail: Geist SemiBold outlines (so no text rotation is needed),
/// 1000 x 3021 viewBox, reading top to bottom. Tint with `text_color`.
pub const WORDMARK_PATH: &str = "brand/clerse-vertical.svg";

/// Codex's and Antigravity's marks in their own colours, for `img()` (an `svg()` has one colour).
/// Their files are 15 px, the size they are drawn at.
pub const CODEX_COLOUR_PATH: &str = "brand/agent-codex.svg";
pub const ANTIGRAVITY_COLOUR_PATH: &str = "brand/agent-antigravity.svg";

/// The embedded files that are not an [`Icon`].
const BRAND: [(&str, &[u8]); 3] = [
    (
        WORDMARK_PATH,
        include_bytes!("../assets/brand/clerse-vertical.svg"),
    ),
    (
        CODEX_COLOUR_PATH,
        include_bytes!("../assets/brand/agent-codex.svg"),
    ),
    (
        ANTIGRAVITY_COLOUR_PATH,
        include_bytes!("../assets/brand/agent-antigravity.svg"),
    ),
];

/// Embedded asset source for the theme's icons (`icons/<name>.svg`) and brand marks.
pub struct Assets;

macro_rules! icons {
    ($($variant:ident => $name:literal),* $(,)?) => {
        /// Every icon the design uses.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($variant),* }

        impl Icon {
            /// All icons, in declaration order.
            pub const ALL: &'static [Icon] = &[$(Icon::$variant),*];

            /// Asset path, `icons/<name>.svg`.
            pub fn path(self) -> &'static str {
                match self { $(Icon::$variant => concat!("icons/", $name, ".svg")),* }
            }

            fn bytes(self) -> &'static [u8] {
                match self {
                    $(Icon::$variant => include_bytes!(concat!("../assets/icons/", $name, ".svg"))),*
                }
            }
        }
    };
}

icons! {
    GitBranch => "git-branch",
    Plus => "plus",
    Search => "search",
    Server => "server",
    Settings => "settings",
    Diff => "diff",
    SquareTerminal => "square-terminal",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    ChevronDown => "chevron-down",
    Minus => "minus",
    // A folded chat's dash is this square (UX page `.cwin-ctl .box`).
    Unfold => "unfold",
    Maximize2 => "maximize-2",
    ArrowUp => "arrow-up",
    // The branch-point chip in a branch's tab (Lucide arrow-up-left, ISC) and the shared-file
    // warning (Lucide triangle-alert, ISC).
    ArrowUpLeft => "arrow-up-left",
    TriangleAlert => "triangle-alert",
    ArrowUpBold => "arrow-up-bold", // the full composer's send: heavier strokes than Lucide's
    Folder => "folder",
    FolderOpen => "folder-open",
    Clock => "clock",
    CirclePlay => "circle-play",
    CircleAlert => "circle-alert",
    Archive => "archive",
    Trash2 => "trash-2",
    House => "house",
    List => "list",
    LayoutGrid => "layout-grid",
    Columns3 => "columns-3",
    X => "x",
    Check => "check",
    MessageSquare => "message-square",
    StickyNote => "sticky-note",
    Image => "image",
    ListTree => "list-tree",
    Focus => "focus",
    CornerDownLeft => "corner-down-left",
    PanelTop => "panel-top",
    File => "file",
    FolderTree => "folder-tree",
    // Drawn on Lucide paths (ISC) for the menu mockups (and the reading mockup, since removed):
    // Note with the fold at the bottom-right.
    Note => "note",
    // Narrow file with two short lines (PDF).
    FileLines => "file-lines",
    // Single-arrow rerun (Lucide rotate-cw).
    RotateCw => "rotate-cw",
    // Edit a sent message (Lucide pencil).
    Pencil => "pencil",
    // Terminal as a wide rounded rectangle (tabs and margin).
    TerminalWide => "terminal-wide",
    // Two boxes joined by an elbow with clear space (Lucide workflow).
    Flow => "flow",
    // Closed folder with the tab bar (Lucide folder-closed): menu collections and breadcrumbs.
    FolderClosed => "folder-closed",
    // Info circle (Lucide info): settings "About".
    Info => "info",
    // Wide rounded window with a header line (Lucide app-window, ticks removed): "Appearance".
    AppWindow => "app-window",
    // Two stacked sheets (Lucide copy): the copy button under a message of yours.
    Copy => "copy",
    // Tool lines of a thread (owner's preview): the wrench before each, the ring that turns while one runs.
    Wrench => "wrench",
    LoaderCircle => "loader-circle",
    // The turning quarter of a running tool's ring (UX page `.tspin`: the top border of a 9 px
    // circle); its track is drawn under it.
    SpinArc => "spin-arc",
    // Agent marks: filled, not stroked (licences in assets/icons/LICENSE). Tint with the text colour.
    AgentClaude => "agent-claude",
    AgentCodex => "agent-codex",
    AgentAntigravity => "agent-antigravity",
    // Chat row icon: squarish bubble with a curled tail (the preview's own drawing).
    ChatBubble => "chat-bubble",
    // The hover radials (the preview's drawings on Lucide paths): btw history, the
    // Views (collection) panel; hide a reply.
    History => "history",
    ViewsPanel => "views-panel",
    EyeOff => "eye-off",

    // A View's link control (Lucide link, ISC).
    Link => "link",

    // The settings sheet's Usage and Cost sections (Lucide gauge and coins, ISC).
    Gauge => "gauge",
    Coins => "coins",

    // The mark as an outline, for the rail's Clerse button (index.html `#rl-home`).
    ClerseOutline => "clerse-outline",

    // Always-allowed tools on the Permissions page (menu.js `TOOL_IC`; Lucide file-diff and
    // book-open, ISC): Edit and Write, WebFetch.
    FileDiff => "file-diff",
    BookOpen => "book-open",

    // Retry, edit and copy under a message of yours (index.html `ICON`, 2391: the preview's own
    // strokes, 2.2 wide; Lucide rotate-ccw, pen-line and copy shapes, ISC).
    MsgRetry => "msg-retry",
    MsgEdit => "msg-edit",
    MsgCopy => "msg-copy",

    // The context panel's category icons (UX page `CI`: line icons, 1.9 wide), one per kind of
    // thing that fills the window; `CtxView` is the linked Views' chain.
    CtxMessages => "ctx-messages",
    CtxTools => "ctx-tools",
    CtxSkills => "ctx-skills",
    CtxPrompt => "ctx-prompt",
    CtxMemory => "ctx-memory",
    CtxMcp => "ctx-mcp",
    CtxAgents => "ctx-agents",
    CtxView => "ctx-view",

    // The left fan's Agents button (UX page `RI.ag`; Lucide bot, ISC) and the list's "Open all"
    // (`.ag-all`: a folder with a second tab behind it).
    Bot => "bot",
    OpenTabs => "open-tabs",

    // Add > View on the rail (UX page `data-k="view"`: a window with a header and a split).
    ViewWindow => "view-window",
    // A minimised Views window's symbol (UX page `.vsym`: a filled window with its folder tab).
    ViewsWindow => "views-window",
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = BRAND.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        Ok(Icon::ALL
            .iter()
            .find(|i| i.path() == path)
            .map(|i| Cow::Borrowed(i.bytes())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .filter(|i| i.path().starts_with(path))
            .map(|i| SharedString::from(i.path()))
            .collect())
    }
}

/// A square icon `size` wide, stroked in `color`.
pub fn icon(icon: Icon, size: Rems, color: Hsla) -> Svg {
    svg()
        .path(icon.path())
        .size(size)
        .flex_none()
        .text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_loads() {
        for i in Icon::ALL {
            let bytes = Assets
                .load(i.path())
                .unwrap()
                .unwrap_or_else(|| panic!("{}", i.path()));
            assert!(bytes.starts_with(b"<svg"), "{}", i.path());
        }
    }

    #[test]
    fn brand_assets_load() {
        for (path, _) in BRAND {
            let bytes = Assets.load(path).unwrap().expect(path);
            assert!(bytes.starts_with(b"<svg"), "{path}");
        }
    }

    #[test]
    fn unknown_path_is_none() {
        assert!(Assets.load("icons/nope.svg").unwrap().is_none());
    }
}
