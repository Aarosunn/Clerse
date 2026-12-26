use super::*;
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, IntoElement,
    LayoutId, Pixels, SharedString, Style, TextAlign, TextRun, Window, WrappedLine, px, size,
};
use std::ops::Range;

const DOTS: &str = "\u{2026}";

pub(super) struct PathText {
    pub text: SharedString,
    pub size: f32,
    pub ink: Hsla,
    pub lit: Range<usize>,
    pub lit_ink: Hsla,
}

impl PathText {
    fn shape(
        &self,
        text: SharedString,
        lit: Range<usize>,
        window: &mut Window,
    ) -> Option<WrappedLine> {
        let font = gpui::Font {
            family: mono_font(),
            ..window.text_style().font()
        };
        let lit_font = gpui::Font {
            weight: WEIGHT_MEDIUM,
            ..font.clone()
        };
        let run = |len, font: &gpui::Font, color| TextRun {
            len,
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mut runs = vec![
            run(lit.start, &font, self.ink),
            run(lit.len(), &lit_font, self.lit_ink),
            run(text.len() - lit.end, &font, self.ink),
        ];
        runs.retain(|r| r.len > 0);
        let em = u(self.size).to_pixels(window.rem_size());
        // Not `shape_line`: a kept layer ([`gpui::kept`]) keeps only what `shape_text` shaped.
        let lines = window.text_system().shape_text(text, em, &runs, None, None);
        lines.ok()?.into_iter().next()
    }
}

fn lit_after(cut: usize, lit: &Range<usize>) -> Range<usize> {
    let at = |i: usize| DOTS.len() + i.saturating_sub(cut);
    at(lit.start)..at(lit.end)
}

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
        let line = self.shape(self.text.clone(), self.lit.clone(), window);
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
        let room = bounds.size.width + px(1.);
        if whole.width() <= room {
            return Some(whole);
        }
        let dots = self.shape(DOTS.into(), 0..0, window)?;
        let at = |i| whole.unwrapped_layout.x_for_index(i);
        let from = cut(&self.text, at, whole.width(), dots.width(), room)?;
        let shown = format!("{DOTS}{}", &self.text[from..]);
        self.shape(shown.into(), lit_after(from, &self.lit), window)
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
            line.paint(bounds.origin, height, TextAlign::Left, None, window, cx)
                .ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_cut_between_two_letters_and_its_end_shows() {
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

    #[test]
    fn the_lit_letters_stay_lit_behind_the_cut() {
        let d = DOTS.len();
        assert_eq!(lit_after(4, &(6..9)), d + 2..d + 5);
        assert_eq!(lit_after(7, &(6..9)), d..d + 2, "one of them is cut");
        assert_eq!(lit_after(9, &(2..5)), d..d, "all of them are");
    }
}
