//! Window content: prose, user bubble, permission card, tool line, attachment buttons, diff block.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, StyledText, TextRun, Window, div,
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
    /// Line height relative to the size (default `PROSE_LINE`; Reader bubbles use 1.5).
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

/// User message: a raised rounded box. `size` is the text size.
pub fn bubble(text_: &str, size: f32) -> Div {
    bubble_with(SharedString::from(text_.to_string()), size)
}

/// Widest a user bubble gets, of the message column (owner's preview, after Claude's).
pub const BUBBLE_MAX: f32 = 0.82;

/// A user bubble around any content (a [`Prose`] in TEXT keeps inline code spans): on the
/// right of the column, as wide as its text up to [`BUBBLE_MAX`], well rounded.
pub fn bubble_with(content: impl IntoElement, size: f32) -> Div {
    div().w_full().flex().justify_end().child(
        div()
            .max_w(gpui::relative(BUBBLE_MAX))
            .px(u(size))
            .py(u(size * 0.6))
            .rounded(u(size * 1.2))
            .bg(color(WINDOW_RAISED))
            .font_family(ui_font())
            .text_size(u(size))
            .line_height(gpui::relative(1.6))
            .text_color(color(TEXT))
            .child(content),
    )
}

/// One decision of a permission card.
pub struct PermOption {
    pub key: SharedString,
    pub label: SharedString,
    pub kind: ButtonKind,
    /// Unused since the gate review (every option label is TEXT_SECONDARY); remove with the next API pass.
    pub muted: bool,
}

/// "Allow Claude to run this command?": title with the time left, the command, then the options.
/// The options are drawn only: the keys answer.
pub fn permission_card(
    title: &str,
    command: &str,
    time_left: &str,
    options: Vec<PermOption>,
    preview: Option<AnyElement>,
) -> Div {
    let buttons = options
        .into_iter()
        .map(|o| button(o.label, o.kind).key(o.key).into_any_element())
        .collect();
    permission_card_with(title, command, time_left, buttons, preview)
}

