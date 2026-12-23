//! The multi-line text area of a Working Note tab (`.tv-note` in the artifact): wraps, caret,
//! mouse and shift-arrow selection, clipboard, undo. The editing rules are `NoteBuffer`; this
//! draws it, maps keys and the platform's IME calls onto it, and tells its owner when the text
//! changed (`NoteEvent`). Enter is a newline here (the composer's `Submit` action, reused so
//! both editors share the `TextInput` key context that keeps canvas letter keys out). As a
//! [`Field`] (a chat's description) it is a short, capped text where Enter saves, Shift+Enter is
//! the newline and Esc cancels. As a composer ([`Field::composer`]: the chat's message box and the
//! btw box) Enter sends the text out (`Submitted`), Shift+Enter is the newline, Up / Down step
//! through the owner's sent messages (`HistoryStep`) once the caret is on the first / last row,
//! and Ctrl+V with files or no text on the clipboard asks for them (`PasteFiles`).

mod text;
use text::NoteText;

use std::ops::Range;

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

/// Key context that adds the note editor's own bindings (clipboard, selection, undo) on top of
/// `input::CONTEXT` (the editor's element has both: "TextInput NoteEditor"); the composer's input
/// does not have it, so ctrl-v still attaches there.
pub const NOTE_CONTEXT: &str = "NoteEditor";

/// Key context a [`Field`] adds, for the keys only a field has (Esc cancels it).
pub const FIELD_CONTEXT: &str = "NoteField";

/// What the owner of a note editor hears.
pub enum NoteEvent {
    /// The text changed (typed, pasted, undone): save it, debounced.
    Edited,
    /// The editor lost focus: save now.
    Blurred,
    /// A [`Field`]'s Enter: the text is done.
    Submitted,
    /// A [`Field`]'s Esc: drop what was typed.
    Cancelled,
}

impl gpui::EventEmitter<NoteEvent> for NoteEditor {}
impl gpui::EventEmitter<Submitted> for NoteEditor {}
impl gpui::EventEmitter<HistoryStep> for NoteEditor {}
impl gpui::EventEmitter<PasteFiles> for NoteEditor {}
impl gpui::EventEmitter<CopyNothing> for NoteEditor {}

/// Ctrl+C in a composer with nothing selected: there is nothing to copy, so the owner may take
/// the key (the workbench stops the running turn with it; M69).
pub struct CopyNothing;

/// Ctrl+V in a composer with files on the clipboard, or no text: the owner may attach them, or an
/// image from it.
pub struct PasteFiles;

/// The files on the clipboard. Text that only names some is none: it stays text.
pub fn copied_files(held: &gpui::ClipboardItem) -> Option<&[std::path::PathBuf]> {
    held.entries().iter().find_map(|e| match e {
        gpui::ClipboardEntry::ExternalPaths(files) => Some(files.paths()),
        _ => None,
    })
}

/// Min height of the text area (artifact `min-height: 120px`), design px.
const MIN_H: f32 = 120.;
/// Its padding (artifact `.tv-note` 14px 16px): a press there is a press on the text.
const PAGE_PAD: (f32, f32) = (16., 14.);

/// What Enter does in a [`Field`].
/// Text brought back from history rising in (UX page `recall .22s ease-out`).
const RECALL_RISE: f32 = 4.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    /// Ends the edit (`NoteEvent::Submitted`); Esc cancels it.
    Save,
    /// Sends the text out and empties the box (`Submitted`); Esc is the owner's.
    Send,
}

/// What turns the page-sized note editor into a short field (a chat's description, artifact
/// `.cdesc textarea`): a cap on the characters, its own type and height, Enter / Esc keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub max_chars: usize,
    /// Shown while it is empty.
    pub hint: &'static str,
    /// Type size, line height (a multiple of it) and least height, design px.
    pub size: f32,
    pub line: f32,
    pub min_h: f32,
    /// The most height, design px: past it the field scrolls (to the caret) instead of growing.
    pub max_h: Option<f32>,
    pub enter: Enter,
    /// The caret's colour.
    pub caret: u32,
}

impl Field {
    /// A message box (artifact `textarea.cinput`, 14px / 1.5) from `min_h` to `max_h` design px:
    /// past `max_h` the text scrolls.
    pub fn composer(min_h: f32, max_h: f32) -> Self {
        Field {
            max_chars: usize::MAX,
            hint: "",
            size: TYPE_BODY,
            line: COMPOSER_LINE,
            min_h,
            max_h: Some(max_h),
            enter: Enter::Send,
            caret: ACCENT_TEXT,
        }
    }
}

