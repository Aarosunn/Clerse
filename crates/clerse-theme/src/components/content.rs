//! Window content: prose, user bubble, tool line, attachment buttons.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, TextRun, Window, div,
    prelude::FluentBuilder,
};

/// Assistant message: one flowing paragraph with inline code, built on `StyledText` runs so words
/// wrap naturally and punctuation stays attached to code. Limit: a `TextRun` cannot change the font
/// size, so inline code is Geist Mono at the surrounding size (not 0.9x), and its background is a
/// square box over the line, not a rounded chip.
#[derive(IntoElement)]
pub struct Prose {
    size: f32,
    color: u32,
    chip: bool,
    caret: bool,
    fade: Option<Fade>,
    line: f32,
    weight: FontWeight,
    pad_right: bool,
    truncate: bool,
    parts: Vec<Part>,
}

/// One styled run of a [`Prose`].
struct Part {
    text: SharedString,
    code: bool,
    bold: bool,
    italic: bool,
    strike: bool,
    link: bool,
}

impl Part {
    fn new(text: SharedString, code: bool) -> Self {
        Part {
            text,
            code,
            bold: false,
            italic: false,
            strike: false,
            link: false,
        }
    }
}

pub fn prose(size: f32) -> Prose {
    Prose {
        size,
        color: TEXT_PROSE,
        chip: true,
        caret: false,
        fade: None,
        line: PROSE_LINE,
        weight: WEIGHT_REGULAR,
        pad_right: true,
        truncate: false,
        parts: vec![],
    }
}

impl Prose {
    /// Text colour (default `TEXT_PROSE`; card summaries use `TEXT_SECONDARY`).
    pub fn color(mut self, c: u32) -> Self {
        self.color = c;
        self
    }
    /// Line height relative to the size (default `PROSE_LINE`).
    pub fn line(mut self, l: f32) -> Self {
        self.line = l;
        self
    }
    /// Inline code without the raised background (meta-size text: mono run only).
    pub fn plain_code(mut self) -> Self {
        self.chip = false;
        self
    }
    /// Writing caret after the last character: a 2 px ACCENT_TEXT bar (still streaming).
    pub fn caret(mut self, on: bool) -> Self {
        self.caret = on;
        self
    }
    /// Fade in the newest text (a streamed reply being revealed, see [`Fade`]).
    pub fn fade(mut self, f: Option<Fade>) -> Self {
        self.fade = f;
        self
    }
    /// Plain text (include your own spaces).
    pub fn text(mut self, t: impl Into<SharedString>) -> Self {
        self.parts.push(Part::new(t.into(), false));
        self
    }
    /// Inline code.
    pub fn code(mut self, t: impl Into<SharedString>) -> Self {
        self.parts.push(Part::new(t.into(), true));
        self
    }
    /// Markdown inline runs (bold, italic, strike, code, link); empty runs are skipped.
    pub fn inlines(mut self, inlines: &[Inline]) -> Self {
        for i in inlines.iter().filter(|i| !i.text.is_empty()) {
            self.parts.push(Part {
                text: i.text.clone().into(),
                code: i.code,
                bold: i.bold,
                italic: i.italic,
                strike: i.strike,
                link: i.link.is_some(),
            });
        }
        self
    }
    /// Weight of the plain text (headings; default regular).
    pub fn weight(mut self, w: FontWeight) -> Self {
        self.weight = w;
        self
    }
    /// Drop the 3 px right inset (a parent that already has it, such as [`markdown`]).
    pub fn flush(mut self) -> Self {
        self.pad_right = false;
        self
    }
    /// One line, cut with an ellipsis at the right edge (table cells).
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
}

