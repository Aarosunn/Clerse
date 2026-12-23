//! Single-line text input (the add-project path, the rename and deny-reason fields), trimmed from gpui 0.2.2 `examples/input.rs`
//! (via `spikes/canvas/src/input.rs`).
//! gpui ships no input widget; this is the minimum: an `EntityInputHandler` (IME-correct
//! text entry) plus a custom element that shapes and paints one line and the cursor.
//! Kept: insert, backspace, left/right, home/end, and select-all (set by `select_all`; the next
//! typed text or Backspace replaces everything, any cursor key drops it: the rename field). Up/down are reported to the owner (one line:
//! they have no meaning inside it). Dropped: selection by mouse, clipboard.
//! The chat composer and the btw box are multi-line `NoteEditor`s (`Field::composer`); this file
//! also holds their `Submit` / `Up` / `Down` actions and the `Submitted` / `HistoryStep` events.

use std::ops::Range;

use gpui::{
    App, Bounds, Context, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Focusable, GlobalElementId, LayoutId, PaintQuad, Pixels, ShapedLine, SharedString, Style,
    Subscription, TextRun, UTF16Selection, Window, actions, div, fill, point, prelude::*, px,
    relative, size,
};

use super::text_pos::{ceil_boundary, fit, next_boundary, prev_boundary, range8, utf16_at};
use clerse_theme::tokens::{TEXT, TEXT_PLACEHOLDER, TITLE_SELECTION_A, color, color_a};

actions!(
    text_input,
    [Backspace, Left, Right, Home, End, Up, Down, Submit]
);

/// Enter was pressed in the input; carries the text (the input is already cleared).
pub struct Submitted(pub String);

impl gpui::EventEmitter<Submitted> for TextInput {}

/// Up (-1) / Down (+1) was pressed in the input. The input does nothing with it: its owner may
/// (the workbench steps through sent messages).
pub struct HistoryStep(pub i32);

impl gpui::EventEmitter<HistoryStep> for TextInput {}

/// Key context of the input. App-level single-letter bindings must exclude it
/// (`"Canvas && !TextInput"`), or they would eat typed letters before the IME path sees them.
pub const CONTEXT: &str = "TextInput";

pub struct TextInput {
    pub focus: FocusHandle,
    /// Where it was last painted (window space), for hit tests that must skip text fields.
    pub bounds: Bounds<Pixels>,
    /// The view it was painted in, which may have moved since.
    view: Option<gpui::EntityId>,
    pub content: SharedString,
    pub placeholder: SharedString,
    /// The most characters typing brings it to (an HTML input's `maxLength`); a longer text it was
    /// given stays.
    pub limit: Option<usize>,
    /// The caret's colour.
    pub caret: u32,
    cursor: usize,
    marked: Option<Range<usize>>,
    /// The whole text is selected (see `select_all`).
    all: bool,
    last_layout: Option<ShapedLine>,
    _focus_watch: [Subscription; 2],
}

impl TextInput {
    pub fn new(placeholder: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        // Typed text reaches the input only through the handler it registers while painting
        // focused (`Window::handle_input` skips it otherwise). It sits in cached views (canvas
        // windows): without a repaint after focus moves in, a cached frame replays the paint
        // from before, with no handler, and the first keys typed are dropped (the e2e flake).
        // Repaint on focus in, and on focus out to take the caret away.
        let _focus_watch = [
            cx.on_focus(&focus, window, |_, _, cx| cx.notify()),
            cx.on_blur(&focus, window, |_, _, cx| cx.notify()),
        ];
        Self {
            focus,
            bounds: Bounds::default(),
            view: None,
            content: SharedString::default(),
            caret: TEXT,
            placeholder: placeholder.to_string().into(),
            limit: None,
            cursor: 0,
            marked: None,
            all: false,
            last_layout: None,
            _focus_watch,
        }
    }