/// [`permission_card`] with the caller's own option buttons (the canvas card's can be clicked).
pub fn permission_card_with(
    title: &str,
    command: &str,
    time_left: &str,
    buttons: Vec<AnyElement>,
    preview: Option<AnyElement>,
) -> Div {
    div()
        .w_full()
        .px(u(16.))
        .pt(u(12.))
        .pb(u(15.))
        .flex()
        .flex_col()
        .gap(u(12.))
        .rounded(u(12.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    text_w(TYPE_BODY, TEXT, WEIGHT_MEDIUM)
                        .child(SharedString::from(title.to_string())),
                )
                .child(
                    mono(TYPE_MONO_CODE, ACCENT_TEXT)
                        .child(SharedString::from(time_left.to_string())),
                ),
        )
        .child(
            mono(TYPE_MONO_CODE, TEXT)
                .px(u(13.))
                .h(u(36.))
                .flex()
                .items_center()
                .rounded(u(8.))
                .bg(color(WINDOW))
                .border_1()
                .border_color(color(KEYCAP_BORDER))
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(SharedString::from(command.to_string())),
        )
        .children(preview)
        .child(
            div()
                .flex()
                .items_center()
                // Four options do not fit a narrow window on one line: they wrap (as in the preview).
                .flex_wrap()
                .gap_x(u(8.))
                .gap_y(u(4.))
                // Every option label reads at TEXT_SECONDARY or brighter (mockup); only the keycap is hint grey.
                .children(buttons),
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
    let s = |x: &str| SharedString::from(x.to_string());
    let [lead, rest, note] = text;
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
    div()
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
            div().flex_1().min_w_0().flex().child(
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
        .child(
            // "+22 \u{2212}4" counts are green and red; a time stays hint grey.
            div()
                .flex()
                .flex_none()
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
        )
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

/// How a step of Claude's task list stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanMark {
    Todo,
    Doing,
    Done,
}

/// Click handler of the plan card's x.
pub type PlanDismiss = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// Claude's plan (the daemon's, from TaskCreate / TaskUpdate) as a card: "Plan  2 of 5", then
/// numbered rows. Done rows are struck through and dim with a check, the one in progress has a
/// turning ring, the rest are plain.
/// `key` tells the spinner from other spinners.
pub fn plan_card(
    size: f32,
    steps: Vec<(String, PlanMark)>,
    key: usize,
    dismiss: Option<PlanDismiss>,
) -> Div {
    let done = steps.iter().filter(|s| s.1 == PlanMark::Done).count();
    let glyph = size * 0.95;
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .child(text_w(size, TEXT_PROSE, WEIGHT_MEDIUM).child("Plan"))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(size * 0.6))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(size * 0.4))
                        .child(div().flex_none().size(u(size * 0.95)).child(
                            crate::shapes::progress_ring(
                                done as f32 / steps.len().max(1) as f32,
                                color(KEYCAP_BORDER),
                                color(TOOL_OK),
                            ),
                        ))
                        .child(
                            mono(size * 0.92, TEXT_HINT)
                                .child(SharedString::from(format!("{done} of {}", steps.len()))),
                        ),
                )
                .children(dismiss.map(|f| {
                    div()
                        .id(("plan-dismiss", key))
                        .debug_selector(|| "plan-dismiss".to_string())
                        .cursor_pointer()
                        .px(u(size * 0.3))
                        .rounded(u(4.))
                        .hover(|s| s.bg(color(ATTACH_OPEN)))
                        .child(icon(Icon::X, u(size), color(TEXT_HINT)))
                        .on_click(move |_, w, cx| f(w, cx))
                })),
        );
    let rows = steps.into_iter().enumerate().map(|(i, (t, m))| {
        let mark: AnyElement = match m {
            PlanMark::Done => icon(Icon::Check, u(glyph), color(TOOL_OK)).into_any_element(),
            PlanMark::Doing => crate::motion::pulse(
                icon(Icon::LoaderCircle, u(glyph), color(ACCENT_TEXT)),
                ("plan-spin", key.wrapping_add(i)),
                750,
                |i, t| i.with_transformation(gpui::Transformation::rotate(gpui::percentage(t))),
            ),
            PlanMark::Todo => div().size(u(glyph)).into_any_element(),
        };
        let c = match m {
            PlanMark::Done => TEXT_HINT,
            PlanMark::Doing => TEXT,
            PlanMark::Todo => TEXT_PROSE,
        };
        let body = text(size, c)
            .flex_1()
            .min_w_0()
            .child(SharedString::from(t));
        let body = if m == PlanMark::Done {
            body.line_through()
        } else {
            body
        };
        div()
            .flex()
            .items_start()
            .gap(u(size * 0.7))
            .py(u(size * 0.15))
            .child(
                mono(size * 0.92, TEXT_HINT)
                    .flex_none()
                    .w(u(size * 1.4))
                    .child(SharedString::from(format!("{}", i + 1))),
            )
            .child(body)
            .child(div().flex_none().w(u(size * 1.1)).child(mark))
    });
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(u(size * 0.4))
        .px(u(size))
        .py(u(size * 0.7))
        .rounded(u(10.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .child(head)
        .children(rows)
}

/// A click on own item `i` of a progress tab.
pub type ItemHandler = std::rc::Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// The progress tab's own items under Claude's plan (V010 §4/§10): a box per item (ticked
/// when done, text struck through), a click toggles it; the last row adds one.
pub fn progress_items(
    size: f32,
    items: Vec<(String, bool)>,
    on_toggle: ItemHandler,
    on_add: PlanDismiss,
) -> Div {
    let glyph = size * 0.95;
    let rows = items.into_iter().enumerate().map(|(i, (t, done))| {
        let on = on_toggle.clone();
        let mark = div()
            .flex_none()
            .size(u(glyph))
            .rounded(u(3.))
            .border_1()
            .border_color(color(KEYCAP_BORDER))
            .flex()
            .items_center()
            .justify_center()
            .children(done.then(|| icon(Icon::Check, u(glyph * 0.8), color(TOOL_OK))));
        let body = text(size, if done { TEXT_HINT } else { TEXT_PROSE })
            .flex_1()
            .min_w_0()
            .child(SharedString::from(t));
        div()
            .id(("own-step", i))
            .debug_selector(move || format!("own-step-{i}"))
            .flex()
            .items_center()
            .gap(u(size * 0.7))
            .py(u(size * 0.15))
            .cursor_pointer()
            .child(mark)
            .child(if done { body.line_through() } else { body })
            .on_click(move |_, w, cx| on(i, w, cx))
    });
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(u(size * 0.3))
        .px(u(size))
        .child(text_w(size, TEXT_PROSE, WEIGHT_MEDIUM).child("Your items"))
        .children(rows)
        .child(
            div()
                .id("own-step-add")
                .debug_selector(|| "own-step-add".to_string())
                .flex()
                .items_center()
                .gap(u(size * 0.7))
                .cursor_pointer()
                .child(icon(Icon::Plus, u(glyph), color(TEXT_HINT)))
                .child(text(size, TEXT_HINT).child("Add a step"))
                .on_click(move |_, w, cx| on_add(w, cx)),
        )
}

/// The quiet "Plan  2/5" line that stands for a dismissed plan card. It is the whole click target.
pub fn plan_note(size: f32, done: usize, total: usize) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(size * 0.5))
        .px(u(size * 0.6))
        .py(u(size * 0.3))
        .rounded(u(6.))
        .bg(color(WINDOW_RAISED))
        .child(
            mono(size * 0.92, TEXT_HINT).child(SharedString::from(format!("Plan {done}/{total}"))),
        )
}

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