/// A new chat's box: type size and height (design px).
const ROOMY_SIZE: f32 = 15.5;
const ROOMY_MIN_H: f32 = 110.;
/// The chat's message box with one line in it.
const CHAT_MIN_H: f32 = 21.;
/// Past this height the message box scrolls.
pub(crate) const CHAT_MAX_H: f32 = 110.;
/// How much a new chat's box grows after `/clear`, from one line of its own type.
pub(crate) const ROOMY_GROWTH: f32 = ROOMY_MIN_H - ROOMY_SIZE * COMPOSER_LINE;

/// Line height of a composer box, a multiple of its type size.
pub const COMPOSER_LINE: f32 = 1.5;

/// The chat composer's box: one row (`min-height: 21px`) to 110 px.
pub fn chat_box() -> Field {
    Field::composer(CHAT_MIN_H, CHAT_MAX_H)
}

/// The btw panel's box: three rows with its 11 px padding (`calc(3 * 1.5em + 16px)`, less the
/// padding the panel draws) to 180 px.
pub fn btw_box() -> Field {
    Field::composer(3. * 21. + 16. - 22., 180. - 22.)
}

pub struct NoteEditor {
    pub focus: FocusHandle,
    /// Where it was last painted.
    pub bounds: Bounds<Pixels>,
    /// The view it was painted in, which may have moved since.
    view: Option<gpui::EntityId>,
    buf: NoteBuffer,
    /// A mouse drag that started in the text is selecting.
    selecting: bool,
    /// Where the caret was asked to go with Up / Down: its x is kept across short lines.
    wanted_x: Option<Pixels>,
    scroll: Option<gpui::ScrollHandle>,
    scroll_to_caret: bool,
    /// How many times history has been brought back into it: each one plays `recall`.
    recalls: usize,
    layout: Option<Layout>,
    /// The box of a chat with nothing in it yet: bigger type and a taller box
    /// ([`NoteEditor::set_roomy`]).
    roomy: Option<f32>,
    /// A short field rather than a page ([`NoteEditor::field`]).
    field: Option<Field>,
    /// Shown while the text is empty.
    pub placeholder: SharedString,
    _focus_watch: [Subscription; 2],
}

/// What the last paint shaped: enough to turn a byte offset into a point and back.
struct Layout {
    origin: Point<Pixels>,
    line_height: Pixels,
    /// One entry per `\n`-separated line: its first byte and its wrapped shape.
    lines: Vec<(usize, gpui::WrappedLine)>,
    /// Nothing typed: the lines are the placeholder, and every offset is the origin.
    placeholder: bool,
}

