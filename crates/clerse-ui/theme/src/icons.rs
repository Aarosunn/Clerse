//! The app must be built with `Application::new().with_assets(clerse_theme::Assets)`: without it
//! `svg()` finds nothing and icons render blank.

use gpui::{AssetSource, Hsla, Rems, Result, SharedString, Styled, Svg, svg};
use std::borrow::Cow;

pub const WORDMARK_PATH: &str = "brand/clerse-vertical.svg";

pub const CODEX_COLOUR_PATH: &str = "brand/agent-codex.svg";
pub const ANTIGRAVITY_COLOUR_PATH: &str = "brand/agent-antigravity.svg";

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

pub struct Assets;

macro_rules! icons {
    ($($variant:ident => $name:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($variant),* }

        impl Icon {
            pub const ALL: &'static [Icon] = &[$(Icon::$variant),*];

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
    Unfold => "unfold",
    Maximize2 => "maximize-2",
    ArrowUp => "arrow-up",
    ArrowUpLeft => "arrow-up-left",
    Pause => "pause",
    TriangleAlert => "triangle-alert",
    ArrowUpBold => "arrow-up-bold",
    FolderOpen => "folder-open",
    Clock => "clock",
    CircleAlert => "circle-alert",
    Archive => "archive",
    List => "list",
    X => "x",
    Check => "check",
    MessageSquare => "message-square",
    StickyNote => "sticky-note",
    Image => "image",
    Focus => "focus",
    CornerDownLeft => "corner-down-left",
    File => "file",
    FolderTree => "folder-tree",
    RotateCw => "rotate-cw",
    ShellPrompt => "shell-prompt",
    TerminalWide => "terminal-wide",
    FolderClosed => "folder-closed",
    Folders => "folders",
    Copy => "copy",
    Phone => "phone",
    Wrench => "wrench",
    LoaderCircle => "loader-circle",
    SpinArc => "spin-arc",
    AgentClaude => "agent-claude",
    AgentCodex => "agent-codex",
    AgentAntigravity => "agent-antigravity",
    ChatBubble => "chat-bubble",
    History => "history",
    Pin => "pin",
    PinFilled => "pin-filled",
    ViewsPanel => "views-panel",
    Eye => "eye",
    EyeOff => "eye-off",

    Link => "link",

    Gauge => "gauge",
    Coins => "coins",

    ClerseOutline => "clerse-outline",

    FileDiff => "file-diff",
    BookOpen => "book-open",

    MsgRetry => "msg-retry",
    MsgEdit => "msg-edit",
    MsgCopy => "msg-copy",

    CtxMessages => "ctx-messages",
    CtxTools => "ctx-tools",
    CtxSkills => "ctx-skills",
    CtxPrompt => "ctx-prompt",
    CtxMemory => "ctx-memory",
    CtxMcp => "ctx-mcp",
    CtxAgents => "ctx-agents",
    CtxView => "ctx-view",

    Bot => "bot",
    OpenTabs => "open-tabs",

    ViewWindow => "view-window",
    ViewsWindow => "views-window",
    Terminals => "terminals",

    Bug => "bug",
    TalkBubble => "talk-bubble",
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
