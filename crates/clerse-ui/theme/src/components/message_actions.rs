//! C18: what hangs under a message of yours. Retry, edit, copy and branch (artifact `.mact`,
//! index.html 565-571, `showMa` 2405, batch 2 `.mact:not(.ract)`): four 26 px buttons 2 px apart,
//! 14 px icons in `MSG_ACTION_TEXT`, a button under the pointer `MSG_ACTION_HOVER` with [`TEXT`].
//! They sit at the bubble's right end, 2 px under it, while the pointer is on the message (and
//! `MSG_ACTIONS_HIDE_MS` after it leaves); the caller places and shows them. Under a reply
//! (`.ract`): copy, hide, edit — no branch button. And the bubble's edit / new-version form
//! (`editBubble` 2440, CSS `.bedit-acts` 573-578): the editor, then a line with the note on the
//! left and Cancel / Save (or Send for a new version).

use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;

/// One button of the row under your message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsgAction {
    Retry,
    Edit,
    Copy,
    Branch,
}

impl MsgAction {
    /// Left to right, as the artifact lays them out.
    pub const ALL: [MsgAction; 4] = [
        MsgAction::Retry,
        MsgAction::Edit,
        MsgAction::Copy,
        MsgAction::Branch,
    ];

    /// The button's tooltip and name (the artifact's `title`).
    pub fn tip(self) -> &'static str {
        match self {
            MsgAction::Retry => "Retry",
            MsgAction::Edit => "Edit",
            MsgAction::Copy => "Copy",
            MsgAction::Branch => "Branch from this message",
        }
    }

    /// Its `debug_selector` stem: `<stem>-<id>`.
    pub fn stem(self) -> &'static str {
        match self {
            MsgAction::Retry => "retry",
            MsgAction::Edit => "edit",
            MsgAction::Copy => "copy",
            MsgAction::Branch => "branch",
        }
    }

    fn glyph(self, copied: bool) -> Icon {
        match self {
            MsgAction::Retry => Icon::MsgRetry,
            MsgAction::Edit => Icon::MsgEdit,
            MsgAction::Copy if copied => Icon::Check,
            MsgAction::Copy => Icon::MsgCopy,
            MsgAction::Branch => Icon::GitBranch,
        }
    }
}

/// One button of the row under an assistant reply (artifact `.ract`): copy, hide, edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyAction {
    Copy,
    Hide,
    Edit,
}

impl ReplyAction {
    /// Left to right, as the artifact lays them out (no branch button on a reply).
    pub const ALL: [ReplyAction; 3] = [ReplyAction::Copy, ReplyAction::Hide, ReplyAction::Edit];

    pub fn tip(self) -> &'static str {
        match self {
            ReplyAction::Copy => "Copy",
            ReplyAction::Hide => "Hide this reply (one line; click it to open)",
            ReplyAction::Edit => "Edit what is shown (Claude keeps the original)",
        }
    }

    pub fn stem(self) -> &'static str {
        match self {
            ReplyAction::Copy => "rcopy",
            ReplyAction::Hide => "rhide",
            ReplyAction::Edit => "redit",
        }
    }

    fn glyph(self, copied: bool) -> Icon {
        match self {
            ReplyAction::Copy if copied => Icon::Check,
            ReplyAction::Copy => Icon::MsgCopy,
            ReplyAction::Hide => Icon::EyeOff,
            ReplyAction::Edit => Icon::MsgEdit,
        }
    }
}

/// Hears a button click under a user message.
pub type MsgActionHandler = Rc<dyn Fn(MsgAction, &mut Window, &mut App)>;

/// Hears a button click under an assistant reply.
pub type ReplyActionHandler = Rc<dyn Fn(ReplyAction, &mut Window, &mut App)>;

/// The row's width: four buttons and three gaps (the artifact's `- 82` shifted `-28px` = `-110`).
pub fn message_actions_w() -> f32 {
    4. * MSG_ACTION + 3. * MSG_ACTION_GAP
}

/// The reply action row's width: three buttons and two gaps.
pub fn reply_actions_w() -> f32 {
    3. * MSG_ACTION + 2. * MSG_ACTION_GAP
}

