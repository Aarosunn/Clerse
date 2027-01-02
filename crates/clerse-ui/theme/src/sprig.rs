use std::any::Any;
use std::borrow::Cow;
use std::ops::Range;
use std::sync::OnceLock;

use clerse_math::doc::as_typed;
pub use clerse_sprig::{About, Plain, TextHalf, switched_off};
use gpui::{AnyElement, App, Bounds, Pixels, Point, SharedString, Window};

use crate::components::{AgentLook, TextLook};

#[derive(Clone, Copy)]
pub struct AppHalf {
    pub text: TextHalf,
    pub signs: &'static [Signs],
    pub draw: fn(&PieceLook, &mut Window, &mut App) -> Option<AnyElement>,
    pub typing: Typing,
}

static ON: OnceLock<Vec<AppHalf>> = OnceLock::new();

pub fn start(bundled: &[AppHalf], off: &[String]) {
    clerse_sprig::start(bundled.iter().map(|half| half.text), off);
    let on = bundled.iter().filter(|half| half.text.about.is_on(off));
    let is_first = ON.set(on.copied().collect()).is_ok();
    assert!(
        is_first,
        "the sprigs are started once, where the app starts"
    );
}

pub fn on() -> &'static [AppHalf] {
    ON.get().map_or(&[], Vec::as_slice)
}

pub fn plain_words(text: &str) -> Cow<'_, str> {
    match clerse_sprig::plain(text) {
        Cow::Borrowed(text) => as_typed(text),
        Cow::Owned(text) => Cow::Owned(as_typed(&text).into_owned()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signs {
    pub open: &'static str,
    pub close: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Piece {
    pub sprig: &'static str,
    pub source: String,
}

pub struct PieceLook {
    pub id: SharedString,
    pub source: SharedString,
    pub size: f32,
    pub color: u32,
    pub agent: AgentLook,
}

#[derive(Clone, Copy)]
pub struct Typing {
    pub action: Action,
    pub button: fn(&str, &Range<usize>) -> Option<Button>,
    pub open_box: fn(&NewBox) -> Option<Box<dyn BoxEditor>>,
}

#[derive(Clone, Copy, Debug)]
pub struct Action {
    pub name: &'static str,
    pub key: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub label: &'static str,
    pub action: &'static str,
}

pub struct NewBox<'a> {
    pub text: &'a str,
    pub max_chars: usize,
    pub start: Start<'a>,
}

pub enum Start<'a> {
    Loaded {
        caret: usize,
    },
    Typed {
        anchor: usize,
        caret: usize,
        by_hand: Range<usize>,
        edit: &'a Edit<'a>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    Left,
    Right,
    LineStart,
    LineEnd,
    Start,
    End,
}

#[derive(Debug)]
pub enum Edit<'a> {
    Type(&'a str),
    Compose {
        text: &'a str,
        selected: Option<Range<usize>>,
    },
    Paste(&'a str),
    PutInFront(&'a str),
    Backspace,
    Delete,
    Redo,
    Go {
        to: Go,
        select: bool,
    },
    SelectAll,
    Act(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChanged(pub bool);

#[derive(Debug, PartialEq, Eq)]
pub enum Undone {
    InBox(TextChanged),
    BeforeBox,
}

#[derive(Debug, PartialEq)]
pub struct RowStep {
    pub text: TextChanged,
    pub wanted_x: Pixels,
    pub at_edge: bool,
}

#[derive(Debug, PartialEq)]
pub struct Rows {
    pub start: Point<Pixels>,
    pub bottom: Pixels,
}

pub trait BoxEditor: Any {
    fn text(&self) -> &str;
    fn caret_byte(&self) -> usize;
    fn selected_bytes(&self) -> Range<usize>;
    fn selected(&self) -> String;
    fn composed_bytes(&self) -> Option<Range<usize>>;
    fn button(&self) -> Option<Button>;

    fn edit(&mut self, edit: &Edit) -> TextChanged;
    fn undo(&mut self) -> Undone;
    fn settle(&mut self) -> TextChanged;
    fn select(&mut self, bytes: &Range<usize>);
    fn put_caret(&mut self, byte: usize);
    fn step_row(
        &mut self,
        down: bool,
        select: bool,
        wanted_x: Option<Pixels>,
        window: &Window,
        cx: &mut App,
    ) -> Option<RowStep>;
    fn press_own(
        &mut self,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut App,
    ) -> Option<TextChanged>;
    fn press(
        &mut self,
        at: Point<Pixels>,
        select: bool,
        window: &Window,
        cx: &mut App,
    ) -> Option<TextChanged>;

    fn height(&mut self, look: &TextLook, width: Pixels, window: &Window, cx: &mut App) -> Pixels;
    fn place(&mut self, origin: Point<Pixels>);
    fn paint(
        &mut self,
        look: &TextLook,
        bounds: Bounds<Pixels>,
        agent: AgentLook,
        window: &mut Window,
        cx: &mut App,
    );
    fn caret_bounds(&self) -> Option<Bounds<Pixels>>;
    fn selected_rows(&self) -> Option<Rows>;
    fn middle_of_line(&self, byte: usize) -> Option<Pixels>;
    fn byte_under(&self, at: Point<Pixels>) -> Option<usize>;
}

#[cfg(any(test, feature = "test-support"))]
pub mod tiny;