impl Layout {
    /// Top of line `k` relative to the origin.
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
    /// Whether byte `at` is on the first visual row of the text.
    fn first_row(&self, at: usize) -> bool {
        self.point_of(at).y < self.origin.y + self.line_height
    }
    /// Whether byte `at` is on the last visual row of the text.
    fn last_row(&self, at: usize) -> bool {
        let Some((_, last)) = self.lines.last() else {
            return true;
        };
        let bottom = self.top(self.lines.len() - 1) + last.size(self.line_height).height;
        self.point_of(at).y + self.line_height >= self.origin.y + bottom
    }
    /// The side of the character with byte `i` of `line` that is nearer to `at`, a place in that line. The
    /// layout knows glyphs, of which a character can have several.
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
        // Below the text, the line's last row: gpui has no index for a row past the wraps.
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
        // As `TextInput`: a repaint on focus changes puts the input handler (and the caret) in,
        // or takes them out, of a cached canvas frame.
        let _focus_watch = [
            cx.on_focus(&focus, window, |_, _, cx| cx.notify()),
            cx.on_blur(&focus, window, |this, _, cx| {
                // A composition in progress is kept as typed text, and saved before the blur.
                if this.buf.settle() {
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
            selecting: false,
            wanted_x: None,
            scroll,
            scroll_to_caret: false,
            layout: None,
            field: None,
            roomy: None,
            recalls: 0,
            placeholder: "Write a note".into(),
            _focus_watch,
        }
    }

    /// Where the text is in the window now.
    pub fn on_screen(&self, window: &Window) -> Bounds<Pixels> {
        let place = self.view.map(|view| window.cached_view_place(view));
        place.unwrap_or_default().bounds(self.bounds)
    }

    /// A [`Field`] holding `text` (cut to its cap), the caret at the end.
    pub fn field(text: &str, field: Field, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroll = field.max_h.map(|_| gpui::ScrollHandle::new());
        let mut e = Self::new("", scroll, window, cx);
        e.buf = NoteBuffer::limited(text, field.max_chars);
        e.field = Some(field);
        e.placeholder = field.hint.into();
        e
    }

    /// A message box: empty, with `placeholder` shown, Enter sending ([`Field::composer`]).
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

    /// A chat with nothing in it yet shows its message box roomier (UX page
    /// `.cwin.empty textarea.cinput`: 15.5 px type, 110 px tall). `on`: how much of that height it has, 0..1 (after `/clear` it grows). Only a
    /// message box changes.
    pub fn set_roomy(&mut self, on: Option<f32>, cx: &mut Context<Self>) {
        if self.roomy != on && self.field.is_some_and(|f| f.enter == Enter::Send) {
            self.roomy = on;
            cx.notify();
        }
    }

    /// [`Self::fill`] with text from the prompt history: it rises in (UX page `recall`).
    pub fn recall(&mut self, text: String) {
        self.fill(text);
        self.recalls += 1;
    }

    /// Replace the whole text (a per-chat draft, a recalled message), caret at the end. The
    /// undo history is dropped; nothing is emitted (the owner put it there).
    pub fn fill(&mut self, text: String) {
        let at = text.len();
        self.fill_at(text, at);
    }
    /// As `fill`, with the caret at byte `caret` (clamped to the text, back to a char boundary).
    pub fn fill_at(&mut self, text: String, caret: usize) {
        self.buf = NoteBuffer::new(&text);
        self.buf.move_to(caret, false);
        self.wanted_x = None;
        self.scroll_to_caret = true;
    }
    /// The caret's byte offset in the text.
    pub fn caret(&self) -> usize {
        self.buf.cursor()
    }
    /// What Enter does for a composer: hand the text to the owner and empty the box.
    pub fn submit_now(&mut self, cx: &mut Context<Self>) {
        let text = self.buf.text().to_string();
        self.buf = NoteBuffer::new("");
        self.wanted_x = None;
        cx.emit(Submitted(text));
        cx.notify();
    }

    pub fn text(&self) -> &str {
        self.buf.text()
    }

    /// The stored text changed outside (another client, a reload): show it.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.buf.text() != text {
            self.buf.reset(text);
            cx.notify();
        }
    }

