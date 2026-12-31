use super::*;
use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    RenderOnce, ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    TextAlign, Window, canvas, div, point, px,
};
use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use unicode_width::UnicodeWidthChar;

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

fn piece_end(line: &str) -> Option<usize> {
    let (most, last) = line.char_indices().nth(PIECE_CHARS)?;
    let ends = || line[..most + last.len_utf8()].char_indices().skip(1);
    let whole_glyphs = |(at, c): &(usize, char)| {
        c.width().is_some_and(|w| w > 0) && !line[..*at].ends_with('\u{200d}')
    };
    let at = (ends().filter(|(_, c)| c.is_ascii()).last())
        .or_else(|| ends().filter(whole_glyphs).last());
    Some(at.map_or(most, |(at, _)| at))
}

struct Piece {
    text: SharedString,
    from: f32,
    to: f32,
}

#[derive(Default)]
struct WideLine(OnceCell<Vec<Piece>>);

impl WideLine {
    fn width(&self, line: &str, text: &RowText) -> f32 {
        let pieces = self.0.get_or_init(|| {
            let (mut rest, mut from) = (line, 0.);
            let mut pieces = vec![];
            while !rest.is_empty() {
                let (piece, after) = rest.split_at(piece_end(rest).unwrap_or(rest.len()));
                let to = from + text.ems(piece);
                let text = piece.to_string().into();
                pieces.push(Piece { text, from, to });
                (rest, from) = (after, to);
            }
            pieces
        });
        pieces.last().map_or(0., |last| last.to)
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let style = window.text_style();
        let em = style.font_size.to_pixels(window.rem_size());
        let seen = window.content_mask().bounds.intersect(&bounds);
        let (left, right) = (seen.left() - bounds.left(), seen.right() - bounds.left());
        let pieces = self.0.get().into_iter().flatten();
        for piece in pieces.filter(|p| p.to * em > left && p.from * em < right) {
            let run = style.to_run(piece.text.len());
            let line = (window.text_system()).shape_line(piece.text.clone(), em, &[run], None);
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
        self.wide = (lines.filter(|(_, line)| piece_end(line).is_some()))
            .map(|(i, _)| (i, Rc::default()))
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
                Some(wide) => (wide.width(line, text) * text.u(CODE_SIZE)).ceil(),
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
        while let Some(at) = piece_end(rest) {
            let (piece, after) = rest.split_at(at);
            pieces.push(piece);
            rest = after;
        }
        pieces.push(rest);
        pieces
    }

    #[test]
    fn a_long_line_is_cut_only_where_a_glyph_ends() {
        assert_eq!(pieces("short"), ["short"]);
        assert_eq!(pieces(&"x".repeat(256)).len(), 1);
        assert_eq!(pieces(&"x".repeat(257)), [&"x".repeat(256), "x"]);
        let family = "\u{1f468}\u{200d}\u{1f469}";
        let marked = "\u{e01}\u{e34}";
        for (glyph, before) in [(family, ""), (marked, "\u{e01}"), ("e\u{301}", "\u{e9}")] {
            let line = format!("{before}{}", glyph.repeat(400));
            let all = pieces(&line);
            assert!(all.len() > 2, "{glyph}");
            assert_eq!(all.concat(), line);
            assert!(all.iter().all(|p| p.chars().count() <= PIECE_CHARS));
            for piece in &all[1..] {
                assert!(piece.starts_with(glyph), "{glyph}: {piece}");
            }
        }
        let flags = format!("{} {}", "x".repeat(200), "\u{1f1e9}\u{1f1ea}".repeat(50));
        assert!(pieces(&flags)[1].starts_with(' '));
    }
}