impl RenderOnce for Prose {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut whole = String::new();
        let mut runs = vec![];
        for part in &self.parts {
            // Chip code is padded with thin no-break spaces so the background is not flush to the glyphs.
            let t: SharedString = if part.code && self.chip {
                format!("\u{202f}{}\u{202f}", part.text).into()
            } else {
                part.text.clone()
            };
            whole.push_str(&t);
            let mut font = gpui::font(if part.code { mono_font() } else { ui_font() });
            font.weight = match (part.code, part.bold) {
                (true, true) => WEIGHT_MEDIUM,
                (true, false) => WEIGHT_REGULAR,
                (false, true) => FontWeight(self.weight.0.max(WEIGHT_SEMIBOLD.0)),
                (false, false) => self.weight,
            };
            // Geist has no italic face and gpui draws none: italic is upright and one step dimmer.
            let c = if part.link {
                ACCENT_TEXT
            } else if part.italic && !part.code {
                TEXT_SECONDARY
            } else {
                self.color
            };
            runs.push(TextRun {
                len: t.len(),
                font,
                // Plain code takes the paragraph's colour (canvas-3 summaries: #A9A7A2).
                color: color(c),
                background_color: (part.code && self.chip).then(|| color(WINDOW_RAISED)),
                underline: part.link.then(|| gpui::UnderlineStyle {
                    thickness: gpui::px(1.),
                    color: Some(color(ACCENT_TEXT)),
                    wavy: false,
                }),
                strikethrough: part.strike.then(|| gpui::StrikethroughStyle {
                    thickness: gpui::px(1.),
                    color: Some(color(c)),
                }),
            });
        }
        let runs = match self.fade {
            Some(f) => fade_runs(&whole, runs, f),
            None => runs,
        };
        let end = whole.len();
        let styled = StyledText::new(whole).with_runs(runs);
        let layout = styled.layout().clone();
        let size = self.size;
        // The caret is painted after the text has been laid out, at the end of its last line.
        let caret = self.caret.then(|| {
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let Some(p) = layout.position_for_index(end) else {
                        return;
                    };
                    let k = f32::from(window.rem_size()) / 16.;
                    let lh = layout.line_height();
                    let h = gpui::px(size * k);
                    let at = gpui::point(p.x + gpui::px(1. * k), p.y + (lh - h) / 2.);
                    window.paint_quad(gpui::fill(
                        gpui::Bounds::new(at, gpui::size(gpui::px(2. * k), h)),
                        color(ACCENT_TEXT),
                    ));
                },
            )
            .absolute()
            .size_full()
        });
        let d = div()
            .relative()
            .w_full()
            // Message text stops short of the column's right edge (canvas-1 wraps "answered").
            .pr(u(if self.pad_right { 3. } else { 0. }))
            .font_family(ui_font())
            .text_size(u(self.size))
            .line_height(gpui::relative(self.line));
        let d = if self.truncate {
            d.whitespace_nowrap().overflow_hidden().text_ellipsis()
        } else {
            d
        };
        d.child(styled).children(caret)
    }
}

/// The newest text of a reply being revealed, fading in (ux.html `.cwin .prose .w`: each word
/// fades in over 0.34 s as it lands): its last `len` bytes ramp from full opacity down to
/// `newest` (0..1) at the very last one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    pub len: usize,
    pub newest: f32,
}

/// Steps of the fade ramp: enough that it reads smooth, few enough that a paragraph stays a
/// handful of runs.
const FADE_STEPS: usize = 12;

/// `runs` over `whole` with the last `f.len` bytes split into up to [`FADE_STEPS`] pieces, each
/// drawn at the ramp's opacity at its middle (text and its chip background alike).
pub fn fade_runs(whole: &str, runs: Vec<TextRun>, f: Fade) -> Vec<TextRun> {
    let end = whole.len();
    let len = f.len.min(end);
    if len == 0 || f.newest >= 1. {
        return runs;
    }
    let mut start = end - len;
    while !whole.is_char_boundary(start) {
        start += 1;
    }
    // Cut points of the ramp's pieces, on char boundaries; piece k runs cuts[k]..cuts[k + 1].
    let mut cuts: Vec<usize> = (0..=FADE_STEPS)
        .map(|k| {
            let mut c = start + (end - start) * k / FADE_STEPS;
            while !whole.is_char_boundary(c) {
                c += 1;
            }
            c
        })
        .collect();
    cuts.dedup();
    let pieces = cuts.len().saturating_sub(1);
    // Opacity at distance d from the end: newest at the end, full at `len` back.
    let alpha_at = |mid: f32| f.newest + (1. - f.newest) * ((end as f32 - mid) / len as f32);
    let mut out = Vec::with_capacity(runs.len() + pieces);
    let mut pos = 0;
    for run in runs {
        let (lo, hi) = (pos, pos + run.len);
        pos = hi;
        if hi <= start {
            out.push(run);
            continue;
        }
        let mut at = lo;
        if at < start {
            out.push(TextRun {
                len: start - at,
                ..run.clone()
            });
            at = start;
        }
        for k in 0..pieces {
            let (a, b) = (cuts[k].max(at), cuts[k + 1].min(hi));
            if a >= b {
                continue;
            }
            let alpha = alpha_at((cuts[k] + cuts[k + 1]) as f32 / 2.).clamp(0., 1.);
            let mut piece = TextRun {
                len: b - a,
                ..run.clone()
            };
            piece.color.a *= alpha;
            if let Some(bg) = piece.background_color.as_mut() {
                bg.a *= alpha;
            }
            out.push(piece);
        }
    }
    out
}

