use clerse_math::cursor::Cursor;
use clerse_math::edit::may_start;
use clerse_math::flow::Sizes;
use clerse_math::page::Stand;

use super::*;
use crate::chat::text_pos::fit;

struct Kept {
    version: usize,
    width: Pixels,
    look: ui::TextLook,
    page: Rc<ui::FormulaPage>,
    unsure: Vec<Range<usize>>,
}

pub(super) struct MathField {
    pub(super) editor: Editor,
    text: String,
    before_composing: Option<String>,
    sizes: Sizes,
    version: usize,
    page: Option<Kept>,
    stand: Option<(usize, Stand)>,
    pub(super) origin: Point<Pixels>,
    began_in_text: bool,
}

impl MathField {
    fn new(editor: Editor, began_in_text: bool) -> Self {
        let mut field = Self {
            text: editor.text(),
            before_composing: None,
            editor,
            sizes: Sizes::default(),
            version: 0,
            page: None,
            stand: None,
            origin: Point::default(),
            began_in_text,
        };
        field.after();
        field
    }

    fn read(text: &str, caret: usize, most: usize) -> Option<Self> {
        if !text.contains("\\(") {
            return None;
        }
        let mut editor = Editor::load(text);
        if !editor.doc().has_math() {
            return None;
        }
        limit(&mut editor, most);
        let mut field = Self::new(editor, false);
        field.put_caret(caret);
        Some(field)
    }

    pub(super) fn of_plain(
        text: &str,
        selection: Range<usize>,
        by_hand: Range<usize>,
        most: usize,
    ) -> Self {
        let count = |byte: usize| text[..byte].chars().count();
        let mut editor = Editor::typed_in(text, count(by_hand.start)..count(by_hand.end));
        limit(&mut editor, most);
        let place = |byte: usize| Cursor::top(count(byte));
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
        let now = self.editor.text();
        let is_new = now != self.text;
        let before = std::mem::replace(&mut self.text, now);
        self.version += usize::from(is_new || self.sizes != was);
        let before = self.before_composing.take().unwrap_or(before);
        if self.editor.is_composing() {
            self.before_composing = Some(before);
            return false;
        }
        before != self.text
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
        if let Some(kept) = &self.page
            && (kept.version, kept.width) == (self.version, width)
            && kept.look == look
        {
            return kept.page.clone();
        }
        let doc = self.editor.doc();
        let page = ui::FormulaPage::new(doc, &self.sizes, look.clone(), width, window, cx);
        let page = Rc::new(page);
        self.page = Some(Kept {
            version: self.version,
            width,
            look,
            page: page.clone(),
            unsure: self.editor.unsure(),
        });
        page
    }

    fn page_now(&mut self, window: &Window, cx: &mut App) -> Option<Rc<ui::FormulaPage>> {
        let kept = self.page.as_ref()?;
        let (width, look) = (kept.width, kept.look.clone());
        Some(self.page(look, width, window, cx))
    }

    fn row(&self) -> Option<usize> {
        let (version, stand) = self.stand.as_ref()?;
        let is_there = *version == self.version && stand.cursor == *self.editor.cursor();
        is_there.then_some(stand.line)
    }

    fn stand_at(&mut self, stand: Stand, select: bool) -> bool {
        self.editor.place(stand.cursor.clone(), select);
        let is_changed = self.after();
        self.stand = Some((self.version, stand));
        is_changed
    }

    pub(super) fn drawn(&self) -> Option<&ui::FormulaPage> {
        self.page.as_ref().map(|kept| &*kept.page)
    }

    pub(super) fn unsure(&self) -> &[Range<usize>] {
        self.page.as_ref().map_or(&[], |kept| &kept.unsure)
    }

    fn in_page(&self, at: Point<Pixels>) -> (f32, f32) {
        let at = at - self.origin;
        (f32::from(at.x), f32::from(at.y))
    }

    pub(super) fn stand_under(&self, at: Point<Pixels>) -> Option<Stand> {
        let (x, y) = self.in_page(at);
        self.drawn()?.page.hit(&self.editor.stops(), x, y)
    }

    fn dots_at(&self, at: Point<Pixels>) -> Option<Range<usize>> {
        let (page, (x, y)) = (self.drawn()?, self.in_page(at));
        let mut unsure = self.unsure().iter();
        let found = unsure.find(|range| {
            let areas = page.under(range);
            (areas.iter()).any(|a| a.x <= x && x <= a.x + a.w && a.y <= y && y <= a.y + a.h)
        });
        found.cloned()
    }

    pub(super) fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        let caret = self.drawn()?.caret(self.editor.cursor(), self.row())?;
        Some(Bounds::new(self.origin + caret.origin, caret.size))
    }

    pub(super) fn middle_of_line(&self, byte: usize) -> Option<Pixels> {
        let at = Cursor::top(self.editor.doc().place_at(byte));
        let caret = self.drawn()?.caret(&at, None)?;
        Some(self.origin.y + caret.center().y)
    }
}

