mod boxes;
mod field;
mod math;
mod math_text;
mod switch;
mod text;
use boxes::typings;
pub use field::*;
pub use math::MATH;
use math_text::MathText;
use text::NoteText;

use std::{ops::Range, rc::Rc};

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Style, Subscription,
    TextAlign, TextRun, UTF16Selection, Window, actions, fill, point, prelude::*, px, relative,
    size,
};

use super::input::{Backspace, Down, End, HistoryStep, Home, Left, Right, Submit, Submitted, Up};
use super::note_buffer::NoteBuffer;
use super::text_pos::{floor_boundary, next_boundary, range8, utf16_at};
use clerse_theme::components as ui;
use clerse_theme::motion;
use clerse_theme::sprig::{
    BoxEditor, Button, Edit, Go, NewBox, RowStep, Rows, Start, TextChanged, Typing, Undone,
};
use clerse_theme::tokens::{
    ACCENT_TEXT, NOTE_PLACEHOLDER, TEXT, TEXT_PLACEHOLDER, TITLE_SELECTION_A, TYPE_BODY, color,
    color_a, u,
};

actions!(
    note_editor,
    [
        Delete,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectHome,
        SelectEnd,
        TextStart,
        TextEnd,
        SelectTextStart,
        SelectTextEnd,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
        NewLine,
        Cancel
    ]
);

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = note_editor, no_json)]
pub struct Act(pub &'static str);

pub const NOTE_CONTEXT: &str = "NoteEditor";

pub const FIELD_CONTEXT: &str = "NoteField";

pub enum NoteEvent {
    Edited,
    Blurred,
    Submitted,
    Cancelled,
}

impl gpui::EventEmitter<NoteEvent> for NoteEditor {}
impl gpui::EventEmitter<Submitted> for NoteEditor {}
impl gpui::EventEmitter<HistoryStep> for NoteEditor {}
impl gpui::EventEmitter<PasteFiles> for NoteEditor {}
impl gpui::EventEmitter<CopyNothing> for NoteEditor {}

pub struct CopyNothing;

pub struct PasteFiles;

pub fn copied_files(held: &gpui::ClipboardItem) -> Option<&[std::path::PathBuf]> {
    held.entries().iter().find_map(|e| match e {
        gpui::ClipboardEntry::ExternalPaths(files) => Some(files.paths()),
        _ => None,
    })
}

const MIN_H: f32 = 120.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub above: f32,
    pub height: f32,
}

const RECALL_RISE: f32 = 4.;

pub struct NoteEditor {
    pub focus: FocusHandle,
    pub bounds: Bounds<Pixels>,
    view: Option<gpui::EntityId>,
    buf: NoteBuffer,
    math: Option<Box<dyn BoxEditor>>,
    undone_math: Option<Box<dyn BoxEditor>>,
    selecting: bool,
    wanted_x: Option<Pixels>,
    scroll: Option<gpui::ScrollHandle>,
    scroll_to_caret: bool,
    recalls: usize,
    layout: Option<Rc<Layout>>,
    pub room: Room,
    roomy: Option<f32>,
    field: Option<Field>,
    agent: ui::AgentLook,
    pub placeholder: SharedString,
    _focus_watch: [Subscription; 2],
}

struct Layout {
    origin: Point<Pixels>,
    line_height: Pixels,
    lines: Vec<(usize, gpui::WrappedLine)>,
    placeholder: bool,
}

