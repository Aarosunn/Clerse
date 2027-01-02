use super::*;
use crate::chat::text_pos::fit;
use clerse_theme::sprig;

pub(super) fn typings() -> impl Iterator<Item = &'static Typing> {
    let of_sprigs = sprig::on().iter().map(|half| &half.typing);
    of_sprigs.chain([&MATH])
}

impl NoteEditor {
    fn open_box(&self, text: &str, start: Start) -> Option<Box<dyn BoxEditor>> {
        let of = self.field.filter(|f| f.math)?;
        let new = NewBox {
            text,
            max_chars: of.max_chars,
            start,
        };
        typings().find_map(|typing| (typing.open_box)(&new))
    }

    pub(super) fn read_math(&self, text: &str, caret: usize) -> Option<Box<dyn BoxEditor>> {
        self.open_box(text, Start::Loaded { caret })
    }

    pub(super) fn after_math(
        &mut self,
        TextChanged(is_changed): TextChanged,
        cx: &mut Context<Self>,
    ) {
        self.wanted_x = None;
        self.scroll_to_caret = true;
        if is_changed {
            cx.emit(NoteEvent::Edited);
        }
        cx.notify();
    }

    pub(super) fn change_math(&mut self, edit: &Edit, cx: &mut Context<Self>) -> bool {
        let Some(field) = &mut self.math else {
            return false;
        };
        let text = field.edit(edit);
        self.after_math(text, cx);
        true
    }

    fn change_if_math(&mut self, edit: &Edit, cx: &mut Context<Self>) -> bool {
        let Some((text, selection)) = self.buf.settled() else {
            return false;
        };
        let start = Start::Typed {
            anchor: selection.start,
            caret: selection.end,
            by_hand: self.buf.by_hand(),
            edit,
        };
        let Some(field) = self.open_box(text, start) else {
            return false;
        };
        self.buf.drop_preedit();
        self.buf.forget_redo();
        self.math = Some(field);
        self.undone_math = None;
        self.after_math(TextChanged(true), cx);
        true
    }

    pub(super) fn act(&mut self, act: &Act, _: &mut Window, cx: &mut Context<Self>) {
        let edit = Edit::Act(act.0);
        if self.marked().is_none() && !self.change_math(&edit, cx) {
            self.change_if_math(&edit, cx);
        }
    }

    fn room(&self) -> usize {
        let most = self.field.map_or(usize::MAX, |f| f.max_chars);
        if most == usize::MAX {
            return most;
        }
        let gone = match self.marked() {
            Some(marked) => self.text()[marked].chars().count(),
            None => self.selected().chars().count(),
        };
        most.saturating_sub(self.text().chars().count().saturating_sub(gone))
    }

    fn other_place(&self, range: Option<Range<usize>>) -> Option<Range<usize>> {
        let known = [self.marked(), Some(self.selection())];
        range.filter(|range| !known.contains(&Some(range.clone())))
    }

    pub(super) fn type_math(
        &mut self,
        range: Option<Range<usize>>,
        typed: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let range = self.other_place(range);
        if let (Some(field), Some(range)) = (&mut self.math, &range) {
            field.select(range);
        }
        let edit = Edit::Type(fit(typed, self.room()));
        self.change_math(&edit, cx) || range.is_none() && self.change_if_math(&edit, cx)
    }

    pub(super) fn mark_math(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) -> bool {
        let range = self.other_place(range);
        if let (Some(field), Some(range)) = (&mut self.math, &range) {
            field.select(range);
        }
        let text = fit(text, self.room());
        self.change_math(&Edit::Compose { text, selected }, cx)
    }

    pub(super) fn paste_math(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let edit = Edit::Paste(fit(text, self.room()));
        self.change_math(&edit, cx) || self.change_if_math(&edit, cx)
    }

    pub(super) fn undo_math(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(field) = &mut self.math else {
            return false;
        };
        match field.undo() {
            Undone::InBox(text) => {
                self.after_math(text, cx);
                true
            }
            Undone::BeforeBox => {
                self.undone_math = self.math.take();
                false
            }
        }
    }

    pub(super) fn redo_math(&mut self, cx: &mut Context<Self>) -> bool {
        self.math = self.undone_math.take();
        self.change_math(&Edit::Redo, cx)
    }

    pub(super) fn step_row_in_math(
        &mut self,
        down: bool,
        select: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.settle() {
            cx.emit(NoteEvent::Edited);
        }
        let Some(field) = &mut self.math else { return };
        let Some(step) = field.step_row(down, select, self.wanted_x, window, cx) else {
            return;
        };
        self.after_math(step.text, cx);
        self.wanted_x = Some(step.wanted_x);
        if step.at_edge && !select && self.field.is_some_and(|f| f.enter == Enter::Send) {
            cx.emit(HistoryStep(if down { 1 } else { -1 }));
        }
    }

    pub(super) fn press_math(
        &mut self,
        at: Point<Pixels>,
        select: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(field) = &mut self.math else {
            return false;
        };
        if let Some(text) = field.press(at, select, window, cx) {
            self.after_math(text, cx);
        }
        true
    }

    pub(super) fn press_dots(
        &mut self,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let field = self.math.as_mut();
        let pressed = field.and_then(|field| field.press_own(at, window, cx));
        if let Some(text) = pressed {
            self.after_math(text, cx);
        }
        pressed.is_some()
    }

    pub(super) fn settle(&mut self) -> bool {
        match &mut self.math {
            Some(field) => field.settle().0,
            None => {
                let is_edit = self.buf.settle();
                if is_edit {
                    self.undone_math = None;
                }
                is_edit
            }
        }
    }

    pub(super) fn selected(&self) -> String {
        match &self.math {
            Some(field) => field.selected(),
            None => self.buf.selected_text().into(),
        }
    }

    pub(super) fn selection(&self) -> Range<usize> {
        (self.math.as_ref()).map_or_else(|| self.buf.selection(), |field| field.selected_bytes())
    }

    pub(super) fn marked(&self) -> Option<Range<usize>> {
        match &self.math {
            Some(field) => field.composed_bytes(),
            None => self.buf.marked(),
        }
    }

    pub fn put_in_front(&mut self, words: &str, cx: &mut Context<Self>) {
        if self.change_math(&Edit::PutInFront(words), cx) {
            return;
        }
        let at = words.len() + self.caret();
        self.fill_at(words.to_owned() + self.text(), at);
        cx.notify();
    }
}
