use clerse_math::edit::{Kind, can_be_math};
use gpui::{AvailableSpace, ClickEvent, canvas, deferred};

use super::*;

const GAP: f32 = 5.;

struct Rows {
    start: Point<Pixels>,
    bottom: Pixels,
}

impl NoteEditor {
    pub(super) fn switch_math(&mut self, _: &SwitchMath, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked().is_none() && !self.change_math(cx, Editor::toggle) {
            self.change_if_math(cx, Editor::toggle);
        }
    }

    pub(super) fn selection_turns_into(&self) -> Option<Kind> {
        if let Some(field) = &self.math {
            return field.editor.selection_turns_into();
        }
        let takes_math = self.field.is_some_and(|f| f.math) && self.marked().is_none();
        let selection = self.buf.selection();
        if !takes_math || selection.is_empty() {
            return None;
        }
        let text = self.buf.text();
        let count = |at: usize| text[..at].chars().count();
        let range = count(selection.start)..count(selection.end);
        let chars: Vec<char> = text.chars().collect();
        can_be_math(&chars, &range).then_some(Kind::Math)
    }

    fn selected_rows(&self) -> Option<Rows> {
        if let Some(field) = &self.math {
            let (path, range) = field.editor.selection()?;
            let areas = field.drawn()?.page.areas(&path, &range);
            let (first, last) = (areas.first()?, areas.last()?);
            return Some(Rows {
                start: field.origin + point(px(first.x), px(first.y)),
                bottom: field.origin.y + px(last.y + last.h),
            });
        }
        let layout = self.layout.as_ref()?;
        let Range { start, end } = self.buf.selection();
        let first = layout.point_of(start);
        let next = layout.point_of(next_boundary(self.buf.text(), start));
        let is_at_row_end = next.y > first.y;
        Some(Rows {
            start: match is_at_row_end {
                true => point(layout.origin.x, next.y),
                false => first,
            },
            bottom: layout.point_of(end).y + layout.line_height,
        })
    }

    pub(super) fn switch_button(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if self.selecting || !self.focus.is_focused(window) {
            return None;
        }
        let name = match self.selection_turns_into()? {
            Kind::Math => "Math",
            Kind::Text => "Text",
        };
        let press = cx.listener(|e, _: &ClickEvent, w, cx| e.switch_math(&SwitchMath, w, cx));
        let button = ui::switch_button(name, self.agent).on_click(press);
        let editor = cx.entity();
        let place = move |_, window: &mut Window, cx: &mut App| {
            let rows = editor.read(cx).selected_rows()?;
            let seen = window.content_mask().bounds;
            if rows.bottom <= seen.top() || rows.start.y >= seen.bottom() {
                return None;
            }
            let at = point(rows.start.x, rows.start.y.max(seen.top()));
            let above = gpui::anchored().anchor(gpui::Anchor::BottomLeft);
            let above = above.snap_to_window();
            let above = above.child(gpui::div().pb(u(GAP)).child(button));
            let mut above = deferred(above).into_any_element();
            above.prepaint_as_root(at, AvailableSpace::min_size(), window, cx);
            Some(above)
        };
        let paint = |_, above: Option<gpui::AnyElement>, window: &mut Window, cx: &mut App| {
            if let Some(mut above) = above {
                above.paint(window, cx);
            }
        };
        Some(canvas(place, paint).absolute())
    }
}
