//! The window with the colour is the one that gets what is typed. The keyboard's focus says which
//! text field that is, and what moved last leads: when a field gets the keys its window takes the
//! colour, and when another window takes the colour the field gives up the keys.

use super::*;
use crate::derive::LitOn;

/// The text field with the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    /// The message box: there is one, and it is the selected window's.
    Box,
    /// One of this window's own: a note, a step, a message or description being edited, an answer.
    Of(WinId),
}

impl Workbench {
    fn field_with_keys(&self, window: &Window, cx: &App) -> Option<Field> {
        if !self.on_canvas() {
            return None;
        }
        if self.input.read(cx).focus.is_focused(window) {
            return Some(Field::Box);
        }
        let reply = (self.perm_reply.as_ref())
            .filter(|r| r.input.read(cx).focus.is_focused(window))
            .map(|r| r.win);
        let edit = || {
            Some(
                self.msg_edit
                    .as_ref()
                    .filter(|e| e.focused(window, cx))?
                    .win(),
            )
        };
        let about = || {
            let e = self.about_edit.as_ref()?;
            e.editor
                .read(cx)
                .focus
                .is_focused(window)
                .then_some(e.win())
        };
        let btw = || {
            let panel = self.btw.panel.as_ref()?;
            self.btw_focused(window, cx).then_some(panel.win)
        };
        let note = || {
            let mut windows = self.windows.iter();
            let (id, _) = windows.find(|(_, w)| w.read(cx).note_focused(window, cx))?;
            Some(*id)
        };
        let win = reply
            .or_else(edit)
            .or_else(about)
            .or_else(btw)
            .or_else(note);
        win.map(Field::Of)
    }

    /// Whether the window of `field` is drawn with the colour. One that is not drawn has none to give.
    fn has_colour(&self, field: Field) -> bool {
        let s = &self.scene;
        let Field::Of(id) = field else {
            return !s.views_lit;
        };
        let Some(w) = s.windows.iter().find(|w| w.id == id) else {
            return true;
        };
        if let Some(head) = &w.side.head {
            return head.lit;
        }
        let Some(view) = crate::viewer::view_of_win(id) else {
            return s.selected == Some(id) && !s.views_lit;
        };
        let mut tiles = s.sections.iter().filter_map(|s| s.tiled.as_ref());
        let holds = tiles.find_map(|t| t.views.iter().find(|v| v.cards.contains(&id)));
        let lit = match holds {
            Some(v) => v.sel,
            None => (self.live_ref()).is_some_and(|l| {
                l.ui.lit.is_some_and(|l| l.on == LitOn::Card(view)) && s.views_lit
            }),
        };
        w.picked && lit
    }

    /// A View that stands free has the colour, and its text does not have the keys (any more).
    fn card_let_go(&self, field: Option<Field>) -> bool {
        let lit = self.live_ref().and_then(|l| l.ui.lit);
        lit.is_some_and(|l| match l.on {
            LitOn::Card(v) => field != Some(Field::Of(crate::viewer::view_win(v))),
            _ => false,
        })
    }

    /// Once the scene is as the last change left it: the keys and the colour are in one window.
    pub(super) fn settle_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.field_with_keys(window, cx);
        if !self.card_let_go(field) {
            let Some(at) = field.filter(|&f| !self.has_colour(f)) else {
                self.keys_at = field.map(|f| (f, true));
                return;
            };
            // It cannot have the colour: what is typed still goes where the caret is.
            if self.keys_at == Some((at, false)) {
                return;
            }
        }
        // After this frame: what is changed while it is drawn would wait for the next input.
        cx.defer_in(window, |t, w, cx| t.follow_keys(w, cx));
    }

    fn follow_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.field_with_keys(window, cx);
        if self.card_let_go(field) {
            self.unselect_views(cx);
            return;
        }
        let Some(field) = field.filter(|&f| !self.has_colour(f)) else {
            return;
        };
        if self.keys_at == Some((field, true)) {
            // Another window took the colour.
            self.keys_at = None;
            window.focus(&self.focus);
            self.adopt_focus(window, cx);
        } else {
            self.keys_at = Some((field, false));
            match field {
                Field::Box => self.unselect_views(cx),
                Field::Of(id) => self.give_colour(id, cx),
            }
        }
        cx.notify();
    }

    fn give_colour(&mut self, id: WinId, cx: &mut Context<Self>) {
        if let Some(key) = self.side_key(id) {
            return self.select_side(key, cx);
        }
        let Some(view) = crate::viewer::view_of_win(id) else {
            // Selected already, its cursor stays at the message it is on.
            return match self.scene.selected == Some(id) {
                true => self.unselect_views(cx),
                false => self.click_window(id, None, cx),
            };
        };
        self.pick_view(id, cx);
        if let Some(l) = self.live_mut()
            && (l.model.views.iter()).any(|v| v.id == view && v.place.is_some())
        {
            l.light(LitOn::Card(view));
        }
    }
}
