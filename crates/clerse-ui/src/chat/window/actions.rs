//! Under a message of yours (C18): retry / edit / copy while the pointer is on it (artifact
//! `showMa` / `hideMa`, `.mact`), the `‹ n/N ›` pill of a retried message (`attDraw`, `.batt`),
//! and the bubble's edit form while it is edited (`editBubble`). The workbench acts on them
//! (`app::workbench::attempts`); this window only keeps which message shows its actions.

use super::*;
use crate::chat::note_editor::{Enter, Field, NoteEditor};
use clerse_theme::components::{
    Attempts, AttemptsHit, EditEnd, EditMode, MsgAction, ReplyAction, attempts_pill,
    message_actions_of, message_edit_form_mode, reply_actions,
};
use std::time::Duration;

/// The two places that keep a message's buttons up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverPart {
    Message,
    Buttons,
}

/// Which message shows retry / edit / copy: the one under the pointer, kept for
/// `MSG_ACTIONS_HIDE_MS` after the pointer leaves it (long enough to reach the buttons, which hang
/// under the bubble). Messages go by their key, not their index: a new turn folds older tool lines
/// and shifts the indices. Pure: the window feeds it hovers and runs the timer.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct HoverHold {
    shown: Option<RowId>,
    /// The message whose buttons just hid and are fading out (`.mact { transition: opacity
    /// .12s }`): still drawn, going, until the fade's timer ends it.
    leaving: Option<RowId>,
    /// Where the pointer is now. One motion can enter a part and leave another, and gpui may tell
    /// the entered part first: only leaving this one counts as leaving.
    over: Option<(RowId, HoverPart)>,
    /// Bumped by every hover change: a hide timer only acts if nothing happened since it started.
    seq: u64,
}

impl HoverHold {
    pub fn shown(&self) -> Option<RowId> {
        self.shown
    }

    /// The message whose buttons are fading out, if any.
    pub fn leaving(&self) -> Option<RowId> {
        self.leaving
    }

    /// The fade-out of `key` ran its course. True when something was still fading.
    pub fn end_leave(&mut self, key: RowId) -> bool {
        if self.leaving != Some(key) {
            return false;
        }
        self.leaving = None;
        true
    }

    /// The pointer is on this part of message `key`: its buttons show now, any pending hide is off.
    /// True when what shows changed.
    pub fn enter(&mut self, key: RowId, part: HoverPart) -> bool {
        self.seq += 1;
        self.over = Some((key, part));
        self.leaving = None;
        let changed = self.shown != Some(key);
        self.shown = Some(key);
        changed
    }

    /// The pointer left this part of message `key`: the ticket a hide timer hands back to `expire`,
    /// or `None` when it is already on another part (nothing to hide).
    pub fn leave(&mut self, key: RowId, part: HoverPart) -> Option<u64> {
        if self.over != Some((key, part)) {
            return None;
        }
        self.over = None;
        self.seq += 1;
        Some(self.seq)
    }

    /// The hide timer of `ticket` ran out: hide, unless the pointer came back since. True when
    /// that hid the buttons.
    pub fn expire(&mut self, ticket: u64) -> bool {
        if ticket != self.seq || self.shown.is_none() {
            return false;
        }
        self.leaving = self.shown.take();
        true
    }

    /// The thread now has these messages: hide at once if the shown one is gone (a retry put a new
    /// attempt in its place), as its buttons go without a "left".
    pub fn retain(&mut self, keys: &[RowId]) {
        if self.shown.is_some_and(|k| !keys.contains(&k))
            || self.leaving.is_some_and(|k| !keys.contains(&k))
        {
            self.clear();
        }
    }

    /// Hide at once (the message became an editor, or its edit was asked for).
    pub fn clear(&mut self) {
        self.seq += 1;
        self.over = None;
        self.shown = None;
        self.leaving = None;
    }
}

/// The editor in a message's place: no cap worth meeting, the message's own type (`.bedit { font:
/// inherit }`), so its lines stay where they are, and two rows (`min-height: 44px; line-height: 1.45`).
pub fn message_field(mode: EditMode) -> Field {
    Field {
        max_chars: 100_000,
        hint: "",
        size: match mode {
            EditMode::Ask => TYPE_BUBBLE,
            EditMode::ReplyEdit => TYPE_BODY,
        },
        line: 1.45,
        min_h: 44.,
        max_h: None,
        enter: Enter::Save,
        caret: ACCENT_TEXT,
    }
}

