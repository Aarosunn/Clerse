use clerse_math::cursor::Cursor;
use clerse_math::edit::Kind;
use gpui::{ClickEvent, Div, deferred};

use super::*;

const LONGEST: usize = 500;
const GAP: f32 = 5.;

impl NoteEditor {
    pub(super) fn switch_math(&mut self, _: &SwitchMath, _: &mut Window, cx: &mut Context<Self>) {
        if !self.change_math(cx, Editor::toggle) {
            self.change_if_math(cx, Editor::toggle);
        }
    }

    pub(super) fn selection_turns_into(&self) -> Option<Kind> {
        if !self.field.is_some_and(|f| f.math) {
            return None;
        }
        if let Some(field) = &self.math {
            return field.editor.selection_turns_into();
        }
        let selected = self.buf.selected_text();
        let is_short = !selected.is_empty() && selected.len() <= LONGEST;
        if !is_short || selected.contains('\n') {
            return None;
        }
        let (text, selection) = self.buf.settled()?;
        MathField::of_plain(text, selection, 0..0, usize::MAX)
            .editor
            .selection_turns_into()
    }

    fn start_of_selection(&self) -> Option<Point<Pixels>> {
        let Some(field) = &self.math else {
            let layout = self.layout.as_ref()?;
            return Some(layout.point_of(self.buf.selection().start) - layout.origin);
        };
        let (path, range) = field.editor.selection()?;
        let at = Cursor {
            path,
            at: range.start,
        };
        Some(field.drawn()?.caret(&at, None)?.origin)
    }

    pub(super) fn switch_button(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.selecting || !self.focus.is_focused(window) {
            return None;
        }
        let name = match self.selection_turns_into()? {
            Kind::Math => "Math",
            Kind::Text => "Text",
        };
        let mut at = self.start_of_selection()?;
        let hidden_above = self.scroll.as_ref().map_or(px(0.), |s| -s.offset().y);
        at.y = at.y.max(hidden_above);
        let press = cx.listener(|e, _: &ClickEvent, w, cx| e.switch_math(&SwitchMath, w, cx));
        let button = ui::switch_button(name).on_click(press);
        let above = gpui::anchored().anchor(gpui::Corner::BottomLeft);
        let shown = deferred(
            above
                .snap_to_window()
                .child(gpui::div().pb(u(GAP)).child(button)),
        );
        Some(gpui::div().absolute().left(at.x).top(at.y).child(shown))
    }
}
