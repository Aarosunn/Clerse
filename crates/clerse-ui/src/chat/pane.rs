//! The window engine's kinds. A chat, a branch, a subagent and a background shell are one window
//! (`chat::window::ThreadWindow`); what tells them apart is this table, and the engine never asks
//! which kind it draws.

use clerse_theme::Icon;
use clerse_theme::components::{MessageMark, MsgAction, ReplyAction};
use clerse_theme::motion::Entry;
use clerse_theme::tokens::{BRANCH_WINDOW, WINDOW};

/// `clerse_protocol::WindowKind` is another thing: whose place the daemon stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowKind {
    /// Its main chain, or the empty project's "New chat".
    Chat,
    Branch,
    /// A branch whose message `/clear` took: a chat of its own that stands where the branch did.
    Detached,
    Agent,
    Shell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextBox {
    On,
    /// Drawn, but nobody types in it.
    Off,
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrows {
    FullScreen,
    Focus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rows {
    Messages,
    Output,
}

#[derive(Debug, PartialEq)]
pub struct Look {
    pub entry: Entry,
    pub tile_name: &'static str,
    /// A branch has none: it is minimised.
    pub close: Option<Icon>,
    pub minimises: bool,
    /// It may close only while another chat is open.
    pub close_needs_another: bool,
    pub arrows: Arrows,
    pub mode_pill: bool,
    pub renames: bool,
    pub tab_moves: bool,
    pub fill: u32,
    pub rows: Rows,
    pub text_box: TextBox,
    /// Empty, it asks what to work on, with its text box in the middle.
    pub asks_first: bool,
    pub message_actions: &'static [MsgAction],
    pub reply_actions: &'static [ReplyAction],
    pub message_mark: Option<MessageMark>,
    pub reply_mark: Option<MessageMark>,
    pub gives_messages: bool,
}

static CHAT: Look = Look {
    entry: Entry::Fade,
    tile_name: "Chat",
    close: Some(Icon::X),
    minimises: true,
    close_needs_another: true,
    arrows: Arrows::FullScreen,
    mode_pill: true,
    renames: true,
    tab_moves: true,
    fill: WINDOW,
    rows: Rows::Messages,
    text_box: TextBox::On,
    asks_first: true,
    message_actions: &MsgAction::ALL,
    reply_actions: &ReplyAction::ALL,
    message_mark: Some(MessageMark::Bar),
    reply_mark: None,
    gives_messages: true,
};

const BRANCH: Look = Look {
    entry: Entry::Branch,
    tile_name: "Branch",
    close: None,
    minimises: true,
    close_needs_another: false,
    arrows: Arrows::Focus,
    mode_pill: true,
    renames: true,
    tab_moves: false,
    fill: BRANCH_WINDOW,
    rows: Rows::Messages,
    text_box: TextBox::On,
    asks_first: false,
    message_actions: &MsgAction::ALL,
    reply_actions: &ReplyAction::ALL,
    message_mark: Some(MessageMark::Outline),
    reply_mark: Some(MessageMark::Outline),
    gives_messages: true,
};

static DETACHED: Look = Look {
    close: Some(Icon::X),
    minimises: false,
    close_needs_another: true,
    ..BRANCH
};

static AGENT: Look = Look {
    entry: Entry::Fade,
    tile_name: "Agent",
    close: Some(Icon::X),
    minimises: true,
    close_needs_another: false,
    arrows: Arrows::Focus,
    mode_pill: false,
    renames: false,
    tab_moves: false,
    fill: BRANCH_WINDOW,
    rows: Rows::Messages,
    text_box: TextBox::Off,
    asks_first: false,
    message_actions: &[MsgAction::Copy],
    reply_actions: &ReplyAction::ALL,
    message_mark: Some(MessageMark::Outline),
    reply_mark: Some(MessageMark::Outline),
    gives_messages: false,
};

static SHELL: Look = Look {
    tile_name: "Shell",
    fill: BRANCH_WINDOW,
    rows: Rows::Output,
    text_box: TextBox::Absent,
    asks_first: false,
    message_actions: &[],
    reply_actions: &[],
    message_mark: None,
    reply_mark: None,
    entry: Entry::Fade,
    close: Some(Icon::X),
    minimises: true,
    close_needs_another: false,
    arrows: Arrows::Focus,
    mode_pill: false,
    renames: false,
    tab_moves: false,
    gives_messages: false,
};

impl WindowKind {
    pub fn look(self) -> &'static Look {
        match self {
            WindowKind::Chat => &CHAT,
            WindowKind::Branch => &BRANCH,
            WindowKind::Detached => &DETACHED,
            WindowKind::Agent => &AGENT,
            WindowKind::Shell => &SHELL,
        }
    }
}

impl Look {
    pub fn typable(&self) -> bool {
        self.text_box == TextBox::On
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_nobody_types_in_offers_nothing_that_would_send() {
        for k in [WindowKind::Agent, WindowKind::Shell] {
            let l = k.look();
            assert!(!l.typable() && !l.mode_pill && !l.gives_messages, "{k:?}");
            let sends = [MsgAction::Retry, MsgAction::Edit, MsgAction::Branch];
            assert!(
                !l.message_actions.iter().any(|a| sends.contains(a)),
                "{k:?}"
            );
        }
        assert!(WindowKind::Chat.look().typable() && WindowKind::Branch.look().typable());
    }
}