impl Layout {
    fn top(&self, k: usize) -> Pixels {
        self.lines[..k]
            .iter()
            .map(|(_, l)| l.size(self.line_height).height)
            .fold(px(0.), |a, h| a + h)
    }
    fn point_of(&self, at: usize) -> Point<Pixels> {
        if self.placeholder {
            return self.origin;
        }
        let k = self.lines.iter().rposition(|(s, _)| *s <= at).unwrap_or(0);
        let Some((start, line)) = self.lines.get(k) else {
            return self.origin;
        };
        let p = line
            .position_for_index(at - start, self.line_height)
            .unwrap_or_default();
        self.origin + point(p.x, self.top(k) + p.y)
    }
    fn first_row(&self, at: usize) -> bool {
        self.point_of(at).y < self.origin.y + self.line_height
    }
    fn last_row(&self, at: usize) -> bool {
        let Some((_, last)) = self.lines.last() else {
            return true;
        };
        let bottom = self.top(self.lines.len() - 1) + last.size(self.line_height).height;
        self.point_of(at).y + self.line_height >= self.origin.y + bottom
    }
    fn nearer_side(&self, line: &gpui::WrappedLine, i: usize, at: Point<Pixels>) -> usize {
        let whole = &line.unwrapped_layout;
        let row = (at.y / self.line_height) as usize;
        let row_starts = (row
            .checked_sub(1)
            .and_then(|k| line.wrap_boundaries().get(k)))
        .map_or(px(0.), |b| {
            whole.runs[b.run_ix].glyphs[b.glyph_ix].position.x
        });
        let x = row_starts + at.x;
        let start = floor_boundary(&line.text, i);
        let end = next_boundary(&line.text, start);
        match whole.x_for_index(end) - x < x - whole.x_for_index(start) {
            true => end,
            false => start,
        }
    }
    fn index_at(&self, p: Point<Pixels>) -> usize {
        if self.placeholder {
            return 0;
        }
        let rel = p - self.origin;
        let mut k = 0;
        while k + 1 < self.lines.len() && self.top(k + 1) <= rel.y {
            k += 1;
        }
        let Some((start, line)) = self.lines.get(k) else {
            return 0;
        };
        let last_row = line.size(self.line_height).height - self.line_height * 0.5;
        let local = point(
            rel.x.max(px(0.)),
            (rel.y - self.top(k)).clamp(px(0.), last_row),
        );
        let i = match line.index_for_position(local, self.line_height) {
            Ok(i) => self.nearer_side(line, i, local),
            Err(i) => i,
        };
        start + i.min(line.len())
    }
}

impl NoteEditor {
    pub fn new(
        text: &str,
        scroll: Option<gpui::ScrollHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let _focus_watch = [
            cx.on_focus(&focus, window, |_, _, cx| cx.notify()),
            cx.on_blur(&focus, window, |this, _, cx| {
                if this.settle() {
                    cx.emit(NoteEvent::Edited);
                }
                cx.emit(NoteEvent::Blurred);
                cx.notify();
            }),
        ];
        Self {
            focus,
            bounds: Bounds::default(),
            view: None,
            buf: NoteBuffer::new(text),
            math: None,
            undone_math: None,
            selecting: false,
            wanted_x: None,
            scroll,
            scroll_to_caret: false,
            layout: None,
            room: Room::default(),
            field: None,
            agent: ui::AgentLook::Claude,
            roomy: None,
            recalls: 0,
            placeholder: ui::NOTE_HINT.into(),
            _focus_watch,
        }
    }

    pub fn on_screen(&self, window: &Window) -> Bounds<Pixels> {
        let place = self.view.map(|view| window.cached_view_place(view));
        place.unwrap_or_default().bounds(self.bounds)
    }

    pub fn field(text: &str, field: Field, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroll = field.max_h.map(|_| gpui::ScrollHandle::new());
        let mut e = Self::new("", scroll, window, cx);
        e.field = Some(field);
        e.buf = NoteBuffer::limited(text, field.max_chars);
        e.math = e.read_math(text, text.len());
        e.placeholder = field.hint.into();
        e
    }

    pub fn composer(
        placeholder: &str,
        field: Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut e = Self::field("", field, window, cx);
        e.placeholder = placeholder.to_string().into();
        e
    }

    pub fn stand_in(
        &mut self,
        scroll: &gpui::ScrollHandle,
        on: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        self.scroll = Some(scroll.clone());
        if self.roomy != on && self.field.is_some_and(|f| f.enter == Enter::Send) {
            self.roomy = on;
            cx.notify();
        }
    }

    pub fn follow_agent(&mut self, agent: ui::AgentLook, cx: &mut Context<Self>) {
        if self.agent != agent {
            self.agent = agent;
            cx.notify();
        }
    }

    pub fn recall(&mut self, text: String) {
        self.fill(text);
        self.recalls += 1;
    }

