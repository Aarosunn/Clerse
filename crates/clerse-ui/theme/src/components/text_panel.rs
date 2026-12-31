use super::*;
use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    RenderOnce, ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    TextAlign, Window, canvas, div, point, px,
};
use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, PartialEq)]
pub enum PanelText {
    Lines(Arc<[SharedString]>),
    Says(SharedString),
}

#[derive(Clone, Debug, IntoElement)]
pub struct TextPanel {
    text: PanelText,
    scroll: ScrollHandle,
    agent: AgentLook,
}

impl PartialEq for TextPanel {
    fn eq(&self, other: &Self) -> bool {
        (self.agent, &self.text) == (other.agent, &other.text)
    }
}

impl TextPanel {
    pub fn new(text: PanelText, scroll: ScrollHandle) -> Self {
        TextPanel {
            text,
            scroll,
            agent: AgentLook::Claude,
        }
    }

    pub fn agent(mut self, agent: AgentLook) -> Self {
        self.agent = agent;
        self
    }

    pub fn text(&self) -> &PanelText {
        &self.text
    }
}

const PIECE_CHARS: usize = 256;

fn piece_end(text: &str) -> usize {
    let (mut chars, mut any, mut calm) = (0, None, None);
    for (at, glyph) in text.grapheme_indices(true) {
        if at > 0 {
            if any.is_none() || chars <= PIECE_CHARS {
                any = Some(at);
                let joins = |c: char| !c.is_ascii_alphanumeric();
                let (before, after) = text.split_at(at);
                if after.starts_with(' ') || !(before.ends_with(joins) || after.starts_with(joins)) {
                    calm = Some(at);
                }
            }
            if chars >= PIECE_CHARS {
                return calm.or(any).unwrap_or(at);
            }
        }
        chars += glyph.chars().count();
    }
    match chars > PIECE_CHARS {
        true => calm.or(any).unwrap_or(text.len()),
        false => text.len(),
    }
}

fn needs_its_whole_line(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefe}'
        | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

fn in_pieces(line: &str) -> bool {
    (line.contains('\t') || line.chars().nth(PIECE_CHARS).is_some()) && !line.contains(needs_its_whole_line)
}

struct Piece {
    text: Range<usize>,
    from: f32,
    to: f32,
}

struct Pieces {
    all: Vec<Piece>,
    width: f32,
}

impl Pieces {
    fn of(line: &str, text: &RowText) -> Self {
        let (mut all, mut start, mut at) = (vec![], 0, 0.);
        for (i, cell) in line.split('\t').enumerate() {
            if i > 0 {
                (start, at) = (start + 1, text.tab_stop(at));
            }
            let end = start + cell.len();
            while start < end {
                let piece = start..start + piece_end(&line[start..end]);
                let to = at + text.ems(&line[piece.clone()]);
                start = piece.end;
                all.push(Piece {
                    text: piece,
                    from: at,
                    to,
                });
                at = to;
            }
        }
        Pieces { all, width: at }
    }
}

struct WideLine {
    line: SharedString,
    pieces: OnceCell<Pieces>,
}

impl WideLine {
    fn new(line: &SharedString) -> Self {
        WideLine {
            line: line.clone(),
            pieces: OnceCell::new(),
        }
    }

    fn width(&self, text: &RowText) -> f32 {
        (self.pieces.get_or_init(|| Pieces::of(&self.line, text))).width
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let Some(Pieces { all, .. }) = self.pieces.get() else {
            return;
        };
        let style = window.text_style();
        let em = style.font_size.to_pixels(window.rem_size());
        let seen = window.content_mask().bounds.intersect(&bounds);
        let (left, right) = (seen.left() - bounds.left(), seen.right() - bounds.left());
        let first = all.partition_point(|p| p.to * em <= left);
        for piece in all[first..].iter().take_while(|p| p.from * em < right) {
            let text = self.line[piece.text.clone()].to_string();
            let run = style.to_run(text.len());
            let line = (window.text_system()).shape_line(text.into(), em, &[run], None);
            let at = point(bounds.left() + piece.from * em, bounds.top());
            line.paint(at, bounds.size.height, TextAlign::Left, None, window, cx)
                .ok();
        }
    }
}

struct UnwrappedRows {
    lines: Arc<[SharedString]>,
    wide: HashMap<usize, Rc<WideLine>>,
}

impl UnwrappedRows {
    fn new(lines: Arc<[SharedString]>) -> Self {
        let wide = HashMap::new();
        UnwrappedRows { lines, wide }
    }
}

impl RowSource for UnwrappedRows {
    fn count(&self) -> usize {
        self.lines.len()
    }
    fn same(&self, was: &Self) -> bool {
        self.lines == was.lines
    }
    fn prepare(&mut self) {
        let lines = self.lines.iter().enumerate();
        self.wide = (lines.filter(|(_, line)| in_pieces(line)))
            .map(|(i, line)| (i, Rc::new(WideLine::new(line))))
            .collect();
    }
    fn height(&self, _: usize, _: f32, text: &mut RowText) -> f32 {
        text.u(CODE_SIZE * CODE_LINE)
    }
    fn width(&self, text: &mut RowText) -> f32 {
        let widths = self
            .lines
            .iter()
            .enumerate()
            .map(|(i, line)| match self.wide.get(&i) {
                Some(wide) => (wide.width(text) * text.u(CODE_SIZE)).ceil(),
                None => text.width(line, CODE_SIZE),
            });
        widths.fold(0., f32::max)
    }
    fn row(&self, i: usize) -> AnyElement {
        let row = mono(CODE_SIZE, SHELL_TEXT)
            .flex_none()
            .h(u(CODE_SIZE * CODE_LINE))
            .line_height(gpui::relative(CODE_LINE))
            .whitespace_nowrap();
        let Some(wide) = self.wide.get(&i).cloned() else {
            return row.child(self.lines[i].clone()).into_any_element();
        };
        let paint = move |bounds, (), window: &mut Window, cx: &mut App| {
            wide.paint(bounds, window, cx);
        };
        row.w_full()
            .child(canvas(|_, _, _| {}, paint).size_full())
            .into_any_element()
    }
}

