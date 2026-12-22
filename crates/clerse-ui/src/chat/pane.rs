//! The window engine's kinds. A chat, a branch, a subagent and a background shell are one window
//! (`chat::window::ThreadWindow`): one list of rows, one body, one scroll and one cursor each.
//! What tells them apart is this table and nothing else; the engine never asks which kind it
//! draws (artifact: `mkPane`, `bwShell`, `agMake`, `shMake`).
//!
//! A new agent or shell window needs: a scene `Win` with `pane` set to its kind, its rows in
//! `Body::Thread`, and its values below. Several of them behind one row of tabs are several
//! windows of which one is drawn, so each keeps its own scroll and cursor while hidden.
//!
//! The btw panel is not one of them: it has no rows, turns, head or place of its own (a question
//! box and a list of past answers hanging from another window), so here it would only be
//! exceptions. Pure: no gpui.

use clerse_theme::Icon;
use clerse_theme::components::{MessageMark, MsgAction, ReplyAction};
use clerse_theme::motion::Entry;
use clerse_theme::tokens::{BRANCH_WINDOW, WINDOW};

/// Which window of the engine it is. (`clerse_protocol::WindowKind` is another thing: whose
/// place the daemon stores.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowKind {
    /// A chat's own window: its main chain, or the empty project's "New chat".
    Chat,
    /// A thread forked from another window's message.
    Branch,
    /// A branch whose message `/clear` took: a chat of its own that stands where the branch did.
    Detached,
    /// A subagent's run, read only.
    Agent,
    /// A background command and its output.
    Shell,
}

/// The text box at the window's foot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextBox {
    On,
    /// Drawn, but nobody types in it.
    Off,
    Absent,
}

/// What the arrows in the head do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrows {
    /// Full screen, and back.
    FullScreen,
    /// Centre the window on the canvas.
    Focus,
}

/// How the rows stand in the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rows {
    /// Messages in a reading column, the mark after the last one.
    Messages,
    /// Lines of output, edge to edge, no space between them.
    Output,
}

/// What a kind has. Everything not here is the same for all four.
#[derive(Debug, PartialEq)]
pub struct Look {
    /// How it comes onto the canvas.
    pub entry: Entry,
    /// The word on its low tab while it is a tile of its chat's section.
    pub tile_name: &'static str,
    /// The glyph that takes it off the canvas. A branch has none: it is minimised.
    pub close: Option<Icon>,
    /// Its head has a dash: there is something to minimise it to.
    pub minimises: bool,
    /// It may close only while another chat is open.
    pub close_needs_another: bool,
    pub arrows: Arrows,
    /// Its head shows the permission mode, when it has one stored.
    pub mode_pill: bool,
    /// A double click on its title renames it.
    pub renames: bool,
    /// Its folder tab moves it within its section (the rest of the head moves the window).
    pub tab_moves: bool,
    /// The body's colour.
    pub fill: u32,
    pub rows: Rows,
    pub text_box: TextBox,
    /// Empty, it asks what to work on, with its text box in the middle. Without: the box stands at
    /// the foot from the start.
    pub asks_first: bool,
    /// The buttons under a message of yours.
    pub message_actions: &'static [MsgAction],
    /// The buttons under a reply.
    pub reply_actions: &'static [ReplyAction],
    /// The mark of a picked message of yours, and of a picked reply.
    pub message_mark: Option<MessageMark>,
    pub reply_mark: Option<MessageMark>,
    /// Messages can be pulled out of it, and versions out of their switcher.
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

/// A branch still, but it closes as the chat it is: there is no message to put it behind.
static DETACHED: Look = Look {
    close: Some(Icon::X),
    minimises: false,
    close_needs_another: true,
    ..BRANCH
};

/// Artifact `agMake`: a branch's window without a name to change, a mode, retry / edit / branch
/// on its task, or anyone typing.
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

/// Artifact `shMake`: an agent's frame with a command's output where the messages stand.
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
    /// The user can type in it (and so drop files on it).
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
