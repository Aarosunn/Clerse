use clerse_math::cursor::Cursor;
use clerse_math::edit::{self, Editor, Kind, can_be_math, may_start};
use clerse_math::flow::Sizes;
use clerse_math::page::Stand;

use super::*;
use clerse_theme::sprig::Action;

pub const MATH: Typing = Typing {
    action: Action {
        name: "math",
        key: "ctrl-shift-m",
    },
    button: button_over,
    open_box: open,
};

fn button_over(text: &str, selection: &Range<usize>) -> Option<Button> {
    let count = |at: usize| text[..at].chars().count();
    let range = count(selection.start)..count(selection.end);
    let chars: Vec<char> = text.chars().collect();
    can_be_math(&chars, &range).then(|| button_to(Kind::Math))
}

fn button_to(kind: Kind) -> Button {
    Button {
        label: match kind {
            Kind::Math => "Math",
            Kind::Text => "Text",
        },
        action: MATH.action.name,
    }
}

fn open(new: &NewBox) -> Option<Box<dyn BoxEditor>> {
    let field = match &new.start {
        Start::Loaded { caret } => MathField::read(new.text, *caret, new.max_chars)?,
        Start::Typed {
            anchor,
            caret,
            by_hand,
            edit,
        } => {
            let at = *anchor.min(caret);
            let may_begin = match edit {
                Edit::Type(typed) => typed.chars().any(|c| may_start(new.text, at, c)),
                Edit::Paste(text) => text.contains("\\(") || text.contains("\\)"),
                Edit::Act(name) => *name == MATH.action.name,
                _ => false,
            };
            if !may_begin {
                return None;
            }
            let selection = *anchor..*caret;
            let by_hand = by_hand.clone();
            let mut field = MathField::of_plain(new.text, selection, by_hand, new.max_chars);
            field.edit(edit);
            let editor = &field.editor;
            if !editor.doc().has_math() && editor.unsure().is_empty() {
                return None;
            }
            field
        }
    };
    Some(Box::new(field))
}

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

    fn of_plain(text: &str, selection: Range<usize>, by_hand: Range<usize>, most: usize) -> Self {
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

    pub(super) fn moved(&mut self, go: impl FnOnce(&mut Editor)) -> bool {
        go(&mut self.editor);
        self.stand = None;
        self.after()
    }

    fn byte_of(&self, cursor: &Cursor) -> usize {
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

    fn page(
        &mut self,
        look: &ui::TextLook,
        width: Pixels,
        window: &Window,
        cx: &mut App,
    ) -> Rc<ui::FormulaPage> {
        if let Some(kept) = &self.page
            && (kept.version, kept.width) == (self.version, width)
            && kept.look == *look
        {
            return kept.page.clone();
        }
        let doc = self.editor.doc();
        let page = ui::FormulaPage::new(doc, &self.sizes, look.clone(), width, window, cx);
        let page = Rc::new(page);
        self.page = Some(Kept {
            version: self.version,
            width,
            look: look.clone(),
            page: page.clone(),
            unsure: self.editor.unsure(),
        });
        page
    }

    fn page_now(&mut self, window: &Window, cx: &mut App) -> Option<Rc<ui::FormulaPage>> {
        let kept = self.page.as_ref()?;
        let (width, look) = (kept.width, kept.look.clone());
        Some(self.page(&look, width, window, cx))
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

    fn unsure(&self) -> &[Range<usize>] {
        self.page.as_ref().map_or(&[], |kept| &kept.unsure)
    }

    fn in_page(&self, at: Point<Pixels>) -> (f32, f32) {
        let at = at - self.origin;
        (f32::from(at.x), f32::from(at.y))
    }

    fn stand_under(&self, at: Point<Pixels>) -> Option<Stand> {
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

    fn under(
        &self,
        page: &ui::FormulaPage,
        bounds: Bounds<Pixels>,
        agent: ui::AgentLook,
        window: &mut Window,
    ) {
        if let Some((path, range)) = self.editor.selection() {
            let mut areas = page.page.areas(&path, &range);
            if path.is_empty() {
                let last = areas.len().saturating_sub(1);
                for (row, area) in areas.iter_mut().enumerate() {
                    let left = if row == 0 { area.x } else { 0. };
                    let right = match row == last {
                        true => area.x + area.w,
                        false => f32::from(bounds.size.width),
                    };
                    (area.x, area.w) = (left, (right - left).max(0.));
                }
            }
            page.boxes(&areas, bounds.origin, color_a(TITLE_SELECTION_A), window);
        }
        if let Some((path, marked)) = self.editor.marked() {
            let mut areas = page.page.areas(&path, &marked);
            let thin = f32::from(window.rem_size()) / 16.;
            for area in &mut areas {
                (area.y, area.h) = (area.y + area.h - thin, thin);
            }
            page.boxes(&areas, bounds.origin, color(TEXT), window);
        }
        for unsure in self.unsure() {
            page.dots(unsure, bounds.origin, agent, window);
        }
    }
}

impl BoxEditor for MathField {
    fn text(&self) -> &str {
        &self.text
    }

    fn caret_byte(&self) -> usize {
        self.byte_of(self.editor.cursor())
    }

    fn selected_bytes(&self) -> Range<usize> {
        let Some((path, range)) = self.editor.selection() else {
            return self.caret_byte()..self.caret_byte();
        };
        let cells = match path.first() {
            Some(step) => step.node..step.node + 1,
            None => range,
        };
        let doc = self.editor.doc();
        let start = match doc.cells[cells.start].math {
            Some(_) => doc.run_of(cells.start).start,
            None => cells.start,
        };
        doc.byte_at(start)..self.byte_of(&Cursor::top(cells.end))
    }

    fn selected(&self) -> String {
        self.editor.copy().unwrap_or_default()
    }

    fn composed_bytes(&self) -> Option<Range<usize>> {
        let (path, range) = self.editor.marked()?;
        if !path.is_empty() {
            return Some(self.caret_byte()..self.caret_byte());
        }
        let doc = self.editor.doc();
        Some(doc.byte_at(range.start)..doc.byte_at(range.end))
    }

    fn button(&self) -> Option<Button> {
        self.editor.selection_turns_into().map(button_to)
    }

    fn edit(&mut self, edit: &Edit) -> TextChanged {
        TextChanged(match *edit {
            Edit::Type(text) => self.apply(|e| e.commit(text)),
            Edit::Compose { text, ref selected } => {
                let count = |byte: usize| text[..byte.min(text.len())].chars().count();
                let selected = selected.as_ref().map(|s| count(s.start)..count(s.end));
                self.apply(|e| e.mark(text, selected))
            }
            Edit::Paste(text) => self.apply(|e| e.paste(text)),
            Edit::PutInFront(text) => self.apply(|e| e.put_in_front(text)),
            Edit::Backspace => self.apply(Editor::backspace),
            Edit::Delete => self.apply(Editor::delete),
            Edit::Redo => self.apply(Editor::redo),
            Edit::Act(name) if name == MATH.action.name => self.apply(Editor::toggle),
            Edit::Act(_) => false,
            Edit::Go { to, select } => self.moved(|e| e.go(way(to), select)),
            Edit::SelectAll => self.moved(Editor::select_all),
        })
    }

    fn undo(&mut self) -> Undone {
        let mut is_undone = false;
        let text = TextChanged(self.apply(|e| is_undone = e.undo()));
        match is_undone || !self.began_in_text {
            true => Undone::InBox(text),
            false => Undone::BeforeBox,
        }
    }

    fn settle(&mut self) -> TextChanged {
        TextChanged(self.editor.is_composing() && self.apply(Editor::keep_marked))
    }

    fn select(&mut self, bytes: &Range<usize>) {
        self.editor.keep_marked();
        let doc = self.editor.doc();
        let (from, to) = (doc.place_at(bytes.start), doc.place_at(bytes.end));
        self.editor.place(Cursor::top(from), false);
        self.editor.place(Cursor::top(to), true);
    }

    fn put_caret(&mut self, byte: usize) {
        let at = self.editor.doc().place_at(byte);
        self.editor.place(Cursor::top(at), false);
        self.after();
    }

    fn step_row(
        &mut self,
        down: bool,
        select: bool,
        wanted_x: Option<Pixels>,
        window: &Window,
        cx: &mut App,
    ) -> Option<RowStep> {
        let page = self.page_now(window, cx)?;
        let from = page.stand(self.editor.cursor(), self.row())?;
        let (doc, page) = (self.editor.doc(), &page.page);
        let spot = page.spot_at(&from)?;
        let wanted_x = wanted_x.unwrap_or(px(spot.x));
        let by = if down { 1 } else { -1 };
        let stops = self.editor.stops();
        let to = page.above_or_below(doc, &stops, &from, by, f32::from(wanted_x));
        let at_edge = to.is_none();
        let end = Cursor::top(if down { doc.cells.len() } else { 0 });
        let to = to.or_else(|| page.stand(&end, None));
        Some(RowStep {
            text: TextChanged(to.is_some_and(|to| self.stand_at(to, select))),
            wanted_x,
            at_edge,
        })
    }

    fn press_own(
        &mut self,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut App,
    ) -> Option<TextChanged> {
        self.page_now(window, cx);
        let range = self.dots_at(at)?;
        Some(TextChanged(self.apply(|e| e.toggle_at(range))))
    }

    fn press(
        &mut self,
        at: Point<Pixels>,
        select: bool,
        window: &Window,
        cx: &mut App,
    ) -> Option<TextChanged> {
        self.page_now(window, cx);
        let to = self.stand_under(at)?;
        Some(TextChanged(self.stand_at(to, select)))
    }

    fn height(
        &mut self,
        look: &ui::TextLook,
        width: Pixels,
        window: &Window,
        cx: &mut App,
    ) -> Pixels {
        self.page(look, width, window, cx).height()
    }

    fn place(&mut self, origin: Point<Pixels>) {
        self.origin = origin;
    }

    fn paint(
        &mut self,
        look: &ui::TextLook,
        bounds: Bounds<Pixels>,
        agent: ui::AgentLook,
        window: &mut Window,
        cx: &mut App,
    ) {
        let page = self.page(look, bounds.size.width, window, cx);
        self.under(&page, bounds, agent, window);
        page.paint(bounds.origin, (color(TEXT), agent), window, cx);
    }

    fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        let caret = self.drawn()?.caret(self.editor.cursor(), self.row())?;
        Some(Bounds::new(self.origin + caret.origin, caret.size))
    }

    fn selected_rows(&self) -> Option<Rows> {
        let (path, range) = self.editor.selection()?;
        let areas = self.drawn()?.page.areas(&path, &range);
        let (first, last) = (areas.first()?, areas.last()?);
        Some(Rows {
            start: self.origin + point(px(first.x), px(first.y)),
            bottom: self.origin.y + px(last.y + last.h),
        })
    }

    fn middle_of_line(&self, byte: usize) -> Option<Pixels> {
        let at = Cursor::top(self.editor.doc().place_at(byte));
        let caret = self.drawn()?.caret(&at, None)?;
        Some(self.origin.y + caret.center().y)
    }

    fn byte_under(&self, at: Point<Pixels>) -> Option<usize> {
        Some(self.byte_of(&self.stand_under(at)?.cursor))
    }
}

fn way(go: Go) -> edit::Go {
    match go {
        Go::Left => edit::Go::Left,
        Go::Right => edit::Go::Right,
        Go::LineStart => edit::Go::LineStart,
        Go::LineEnd => edit::Go::LineEnd,
        Go::Start => edit::Go::Start,
        Go::End => edit::Go::End,
    }
}

fn limit(editor: &mut Editor, most: usize) {
    if most < usize::MAX {
        editor.limit(most);
    }
}