/// Retry, edit, copy. `id` makes the buttons' ids and selectors unique (one row per message);
/// `copied`: the copy button shows the tick (the artifact's 1.2 s `done`).
pub fn message_actions(id: impl Into<SharedString>, copied: bool, on: MsgActionHandler) -> Div {
    message_actions_of(id, copied, &MsgAction::ALL, on)
}

/// [`message_actions`] with only `actions` (a branch's message of yours: copy and branch, UX
/// page `showRa` for `.bb`).
pub fn message_actions_of(
    id: impl Into<SharedString>,
    copied: bool,
    actions: &[MsgAction],
    on: MsgActionHandler,
) -> Div {
    let id: SharedString = id.into();
    let button = |a: MsgAction| {
        let on = on.clone();
        let el = format!("{}-{id}", a.stem());
        let sel = el.clone();
        let group: SharedString = el.clone().into();
        div()
            .id(ElementId::Name(el.into()))
            .debug_selector(move || sel.clone())
            .group(group.clone())
            .size(u(MSG_ACTION))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(6.))
            .cursor_pointer()
            .hover(|s| s.bg(color(MSG_ACTION_HOVER)))
            .tooltip(text_tip(a.tip()))
            .child(
                icon(a.glyph(copied), u(MSG_ACTION_ICON), color(MSG_ACTION_TEXT))
                    .group_hover(group, |s| s.text_color(color(TEXT))),
            )
            // Keeps its press: the message under it would move the cursor or select on it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_: &ClickEvent, w, cx| {
                cx.stop_propagation();
                on(a, w, cx)
            })
    };
    div()
        .flex()
        .gap(u(MSG_ACTION_GAP))
        .children(actions.iter().map(|&a| button(a)))
}

/// Copy, hide, edit under an assistant reply (no branch button).
pub fn reply_actions(id: impl Into<SharedString>, copied: bool, on: ReplyActionHandler) -> Div {
    let id: SharedString = id.into();
    let button = |a: ReplyAction| {
        let on = on.clone();
        let el = format!("{}-{id}", a.stem());
        let sel = el.clone();
        let group: SharedString = el.clone().into();
        div()
            .id(ElementId::Name(el.into()))
            .debug_selector(move || sel.clone())
            .group(group.clone())
            .size(u(MSG_ACTION))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(6.))
            .cursor_pointer()
            .hover(|s| s.bg(color(MSG_ACTION_HOVER)))
            .tooltip(text_tip(a.tip()))
            .child(
                icon(a.glyph(copied), u(MSG_ACTION_ICON), color(MSG_ACTION_TEXT))
                    .group_hover(group, |s| s.text_color(color(TEXT))),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_: &ClickEvent, w, cx| {
                cx.stop_propagation();
                on(a, w, cx)
            })
    };
    div()
        .flex()
        .gap(u(MSG_ACTION_GAP))
        .children(ReplyAction::ALL.map(button))
}

/// How the edit form was left by a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditEnd {
    Cancel,
    Save,
}

/// Which mode the bubble editor is opened in (artifact `editBubble(b, blank)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMode {
    /// Editing the last user message: makes a new attempt, keeping the old one.
    LastAsk,
    /// Editing an older user message: says "the app would branch from here".
    OlderAsk,
    /// Branch button: empty box with placeholder "New message: the current one is kept", Send button.
    BranchNew,
    /// Display-only edit of an assistant reply (M26).
    ReplyEdit,
}

/// Hears Cancel or Save / Send.
pub type EditEndHandler = Rc<dyn Fn(EditEnd, &mut Window, &mut App)>;

/// The note left of the buttons when the edit makes a new attempt (the artifact's `isLastAsk`).
pub const EDIT_NOTE: &str = "a new attempt; the old one is kept";

/// The note left of the buttons when editing an older message (artifact `editBubble`).
pub const EDIT_NOTE_OLDER: &str = "the app would branch from here";

/// The note left of the buttons when editing an assistant reply for display only (M26).
pub const EDIT_NOTE_REPLY: &str = "Display only: Claude still has the original";

/// Placeholder for the new-version box opened by the branch button (artifact `editBubble(b, true)`).
pub const BRANCH_PLACEHOLDER: &str = "New message: the current one is kept";

/// The bubble while it is edited: `editor` (the caller's text field), then the note and Cancel /
/// Save. As wide as `min(column, MSG_EDIT_MAX_W)`; the caller right-aligns it like the bubble.
pub fn message_edit_form(editor: AnyElement, size: f32, on_end: EditEndHandler) -> Div {
    message_edit_form_mode(editor, size, EditMode::LastAsk, on_end)
}

