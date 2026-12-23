//! A path that is cut at its start, with "…", where it has less room than it needs.

use super::*;
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, IntoElement,
    LayoutId, Pixels, SharedString, Style, TextAlign, TextRun, Window, WrappedLine, px, size,
};

const DOTS: &str = "\u{2026}";

/// One line of mono text whose end always shows: a file's name says more than the folders above
/// it. (gpui's own ellipsis cuts the end.) Its width is its text's, and it gives way.
pub(super) struct PathText {
    pub text: SharedString,
    /// Design px.
    pub size: f32,
    pub ink: Hsla,
}

impl PathText {
    fn shape(&self, text: SharedString, window: &mut Window) -> Option<WrappedLine> {
        let run = TextRun {
            len: text.len(),
            font: gpui::Font {
                family: mono_font(),
                ..window.text_style().font()
            },
            color: self.ink,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let em = u(self.size).to_pixels(window.rem_size());
        // Not `shape_line`: a kept layer ([`gpui::kept`]) keeps only what `shape_text` shaped.
        let lines = window
            .text_system()
            .shape_text(text, em, &[run], None, None);
        lines.ok()?.into_iter().next()
    }
}

/// The byte `text` is shown from so that it takes at most `room`: the first character with enough
/// room for the rest and for the `dots` before it. `at`: where the character at a byte begins.
/// `None`: not even the last one fits beside the dots.
fn cut(
    text: &str,
    at: impl Fn(usize) -> Pixels,
    whole: Pixels,
    dots: Pixels,
    room: Pixels,
) -> Option<usize> {
    let mut starts = text.char_indices().map(|(i, _)| i).skip(1);
    starts.find(|&i| whole - at(i) + dots <= room)
}

impl IntoElement for PathText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for PathText {
    type RequestLayoutState = Option<WrappedLine>;
    /// The line as it is drawn.
    type PrepaintState = Option<WrappedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Option<WrappedLine>) {
        let em = u(self.size).to_pixels(window.rem_size());
        let line = self.shape(self.text.clone(), window);
        let width = line.as_ref().map_or(px(0.), |l| l.width());
        let mut style = Style {
            size: size(width.into(), (em * LINE).into()),
            ..Style::default()
        };
        style.min_size.width = px(0.).into();
        (window.request_layout(style, [], cx), line)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        line: &mut Option<WrappedLine>,
        window: &mut Window,
        _: &mut App,
    ) -> Option<WrappedLine> {
        let whole = line.take()?;
        // The layout rounds to whole device pixels: a part of one may be missing.
        let room = bounds.size.width + px(1.);
        if whole.width() <= room {
            return Some(whole);
        }
        let dots = self.shape(DOTS.into(), window)?;
        let at = |i| whole.unwrapped_layout.x_for_index(i);
        let from = cut(&self.text, at, whole.width(), dots.width(), room)?;
        self.shape(format!("{DOTS}{}", &self.text[from..]).into(), window)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Option<WrappedLine>,
        line: &mut Option<WrappedLine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(line) = line {
            let height = bounds.size.height;
            // A frame without it is drawn again with the next change of its row.
            let _ = line.paint(bounds.origin, height, TextAlign::Left, None, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_cut_between_two_letters_and_its_end_shows() {
        // Every letter 10 px wide, whatever its bytes.
        let shown = |text: &str, room: f32| {
            let at = |i: usize| px(text[..i].chars().count() as f32 * 10.);
            let whole = at(text.len());
            cut(text, at, whole, px(10.), px(room)).map(|i| text[i..].to_string())
        };
        assert_eq!(shown("/tmp/a/note.txt", 90.).as_deref(), Some("note.txt"));
        assert_eq!(shown("/tmp/a/note.txt", 99.).as_deref(), Some("note.txt"));
        assert_eq!(shown("/tmp/a/note.txt", 100.).as_deref(), Some("/note.txt"));
        assert_eq!(shown("/tmp/éüö.txt", 70.).as_deref(), Some("üö.txt"));
        assert_eq!(shown("/tmp/a", 20.).as_deref(), Some("a"));
        assert_eq!(shown("/tmp/a", 19.), None, "no half a letter");
    }
}