impl ThreadWindow {
    /// The editor of the message the workbench opened for editing (or closed): (item, editor, mode).
    pub fn set_msg_edit(&mut self, edit: Option<(usize, Entity<NoteEditor>, EditMode)>) -> bool {
        let id = |e: &Option<(usize, Entity<NoteEditor>, EditMode)>| {
            e.as_ref().map(|(i, e, m)| (*i, e.entity_id(), *m))
        };
        if id(&self.msg_edit) == id(&edit) {
            return false;
        }
        if edit.is_some() {
            // It stands in a row of the thread as it is now.
            self.end_hold();
            self.hover.clear();
        }
        self.msg_edit = edit;
        true
    }

    /// The edit form standing in for user message `i`'s bubble, if it is being edited.
    pub(super) fn msg_editor(&self, i: usize, size: f32) -> Option<AnyElement> {
        let (at, editor, mode) = self.msg_edit.as_ref()?;
        if *at != i {
            return None;
        }
        let on = self.on_event.clone();
        let id = self.win.id;
        Some(
            message_edit_form_mode(
                editor.clone().into_any_element(),
                size,
                *mode,
                Rc::new(move |end: EditEnd, w, cx| on(WinEvent::EditEnd(id, end), w, cx)),
            )
            .into_any_element(),
        )
    }

    /// The counters left of user message `i`, centred on the first [`ATTEMPTS_ALIGN_H`] of its
    /// bubble, further ones below the first (UX `forkPlace`). `None` without one.
    pub(super) fn attempts_beside(&self, i: usize, attempts: &[Attempts]) -> Option<gpui::Div> {
        let (id, row) = (self.win.id, self.row(i));
        let grabs = self.look().is_some_and(|l| l.gives_messages);
        let counter = |(k, a): (usize, &Attempts)| {
            let on = self.on_event.clone();
            let grab = self.on_event.clone();
            let name = match k {
                0 => format!("att-{id}-{i}"),
                _ => format!("att-{id}-{i}-{k}"),
            };
            attempts_pill(
                name,
                a,
                Rc::new(move |hit: AttemptsHit, w, cx| {
                    on(WinEvent::Row(id, row, RowHit::Attempt(k, hit)), w, cx)
                }),
                grabs.then(|| {
                    Rc::new(move |at, w: &mut Window, cx: &mut App| {
                        grab(WinEvent::Row(id, row, RowHit::VersionGrab(k, at)), w, cx)
                    }) as _
                }),
            )
            .flex_none()
        };
        let first = div()
            .h(u(ATTEMPTS_H))
            .flex()
            .flex_col()
            .children(attempts.iter().enumerate().map(counter));
        (!attempts.is_empty()).then(|| {
            div()
                .flex_none()
                .max_h(u(ATTEMPTS_ALIGN_H))
                .flex()
                .flex_col()
                .justify_center()
                .child(first)
        })
    }

    /// What hangs under user message `i` (no layout height: the row's bottom margin is its
    /// room): retry / edit / copy / branch while the message is hovered.
    pub(super) fn under_message(&self, i: usize) -> Vec<AnyElement> {
        let id = self.win.id;
        let mut out = vec![];
        let under = |right: f32| {
            div()
                .absolute()
                .top(gpui::relative(1.))
                .pt(u(MSG_ACTIONS_DROP))
                .right(u(right))
        };
        let editing = self.msg_edit.as_ref().is_some_and(|(at, _, _)| *at == i);
        if self.row_visible(i) && !editing && !self.unsent(i) {
            let on = self.on_event.clone();
            let me = self.me.clone();
            let actions = self.look().map_or(&[][..], |l| l.message_actions);
            let key = self.row(i);
            let row = message_actions_of(
                format!("{id}-{i}"),
                self.copied == Some(key),
                actions,
                Rc::new(move |a: MsgAction, w, cx| {
                    let hit = match a {
                        MsgAction::Retry => RowHit::Retry,
                        MsgAction::Edit => RowHit::Edit,
                        MsgAction::Copy => RowHit::Copy,
                        MsgAction::Branch => RowHit::Branch,
                    };
                    if a == MsgAction::Copy
                        && let Some(me) = me.as_ref().and_then(|m| m.upgrade())
                    {
                        me.update(cx, |t, cx| t.flash_copied(key, cx));
                    }
                    on(WinEvent::Row(id, key, hit), w, cx)
                }),
            )
            .id(("msg-actions", i))
            .on_hover(self.hover_listener(i, HoverPart::Buttons));
            out.push(self.fade_row(i, under(0.).child(row)));
        }
        out
    }

    /// Message `i` is the text of a branch that has no message yet: nothing acts on it.
    fn unsent(&self, i: usize) -> bool {
        let Body::Thread { items, .. } = &self.win.body else {
            return false;
        };
        matches!(items.get(i), Some(Item::User { unsent: true, .. }))
    }

