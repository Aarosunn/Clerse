use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsgAction {
    Retry,
    Edit,
    Copy,
    Branch,
}

impl MsgAction {
    pub const ALL: [MsgAction; 4] = [
        MsgAction::Retry,
        MsgAction::Edit,
        MsgAction::Copy,
        MsgAction::Branch,
    ];

    pub fn tip(self) -> &'static str {
        match self {
            MsgAction::Retry => "Retry",
            MsgAction::Edit => "Edit",
            MsgAction::Copy => "Copy",
            MsgAction::Branch => "Branch from this message",
        }
    }

    /// Its `debug_selector` is `<stem>-<id>`.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyAction {
    Copy,
    Hide,
    Edit,
}

impl ReplyAction {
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

type ActionHandler<A> = Rc<dyn Fn(A, &mut Window, &mut App)>;

pub type MsgActionHandler = ActionHandler<MsgAction>;

pub type ReplyActionHandler = ActionHandler<ReplyAction>;

/// `id` is one per message; `copied`: the copy button shows the tick.
pub fn message_actions(id: impl Into<SharedString>, copied: bool, on: MsgActionHandler) -> Div {
    message_actions_of(id, copied, &MsgAction::ALL, on)
}

/// [`message_actions`] with only `actions`.
pub fn message_actions_of(
    id: impl Into<SharedString>,
    copied: bool,
    actions: &[MsgAction],
    on: MsgActionHandler,
) -> Div {
    action_row(
        id.into(),
        actions,
        |a| (a.stem(), a.tip(), a.glyph(copied)),
        on,
    )
}

pub fn reply_actions(
    id: impl Into<SharedString>,
    copied: bool,
    actions: &[ReplyAction],
    on: ReplyActionHandler,
) -> Div {
    action_row(
        id.into(),
        actions,
        |a| (a.stem(), a.tip(), a.glyph(copied)),
        on,
    )
}

fn action_row<A: Copy + 'static>(
    id: SharedString,
    actions: &[A],
    of: impl Fn(A) -> (&'static str, &'static str, Icon),
    on: ActionHandler<A>,
) -> Div {
    let button = |a: A| {
        let on = on.clone();
        let (stem, tip, glyph) = of(a);
        let el = format!("{stem}-{id}");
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
            .tooltip(text_tip(tip))
            .child(
                icon(glyph, u(MSG_ACTION_ICON), color(MSG_ACTION_TEXT))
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
        .children(actions.iter().copied().map(button))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditEnd {
    Cancel,
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMode {
    Ask,
    /// Changes what is shown, not what the model has.
    ReplyEdit,
}

pub type EditEndHandler = Rc<dyn Fn(EditEnd, &mut Window, &mut App)>;

pub const EDIT_NOTE: &str = "replaces the answer and everything after it";

pub const EDIT_NOTE_REPLY: &str = "Display only: Claude still has the original";

/// `editor`: the caller's text field.
pub fn message_edit_form_mode(
    editor: AnyElement,
    size: f32,
    mode: EditMode,
    on_end: EditEndHandler,
) -> Div {
    let (note, go_label) = match mode {
        EditMode::Ask => (EDIT_NOTE, "Save"),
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
            // The press, not the click: the press takes the focus from the field, before a click
            // lands.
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
                    .debug_selector(|| "edit-note".to_string())
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .child(note),
            )
        })
        .child(button(EditEnd::Cancel))
        .child(button(EditEnd::Save));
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
        assert_eq!(4. * MSG_ACTION + 3. * MSG_ACTION_GAP, 110.);
    }

    #[test]
    fn the_reply_row_is_copy_hide_edit_with_no_branch_button() {
        let stems: Vec<_> = ReplyAction::ALL.iter().map(|a| a.stem()).collect();
        assert_eq!(stems, ["rcopy", "rhide", "redit"]);
        assert_eq!(3. * MSG_ACTION + 2. * MSG_ACTION_GAP, 82.);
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
