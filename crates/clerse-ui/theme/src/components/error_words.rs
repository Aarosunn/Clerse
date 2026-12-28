use super::*;
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, SharedString, Style, TextAlign, TextStyle, Window, WrappedLine, point, px, relative,
    size,
};
use std::ops::Range;

const LEAD: &str = "error  ";
const DOTS: char = '\u{2026}';
const LINES: usize = 3;
const LEAST_OF_A_FOLDER: usize = 16;

#[derive(Clone)]
pub(super) struct ErrorWords {
    words: String,
    folder: Option<Range<usize>>,
}

impl ErrorWords {
    pub(super) fn new(words: &str, folder: Option<&str>) -> Self {
        let words = format!("{LEAD}{words}");
        let folder = folder.and_then(|folder| {
            let at = words.find(folder)?;
            Some(at..at + folder.len())
        });
        Self { words, folder }
    }

    fn fitted(&self, lines: impl Fn(&str) -> usize) -> String {
        let words = self.words.as_str();
        if lines(words) <= LINES {
            return words.into();
        }
        let Some(folder) = self.folder.clone() else {
            return without_end(words, lines);
        };
        let (before, after) = (&words[..folder.start], &words[folder.end..]);
        let folder = &words[folder];
        let shortened = |kept| format!("{before}{}{after}", without_middle(folder, kept));
        let least = shortened(LEAST_OF_A_FOLDER);
        if lines(&least) > LINES {
            return without_end(&least, lines);
        }
        let fits = |kept| lines(&shortened(kept)) <= LINES;
        shortened(most(LEAST_OF_A_FOLDER, folder.chars().count(), fits))
    }
}

fn without_end(words: &str, lines: impl Fn(&str) -> usize) -> String {
    let begin = |kept| {
        let begin: String = words.chars().take(kept).collect();
        format!("{}{DOTS}", begin.trim_end())
    };
    let fits = |kept| lines(&begin(kept)) <= LINES;
    begin(most(0, words.chars().count(), fits))
}

fn without_middle(folder: &str, kept: usize) -> String {
    let letters = folder.chars().count();
    if letters <= kept + 1 {
        return folder.into();
    }
    let front = kept / 3;
    let begin: String = folder.chars().take(front).collect();
    let end: String = folder.chars().skip(letters - (kept - front)).collect();
    format!("{begin}{DOTS}{end}")
}

fn most(fitting: usize, all: usize, fits: impl Fn(usize) -> bool) -> usize {
    let (mut fitting, mut over) = (fitting, all.min(2 * fitting.max(LEAST_OF_A_FOLDER)));
    while over < all && fits(over) {
        (fitting, over) = (over, all.min(2 * over));
    }
    while over > fitting + 1 {
        let kept = fitting.midpoint(over);
        if fits(kept) {
            fitting = kept;
        } else {
            over = kept;
        }
    }
    fitting
}

#[derive(Clone)]
pub(super) struct Type {
    style: TextStyle,
    size: Pixels,
    line_height: Pixels,
}

impl Type {
    fn now(window: &Window) -> Self {
        let style = window.text_style();
        Self {
            size: style.font_size.to_pixels(window.rem_size()),
            line_height: window.line_height(),
            style,
        }
    }

    fn set(&self, words: &str, width: Pixels, window: &Window) -> Vec<WrappedLine> {
        let lead = match words.starts_with(LEAD) {
            true => LEAD.len(),
            false => words.len(),
        };
        let mut red = self.style.to_run(lead);
        red.color = color(DANGER);
        let runs = [red, self.style.to_run(words.len() - lead)];
        let words = SharedString::from(words.to_string());
        // Not `shape_line`: a kept head ([`gpui::kept`]) keeps only what `shape_text` shaped.
        (window.text_system())
            .shape_text(words, self.size, &runs, Some(width), None)
            .unwrap_or_default()
            .into_vec()
    }

    fn fitted(&self, error: &ErrorWords, width: Pixels, window: &Window) -> Vec<WrappedLine> {
        let shown = error.fitted(|words| rows(&self.set(words, width, window)));
        self.set(&shown, width, window)
    }
}

fn rows(lines: &[WrappedLine]) -> usize {
    lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum()
}

impl Element for ErrorWords {
    type RequestLayoutState = Type;
    type PrepaintState = Vec<WrappedLine>;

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
        _: &mut App,
    ) -> (LayoutId, Type) {
        let set = Type::now(window);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let (error, measured) = (self.clone(), set.clone());
        let layout = window.request_measured_layout(style, move |known, room, window, _| {
            let width = known.width.or(match room.width {
                AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            let Some(width) = width else {
                return size(px(0.), measured.line_height);
            };
            let rows = rows(&measured.fitted(&error, width, window));
            size(width, measured.line_height * rows)
        });
        (layout, set)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        set: &mut Type,
        window: &mut Window,
        _: &mut App,
    ) -> Vec<WrappedLine> {
        set.fitted(self, bounds.size.width, window)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        set: &mut Type,
        lines: &mut Vec<WrappedLine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let widest = lines.iter().map(|l| l.width()).fold(px(0.), Pixels::max);
        let mut at = point(bounds.right() - widest, bounds.top());
        for line in lines {
            line.paint(at, set.line_height, TextAlign::Left, None, window, cx)
                .ok();
            at.y += line.size(set.line_height).height;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: usize = 10;

    fn shown(words: &str, folder: Option<&str>) -> String {
        let lines = |words: &str| words.chars().count().div_ceil(WIDE);
        let shown = ErrorWords::new(words, folder).fitted(lines);
        shown.strip_prefix(LEAD).unwrap().to_string()
    }

    #[test]
    fn only_as_much_of_a_folder_is_left_out_as_has_to_be() {
        let folder = "/b\u{fc}cher/0123456789";
        let of = |after: &str| shown(&format!("{folder}{after}"), Some(folder));
        let least = "/b\u{fc}ch\u{2026}/0123456789";
        assert_eq!(of(" 2345"), format!("{folder} 2345"), "30 letters fit");
        assert_eq!(of(" 23456"), format!("{least} 23456"), "31 do not");
        let deeper = format!("/a/b/c{folder}");
        let most = "/a/b/c/\u{2026}cher/0123456789";
        assert_eq!(shown(&deeper, Some(&deeper)), most);
        assert_eq!(of(&" x".repeat(20)), format!("{least} x x\u{2026}"));
    }

    #[test]
    fn words_too_long_for_all_lines_lose_their_end() {
        let letters = "0123456789".repeat(20);
        let kept = format!("{}\u{2026}", &letters[..30 - LEAD.len() - 1]);
        assert_eq!(shown(&letters, None), kept);
        assert_eq!(shown(&letters, Some("/not/named")), kept);
        assert_eq!(shown(&letters[..23], None), letters[..23], "it fits");
        let named = format!("/w {letters}");
        let kept = format!("{}\u{2026}", &named[..30 - LEAD.len() - 1]);
        assert_eq!(shown(&named, Some("/w")), kept);
        assert_eq!(
            shown(&"word ".repeat(40), None),
            "word word word word wo\u{2026}"
        );
    }
}