/// A hidden assistant reply collapsed to a 2 px hairline inside a 16 px click target (M25,
/// artifact `.play .rfold`). Consecutive hidden lines stack ~7 px apart. Click opens it.
pub fn hidden_reply_line(
    id: usize,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(("hidden-reply", id))
        .debug_selector(move || format!("hidden-reply-{id}"))
        .w_full()
        .h(u(16.))
        .my(u(-4.5))
        .flex()
        .items_center()
        .cursor_pointer()
        .group("rfold")
        .on_click(move |_, w, cx| on_open(w, cx))
        .child(
            div()
                .w_full()
                .h(u(2.))
                .rounded(u(2.))
                .bg(color(WINDOW_HAIRLINE))
                .group_hover("rfold", |s| s.bg(color(TEXT_PLACEHOLDER))),
        )
}

/// Toggle mark shown under an edited assistant reply (M26, artifact `.play .rmark`):
/// toggles between the owner's display edit and the original reply, with the note
/// "Claude still has the original".
pub fn reply_edit_mark(
    id: usize,
    showing_edit: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let label = if showing_edit {
        "Edited \u{b7} Claude still has the original"
    } else {
        "Original reply \u{b7} click to show your edit"
    };
    div()
        .id(("reply-edit-mark", id))
        .debug_selector(move || format!("reply-edit-mark-{id}"))
        .flex_none()
        .size(u(20.))
        .rounded(u(5.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(showing_edit, |d| d.bg(color(RAISED_CARD)))
        .hover(|s| s.bg(color(WINDOW_RAISED)))
        .tooltip(text_tip(label))
        .on_click(move |_, w, cx| on_toggle(w, cx))
        .child(icon(
            Icon::MsgEdit,
            u(12.),
            color(if showing_edit { ACCENT_TEXT } else { TEXT_HINT }),
        ))
}

/// User message: a raised rounded box. `size` is the text size.
pub fn bubble(text_: &str, size: f32) -> Div {
    bubble_with(SharedString::from(text_.to_string()), size)
}

/// Widest a user bubble gets, of the message column (owner's preview, after Claude's).
pub const BUBBLE_MAX: f32 = 0.82;

/// How the message j / k picked is marked (ux.html `.msel`; a click or a followed turn marks
/// nothing). A chat's reply has no mark of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageMark {
    /// A chat's message of yours: a 3 px bar 11 px left of the bubble, 3 px short of its top
    /// and bottom (`.cwin .bubble.msel::after`).
    Bar,
    /// A branch's message or reply: a 1.5 px outline 4 px outside it, rounded 4 px
    /// (`.bwin .msel`; the outline's curve follows the radius plus the offset).
    Outline,
}

/// The mark of [`MessageMark`] `m`, to lay over (absolute) the message it marks.
pub fn message_mark(m: MessageMark) -> Div {
    let d = div()
        .absolute()
        .debug_selector(|| "message-mark".to_string());
    match m {
        MessageMark::Bar => d
            .left(u(-11.))
            .top(u(3.))
            .bottom(u(3.))
            .w(u(3.))
            .rounded(u(2.))
            .bg(color(MESSAGE_MARK)),
        MessageMark::Outline => d
            .top(u(-5.5))
            .bottom(u(-5.5))
            .left(u(-5.5))
            .right(u(-5.5))
            .border(u(1.5))
            .border_color(color(MESSAGE_MARK))
            .rounded(u(9.5)),
    }
}

/// A user bubble around any content (a [`Prose`] in TEXT keeps inline code spans): on the
/// right of the column, as wide as its text up to [`BUBBLE_MAX`], well rounded.
pub fn bubble_with(content: impl IntoElement, size: f32) -> Div {
    bubble_marked(content, size, None)
}

/// [`bubble_with`], marked as the message j / k picked.
pub fn bubble_marked(content: impl IntoElement, size: f32, mark: Option<MessageMark>) -> Div {
    div().w_full().flex().justify_end().child(
        div()
            .relative()
            .max_w(gpui::relative(BUBBLE_MAX))
            .px(u(size))
            .py(u(size * 0.6))
            .rounded(u(size * 1.2))
            .bg(color(WINDOW_RAISED))
            .font_family(ui_font())
            .text_size(u(size))
            .line_height(gpui::relative(1.6))
            .text_color(color(TEXT))
            .child(content)
            .children(mark.map(message_mark)),
    )
}

/// How a tool use stands: the mark at the right end of its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolMark {
    /// Still going: a small ring that turns (still with motion off).
    Running,
    Done,
    Failed,
    /// Never finished: its turn was stopped.
    Stopped,
}