    fn prev(&self, i: usize) -> usize {
        prev_boundary(&self.content, i)
    }
    fn next(&self, i: usize) -> usize {
        next_boundary(&self.content, i)
    }
    fn backspace(&mut self, _: &Backspace, w: &mut Window, cx: &mut Context<Self>) {
        let start = if self.all { 0 } else { self.prev(self.cursor) };
        if self.all {
            self.cursor = self.content.len();
        }
        self.replace_text_in_range(Some(self.utf16(start)..self.utf16(self.cursor)), "", w, cx);
    }
    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        self.all = false;
        self.cursor = self.prev(self.cursor);
        cx.notify();
    }
    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        self.all = false;
        self.cursor = self.next(self.cursor);
        cx.notify();
    }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.all = false;
        self.cursor = 0;
        cx.notify();
    }
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.all = false;
        self.cursor = self.content.len();
        cx.notify();
    }
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(HistoryStep(-1));
    }
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(HistoryStep(1));
    }

    /// Enter: hand the text to whoever owns this input (the workbench sends it through
    /// `Model::submit`) and clear; a refused prompt is put back with `set_text`.
    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        self.submit_now(cx);
    }

    /// What Enter does, for the composer's send button.
    pub fn submit_now(&mut self, cx: &mut Context<Self>) {
        let text = std::mem::take(&mut self.content).to_string();
        self.cursor = 0;
        self.marked = None;
        cx.emit(Submitted(text));
        cx.notify();
    }

    /// Put `text`, as much of it as [`TextInput::limit`] leaves room for, in place of `r` (UTF-16),
    /// else of the selection, else of the preedit, else at the caret, which ends up after it.
    /// Returns where it stands.
    fn insert(&mut self, r: Option<Range<usize>>, text: &str) -> Range<usize> {
        let all = std::mem::take(&mut self.all);
        let r = r
            .map(|r| self.range8(&r))
            .or(all.then_some(0..self.content.len()))
            .or(self.marked.take().filter(|m| m.end <= self.content.len()))
            .unwrap_or(self.cursor..self.cursor);
        let (before, after) = (&self.content[..r.start], &self.content[r.end..]);
        let kept = before.chars().count() + after.chars().count();
        let text = match self.limit {
            Some(most) => fit(text, most.saturating_sub(kept)),
            None => text,
        };
        self.content = format!("{before}{text}{after}").into();
        let end = r.start + text.len();
        self.cursor = ceil_boundary(&self.content, end);
        r.start..end
    }

    fn utf16(&self, utf8: usize) -> usize {
        utf16_at(&self.content, utf8)
    }
    fn range8(&self, r: &Range<usize>) -> Range<usize> {
        range8(&self.content, r)
    }
    /// Where the field is in the window now.
    pub fn on_screen(&self, window: &Window) -> Bounds<Pixels> {
        let place = self.view.map(|view| window.cached_view_place(view));
        place.unwrap_or_default().bounds(self.bounds)
    }
    /// Replace the whole text (per-window drafts), cursor at the end.
    pub fn set_text(&mut self, text: String) {
        self.cursor = text.len();
        self.content = text.into();
        self.marked = None;
        self.all = false;
    }
    /// The caret's byte offset in the text.
    pub fn caret(&self) -> usize {
        self.cursor
    }
    /// Select the whole text: the next typed text or Backspace replaces it.
    pub fn select_all(&mut self) {
        self.all = !self.content.is_empty();
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.range8(&r);
        actual.replace(self.utf16(r.start)..self.utf16(r.end));
        Some(self.content[r].to_string())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let c = self.utf16(self.cursor);
        Some(UTF16Selection {
            range: c..c,
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|r| self.utf16(r.start)..self.utf16(r.end))
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert(r, text);
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let put = self.insert(r, text);
        self.marked = (!put.is_empty()).then_some(put);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let l = self.last_layout.as_ref()?;
        let r = self.range8(&r);
        Some(Bounds::from_corners(
            point(b.left() + l.x_for_index(r.start), b.top()),
            point(b.left() + l.x_for_index(r.end), b.bottom()),
        ))
    }
    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// Shapes and paints the line; registers the input handler for this frame in `paint`.
struct TextLine(Entity<TextInput>);

impl IntoElement for TextLine {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for TextLine {
    type RequestLayoutState = ();
    type PrepaintState = (ShapedLine, Option<PaintQuad>, Pixels, Option<PaintQuad>);

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.0.read(cx);
        let style = window.text_style();
        let (text, text_color) = if input.content.is_empty() {
            (input.placeholder.clone(), color(TEXT_PLACEHOLDER))
        } else {
            // Typed text is primary; the slot's own colour is the placeholder hint.
            (input.content.clone(), color(TEXT))
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        // Font size resolves against the *current* rem size, so this follows canvas zoom.
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(text, font_size, &[run], None);
        let x = if input.content.is_empty() {
            px(0.)
        } else {
            line.x_for_index(input.cursor)
        };
        // Long text scrolls left so the cursor stays in view.
        let k = f32::from(window.rem_size()) / 16.;
        let shift = (x - bounds.size.width + px(2. * k)).max(px(0.));
        let cursor = fill(
            Bounds::new(
                point(bounds.left() + x - shift, bounds.top()),
                size(px(1.5 * k), bounds.size.height),
            ),
            color(input.caret),
        );
        let selection = input.all.then(|| {
            fill(
                Bounds::new(
                    point(bounds.left() - shift, bounds.top()),
                    size(line.x_for_index(input.content.len()), bounds.size.height),
                ),
                color_a(TITLE_SELECTION_A),
            )
        });
        (line, Some(cursor), shift, selection)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (line, cursor, shift, selection): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = window.current_view();
        self.0.update(cx, |i, _| {
            i.bounds = bounds;
            i.view = Some(view);
        });
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        if let Some(q) = selection.take() {
            window.paint_quad(q);
        }
        let origin = point(bounds.left() - *shift, bounds.top());
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            line.paint(origin, window.line_height(), window, cx).ok();
        });
        if focus.is_focused(window)
            && let Some(c) = cursor.take()
        {
            window.paint_quad(c);
        }
        let line = line.clone();
        self.0.update(cx, |i, _| i.last_layout = Some(line));
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::submit))
            .w_full()
            .cursor_text()
            .child(TextLine(cx.entity()))
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn ime_preedit_updates_replace_the_marked_text(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(|w, cx| TextInput::new("", w, cx));
        input.update_in(cx, |i, w, cx| {
            i.replace_text_in_range(None, "a", w, cx);
            // Composition: each update replaces the previous preedit (no range given).
            i.replace_and_mark_text_in_range(None, "k", None, w, cx);
            i.replace_and_mark_text_in_range(None, "ka", None, w, cx);
            i.replace_and_mark_text_in_range(None, "か", None, w, cx);
            i.replace_text_in_range(None, "か", w, cx);
            assert_eq!(i.content.as_ref(), "aか");
            assert_eq!(i.cursor, i.content.len());
            // A reversed range from an IME does not panic.
            assert_eq!(
                i.text_for_range(std::ops::Range { start: 1, end: 0 }, &mut None, w, cx)
                    .as_deref(),
                Some("a")
            );
        });
    }

    #[gpui::test]
    fn a_character_of_several_parts_is_never_cut(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(|w, cx| TextInput::new("", w, cx));
        input.update_in(cx, |i, w, cx| {
            i.set_text("a👍🏽e\u{301}".into());
            i.left(&Left, w, cx);
            assert_eq!(i.cursor, 9);
            i.left(&Left, w, cx);
            assert_eq!(i.cursor, 1);
            i.right(&Right, w, cx);
            i.backspace(&Backspace, w, cx);
            assert_eq!(i.content.as_ref(), "ae\u{301}");
            i.end(&End, w, cx);
            i.backspace(&Backspace, w, cx);
            assert_eq!(i.content.as_ref(), "a");
            i.limit = Some(2);
            i.replace_text_in_range(None, "👍🏽", w, cx);
            assert_eq!(i.content.as_ref(), "a", "it does not fit whole");
        });
    }

    /// Typing stops at the limit, wherever the caret is, an IME's text too; what is there stays.
    #[gpui::test]
    fn typing_stops_at_the_limit(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(|w, cx| TextInput::new("", w, cx));
        input.update_in(cx, |i, w, cx| {
            i.limit = Some(4);
            i.replace_text_in_range(None, "éa", w, cx);
            i.home(&Home, w, cx);
            i.replace_text_in_range(None, "xyz", w, cx);
            assert_eq!((i.content.as_ref(), i.cursor), ("xyéa", 2));
            i.replace_text_in_range(None, "k", w, cx);
            assert_eq!(i.content.as_ref(), "xyéa", "full");
            i.replace_and_mark_text_in_range(None, "k", None, w, cx);
            assert_eq!((i.content.as_ref(), i.marked.clone()), ("xyéa", None));
            i.backspace(&Backspace, w, cx);
            i.replace_and_mark_text_in_range(None, "かき", None, w, cx);
            assert_eq!(
                (i.content.as_ref(), i.marked.clone()),
                ("xかéa", Some(1..4))
            );
            i.select_all();
            i.replace_text_in_range(None, "longer", w, cx);
            assert_eq!(i.content.as_ref(), "long");
            i.set_text("given longer".into());
            i.replace_text_in_range(None, "!", w, cx);
            assert_eq!(i.content.as_ref(), "given longer");
        });
    }

    #[gpui::test]
    fn ime_over_a_select_all_replaces_everything(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(|w, cx| TextInput::new("", w, cx));
        input.update_in(cx, |i, w, cx| {
            i.set_text("Old name".into());
            i.select_all();
            i.replace_and_mark_text_in_range(None, "k", None, w, cx);
            i.replace_and_mark_text_in_range(None, "ka", None, w, cx);
            assert_eq!(i.content.as_ref(), "ka");
            assert_eq!(i.marked, Some(0..2));
            // Would panic if the marked range lay past the text.
            assert_eq!(i.marked_text_range(w, cx), Some(0..2));
        });
    }

    #[gpui::test]
    fn select_all_is_replaced_by_typing_or_backspace_and_dropped_by_cursor_keys(
        cx: &mut TestAppContext,
    ) {
        let (input, cx) = cx.add_window_view(|w, cx| TextInput::new("", w, cx));
        input.update_in(cx, |i, w, cx| {
            i.set_text("Old".into());
            i.select_all();
            i.backspace(&Backspace, w, cx);
            assert_eq!(i.content.as_ref(), "");
            i.set_text("Old".into());
            i.select_all();
            i.replace_text_in_range(None, "New", w, cx);
            assert_eq!(i.content.as_ref(), "New");
            for key in 0..4 {
                i.set_text("Old".into());
                i.select_all();
                match key {
                    0 => i.left(&Left, w, cx),
                    1 => i.right(&Right, w, cx),
                    2 => i.home(&Home, w, cx),
                    _ => i.end(&End, w, cx),
                }
                i.replace_text_in_range(None, "x", w, cx);
                assert_eq!(i.content.len(), 4, "key {key} inserted, not replaced");
            }
        });
    }
}
