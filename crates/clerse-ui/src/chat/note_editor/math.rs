use clerse_math::cursor::Cursor;
use clerse_math::edit::may_start;
use clerse_math::flow::Sizes;

use super::*;
use crate::chat::text_pos::fit;

pub(super) struct MathField {
    pub(super) editor: Editor,
    text: String,
    sizes: Sizes,
    version: usize,
    page: Option<(usize, Pixels, ui::TextLook, Rc<ui::FormulaPage>)>,
    pub(super) origin: Point<Pixels>,
    began_in_text: bool,
}

impl MathField {
    fn new(editor: Editor, began_in_text: bool) -> Self {
        let mut field = Self {
            text: editor.text(),
            editor,
            sizes: Sizes::default(),
            version: 0,
            page: None,
            origin: Point::default(),
            began_in_text,
        };
        field.after();
        field
    }

    fn read(text: &str, caret: usize) -> Option<Self> {
        if !text.contains("\\(") {
            return None;
        }
        let editor = Editor::load(text);
        if !editor.doc().has_math() {
            return None;
        }
        let mut field = Self::new(editor, false);
        field.put_caret(caret);
        Some(field)
    }

    pub(super) fn of_plain(text: &str, selection: Range<usize>) -> Self {
        let mut editor = Editor::typed(text);
        let place = |byte: usize| Cursor::top(text[..byte].chars().count());
        editor.place(place(selection.start), false);
        if selection.end != selection.start {
            editor.place(place(selection.end), true);
        }
        Self::new(editor, true)
    }

    fn after(&mut self) -> bool {
        let cursor = self.editor.cursor().clone();
        let was = self.sizes.clone();
        self.sizes.follow(self.editor.doc(), Some(&cursor));
        let text = self.editor.text();
        let is_changed = text != self.text;
        self.text = text;
        self.version += usize::from(is_changed || self.sizes != was);
        is_changed
    }

    fn apply<R>(&mut self, change: impl FnOnce(&mut Editor) -> R) -> bool {
        change(&mut self.editor);
        self.version += 1;
        self.after()
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn byte_of(&self, cursor: &Cursor) -> usize {
        let doc = self.editor.doc();
        let at = cursor.top_index();
        let is_in_formula = doc.cells.get(at).is_some_and(|c| c.math.is_some())
            && (!cursor.path.is_empty() || doc.run_of(at).start < at);
        doc.byte_at(if is_in_formula {
            doc.run_of(at).end
        } else {
            at
        })
    }

    pub(super) fn caret(&self) -> usize {
        self.byte_of(self.editor.cursor())
    }

    pub(super) fn put_caret(&mut self, byte: usize) {
        let at = self.editor.doc().place_at(byte);
        self.editor.place(Cursor::top(at), false);
        self.after();
    }

    fn select(&mut self, bytes: &Range<usize>) {
        let doc = self.editor.doc();
        let (from, to) = (doc.place_at(bytes.start), doc.place_at(bytes.end));
        self.editor.place(Cursor::top(from), false);
        self.editor.place(Cursor::top(to), true);
    }

    pub(super) fn page(
        &mut self,
        look: ui::TextLook,
        width: Pixels,
        window: &Window,
        cx: &mut App,
    ) -> Rc<ui::FormulaPage> {
        if let Some((version, of, kept, page)) = &self.page
            && (*version, *of) == (self.version, width)
            && *kept == look
        {
            return page.clone();
        }
        let doc = self.editor.doc();
        let page = ui::FormulaPage::new(doc, &self.sizes, look.clone(), width, window, cx);
        let page = Rc::new(page);
        self.page = Some((self.version, width, look, page.clone()));
        page
    }

    pub(super) fn drawn(&self) -> Option<&ui::FormulaPage> {
        self.page.as_ref().map(|(.., page)| &**page)
    }

    fn in_page(&self, at: Point<Pixels>) -> (f32, f32) {
        let at = at - self.origin;
        (f32::from(at.x), f32::from(at.y))
    }

    pub(super) fn cursor_at(&self, at: Point<Pixels>) -> Option<Cursor> {
        let (x, y) = self.in_page(at);
        self.drawn()?.page.hit(&self.editor.stops(), x, y)
    }

    fn dots_at(&self, at: Point<Pixels>) -> Option<Range<usize>> {
        let (page, (x, y)) = (self.drawn()?, self.in_page(at));
        self.editor.unsure().into_iter().find(|range| {
            let areas = page.under(range);
            (areas.iter()).any(|a| a.x <= x && x <= a.x + a.w && a.y <= y && y <= a.y + a.h)
        })
    }

    pub(super) fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        let caret = self.drawn()?.caret(self.editor.cursor())?;
        Some(Bounds::new(self.origin + caret.origin, caret.size))
    }

    pub(super) fn middle_of_line(&self, byte: usize) -> Option<Pixels> {
        let at = Cursor::top(self.editor.doc().place_at(byte));
        let caret = self.drawn()?.caret(&at)?;
        Some(self.origin.y + caret.center().y)
    }
}

impl NoteEditor {
    pub(super) fn read_math(&self, text: &str, caret: usize) -> Option<Box<MathField>> {
        let takes_math = self.field.is_some_and(|f| f.math);
        let field = takes_math.then(|| MathField::read(text, caret))??;
        Some(Box::new(field))
    }

