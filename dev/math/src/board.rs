use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use clerse_math::cursor::Cursor;
use clerse_math::edit::{Editor, Go};
use clerse_math::flow::{Page, set};
use clerse_math::font::MathFont;
use clerse_theme::fonts::{MONO_FAMILY, UI_FAMILY};
use clerse_theme::tokens::{
    BUBBLE_LINE, PILL_FOCUS, TEXT, TEXT_HINT, TEXT_PLACEHOLDER, TEXT_PROSE, TITLE_SELECTION_A,
    TYPE_BUBBLE, WIN_CTL_HOVER, WINDOW, color, color_a,
};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, SharedString, UTF16Selection, Window, actions, canvas,
    div, fill, point, prelude::*, px, size,
};

use crate::draw::{Brush, Pen, dotted};

pub(crate) const TOGGLE_KEY: &str = "ctrl-shift-m";
const TOGGLE_KEY_NAME: &str = "Ctrl+Shift+M";
const CONTEXT: &str = "Board";
const COLUMN: f32 = 640.;
const SIDE: f32 = 32.;
const PAD: (f32, f32) = (18., 14.);
const LEAST_LINES: f32 = 3.;
const CARET: f32 = 1.5;
const PLACEHOLDER: &str = "Type here, for example x^2 + 1/2";

const EXAMPLES: [&str; 8] = [
    "so \\(y = 2x^2 + \\pi\\) is the area, and it costs $5",
    "\\(x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\\)",
    "\\(\\sum_{i=1}^n i = \\frac{n(n+1)}{2}\\)",
    "the sum \\(\\sum_{i=1}^n i^2\\) and the limit \\(\\lim_{x \\to 0} \\frac{\\sin(x)}{x} = 1\\) in a sentence",
    "\\(\\int_0^\\infty e^{-x^2} dx = \\frac{\\sqrt{\\pi}}{2}\\)",
    "\\(\\left(1 + \\frac{1}{n}\\right)^n \\to e\\)",
    "for \\(x_1 \\neq x_2\\) and \\(\\theta \\in A\\) we get \\(\\sigma^2 \\geq 0\\)",
    "an unknown one keeps its code: \\(\\overline{x} + 1\\)",
];

actions!(
    board,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        Home,
        End,
        Start,
        Finish,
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
        Toggle
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    let on = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, on),
        KeyBinding::new("shift-backspace", Backspace, on),
        KeyBinding::new("delete", Delete, on),
        KeyBinding::new("left", Left, on),
        KeyBinding::new("right", Right, on),
        KeyBinding::new("up", Up, on),
        KeyBinding::new("down", Down, on),
        KeyBinding::new("home", Home, on),
        KeyBinding::new("end", End, on),
        KeyBinding::new("ctrl-home", Start, on),
        KeyBinding::new("ctrl-end", Finish, on),
        KeyBinding::new("shift-left", SelectLeft, on),
        KeyBinding::new("shift-right", SelectRight, on),
        KeyBinding::new("shift-up", SelectUp, on),
        KeyBinding::new("shift-down", SelectDown, on),
        KeyBinding::new("shift-home", SelectHome, on),
        KeyBinding::new("shift-end", SelectEnd, on),
        KeyBinding::new("ctrl-a", SelectAll, on),
        KeyBinding::new("ctrl-c", Copy, on),
        KeyBinding::new("ctrl-x", Cut, on),
        KeyBinding::new("ctrl-v", Paste, on),
        KeyBinding::new("ctrl-z", Undo, on),
        KeyBinding::new("ctrl-shift-z", Redo, on),
        KeyBinding::new("ctrl-y", Redo, on),
        KeyBinding::new("enter", NewLine, on),
        KeyBinding::new("shift-enter", NewLine, on),
        KeyBinding::new(TOGGLE_KEY, Toggle, on),
    ]);
}