impl NoteEditor {
    pub(super) fn read_math(&self, text: &str, caret: usize) -> Option<Box<MathField>> {
        let of = self.field.filter(|f| f.math)?;
        let field = MathField::read(text, caret, of.max_chars)?;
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
        field.stand = None;
        let is_changed = field.after();
        self.after_math(is_changed, cx);
        true
    }

    pub(super) fn change_if_math(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Editor),
    ) -> bool {
        let Some(of) = self.field.filter(|f| f.math) else {
            return false;
        };
        let Some((text, selection)) = self.buf.settled() else {
            return false;
        };
        let mut field = MathField::of_plain(text, selection, self.buf.by_hand(), of.max_chars);
        field.apply(change);
        if !field.editor.doc().has_math() && field.editor.unsure().is_empty() {
            return false;
        }
        self.buf.drop_preedit();
        self.buf.forget_redo();
        self.math = Some(Box::new(field));
        self.undone_math = None;
        self.after_math(true, cx);
        true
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
            field.editor.keep_marked();
            field.select(range);
        }
        let typed = fit(typed, self.room());
        if self.math.is_some() {
            return self.change_math(cx, |e| e.commit(typed));
        }
        let Some((text, selection)) = self.buf.settled() else {
            return false;
        };
        let at = selection.start.min(selection.end);
        range.is_none()
            && typed.chars().any(|c| may_start(text, at, c))
            && self.change_if_math(cx, |e| e.commit(typed))
    }

    pub(super) fn mark_math(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) -> bool {
        let range = self.other_place(range);
        let Some(field) = &mut self.math else {
            return false;
        };
        if let Some(range) = &range {
            field.editor.keep_marked();
            field.select(range);
        }
        let text = fit(text, self.room());
        let count = |byte: usize| text[..byte.min(text.len())].chars().count();
        let selected = selected.map(|s| count(s.start)..count(s.end));
        self.change_math(cx, |e| e.mark(text, selected))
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
        let Some(page) = field.page_now(window, cx) else {
            return;
        };
        let Some(from) = page.stand(field.editor.cursor(), field.row()) else {
            return;
        };
        let (doc, page) = (field.editor.doc(), &page.page);
        let Some(spot) = page.spot_at(&from) else {
            return;
        };
        let x = *self.wanted_x.get_or_insert(px(spot.x));
        let by = if down { 1 } else { -1 };
        let stops = field.editor.stops();
        let to = page.above_or_below(doc, &stops, &from, by, f32::from(x));
        let is_edge = to.is_none();
        let end = Cursor::top(if down { doc.cells.len() } else { 0 });
        let to = to.or_else(|| page.stand(&end, None));
        let is_changed = to.is_some_and(|to| field.stand_at(to, select));
        self.after_math(is_changed, cx);
        self.wanted_x = Some(x);
        if is_edge && !select && self.field.is_some_and(|f| f.enter == Enter::Send) {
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
        field.page_now(window, cx);
        if let Some(to) = field.stand_under(at) {
            let is_changed = field.stand_at(to, select);
            self.after_math(is_changed, cx);
        }
        true
    }

    pub(super) fn press_dots(
        &mut self,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let range = self.math.as_mut().and_then(|field| {
            field.page_now(window, cx);
            field.dots_at(at)
        });
        range.is_some_and(|range| self.change_math(cx, |e| e.toggle_at(range)))
    }

    pub(super) fn settle(&mut self) -> bool {
        match &mut self.math {
            Some(field) => field.editor.is_composing() && field.apply(Editor::keep_marked),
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
            Some(field) => field.editor.copy().unwrap_or_default(),
            None => self.buf.selected_text().into(),
        }
    }

    pub(super) fn selection(&self) -> Range<usize> {
        let Some(field) = &self.math else {
            return self.buf.selection();
        };
        let Some((path, range)) = field.editor.selection() else {
            return field.caret()..field.caret();
        };
        let cells = match path.first() {
            Some(step) => step.node..step.node + 1,
            None => range,
        };
        let doc = field.editor.doc();
        let start = match doc.cells[cells.start].math {
            Some(_) => doc.run_of(cells.start).start,
            None => cells.start,
        };
        doc.byte_at(start)..field.byte_of(&Cursor::top(cells.end))
    }

    pub(super) fn marked(&self) -> Option<Range<usize>> {
        let Some(field) = &self.math else {
            return self.buf.marked();
        };
        let (path, range) = field.editor.marked()?;
        if !path.is_empty() {
            return Some(field.caret()..field.caret());
        }
        let doc = field.editor.doc();
        Some(doc.byte_at(range.start)..doc.byte_at(range.end))
    }

    pub fn put_in_front(&mut self, words: &str, cx: &mut Context<Self>) {
        let words = words.to_string();
        if self.change_math(cx, |e| e.put_in_front(&words)) {
            return;
        }
        let at = words.len() + self.caret();
        self.fill_at(words + self.text(), at);
        cx.notify();
    }
}

fn limit(editor: &mut Editor, most: usize) {
    if most < usize::MAX {
        editor.limit(most);
    }
}