#[derive(Clone, Default)]
struct Bars {
    down: ScrollPill,
    across: ScrollPill,
    rem: Rc<Cell<Pixels>>,
}

fn along_one_axis(e: &ScrollEvent, window: &Window) -> Point<Pixels> {
    let by = e.delta.pixel_delta(window.line_height());
    match by.x.abs() > by.y.abs() {
        true => point(by.x, px(0.)),
        false if e.modifiers.shift => point(by.y, px(0.)),
        false => point(px(0.), by.y),
    }
}

fn takes_wheel(scroll: &ScrollHandle, by: Point<Pixels>) -> bool {
    let most = scroll.max_offset();
    let room = if by.x == px(0.) { most.y } else { most.x };
    if room <= px(0.) {
        return false;
    }
    let to = scroll.offset() + by;
    scroll.set_offset(point(
        to.x.clamp(-most.x, px(0.)),
        to.y.clamp(-most.y, px(0.)),
    ));
    true
}

impl RenderOnce for TextPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let bars = window.use_keyed_state("text-panel-bars", cx, |_, _| Bars::default());
        let Bars { down, across, rem } = bars.read(cx).clone();
        let was = rem.replace(window.rem_size());
        if was > px(0.) && was != window.rem_size() {
            let same_place = self.scroll.offset() * (window.rem_size() / was);
            self.scroll.set_offset(same_place);
        }
        let bar = |id, axis, pill| pill_bar(id, axis, &self.scroll, pill).shown_over();
        let bars = [
            bar("text-panel-down", ScrollAxis::Vertical, &down),
            bar("text-panel-across", ScrollAxis::Horizontal, &across),
        ];
        let text = match self.text {
            PanelText::Lines(lines) => {
                long_rows("text-panel-rows", UnwrappedRows::new(lines)).into_any_element()
            }
            PanelText::Says(words) => text(TYPE_META, TEXT_SECONDARY)
                .child(words)
                .into_any_element(),
        };
        let text = div()
            .debug_selector(|| "text-panel-rows".into())
            .flex_none()
            .px(u(TEXT_PANEL_PAD.0))
            .py(u(TEXT_PANEL_PAD.1))
            .child(text);
        let roll = div()
            .id("text-panel")
            .max_h(u(TEXT_PANEL_MAX_H))
            .flex()
            .items_start()
            .overflow_hidden()
            .track_scroll(&self.scroll)
            .child(text);
        let (view, scroll) = (window.current_view(), self.scroll.clone());
        div()
            .debug_selector(|| "text-panel".into())
            .relative()
            .w_full()
            .min_w_0()
            .rounded(u(TEXT_PANEL_RADIUS))
            .bg(color(self.agent.grey(TEXT_PANEL_BG)))
            .on_scroll(move |e, window, cx| {
                if takes_wheel(&scroll, along_one_axis(e, window)) {
                    down.stop_glide();
                    across.stop_glide();
                    cx.notify(view);
                    cx.stop_propagation();
                }
            })
            .child(roll)
            .children(bars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(line: &str) -> Vec<&str> {
        let (mut rest, mut pieces) = (line, vec![]);
        while !rest.is_empty() {
            let (piece, after) = rest.split_at(piece_end(rest));
            pieces.push(piece);
            rest = after;
        }
        pieces
    }

    #[test]
    fn a_long_line_is_cut_only_where_a_glyph_ends() {
        assert_eq!(pieces("short"), ["short"]);
        assert_eq!(pieces(&"x".repeat(256)).len(), 1);
        assert_eq!(pieces(&"x".repeat(257)), [&"x".repeat(256), "x"]);
        let family = "\u{1f468}\u{200d}\u{1f469}";
        let flag = "\u{1f1e9}\u{1f1ea}";
        let thumb = "\u{1f44d}\u{1f3fd}";
        for glyph in [family, flag, thumb, "\u{e01}\u{e34}", "e\u{301}", "\u{4e2d}"] {
            for before in ["", "\u{e9}", "ab"] {
                let line = format!("{before}{}", glyph.repeat(400));
                let all = pieces(&line);
                assert_eq!(all.concat(), line);
                assert!(all.len() > 1, "{glyph}");
                for piece in &all {
                    assert!(piece.chars().count() <= PIECE_CHARS);
                    let whole = piece.strip_prefix(before).unwrap_or(piece);
                    let whole = whole.trim_start_matches('b');
                    assert_eq!(whole.replace(glyph, ""), "", "{glyph}: {piece}");
                }
            }
        }
        let marks = format!("e{}", "\u{301}".repeat(300));
        assert_eq!(pieces(&format!("{marks}x")), [&marks, "x"]);
        let arrows = pieces(&"ab =>".repeat(100)).concat();
        assert_eq!(arrows.len(), 500);
        assert!(pieces(&"ab =>".repeat(100)).iter().all(|p| !p.starts_with('>')));
    }

    #[test]
    fn a_line_that_needs_its_whole_line_stays_whole() {
        let long = |part: &str| part.repeat(300);
        assert!(in_pieces("a\tb"));
        assert!(!in_pieces("ab"));
        assert!(in_pieces(&long("ab")));
        for part in ["\u{5d0} ", "\u{627}\u{644}", "a\u{202e}b\t"] {
            assert!(!in_pieces(&long(part)), "{part}");
        }
    }
}