    fn after_math(&mut self, is_changed: bool, cx: &mut Context<Self>) {
        self.wanted_x = None;
        self.scroll_to_caret = true;
        if is_changed {
            cx.emit(NoteEvent::Edited);
        }
        cx.notify();
    }

    pub(super) fn change_math<R>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Editor) -> R,
    ) -> bool {
        let Some(field) = &mut self.math else {
            return false;
        };
        let is_changed = field.apply(change);
        self.after_math(is_changed, cx);
        true
    }

    pub(super) fn move_in_math(
        &mut self,
        cx: &mut Context<Self>,
        go: impl FnOnce(&mut Editor),
    ) -> bool {
        let Some(field) = &mut self.math else {
            return false;
        };
        go(&mut field.editor);
        let is_changed = field.after();
        self.after_math(is_changed, cx);
        true
    }

    pub(super) fn change_if_math(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Editor),
    ) -> bool {
        if !self.field.is_some_and(|f| f.math) {
            return false;
        }
        let Some((text, selection)) = self.buf.settled() else {
            return false;
        };
        let mut field = MathField::of_plain(text, selection);
        field.apply(change);
        if !field.editor.doc().has_math() && field.editor.unsure().is_empty() {
            return false;
        }
        self.buf.drop_preedit();
        self.math = Some(Box::new(field));
        self.undone_math = None;
        self.after_math(true, cx);
        true
    }

    fn room(&self) -> usize {
        let most = self.field.map_or(usize::MAX, |f| f.max_chars);
        match most {
            usize::MAX => usize::MAX,
            most => most.saturating_sub(self.text().chars().count()),
        }
    }

    pub(super) fn type_math(
        &mut self,
        range: Option<Range<usize>>,
        typed: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let typed = fit(typed, self.room());
        if let Some(field) = &mut self.math {
            field.editor.unmark();
            if let Some(range) = range {
                field.select(&range);
            }
            return self.change_math(cx, |e| match typed {
                "" if e.selection().is_some() => e.backspace(),
                typed => e.type_text(typed),
            });
        }
        let at = self.buf.selection().start;
        let text = self.buf.text();
        range.is_none()
            && typed.chars().any(|c| may_start(text, at, c))
            && self.change_if_math(cx, |e| e.type_text(typed))
    }

    pub(super) fn paste_math(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let text = fit(text, self.room());
        if self.change_math(cx, |e| e.paste(text)) {
            return true;
        }
        let may_hold = |text: &str| text.contains("\\(") || text.contains("\\)");
        may_hold(text) && self.change_if_math(cx, |e| e.paste(text))
    }

    pub(super) fn undo_math(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(field) = &mut self.math else {
            return false;
        };
        let mut is_undone = false;
        let is_changed = field.apply(|e| is_undone = e.undo());
        if !is_undone && field.began_in_text {
            self.undone_math = self.math.take();
            return false;
        }
        self.after_math(is_changed, cx);
        true
    }

    pub(super) fn redo_math(&mut self, cx: &mut Context<Self>) -> bool {
        self.math = self.undone_math.take();
        self.change_math(cx, Editor::redo)
    }

    pub(super) fn step_row_in_math(&mut self, down: bool, select: bool, cx: &mut Context<Self>) {
        let Some(field) = &mut self.math else { return };
        field.editor.keep_marked();
        let Some(page) = field.drawn() else { return };
        let (doc, cursor) = (field.editor.doc(), field.editor.cursor());
        let Some((_, spot)) = page.page.spot(cursor) else {
            return;
        };
        let x = *self.wanted_x.get_or_insert(px(spot.x));
        let by = if down { 1 } else { -1 };
        let stops = field.editor.stops();
        let to = (page.page).above_or_below(doc, &stops, cursor, by, f32::from(x));
        let is_edge = to.is_none();
        let end = if down { doc.cells.len() } else { 0 };
        let to = to.unwrap_or(Cursor::top(end));
        self.move_in_math(cx, |e| e.place(to, select));
        self.wanted_x = Some(x);
        if is_edge && !select && self.field.is_some_and(|f| f.enter == Enter::Send) {
            cx.emit(HistoryStep(if down { 1 } else { -1 }));
        }
    }

    pub(super) fn press_dots(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let range = self.math.as_ref().and_then(|m| m.dots_at(at));
        range.is_some_and(|range| self.change_math(cx, |e| e.toggle_at(range)))
    }

    pub(super) fn settle(&mut self) -> bool {
        match &mut self.math {
            Some(field) => field.apply(Editor::keep_marked),
            None => self.buf.settle(),
        }
    }

    pub(super) fn selected(&self) -> String {
        match &self.math {
            Some(field) => field.editor.copy().unwrap_or_default(),
            None => self.buf.selected_text().into(),
        }
    }

    pub(super) fn selection(&self) -> Range<usize> {
        let Some(field) = &self.math else {
            return self.buf.selection();
        };
        match field.editor.selection() {
            Some((path, range)) if path.is_empty() => {
                let doc = field.editor.doc();
                doc.byte_at(range.start)..doc.byte_at(range.end)
            }
            _ => field.caret()..field.caret(),
        }
    }

    pub(super) fn marked(&self) -> Option<Range<usize>> {
        let Some(field) = &self.math else {
            return self.buf.marked();
        };
        let range = field.editor.marked()?;
        if !field.editor.cursor().path.is_empty() {
            return Some(field.caret()..field.caret());
        }
        let doc = field.editor.doc();
        Some(doc.byte_at(range.start)..doc.byte_at(range.end))
    }
}
