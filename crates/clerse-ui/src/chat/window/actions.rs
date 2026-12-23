//! Under a message: its buttons while the pointer is on it, the `‹ n/N ›` pill of its versions, and
//! the edit form. The workbench acts on them (`app::workbench::attempts`).

use super::*;
use crate::chat::note_editor::{Enter, Field, NoteEditor};
use clerse_theme::components::{
    Attempts, AttemptsHit, EditEnd, EditMode, MsgAction, ReplyAction, attempts_pill,
    message_actions_of, message_edit_form_mode, reply_actions,
};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverPart {
    Message,
    Buttons,
}

/// Which message shows its buttons: the one under the pointer, kept for `MSG_ACTIONS_HIDE_MS` after
/// the pointer leaves it. Messages go by their key: a new turn folds older tool lines and shifts
/// the indices.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct HoverHold {
    shown: Option<RowId>,
    leaving: Option<RowId>,
    /// One mouse move runs every hover listener, the one painted last first (gpui `div.rs`), so a
    /// part can be entered before the other is left: only leaving this one counts.
    over: Option<(RowId, HoverPart)>,
    /// Bumped by every hover change: a hide timer only acts if nothing happened since it started.
    seq: u64,
}

impl HoverHold {
    pub fn shown(&self) -> Option<RowId> {
        self.shown
    }

    pub fn leaving(&self) -> Option<RowId> {
        self.leaving
    }

    pub fn end_leave(&mut self, key: RowId) -> bool {
        if self.leaving != Some(key) {
            return false;
        }
        self.leaving = None;
        true
    }

    pub fn enter(&mut self, key: RowId, part: HoverPart) -> bool {
        self.seq += 1;
        self.over = Some((key, part));
        self.leaving = None;
        let changed = self.shown != Some(key);
        self.shown = Some(key);
        changed
    }

    /// The ticket a hide timer hands back to `expire`; `None` when the pointer is already on
    /// another part.
    pub fn leave(&mut self, key: RowId, part: HoverPart) -> Option<u64> {
        if self.over != Some((key, part)) {
            return None;
        }
        self.over = None;
        self.seq += 1;
        Some(self.seq)
    }

    pub fn expire(&mut self, ticket: u64) -> bool {
        if ticket != self.seq || self.shown.is_none() {
            return false;
        }
        self.leaving = self.shown.take();
        true
    }

    /// A shown one that is gone hides at once: nothing tells that the pointer left it.
    pub fn retain(&mut self, keys: &[RowId]) {
        if self.shown.is_some_and(|k| !keys.contains(&k))
            || self.leaving.is_some_and(|k| !keys.contains(&k))
        {
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        self.seq += 1;
        self.over = None;
        self.shown = None;
        self.leaving = None;
    }
}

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

    fn unsent(&self, i: usize) -> bool {
        let Body::Thread { items, .. } = &self.win.body else {
            return false;
        };
        matches!(items.get(i), Some(Item::User { unsent: true, .. }))
    }

    pub(super) fn under_reply(&self, i: usize) -> Vec<AnyElement> {
        let editing = self.msg_edit.as_ref().is_some_and(|(at, _, _)| *at == i);
        if !self.row_visible(i) || editing {
            return vec![];
        }
        let id = self.win.id;
        let on = self.on_event.clone();
        let me = self.me.clone();
        let key = self.row(i);
        // Only a stored message can be hidden or edited.
        let stored = self.nodes.is_empty() || key.0 > 0;
        let actions: Vec<_> = (self.look().map_or(&[][..], |l| l.reply_actions).iter())
            .copied()
            .filter(|a| stored || *a == ReplyAction::Copy)
            .collect();
        let row = reply_actions(
            format!("{id}-{i}"),
            self.copied == Some(key),
            &actions,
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

    fn row_visible(&self, i: usize) -> bool {
        let key = self.rows.ids().get(i).copied();
        key.is_some() && (self.hover.shown() == key || self.hover.leaving() == key)
    }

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