/// [`attach_button`] with any icon (the Reader's side chats, notes and diagrams).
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

/// How a diff line changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
}

/// A numbered diff line.
pub struct DiffLine {
    pub n: u32,
    pub text: SharedString,
    pub kind: DiffKind,
}

pub fn diff_line(n: u32, text: impl Into<SharedString>, kind: DiffKind) -> DiffLine {
    DiffLine {
        n,
        text: text.into(),
        kind,
    }
}

/// One numbered diff line: tinted when added or removed.
fn diff_line_row(l: DiffLine, pl: f32, num_w: f32, gap: f32) -> Div {
    let (bg, c) = match l.kind {
        DiffKind::Context => (None, TEXT_SECONDARY),
        DiffKind::Added => (Some(DIFF_ADDED_BG), SUCCESS),
        DiffKind::Removed => (Some(DIFF_REMOVED_BG), DANGER),
    };
    let num = mono(TYPE_MONO_DIFF, TEXT_FAINT).w(u(num_w));
    let r = mono(TYPE_MONO_DIFF, c)
        .h(u(20.))
        .flex_none()
        .pl(u(pl))
        .pr(u(8.))
        .flex()
        .items_center()
        .gap(u(gap))
        .child(num.child(SharedString::from(l.n.to_string())))
        .child(SharedString::from(l.text.replace(' ', "\u{a0}")));
    match bg {
        Some(b) => r.bg(color(b)),
        None => r,
    }
}

/// One side of a diff: its head word ("before" / "after") over numbered lines.
fn diff_column(head: &str, rows: Vec<DiffLine>) -> Div {
    let rows = rows.into_iter().map(|l| diff_line_row(l, 8., 18., 10.));
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .pt(u(8.))
        .pb(u(6.))
        .child(
            mono(TYPE_MONO_TINY, TEXT_FAINT)
                .h(u(26.))
                .flex_none()
                .px(u(10.))
                .flex()
                .items_center()
                .child(SharedString::from(head.to_string())),
        )
        .children(rows)
}

/// Before / after diff body: two columns, line numbers, added and removed row tints.
pub fn diff_block(before: Vec<DiffLine>, after: Vec<DiffLine>) -> Div {
    div()
        .w_full()
        .flex()
        .child(diff_column("before", before))
        .child(div().w(gpui::px(1.)).bg(color(WINDOW_HAIRLINE)))
        .child(diff_column("after", after))
}

/// A few diff lines inside a permission card (what the edit would change); `more` lines were
/// left out.
pub fn diff_preview(rows: Vec<DiffLine>, more: usize) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .py(u(4.))
        .rounded(u(8.))
        .bg(color(WINDOW))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .overflow_hidden()
        .children(rows.into_iter().map(|l| diff_line_row(l, 8., 18., 10.)))
        .children((more > 0).then(|| {
            mono(TYPE_MONO_DIFF, TEXT_FAINT)
                .h(u(20.))
                .pl(u(8. + 18. + 10.))
                .flex()
                .items_center()
                .child(SharedString::from(format!("\u{2026} {more} more lines")))
        }))
}

/// The file path over a unified diff.
pub fn diff_path(path: &str) -> Div {
    mono(TYPE_MONO_TINY, TEXT_FAINT)
        .h(u(34.))
        .flex_none()
        .px(u(10.))
        .flex()
        .items_center()
        .child(SharedString::from(path.to_string()))
}

/// A banner over a diff ("Edit did not apply · Nothing changed"): danger text on the removed tint.
pub fn diff_banner(text: &str) -> Div {
    mono(TYPE_MONO_TINY, DANGER)
        .h(u(28.))
        .flex_none()
        .px(u(10.))
        .flex()
        .items_center()
        .bg(color(DIFF_REMOVED_BG))
        .child(SharedString::from(text.to_string()))
}