/// One tool line of a thread (owner's preview): wrench, a bright `text[0]` ("Read 3 files", "$",
/// "Edit"), the quieter `text[1]` (command, path; cut with an ellipsis), then `text[2]` ("+22 −4",
/// "1.2s") and the status mark at the right end. `wrench: false` is a row under a summary
/// line: no icon, the caller indents it. `dash`: the minimise control of a finished line (left of the mark). `key` tells the spinners of sibling lines apart.
pub fn tool_row(
    size: f32,
    wrench: bool,
    text: [&str; 3],
    dash: Option<AnyElement>,
    mark: ToolMark,
    key: usize,
) -> Div {
    tool_row_warned(size, wrench, text, dash, mark, key, None)
}

/// "also edited in fix-tests": the amber line on an edit row (M55). Warns only; blocks nothing.
pub fn also_edited_line(size: f32, text: &str) -> Div {
    mono(size * 0.92, WARN_AMBER)
        .flex_none()
        .whitespace_nowrap()
        .cursor_pointer()
        .border_b_1()
        .border_dashed()
        .border_color(color(WARN_AMBER))
        .hover(|s| s.text_color(color(WARN_AMBER_HOVER)))
        .child(SharedString::from(text.to_string()))
}

/// The amber disc with a triangle that marks a group (or a branch) holding a shared edit (M55).
pub fn warn_mark(size: f32) -> Div {
    let d = size * 1.15;
    div()
        .size(u(d))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color(WARN_AMBER))
        .child(icon(
            Icon::TriangleAlert,
            u(size * 0.7),
            color(WARN_ON_AMBER),
        ))
}

