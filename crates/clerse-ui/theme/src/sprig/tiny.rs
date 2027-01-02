use gpui::{InteractiveElement, IntoElement, ParentElement, Styled, div, fill, point, px, size};

use super::*;
use crate::tokens::{TEXT, color};

pub const TINY: AppHalf = AppHalf {
    text: TextHalf {
        about: About {
            name: "tiny",
            version: "1",
        },
        plain,
        how_to_answer: "",
    },
    signs: &[
        Signs {
            open: "{{",
            close: "}}",
        },
        Signs {
            open: "%%%",
            close: "%%%",
        },
        Signs {
            open: "@",
            close: "@",
        },
    ],
    draw,
    typing: Typing {
        action: Action {
            name: "tiny",
            key: "ctrl-shift-k",
        },
        button,
        open_box,
    },
};

fn plain(text: &str) -> Vec<Plain> {
    let starts = text.match_indices("{{").map(|(at, _)| at);
    let pieces = starts.filter_map(|at| {
        let end = at + text[at..].find("}}")?;
        Some(Plain {
            bytes: at..end + 2,
            words: format!("{}!", &text[at + 2..end]),
        })
    });
    pieces.collect()
}

fn draw(look: &PieceLook, _: &mut Window, _: &mut App) -> Option<AnyElement> {
    let words = look.source.strip_prefix("{{")?.strip_suffix("}}")?;
    let drawn = div().size(px(40.)).debug_selector(|| "tiny".into());
    Some(drawn.child(words.to_owned()).into_any_element())
}

const BUTTON: Button = Button {
    label: "Tiny",
    action: "tiny",
};

fn button(text: &str, selection: &Range<usize>) -> Option<Button> {
    (&text[selection.clone()] == "tiny").then_some(BUTTON)
}

fn open_box(new: &NewBox) -> Option<Box<dyn BoxEditor>> {
    let text = match &new.start {
        Start::Loaded { .. } => new.text.contains("{{").then(|| new.text.to_owned())?,
        Start::Typed { edit, .. } => match edit {
            Edit::Act("tiny") => format!("{{{{{}}}}}", new.text),
            _ => return None,
        },
    };
    Some(Box::new(TinyBox {
        text,
        ..TinyBox::default()
    }))
}

#[derive(Default)]
struct TinyBox {
    text: String,
    origin: Point<Pixels>,
}

impl BoxEditor for TinyBox {
    fn text(&self) -> &str {
        &self.text
    }
    fn caret_byte(&self) -> usize {
        self.text.len()
    }
    fn selected_bytes(&self) -> Range<usize> {
        self.text.len()..self.text.len()
    }
    fn selected(&self) -> String {
        String::new()
    }
    fn composed_bytes(&self) -> Option<Range<usize>> {
        None
    }
    fn button(&self) -> Option<Button> {
        Some(BUTTON)
    }
    fn edit(&mut self, edit: &Edit) -> TextChanged {
        match edit {
            Edit::Type(text) => self.text.push_str(text),
            Edit::Act("tiny") => self.text.push('+'),
            _ => return TextChanged(false),
        }
        TextChanged(true)
    }
    fn undo(&mut self) -> Undone {
        Undone::BeforeBox
    }
    fn settle(&mut self) -> TextChanged {
        TextChanged(false)
    }
    fn select(&mut self, _: &Range<usize>) {}
    fn put_caret(&mut self, _: usize) {}
    fn step_row(
        &mut self,
        _: bool,
        _: bool,
        _: Option<Pixels>,
        _: &Window,
        _: &mut App,
    ) -> Option<RowStep> {
        None
    }
    fn press_own(&mut self, _: Point<Pixels>, _: &Window, _: &mut App) -> Option<TextChanged> {
        None
    }
    fn press(&mut self, _: Point<Pixels>, _: bool, _: &Window, _: &mut App) -> Option<TextChanged> {
        None
    }
    fn height(&mut self, _: &TextLook, _: Pixels, _: &Window, _: &mut App) -> Pixels {
        px(77.)
    }
    fn place(&mut self, origin: Point<Pixels>) {
        self.origin = origin;
    }
    fn paint(
        &mut self,
        _: &TextLook,
        bounds: Bounds<Pixels>,
        _: AgentLook,
        window: &mut Window,
        _: &mut App,
    ) {
        let mark = Bounds::new(bounds.origin, size(px(33.), px(7.)));
        window.paint_quad(fill(mark, color(TEXT)));
    }
    fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(self.origin, size(px(0.), px(20.))))
    }
    fn selected_rows(&self) -> Option<Rows> {
        Some(Rows {
            start: self.origin + point(px(5.), px(60.)),
            bottom: self.origin.y + px(77.),
        })
    }
    fn middle_of_line(&self, _: usize) -> Option<Pixels> {
        None
    }
    fn byte_under(&self, _: Point<Pixels>) -> Option<usize> {
        None
    }
}