pub(crate) struct Board {
    editor: Editor,
    pen: Rc<Pen>,
    page: Rc<Page>,
    width: f32,
    origin: Point<Pixels>,
    selecting: bool,
    over_dots: bool,
    examples: Vec<Rc<Page>>,
    focus: FocusHandle,
    shows_times: bool,
}

impl Board {
    pub(crate) fn new(
        math: Rc<MathFont>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            editor: Editor::load(text),
            pen: Rc::new(Pen::new(math, TYPE_BUBBLE, window)),
            page: Rc::default(),
            width: 0.,
            origin: Point::default(),
            selecting: false,
            over_dots: false,
            examples: vec![],
            focus,
            shows_times: std::env::var_os("MATH_TIMES").is_some(),
        }
    }

    fn page_of(&self, editor: &Editor, width: f32) -> Rc<Page> {
        let look = self.pen.look(width, (TYPE_BUBBLE * BUBBLE_LINE).round());
        Rc::new(set(editor.doc(), &self.pen.math, &*self.pen, &look))
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Editor)) {
        let start = Instant::now();
        change(&mut self.editor);
        let typed = start.elapsed();
        self.page = self.page_of(&self.editor, self.width);
        if self.shows_times {
            let (typed, all) = (
                typed.as_secs_f32() * 1e3,
                start.elapsed().as_secs_f32() * 1e3,
            );
            eprintln!("key {typed:.3} ms, with layout {all:.3} ms");
        }
        cx.notify();
    }

    fn go(&mut self, go: Go, select: bool, cx: &mut Context<Self>) {
        self.change(cx, |e| e.go(go, select));
    }

    fn go_line(&mut self, by: isize, select: bool, cx: &mut Context<Self>) {
        let (doc, stops) = (self.editor.doc(), self.editor.stops());
        let to = self
            .page
            .above_or_below(doc, &stops, self.editor.cursor(), by);
        if let Some(to) = to {
            self.change(cx, |e| e.place(to, select));
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.editor.copy() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, cx: &mut Context<Self>) {
        self.copy(cx);
        self.change(cx, |e| drop(e.cut()));
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            self.change(cx, |e| e.paste(&text));
        }
    }

    fn place_of(&self, at: Point<Pixels>) -> (f32, f32) {
        let at = at - self.origin;
        (f32::from(at.x), f32::from(at.y))
    }

    fn cursor_at(&self, at: Point<Pixels>) -> Option<Cursor> {
        let (x, y) = self.place_of(at);
        self.page.hit(&self.editor.stops(), x, y)
    }

    fn dotted_at(&self, at: Point<Pixels>) -> Option<Range<usize>> {
        let (x, y) = self.place_of(at);
        self.editor.unsure().into_iter().find(|range| {
            dotted(&self.page, range).iter().any(|(area, base)| {
                let (top, bottom) = (base - 0.2 * TYPE_BUBBLE, area.y + area.h);
                area.x <= x && x <= area.x + area.w && top <= y && y <= bottom
            })
        })
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        if let Some(range) = self.dotted_at(e.position) {
            self.change(cx, |editor| editor.toggle_at(range));
            return;
        }
        self.selecting = true;
        if e.click_count == 3 {
            self.go(Go::LineStart, false, cx);
            self.go(Go::LineEnd, true, cx);
        } else if let Some(to) = self.cursor_at(e.position) {
            self.change(cx, |editor| editor.place(to, e.modifiers.shift));
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let over_dots = self.dotted_at(e.position).is_some();
        if over_dots != self.over_dots {
            self.over_dots = over_dots;
            cx.notify();
        }
        if !(self.selecting && e.dragging()) {
            return;
        }
        if let Some(to) = self
            .cursor_at(e.position)
            .filter(|to| to != self.editor.cursor())
        {
            self.change(cx, |editor| editor.place(to, true));
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let brush = Brush {
            pen: &self.pen,
            origin: bounds.origin,
        };
        if let Some((path, range)) = self.editor.selection() {
            let areas = self.page.areas(&path, &range);
            brush.boxes(&areas, color_a(TITLE_SELECTION_A), window);
        }
        for range in self.editor.unsure() {
            brush.dots(&self.page, &range, window);
        }
        brush.page(&self.page, window, cx);
        if let Some((_, spot)) = self.page.spot(self.editor.cursor())
            && self.editor.selection().is_none()
            && self.focus.is_focused(window)
        {
            let top = bounds.origin + point(px(spot.x - CARET / 3.), px(spot.y - 0.82 * spot.size));
            let caret = Bounds::new(top, size(px(CARET), px(1.06 * spot.size)));
            window.paint_quad(fill(caret, color(TEXT)));
        }
    }
}

fn label(text: &'static str) -> gpui::Div {
    div()
        .mt(px(26.))
        .mb(px(8.))
        .text_size(px(12.5))
        .text_color(color(TEXT_HINT))
        .child(text)
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let column = (f32::from(window.viewport_size().width) - 2. * SIDE).clamp(200., COLUMN);
        let width = column - 2. * PAD.0;
        if (width - self.width).abs() > 0.5 {
            self.width = width;
            self.page = self.page_of(&self.editor, width);
            let example = |text: &&str| self.page_of(&Editor::load(text), column - 20.);
            self.examples = EXAMPLES.iter().map(example).collect();
        }
        let least = LEAST_LINES * (TYPE_BUBBLE * BUBBLE_LINE).round();
        let me = cx.entity();
        let paper = canvas(
            |_, _, _| (),
            move |bounds, (), window: &mut Window, cx: &mut App| paint_box(&me, bounds, window, cx),
        )
        .h(px(self.page.height().max(least)))
        .w_full();
        let text = self.editor.text();
        let is_empty = text.is_empty();
        let typing = div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|b, _: &Backspace, _, cx| b.change(cx, Editor::backspace)))
            .on_action(cx.listener(|b, _: &Delete, _, cx| b.change(cx, Editor::delete)))
            .on_action(cx.listener(|b, _: &Left, _, cx| b.go(Go::Left, false, cx)))
            .on_action(cx.listener(|b, _: &Right, _, cx| b.go(Go::Right, false, cx)))
            .on_action(cx.listener(|b, _: &Up, _, cx| b.go_line(-1, false, cx)))
            .on_action(cx.listener(|b, _: &Down, _, cx| b.go_line(1, false, cx)))
            .on_action(cx.listener(|b, _: &Home, _, cx| b.go(Go::LineStart, false, cx)))
            .on_action(cx.listener(|b, _: &End, _, cx| b.go(Go::LineEnd, false, cx)))
            .on_action(cx.listener(|b, _: &Start, _, cx| b.go(Go::Start, false, cx)))
            .on_action(cx.listener(|b, _: &Finish, _, cx| b.go(Go::End, false, cx)))
            .on_action(cx.listener(|b, _: &SelectLeft, _, cx| b.go(Go::Left, true, cx)))
            .on_action(cx.listener(|b, _: &SelectRight, _, cx| b.go(Go::Right, true, cx)))
            .on_action(cx.listener(|b, _: &SelectUp, _, cx| b.go_line(-1, true, cx)))
            .on_action(cx.listener(|b, _: &SelectDown, _, cx| b.go_line(1, true, cx)))
            .on_action(cx.listener(|b, _: &SelectHome, _, cx| b.go(Go::LineStart, true, cx)))
            .on_action(cx.listener(|b, _: &SelectEnd, _, cx| b.go(Go::LineEnd, true, cx)))
            .on_action(cx.listener(|b, _: &SelectAll, _, cx| b.change(cx, Editor::select_all)))
            .on_action(cx.listener(|b, _: &Copy, _, cx| b.copy(cx)))
            .on_action(cx.listener(|b, _: &Cut, _, cx| b.cut(cx)))
            .on_action(cx.listener(|b, _: &Paste, _, cx| b.paste(cx)))
            .on_action(cx.listener(|b, _: &Undo, _, cx| b.change(cx, |e| _ = e.undo())))
            .on_action(cx.listener(|b, _: &Redo, _, cx| b.change(cx, |e| _ = e.redo())))
            .on_action(cx.listener(|b, _: &NewLine, _, cx| b.change(cx, |e| e.type_char('\n'))))
            .on_action(cx.listener(|b, _: &Toggle, _, cx| b.change(cx, Editor::toggle)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .cursor(if self.over_dots {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            })
            .relative()
            .px(px(PAD.0))
            .py(px(PAD.1))
            .rounded(px(18.))
            .bg(color(PILL_FOCUS))
            .when(is_empty, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(PAD.0))
                        .top(px(PAD.1))
                        .line_height(px((TYPE_BUBBLE * BUBBLE_LINE).round()))
                        .text_color(color(TEXT_PLACEHOLDER))
                        .child(PLACEHOLDER),
                )
            })
            .child(paper);
        let result = div()
            .min_h(px(20.))
            .font_family(MONO_FAMILY)
            .text_size(px(12.5))
            .line_height(px(20.))
            .text_color(color(TEXT_PROSE))
            .child(SharedString::from(text));
        let examples = self
            .examples
            .iter()
            .zip(EXAMPLES)
            .enumerate()
            .map(|(i, (page, text))| {
                let (page, pen) = (page.clone(), self.pen.clone());
                let height = page.height();
                let drawn = canvas(
                    |_, _, _| (),
                    move |bounds, (), window: &mut Window, cx: &mut App| {
                        let origin = bounds.origin;
                        Brush { pen: &pen, origin }.page(&page, window, cx);
                    },
                );
                div()
                    .id(("example", i))
                    .px(px(10.))
                    .py(px(5.))
                    .mx(px(-10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(WIN_CTL_HOVER)))
                    .child(drawn.h(px(height)).w_full())
                    .on_click(cx.listener(move |b, _, window, cx| {
                        window.focus(&b.focus);
                        b.change(cx, |e| e.replace_all(text));
                    }))
            });
        div()
            .id("board")
            .size_full()
            .overflow_y_scroll()
            .bg(color(WINDOW))
            .font_family(UI_FAMILY)
            .text_size(px(TYPE_BUBBLE))
            .text_color(color(TEXT))
            .child(
                div()
                    .w(px(column))
                    .mx_auto()
                    .py(px(SIDE))
                    .flex()
                    .flex_col()
                    .child(typing)
                    .child(
                        div()
                            .mt(px(8.))
                            .text_size(px(12.5))
                            .text_color(color(TEXT_HINT))
                            .child(format!(
                                "{TOGGLE_KEY_NAME} switches a phrase between math and text"
                            )),
                    )
                    .child(label("What an agent gets"))
                    .child(result)
                    .child(label("Examples"))
                    .children(examples),
            )
    }
}

fn paint_box(me: &Entity<Board>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    me.update(cx, |board, _| board.origin = bounds.origin);
    let focus = me.read(cx).focus.clone();
    window.handle_input(&focus, ElementInputHandler::new(bounds, me.clone()), cx);
    me.update(cx, |board, cx| board.paint(bounds, window, cx));
}

impl EntityInputHandler for Board {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.editor.is_marking().then_some(0..0)
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.change(cx, |e| drop(e.unmark()));
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(cx, |e| {
            e.unmark();
            e.type_text(text);
        });
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(cx, |e| e.mark(text));
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (_, spot) = self.page.spot(self.editor.cursor())?;
        let at = bounds.origin + point(px(spot.x), px(spot.y - spot.size));
        Some(Bounds::new(at, size(px(1.), px(1.3 * spot.size))))
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