/// [`tool_row`] with `warn` (an [`also_edited_line`], or a [`warn_mark`] on a summary line)
/// between the path and the counts.
pub fn tool_row_warned(
    size: f32,
    wrench: bool,
    text: [&str; 3],
    dash: Option<AnyElement>,
    mark: ToolMark,
    key: usize,
    warn: Option<AnyElement>,
) -> Div {
    let s = |x: &str| SharedString::from(x.to_string());
    let [lead, rest, note_full] = text;
    let (note, subline) = match note_full.split_once('\n') {
        Some((a, b)) => (a, Some(b)),
        None => (note_full, None),
    };
    let glyph = size * 0.95;
    let mark: AnyElement = match mark {
        // The only moving part, and as small as it can be: while it shows, the window repaints
        // every frame (`motion::pulse`).
        ToolMark::Running => crate::motion::pulse(
            icon(Icon::LoaderCircle, u(glyph), color(ACCENT_TEXT)),
            ("tool-spin", key),
            750,
            |i, t| i.with_transformation(gpui::Transformation::rotate(gpui::percentage(t))),
        ),
        ToolMark::Done => icon(Icon::Check, u(glyph), color(TOOL_OK)).into_any_element(),
        ToolMark::Failed => icon(Icon::X, u(glyph), color(DANGER)).into_any_element(),
        ToolMark::Stopped => div()
            .size(u(size * 0.5))
            .rounded(u(1.))
            .bg(color(TEXT_HINT))
            .into_any_element(),
    };
    // No width of its own: the negative margin widens it past the column, the fill (and the
    // mark) then sit level with the text on both sides.
    let row = div()
        .group("tool-line")
        .px(u(size * 0.6))
        .mx(u(-size * 0.6))
        .py(u(size * 0.3))
        .rounded(u(6.))
        .flex()
        .items_center()
        .gap(u(size * 0.7))
        .children(wrench.then(|| icon(Icon::Wrench, u(size), color(TEXT_HINT))))
        .child(
            mono(size, TEXT_PROSE)
                .font_weight(WEIGHT_SEMIBOLD)
                .flex_none()
                .child(s(lead)),
        )
        .child(
            // A long target (a path) is cut at its start, so the file name stays (Verify B v1:
            // "Write /tm"). The inner box shrinks to the room left and puts its text at its end:
            // a target that fits sits left, one that does not overflows (clipped) on the left.
            // ponytail: a hard clip, no "…"; measuring the text (as `Crumb` does) would add one.
            // Sized by its text (not `flex_1`'s zero basis), so in a narrow row the note below
            // gives way first and the path keeps its room (W verify4 12: "Write txt").
            div().flex_grow().flex_shrink().min_w_0().flex().child(
                div()
                    .debug_selector(|| "tool-target-box".to_string())
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .justify_end()
                    .child(
                        mono(size, TEXT_SECONDARY)
                            .debug_selector(|| "tool-target".to_string())
                            .flex_none()
                            .whitespace_nowrap()
                            .child(s(rest)),
                    ),
            ),
        )
        .children(warn)
        .child(
            // "+22 \u{2212}4" counts are green and red; a time stays hint grey. A long status
            // ("did not apply · User denied in Clerse") shrinks, clipped, before the path does.
            div()
                .flex()
                .min_w_0()
                .overflow_hidden()
                .map(|mut d| {
                    d.style().flex_shrink = Some(1000.);
                    d
                })
                .gap(u(size * 0.6))
                .children(note.split_whitespace().map(|w| {
                    let c = match w.chars().next() {
                        Some('+') => SUCCESS,
                        Some('\u{2212}') => DANGER,
                        _ => TEXT_HINT,
                    };
                    mono(size * 0.92, c).child(s(w))
                })),
        )
        .children(dash)
        .child(
            div()
                .w(u(size * 1.1))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(mark),
        );
    match subline {
        Some(said) => div().flex().flex_col().child(row).child(
            div()
                .pl(u(19.))
                .pt(u(2.))
                .pb(u(4.))
                .child(super::text(size * 0.95, TEXT_SECONDARY).child(s(said))),
        ),
        None => row,
    }
}

/// A quiet line that is not a tool: "stopped · 12s" under a cut-off reply (no icon, all hint
/// grey), or an icon in DANGER with "Failed" and the reason.
pub fn quiet_row(size: f32, mark: Option<Icon>, lead: &str, rest: &str) -> Div {
    let s = |x: &str| SharedString::from(x.to_string());
    let failed = mark.is_some();
    let lead_text = if rest.is_empty() || failed {
        s(lead)
    } else {
        s(&format!("{lead} \u{b7} {rest}"))
    };
    div()
        .w_full()
        .py(u(size * 0.3))
        .flex()
        .items_center()
        .gap(u(size * 0.7))
        .children(mark.map(|m| icon(m, u(size), color(DANGER))))
        .child(
            mono(size, if failed { TEXT_PROSE } else { TEXT_HINT })
                .font_weight(if failed {
                    WEIGHT_MEDIUM
                } else {
                    WEIGHT_REGULAR
                })
                .flex_none()
                .child(lead_text),
        )
        .children((failed && !rest.is_empty()).then(|| {
            mono(size, TEXT_SECONDARY)
                .flex_1()
                .min_w_0()
                .truncate()
                .child(s(rest))
        }))
}

/// Click handler of the plan card's x.
pub type PlanDismiss = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// A click on own item `i` of a progress tab.
pub type ItemHandler = std::rc::Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// The small minimise dash at the right of a finished tool line.
pub fn tool_dash(size: f32) -> Div {
    // Faint until the pointer is over its line.
    div()
        .flex_none()
        .opacity(0.35)
        .group_hover("tool-line", |s| s.opacity(1.))
        .px(u(size * 0.3))
        .rounded(u(4.))
        .child(icon(Icon::Minus, u(size), color(TEXT_HINT)))
}