type Pair = (Option<DiffLine>, Option<DiffLine>);

/// Pairs an edit's rows for two columns: each removed run sits beside the added run after it,
/// the shorter side gets `None`; context lines sit on both sides.
pub fn pair_rows(rows: Vec<DiffLine>) -> Vec<Pair> {
    fn flush(out: &mut Vec<Pair>, del: &mut Vec<DiffLine>, add: &mut Vec<DiffLine>) {
        let (mut d, mut a) = (
            std::mem::take(del).into_iter(),
            std::mem::take(add).into_iter(),
        );
        loop {
            let (l, r) = (d.next(), a.next());
            if l.is_none() && r.is_none() {
                break;
            }
            out.push((l, r));
        }
    }
    let (mut out, mut del, mut add) = (vec![], vec![], vec![]);
    for l in rows {
        match l.kind {
            // A removed line after an added one starts the next run.
            DiffKind::Removed => {
                if !add.is_empty() {
                    flush(&mut out, &mut del, &mut add);
                }
                del.push(l);
            }
            DiffKind::Added => add.push(l),
            DiffKind::Context => {
                flush(&mut out, &mut del, &mut add);
                let r = diff_line(l.n, l.text.clone(), DiffKind::Context);
                out.push((Some(l), Some(r)));
            }
        }
    }
    flush(&mut out, &mut del, &mut add);
    out
}

/// One half of a split row: number column (right-aligned, fills its 40 px), then the code; a
/// hatched blank where this side has no line.
fn diff_half(l: Option<DiffLine>) -> Div {
    let half = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .items_center();
    let Some(l) = l else {
        return half.bg(gpui::pattern_slash(color_a(DIFF_NIL_STRIPE), 1., 6.));
    };
    let (bg, c) = match l.kind {
        DiffKind::Context => (None, TEXT_SECONDARY),
        DiffKind::Added => (Some(DIFF_ADDED_BG), SUCCESS),
        DiffKind::Removed => (Some(DIFF_REMOVED_BG), DANGER),
    };
    let half = half
        .child(
            mono(TYPE_MONO_DIFF, TEXT_FAINT)
                .w(u(DIFF_NUM_W))
                .flex_none()
                .pr(u(DIFF_CODE_PAD))
                .flex()
                .justify_end()
                .child(SharedString::from(l.n.to_string())),
        )
        .child(
            mono(TYPE_MONO_DIFF, c)
                .pl(u(DIFF_CODE_PAD))
                .child(SharedString::from(l.text.replace(' ', "\u{a0}"))),
        );
    match bg {
        Some(b) => half.bg(color(b)),
        None => half,
    }
}

/// The rows of an edit side by side (canvas): old left, new right, rows edge to edge, no divider.
pub fn diff_split(rows: Vec<DiffLine>) -> Vec<Div> {
    pair_rows(rows)
        .into_iter()
        .map(|(l, r)| {
            div()
                .w_full()
                .h(u(20.))
                .flex_none()
                .flex()
                .child(diff_half(l))
                .child(diff_half(r))
        })
        .collect()
}

/// The rows of an edit stacked (a narrow View, V010 §4): one full-width row each, in order.
pub fn diff_stacked(rows: Vec<DiffLine>) -> Vec<Div> {
    rows.into_iter()
        .map(|l| {
            div()
                .w_full()
                .h(u(20.))
                .flex_none()
                .flex()
                .child(diff_half(Some(l)))
        })
        .collect()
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
mod split_tests {
    use super::*;

    fn l(n: u32, k: DiffKind) -> DiffLine {
        diff_line(n, "x", k)
    }

    #[test]
    fn removed_run_pairs_with_the_added_run_after_it() {
        use DiffKind::*;
        let rows = vec![
            l(1, Removed),
            l(2, Removed),
            l(3, Removed),
            l(1, Added),
            l(2, Added),
        ];
        let p = pair_rows(rows);
        let shape: Vec<_> = p.iter().map(|(a, b)| (a.is_some(), b.is_some())).collect();
        assert_eq!(shape, [(true, true), (true, true), (true, false)]);
        // Pure addition: blank old side.
        let p = pair_rows(vec![l(1, Added)]);
        assert!(p[0].0.is_none() && p[0].1.is_some());
    }
}