    pub fn fill(&mut self, text: String) {
        let at = text.len();
        self.fill_at(text, at);
    }
    pub fn fill_at(&mut self, text: String, caret: usize) {
        self.math = self.read_math(&text, caret);
        self.undone_math = None;
        self.buf = NoteBuffer::new(&text);
        self.buf.move_to(caret, false);
        self.wanted_x = None;
        self.scroll_to_caret = true;
    }
    pub fn caret(&self) -> usize {
        (self.math.as_ref()).map_or_else(|| self.buf.cursor(), |m| m.caret_byte())
    }
    pub fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.buf.replace(Some(range), text);
        cx.emit(NoteEvent::Edited);
        cx.notify();
    }
    pub fn put_caret(&mut self, at: usize, cx: &mut Context<Self>) {
        match &mut self.math {
            Some(m) => m.put_caret(at),
            None => self.buf.move_to(at, false),
        }
        self.wanted_x = None;
        cx.notify();
    }
    pub fn middle_of_line(&self, at: usize) -> Option<Pixels> {
        if let Some(m) = &self.math {
            return m.middle_of_line(at);
        }
        let l = self.layout.as_ref()?;
        Some(l.point_of(at).y + l.line_height / 2.)
    }
    pub fn submit_now(&mut self, cx: &mut Context<Self>) {
        let text = self.text().to_string();
        self.fill(String::new());
        cx.emit(Submitted(text));
        cx.notify();
    }

    pub fn text(&self) -> &str {
        (self.math.as_ref()).map_or_else(|| self.buf.text(), |m| m.text())
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.text() != text {
            self.undone_math = None;
            self.buf.reset(text);
            self.math = self.read_math(text, self.buf.cursor());
            cx.notify();
        }
    }

    fn edited(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut NoteBuffer)) {
        f(&mut self.buf);
        self.undone_math = None;
        self.changed(cx);
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.wanted_x = None;
        self.scroll_to_caret = true;
        cx.emit(NoteEvent::Edited);
        cx.notify();
    }
    fn moved(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut NoteBuffer)) {
        let settled = self.settle();
        f(&mut self.buf);
        self.wanted_x = None;
        self.scroll_to_caret = true;
        if settled {
            cx.emit(NoteEvent::Edited);
        }
        cx.notify();
    }

    fn step_row(&mut self, down: bool, select: bool, w: &Window, cx: &mut Context<Self>) {
        if self.math.is_some() {
            return self.step_row_in_math(down, select, w, cx);
        }
        let Some(l) = &self.layout else { return };
        let at = l.point_of(self.buf.cursor());
        let x = *self.wanted_x.get_or_insert(at.x);
        let target = point(
            x,
            at.y + if down {
                l.line_height * 1.5
            } else {
                -l.line_height * 0.5
            },
        );
        let to = if target.y < l.origin.y {
            0
        } else {
            l.index_at(target)
        };
        let to = if down && to == self.buf.cursor() {
            self.buf.text().len()
        } else {
            to
        };
        let edge = if down {
            l.last_row(self.buf.cursor())
        } else {
            l.first_row(self.buf.cursor())
        };
        let wanted = self.wanted_x;
        self.moved(cx, |b| b.move_to(to, select));
        self.wanted_x = wanted;
        if edge && !select && self.field.is_some_and(|f| f.enter == Enter::Send) {
            cx.emit(HistoryStep(if down { 1 } else { -1 }));
        }
    }

    fn go(&mut self, go: Go, select: bool, cx: &mut Context<Self>) {
        if self.change_math(&Edit::Go { to: go, select }, cx) {
            return;
        }
        self.moved(cx, |b| match go {
            Go::Left => b.left(select),
            Go::Right => b.right(select),
            Go::LineStart => b.home(select),
            Go::LineEnd => b.end(select),
            Go::Start => b.text_start(select),
            Go::End => b.text_end(select),
        });
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if !self.change_math(&Edit::Backspace, cx) && self.buf.backspace() {
            self.undone_math = None;
            self.changed(cx);
        }
    }
    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if !self.change_math(&Edit::Delete, cx) && self.buf.delete() {
            self.undone_math = None;
            self.changed(cx);
        }
    }
    fn enter(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        match self.field.map(|f| f.enter) {
            Some(Enter::Send) => self.submit_now(cx),
            Some(Enter::Save) => cx.emit(NoteEvent::Submitted),
            Some(Enter::Line) | None => self.new_line(cx),
        }
    }
    fn newline(&mut self, _: &NewLine, _: &mut Window, cx: &mut Context<Self>) {
        self.new_line(cx);
    }
    fn new_line(&mut self, cx: &mut Context<Self>) {
        if !self.type_math(None, "\n", cx) {
            self.edited(cx, |b| b.replace(None, "\n"));
        }
    }
    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(NoteEvent::Cancelled);
    }
    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::Left, false, cx);
    }
    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::Right, false, cx);
    }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::LineStart, false, cx);
    }
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::LineEnd, false, cx);
    }
    fn up(&mut self, _: &Up, w: &mut Window, cx: &mut Context<Self>) {
        self.step_row(false, false, w, cx);
    }
    fn down(&mut self, _: &Down, w: &mut Window, cx: &mut Context<Self>) {
        self.step_row(true, false, w, cx);
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::Left, true, cx);
    }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::Right, true, cx);
    }
    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::LineStart, true, cx);
    }
    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::LineEnd, true, cx);
    }
    fn text_start(&mut self, _: &TextStart, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::Start, false, cx);
    }
    fn text_end(&mut self, _: &TextEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::End, false, cx);
    }
    fn select_text_start(&mut self, _: &SelectTextStart, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::Start, true, cx);
    }
    fn select_text_end(&mut self, _: &SelectTextEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.go(Go::End, true, cx);
    }
    fn select_up(&mut self, _: &SelectUp, w: &mut Window, cx: &mut Context<Self>) {
        self.step_row(false, true, w, cx);
    }
    fn select_down(&mut self, _: &SelectDown, w: &mut Window, cx: &mut Context<Self>) {
        self.step_row(true, true, w, cx);
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        if !self.change_math(&Edit::SelectAll, cx) {
            self.moved(cx, NoteBuffer::select_all);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let sel = self.selected();
        if !sel.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(sel));
        } else if self.field.is_some_and(|f| f.enter == Enter::Send) {
            cx.emit(CopyNothing);
        }
    }
    fn cut(&mut self, _: &Cut, w: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, w, cx);
        if !self.selected().is_empty() {
            self.backspace(&Backspace, w, cx);
        }
    }
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let composer = self.field.is_some_and(|f| f.enter == Enter::Send);
        let held = cx.read_from_clipboard();
        if composer && held.as_ref().is_some_and(|c| copied_files(c).is_some()) {
            return cx.emit(PasteFiles);
        }
        if let Some(t) = held.and_then(|c| c.text()) {
            let t = t.replace("\r\n", "\n");
            if !self.paste_math(&t, cx) {
                self.edited(cx, |b| b.replace(None, &t));
            }
        } else if composer {
            cx.emit(PasteFiles);
        }
    }
    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if self.undo_math(cx) {
            return;
        }
        if self.buf.undo() {
            self.changed(cx);
        } else {
            cx.notify();
        }
    }
    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.change_math(&Edit::Redo, cx) {
            return;
        }
        if self.buf.redo() {
            self.changed(cx);
        } else if !self.redo_math(cx) {
            cx.notify();
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        cx.stop_propagation();
        if self.press_dots(e.position, w, cx) {
            return;
        }
        self.selecting = true;
        self.mouse_to(e.position, e.modifiers.shift, w, cx);
    }
    fn mouse_move(&mut self, e: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && e.dragging() {
            self.mouse_to(e.position, true, w, cx);
        }
    }
    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.selecting) {
            cx.notify();
        }
    }
    fn mouse_to(&mut self, at: Point<Pixels>, select: bool, w: &Window, cx: &mut Context<Self>) {
        if self.press_math(at, select, w, cx) {
            return;
        }
        if let Some(l) = &self.layout {
            let to = l.index_at(at);
            self.moved(cx, |b| b.move_to(to, select));
        }
    }

    fn utf16(&self, utf8: usize) -> usize {
        utf16_at(self.text(), utf8)
    }
}