/// All the finished tool lines of a reply, folded: one small wrench chip and a "+" that brings
/// them back (`count` lines hidden).
pub fn tool_folded(size: f32, count: usize) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(size * 0.4))
        .px(u(size * 0.6))
        .py(u(size * 0.3))
        .rounded(u(6.))
        .bg(color(WINDOW_RAISED))
        .child(icon(Icon::Wrench, u(size), color(TEXT_HINT)))
        .child(mono(size * 0.92, TEXT_HINT).child(SharedString::from(count.to_string())))
        .child(icon(Icon::Plus, u(size), color(TEXT_HINT)))
}

/// What an attachment button stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachKind {
    File,
    Diff,
    Terminal,
}

/// 26 px chip in the message margin. `open` (its window is showing) is lighter with a bright icon.
pub fn attach_button(kind: AttachKind, open: bool) -> Div {
    let i = match kind {
        AttachKind::File => Icon::File,
        AttachKind::Diff => Icon::Diff,
        AttachKind::Terminal => Icon::SquareTerminal,
    };
    attach_icon(i, open)
}

/// [`attach_button`] with any icon (side chats, notes and diagrams).
pub fn attach_icon(i: Icon, open: bool) -> Div {
    div()
        .size(u(ATTACH_SIZE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(7.))
        .bg(color(if open { ATTACH_OPEN } else { WINDOW_RAISED }))
        .child(icon(i, u(11.), color(if open { TEXT } else { TEXT_HINT })))
}

/// Thin countdown line under a request title: `fraction` of the time is left.
pub fn countdown_bar(fraction: f32) -> Div {
    div()
        .w_full()
        .h(u(3.))
        .rounded_full()
        .bg(color(PILL))
        .child(
            div()
                .h_full()
                .w(gpui::relative(fraction.clamp(0., 1.)))
                .rounded_full()
                .bg(color(COUNTDOWN_FILL)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(len: usize) -> TextRun {
        TextRun {
            len,
            font: gpui::font("Geist"),
            color: color(TEXT),
            background_color: None,
            underline: None,
            strikethrough: None,
        }
    }

    /// The newest text fades: its runs keep their lengths in sum, the text before the ramp is
    /// untouched, and opacity falls towards the end down to about `newest`.
    #[test]
    fn the_fade_ramps_the_last_bytes_down_to_the_newest_opacity() {
        let whole = "Done. I made a text file and opened it.";
        let runs = vec![run(6), run(whole.len() - 6)];
        let f = Fade {
            len: 24,
            newest: 0.,
        };
        let out = fade_runs(whole, runs, f);
        assert_eq!(out.iter().map(|r| r.len).sum::<usize>(), whole.len());
        assert_eq!(out[0].len, 6);
        assert_eq!(out[0].color.a, 1., "before the ramp: full");
        let alphas: Vec<f32> = out.iter().map(|r| r.color.a).collect();
        for w in alphas.windows(2) {
            assert!(w[1] <= w[0] + 1e-6, "falls towards the end: {alphas:?}");
        }
        let last = *alphas.last().unwrap();
        assert!(
            last < 0.1,
            "the newest bytes are nearly transparent: {last}"
        );
        // Settled (newest at 1) or nothing to fade: the runs come back as they were.
        let same = fade_runs(
            whole,
            vec![run(whole.len())],
            Fade {
                len: 24,
                newest: 1.,
            },
        );
        assert_eq!(same.len(), 1);
        let same = fade_runs(whole, vec![run(whole.len())], Fade { len: 0, newest: 0. });
        assert_eq!(same.len(), 1);
    }

    #[test]
    fn the_fade_cuts_only_on_char_boundaries() {
        let whole = "ééééééééééé";
        let out = fade_runs(
            whole,
            vec![run(whole.len())],
            Fade {
                len: 7,
                newest: 0.5,
            },
        );
        let mut at = 0;
        for r in &out {
            at += r.len;
            assert!(whole.is_char_boundary(at), "{at}");
        }
        assert_eq!(at, whole.len());
    }
}