/// The bubble editor in an explicit [`EditMode`].
pub fn message_edit_form_mode(
    editor: AnyElement,
    size: f32,
    mode: EditMode,
    on_end: EditEndHandler,
) -> Div {
    let (note, go_label) = match mode {
        EditMode::LastAsk => (EDIT_NOTE, "Save"),
        EditMode::OlderAsk => (EDIT_NOTE_OLDER, "Save"),
        EditMode::BranchNew => ("", "Send"),
        EditMode::ReplyEdit => (EDIT_NOTE_REPLY, "Save"),
    };
    let button = |end: EditEnd| {
        let on_end = on_end.clone();
        let (label, go) = match end {
            EditEnd::Cancel => ("Cancel", false),
            EditEnd::Save => (go_label, true),
        };
        let sel = format!(
            "edit-{}",
            match end {
                EditEnd::Cancel => "cancel",
                EditEnd::Save => "save",
            }
        );
        div()
            .id(ElementId::Name(sel.clone().into()))
            .debug_selector(move || sel.clone())
            .px(u(11.))
            .py(u(5.))
            .rounded(u(7.))
            .cursor_pointer()
            .child(
                text_w(
                    MSG_EDIT_BUTTON_SIZE,
                    if go {
                        MSG_EDIT_SAVE_TEXT
                    } else {
                        TEXT_SECONDARY
                    },
                    if go {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    },
                )
                .child(label),
            )
            .when(go, |d| {
                d.bg(color(MSG_EDIT_SAVE))
                    .hover(|s| s.bg(color(MSG_EDIT_SAVE_HOVER)))
            })
            .when(!go, |d| d.hover(|s| s.bg(color(MSG_EDIT_BUTTON_HOVER))))
            // Mouse down, not click: the field loses focus on the press, before a click lands.
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                cx.stop_propagation();
                on_end(end, w, cx)
            })
    };
    let reply = mode == EditMode::ReplyEdit;
    let acts = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(u(8.))
        .mt(u(8.))
        .when(!reply, |d| {
            d.child(
                text(MSG_EDIT_NOTE_SIZE, MSG_ACTION_TEXT)
                    .flex_1()
                    .child(note),
            )
        })
        .child(button(EditEnd::Cancel))
        .child(button(EditEnd::Save));
    // A reply is edited in place: the full message width, no box, no note (UX page
    // `.cwin .rediting`, `editReply`).
    if reply {
        return div()
            .debug_selector(|| "edit-form".to_string())
            .w_full()
            .child(editor)
            .child(acts);
    }
    div().w_full().flex().justify_end().child(
        div()
            .debug_selector(|| "edit-form".to_string())
            .w_full()
            .max_w(u(MSG_EDIT_MAX_W))
            .px(u(12.))
            .py(u(10.))
            .rounded(u(size * 1.2))
            .bg(color(WINDOW_RAISED))
            .child(editor)
            .child(acts),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_is_retry_edit_copy_branch_110_px_wide() {
        let tips: Vec<_> = MsgAction::ALL.iter().map(|a| a.tip()).collect();
        assert_eq!(tips, ["Retry", "Edit", "Copy", "Branch from this message"]);
        assert_eq!(message_actions_w(), 110.);
    }

    #[test]
    fn the_reply_row_is_copy_hide_edit_with_no_branch_button() {
        let stems: Vec<_> = ReplyAction::ALL.iter().map(|a| a.stem()).collect();
        assert_eq!(stems, ["rcopy", "rhide", "redit"]);
        assert_eq!(reply_actions_w(), 82.);
        assert_eq!(ReplyAction::Copy.glyph(true), Icon::Check);
        assert_eq!(ReplyAction::Hide.glyph(false), Icon::EyeOff);
        assert_eq!(ReplyAction::Edit.glyph(false), Icon::MsgEdit);
    }

    #[test]
    fn copied_swaps_only_the_copy_glyph_for_the_tick() {
        assert_eq!(MsgAction::Copy.glyph(true), Icon::Check);
        assert_eq!(MsgAction::Copy.glyph(false), Icon::MsgCopy);
        assert_eq!(MsgAction::Retry.glyph(true), Icon::MsgRetry);
    }
}