impl EntityInputHandler for NoteEditor {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = range8(self.text(), &r);
        actual.replace(self.utf16(r.start)..self.utf16(r.end));
        Some(self.text()[r].to_string())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let s = self.selection();
        Some(UTF16Selection {
            range: self.utf16(s.start)..self.utf16(s.end),
            reversed: self.caret() == s.start && !s.is_empty(),
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked()
            .map(|r| self.utf16(r.start)..self.utf16(r.end))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.settle() {
            self.changed(cx);
        } else {
            cx.notify();
        }
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = r.map(|r| range8(self.text(), &r));
        if self.type_math(range.clone(), text, cx) {
            return;
        }
        if self.buf.commit(range, text) {
            self.undone_math = None;
            self.changed(cx);
        } else {
            cx.notify();
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = r.map(|r| range8(self.text(), &r));
        let rel_sel = sel.map(|s| range8(text, &s));
        if self.mark_math(range.clone(), text, rel_sel.clone(), cx) {
            return;
        }
        self.buf.replace_preedit(range, text, rel_sel);
        self.wanted_x = None;
        self.scroll_to_caret = true;
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if let Some(m) = &self.math {
            return m.caret_bounds();
        }
        let l = self.layout.as_ref()?;
        let r = range8(self.buf.text(), &r);
        let (a, b) = (l.point_of(r.start), l.point_of(r.end));
        Some(Bounds::from_corners(
            a,
            point(b.x.max(a.x), b.y + l.line_height),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = match &self.math {
            Some(m) => m.byte_under(p)?,
            None => floor_boundary(self.text(), self.layout.as_ref()?.index_at(p)),
        };
        Some(self.utf16(at))
    }
}

#[derive(IntoElement)]
pub struct KeysOnly(pub Entity<NoteEditor>);

impl gpui::RenderOnce for KeysOnly {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let lines = self.0.update(cx, |e, cx| e.lines_with_keys(cx));
        let lines = gpui::div()
            .w(u(crate::canvas::layout::CHAT_MAX_W))
            .child(lines);
        (gpui::div().absolute().size_0().overflow_hidden()).child(lines.absolute().right_0())
    }
}

impl NoteEditor {
    fn lines_with_keys(&self, cx: &mut Context<Self>) -> gpui::Div {
        let lines = match &self.field {
            Some(field) => field.lines(self.roomy),
            None => ui::text(TYPE_BODY, TEXT)
                .line_height(relative(ui::NOTE_LINE))
                .w_full()
                .min_h(u(self.room.height.max(MIN_H)))
                .whitespace_normal(),
        };
        let context = match self.field.map(|f| f.enter) {
            Some(Enter::Save | Enter::Line) => "TextInput NoteEditor NoteField",
            _ => "TextInput NoteEditor",
        };
        lines
            .debug_selector(|| "note-editor".into())
            .key_context(context)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::text_start))
            .on_action(cx.listener(Self::text_end))
            .on_action(cx.listener(Self::select_text_start))
            .on_action(cx.listener(Self::select_text_end))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::act))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .when(self.field.is_none(), |d| {
                let (x, y) = ui::NOTE_PAD;
                (d.flex_grow_1().flex_shrink_0())
                    .px(u(x))
                    .pt(u(y + self.room.above))
                    .pb(u(y))
            })
            .cursor_text()
            .child(match self.math {
                Some(_) => MathText(cx.entity()).into_any_element(),
                None => NoteText(cx.entity()).into_any_element(),
            })
    }
}

impl Render for NoteEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = (self.lines_with_keys(cx)).children(self.switch_button(window, cx));
        let editor = match self.recalls {
            0 => editor.into_any_element(),
            n => motion::play(editor.relative(), ("recall", n), motion::RECALL, |d, t| {
                d.top(u(RECALL_RISE * (1. - t))).opacity(0.3 + 0.7 * t)
            }),
        };
        match (self.field.and_then(|f| f.max_h), &self.scroll) {
            (Some(max_h), Some(scroll)) => scrolled(Some(max_h), scroll, editor)
                .debug_selector(|| "note-field".into())
                .into_any_element(),
            _ => editor,
        }
    }
}

impl Focusable for NoteEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(test)]
mod math_any_tests;
#[cfg(test)]
mod math_tests;
#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;