    /// Run an edit on the buffer: the text changed, so tell the owner.
    fn edited(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut NoteBuffer)) {
        f(&mut self.buf);
        self.changed(cx);
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.wanted_x = None;
        self.scroll_to_caret = true;
        cx.emit(NoteEvent::Edited);
        cx.notify();
    }
    /// A caret move. It ends a composition in progress, keeping its preedit as typed text,
    /// which is then an edit to save.
    fn moved(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut NoteBuffer)) {
        let settled = self.buf.settle();
        f(&mut self.buf);
        self.wanted_x = None;
        self.scroll_to_caret = true;
        if settled {
            cx.emit(NoteEvent::Edited);
        }
        cx.notify();
    }

    /// Up / Down by one visual row (`select` extends the selection); the first / last row goes
    /// to the start / end of the text. In a composer, that same press (no selection) also asks
    /// the owner for an older / newer sent message: the caret was already on the edge row.
    fn step_row(&mut self, down: bool, select: bool, cx: &mut Context<Self>) {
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

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.buf.backspace() {
            self.changed(cx);
        }
    }
    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.buf.delete() {
            self.changed(cx);
        }
    }
    /// Enter: a newline in a note, the end of a field, the send of a composer.
    fn enter(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        match self.field.map(|f| f.enter) {
            Some(Enter::Send) => self.submit_now(cx),
            Some(Enter::Save) => cx.emit(NoteEvent::Submitted),
            None => self.edited(cx, |b| b.replace(None, "\n")),
        }
    }
    fn newline(&mut self, _: &NewLine, _: &mut Window, cx: &mut Context<Self>) {
        self.edited(cx, |b| b.replace(None, "\n"));
    }
    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(NoteEvent::Cancelled);
    }
    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        self.moved(cx, |b| b.left(false));
    }
    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        self.moved(cx, |b| b.right(false));
    }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.moved(cx, |b| b.home(false));
    }
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.moved(cx, |b| b.end(false));
    }
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        self.step_row(false, false, cx);
    }
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        self.step_row(true, false, cx);
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.moved(cx, |b| b.left(true));
    }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.moved(cx, |b| b.right(true));
    }
    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.moved(cx, |b| b.home(true));
    }
    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.moved(cx, |b| b.end(true));
    }
    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step_row(false, true, cx);
    }
    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step_row(true, true, cx);
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.moved(cx, NoteBuffer::select_all);
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let sel = self.buf.selected_text();
        if !sel.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(sel.to_string()));
        } else if self.field.is_some_and(|f| f.enter == Enter::Send) {
            cx.emit(CopyNothing);
        }
    }
    fn cut(&mut self, _: &Cut, w: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, w, cx);
        if !self.buf.selected_text().is_empty() {
            self.edited(cx, |b| {
                b.backspace();
            });
        }
    }
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let composer = self.field.is_some_and(|f| f.enter == Enter::Send);
        let held = cx.read_from_clipboard();
        if composer && held.as_ref().is_some_and(|c| copied_files(c).is_some()) {
            return cx.emit(PasteFiles);
        }
        if let Some(t) = held.and_then(|c| c.text()) {
            self.edited(cx, |b| b.replace(None, &t.replace("\r\n", "\n")));
        } else if composer {
            cx.emit(PasteFiles);
        }
    }
    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if self.buf.undo() {
            self.changed(cx);
        } else {
            // A dropped preedit still needs a repaint.
            cx.notify();
        }
    }
    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.buf.redo() {
            self.changed(cx);
        } else {
            cx.notify();
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w);
        self.selecting = true;
        self.mouse_to(e.position, e.modifiers.shift, cx);
        cx.stop_propagation();
    }
    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && e.dragging() {
            self.mouse_to(e.position, true, cx);
        }
    }
    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }
    fn mouse_to(&mut self, at: Point<Pixels>, select: bool, cx: &mut Context<Self>) {
        if let Some(l) = &self.layout {
            let to = l.index_at(at);
            self.moved(cx, |b| b.move_to(to, select));
        }
    }

    fn utf16(&self, utf8: usize) -> usize {
        utf16_at(self.buf.text(), utf8)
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
        let r = range8(self.buf.text(), &r);
        actual.replace(self.utf16(r.start)..self.utf16(r.end));
        Some(self.buf.text()[r].to_string())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let s = self.buf.selection();
        Some(UTF16Selection {
            range: self.utf16(s.start)..self.utf16(s.end),
            reversed: self.buf.cursor() == s.start && !s.is_empty(),
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.buf
            .marked()
            .map(|r| self.utf16(r.start)..self.utf16(r.end))
    }
    /// The IME accepts the preedit as it stands.
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.buf.settle() {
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
        let range = r.map(|r| range8(self.buf.text(), &r));
        if self.buf.commit(range, text) {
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
        let range = r.map(|r| range8(self.buf.text(), &r));
        let rel_sel = sel.map(|s| range8(text, &s));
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
        let at = self.layout.as_ref()?.index_at(p);
        Some(self.utf16(at))
    }
}

impl Render for NoteEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (size, line, min_h) = self
            .field
            .map_or((TYPE_BODY, 1.6, MIN_H), |f| (f.size, f.line, f.min_h));
        let (size, min_h) = match self.roomy {
            Some(grown) => (ROOMY_SIZE, ROOMY_MIN_H - ROOMY_GROWTH * (1. - grown)),
            None => (size, min_h),
        };
        let context = match self.field.map(|f| f.enter) {
            Some(Enter::Save) => "TextInput NoteEditor NoteField",
            _ => "TextInput NoteEditor",
        };
        let editor = ui::text(size, TEXT)
            .line_height(relative(line))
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
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            // A drag that began in it can end anywhere.
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .w_full()
            .min_h(u(min_h))
            .when(self.field.is_none(), |d| {
                let (x, y) = PAGE_PAD;
                d.flex_grow().flex_shrink_0().px(u(x)).py(u(y))
            })
            .whitespace_normal()
            .cursor_text()
            .child(NoteText(cx.entity()));
        let editor = match self.recalls {
            0 => editor.into_any_element(),
            n => motion::play(editor.relative(), ("recall", n), motion::RECALL, |d, t| {
                d.top(u(RECALL_RISE * (1. - t))).opacity(0.3 + 0.7 * t)
            }),
        };
        // A field with a most height scrolls itself; a page scrolls in its window's body.
        match (self.field.and_then(|f| f.max_h), &self.scroll) {
            (Some(max_h), Some(scroll)) => gpui::div()
                .id("note-field")
                .debug_selector(|| "note-field".into())
                .w_full()
                .max_h(u(max_h))
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(editor)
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
mod tests;