    /// What hangs under assistant reply `i` while hovered: copy, hide, edit (no branch button).
    pub(super) fn under_reply(&self, i: usize) -> Vec<AnyElement> {
        // A reply being edited shows no buttons (UX page: `.rediting` hides `.ract`).
        let editing = self.msg_edit.as_ref().is_some_and(|(at, _, _)| *at == i);
        if !self.row_visible(i) || editing {
            return vec![];
        }
        let id = self.win.id;
        let on = self.on_event.clone();
        let me = self.me.clone();
        let key = self.row(i);
        let row = reply_actions(
            format!("{id}-{i}"),
            self.copied == Some(key),
            self.look().map_or(&[][..], |l| l.reply_actions),
            Rc::new(move |a: ReplyAction, w, cx| {
                let hit = match a {
                    ReplyAction::Copy => RowHit::ReplyCopy,
                    ReplyAction::Hide => RowHit::ReplyHide,
                    ReplyAction::Edit => RowHit::ReplyEdit,
                };
                if a == ReplyAction::Copy
                    && let Some(me) = me.as_ref().and_then(|m| m.upgrade())
                {
                    me.update(cx, |t, cx| t.flash_copied(key, cx));
                }
                on(WinEvent::Row(id, key, hit), w, cx)
            }),
        )
        .id(("reply-actions", i))
        .on_hover(self.hover_listener(i, HoverPart::Buttons));
        vec![
            self.fade_row(
                i,
                div()
                    .absolute()
                    .top(gpui::relative(1.))
                    .pt(u(MSG_ACTIONS_DROP))
                    .left(u(-4.))
                    .child(row),
            ),
        ]
    }

    fn shows_buttons(&self, i: usize) -> bool {
        self.hover.shown().is_some() && self.hover.shown() == self.rows.ids().get(i).copied()
    }

    /// Message `i`'s buttons are drawn: shown, or fading out.
    fn row_visible(&self, i: usize) -> bool {
        let key = self.rows.ids().get(i).copied();
        key.is_some() && (self.hover.shown() == key || self.hover.leaving() == key)
    }

    /// The buttons' row fading in as it shows and out as it hides (`.mact { transition: opacity
    /// .12s }`). The in and out are different elements, so each plays from its own start.
    fn fade_row(&self, i: usize, row: gpui::Div) -> AnyElement {
        use clerse_theme::motion;
        let shown = self.shows_buttons(i);
        let key = self.rows.ids()[i];
        let id = gpui::ElementId::Name(
            format!(
                "mact-{}-{}-{}-{}-{}",
                if shown { "in" } else { "out" },
                self.win.id,
                key.0,
                key.1,
                key.2
            )
            .into(),
        );
        motion::animate_eased(row, id, motion::fast(), motion::ease_css, move |d, t| {
            d.opacity(if shown { t } else { 1. - t })
        })
    }

    /// Hover in / out of message `i` or its buttons.
    pub(super) fn hover_listener(
        &self,
        i: usize,
        part: HoverPart,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let me = self.me.clone();
        let key = self.rows.ids()[i];
        move |hovered, _, cx| {
            if let Some(me) = me.as_ref().and_then(|m| m.upgrade()) {
                me.update(cx, |t, cx| t.msg_hover(key, part, *hovered, cx));
            }
        }
    }

    fn msg_hover(&mut self, key: RowId, part: HoverPart, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            if self.hover.enter(key, part) {
                cx.notify();
            }
            return;
        }
        let Some(ticket) = self.hover.leave(key, part) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let wait = Duration::from_millis(MSG_ACTIONS_HIDE_MS);
            cx.background_executor().timer(wait).await;
            let fading = this
                .update(cx, |t, cx| {
                    let hid = t.hover.expire(ticket);
                    if hid {
                        cx.notify();
                    }
                    hid.then(|| t.hover.leaving()).flatten()
                })
                .ok()
                .flatten();
            let Some(key) = fading else { return };
            cx.background_executor()
                .timer(clerse_theme::motion::dur(crate::chat::items::TURN_FADE_MS))
                .await;
            this.update(cx, |t, cx| {
                if t.hover.end_leave(key) {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The copy button shows its tick for `MSG_COPIED_MS`.
    fn flash_copied(&mut self, row: RowId, cx: &mut Context<Self>) {
        self.copied = Some(row);
        self.copied_seq += 1;
        let ticket = self.copied_seq;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let wait = Duration::from_millis(MSG_COPIED_MS);
            cx.background_executor().timer(wait).await;
            this.update(cx, |t, cx| {
                if t.copied_seq == ticket {
                    t.copied = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}
