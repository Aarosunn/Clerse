//! Window content: prose, user bubble, permission card, tool line, attachment buttons.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled,
    StyledText, TextRun, Window, div, prelude::FluentBuilder,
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

/// Whether a permission card's countdown is urgent (red at 10 s or less, M34).
pub fn perm_timeout_soon(seconds_left: u32) -> bool {
    seconds_left <= 10
}

/// The permission card's countdown label (M34, artifact `times out in Ns`).
pub fn perm_timeout_label(seconds_left: u32) -> String {
    format!("times out in {seconds_left}s")
}

/// [`permission_card`] with the caller's own option buttons (the canvas card's can be clicked).
pub fn permission_card_with(
    title: &str,
    command: &str,
    time_left: &str,
    buttons: Vec<AnyElement>,
    preview: Option<AnyElement>,
) -> Div {
    permission_card_with_soon(title, command, time_left, false, buttons, preview)
}

/// Compact inline keycap + label button for a permission card (UX `.tperm-keys button`).
pub fn perm_key_button(
    id: impl Into<ElementId>,
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (kbg, kfg) = if primary {
        (ACCENT, WINDOW)
    } else {
        (PILL, TEXT)
    };
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .gap(u(5.))
        .pl(u(3.))
        .pr(u(7.))
        .py(u(3.))
        .rounded(u(7.))
        .cursor_pointer()
        .hover(|s| s.bg(color(WINDOW)))
        .on_click(on_click)
        .child(
            div()
                .min_w(u(19.))
                .h(u(19.))
                .px(u(4.))
                .rounded(u(5.))
                .bg(color(kbg))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    mono(TYPE_META, kfg)
                        .font_weight(WEIGHT_SEMIBOLD)
                        .child(key.into()),
                ),
        )
        .child(
            text(TYPE_META, TEXT_SECONDARY)
                .whitespace_nowrap()
                .child(label.into()),
        )
}

/// Inline header row of a permission card (UX `.tperm-q`): `"Claude wants to run <cmd>"` + countdown.
fn perm_header(title: &str, command: &str, time_left: &str, soon: bool) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(8.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_x(u(6.))
                .gap_y(u(3.))
                .child(
                    text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM)
                        .whitespace_nowrap()
                        .child(SharedString::from(title.to_string())),
                )
                .when(!command.is_empty(), |d| {
                    d.child(
                        mono(TYPE_META, TEXT)
                            .px(u(6.))
                            .py(u(2.))
                            .rounded(u(4.))
                            .bg(color(WINDOW))
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(SharedString::from(command.to_string())),
                    )
                }),
        )
        .when(!time_left.is_empty(), |d| {
            d.child(
                mono(TYPE_META, if soon { DANGER } else { TEXT_HINT })
                    .flex_none()
                    .whitespace_nowrap()
                    .child(SharedString::from(time_left.to_string())),
            )
        })
}

/// [`permission_card_with`] with an urgent flag that colours the countdown red (M34).
pub fn permission_card_with_soon(
    title: &str,
    command: &str,
    time_left: &str,
    soon: bool,
    buttons: Vec<AnyElement>,
    preview: Option<AnyElement>,
) -> Div {
    div()
        .w_full()
        .px(u(13.))
        .py(u(11.))
        .flex()
        .flex_col()
        .gap(u(9.))
        .rounded(u(9.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .child(perm_header(title, command, time_left, soon))
        .children(preview)
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_x(u(6.))
                .gap_y(u(4.))
                .children(buttons),
        )
}

/// [`permission_card_with_soon`] with the inline deny-reason box open instead of the option buttons (M36).
#[allow(clippy::too_many_arguments)]
pub fn permission_card_reply(
    title: &str,
    command: &str,
    time_left: &str,
    soon: bool,
    preview: Option<AnyElement>,
    input: AnyElement,
    on_back: impl Fn(&mut Window, &mut App) + 'static,
    on_send: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let reply_box = div()
        .debug_selector(|| "perm-reply-box".into())
        .flex()
        .flex_col()
        .gap(u(8.))
        .child(
            div()
                .px(u(11.))
                .py(u(8.))
                .rounded(u(8.))
                .bg(color(WINDOW))
                .border_1()
                .border_color(color(ACCENT_OUTLINE))
                .font_family(ui_font())
                .text_size(u(TYPE_BODY))
                .text_color(color(TEXT))
                .child(input),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(
                    text(TYPE_KEYCAP, TEXT_HINT)
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child("Enter sends the reply and denies \u{b7} Esc backs out"),
                )
                .child(
                    button("Back", ButtonKind::Secondary)
                        .on_click("perm-reply-back", move |_, w, cx| on_back(w, cx)),
                )
                .child(
                    button("Send and deny", ButtonKind::Warm)
                        .on_click("perm-reply-send", move |_, w, cx| on_send(w, cx)),
                ),
        );
    div()
        .w_full()
        .px(u(13.))
        .py(u(11.))
        .flex()
        .flex_col()
        .gap(u(9.))
        .rounded(u(9.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .child(perm_header(title, command, time_left, soon))
        .children(preview)
        .child(reply_box)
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

/// A hairline across the window with a small hint label in the middle: where a `/clear` cut the
/// session. The messages above stay; the next one starts fresh.
pub fn divider_row(size: f32, label: &str) -> Div {
    let line = || div().flex_1().h(u(1.)).bg(color(WINDOW_HAIRLINE));
    div()
        .w_full()
        .py(u(size * 0.5))
        .flex()
        .items_center()
        .gap(u(size * 0.8))
        .child(line())
        .child(
            mono(size, TEXT_HINT)
                .flex_none()
                .child(SharedString::from(label.to_string())),
        )
        .child(line())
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
    plan_card_with(size, steps, key, None, dismiss)
}

/// Like [`plan_card`], with optional "Pin to View" and "Dismiss" footer actions (artifact `.cp-foot`).
pub fn plan_card_with(
    size: f32,
    steps: Vec<(String, PlanMark)>,
    key: usize,
    pin: Option<PlanDismiss>,
    dismiss: Option<PlanDismiss>,
) -> Div {
    let done = steps.iter().filter(|s| s.1 == PlanMark::Done).count();
    let doing = steps.iter().any(|s| s.1 == PlanMark::Doing);
    let total = steps.len();
    let status_note = if total > 0 && done == total {
        Some("All done")
    } else if total > 0 && !doing {
        Some("Paused \u{b7} picks up next turn")
    } else {
        None
    };
    let glyph = size * 0.95;
    let head =
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(text_w(size, TEXT_PROSE, WEIGHT_MEDIUM).child("Plan"))
                    .children(status_note.map(|s| text(size * 0.88, TEXT_HINT).child(s))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(size * 0.4))
                    .child(div().flex_none().size(u(size * 0.95)).child(
                        crate::shapes::progress_ring(
                            done as f32 / total.max(1) as f32,
                            color(KEYCAP_BORDER),
                            color(TOOL_OK),
                        ),
                    ))
                    .child(
                        mono(size * 0.92, TEXT_HINT)
                            .child(SharedString::from(format!("{done}/{total}"))),
                    ),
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
    let foot = (pin.is_some() || dismiss.is_some()).then(|| {
        div()
            .flex()
            .items_center()
            .gap(u(6.))
            .pt(u(4.))
            .children(pin.map(|f| {
                div()
                    .id(("plan-pin", key))
                    .debug_selector(|| "plan-pin".to_string())
                    .cursor_pointer()
                    .px(u(9.))
                    .py(u(4.))
                    .rounded(u(7.))
                    .bg(color(PILL))
                    .hover(|s| s.bg(color(ATTACH_OPEN)))
                    .child(text_w(TYPE_META, TEXT_PROSE, WEIGHT_MEDIUM).child("Pin to View"))
                    .on_click(move |_, w, cx| f(w, cx))
            }))
            .children(dismiss.map(|f| {
                div()
                    .id(("plan-dismiss", key))
                    .debug_selector(|| "plan-dismiss".to_string())
                    .ml_auto()
                    .cursor_pointer()
                    .px(u(9.))
                    .py(u(4.))
                    .rounded(u(7.))
                    .hover(|s| s.bg(color(ATTACH_OPEN)))
                    .child(text_w(TYPE_META, TEXT_PLACEHOLDER, WEIGHT_MEDIUM).child("Dismiss"))
                    .on_click(move |_, w, cx| f(w, cx))
            }))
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
        .children(foot)
}

/// The status mark at the left of a progress list row (artifact `.cp-st`): a 9 px circle for
/// todo, a green check for done, a turning spinner for doing.
pub(super) fn progress_mark(mark: PlanMark, spin_key: usize) -> AnyElement {
    let inner: AnyElement = match mark {
        PlanMark::Done => icon(Icon::Check, u(12.), color(TOOL_OK)).into_any_element(),
        PlanMark::Doing => crate::motion::pulse(
            icon(Icon::LoaderCircle, u(12.), color(ACCENT_TEXT)),
            ("prog-spin", spin_key),
            750,
            |i, t| i.with_transformation(gpui::Transformation::rotate(gpui::percentage(t))),
        ),
        PlanMark::Todo => div()
            .size(u(9.))
            .rounded_full()
            .border(u(1.5))
            .border_color(color(TEXT_FAINT))
            .into_any_element(),
    };
    div()
        .flex_none()
        .size(u(14.))
        .mt(u(2.))
        .flex()
        .items_center()
        .justify_center()
        .child(inner)
        .into_any_element()
}

/// The merged Progress tab body (artifact `.cp-list.tv-prog`, `.tv-empty`, `.tv-step`):
/// Claude's read-only plan steps, then the user's clickable own items, or "No progress yet."
/// when both are empty, followed by the "Add a step" input box.
pub fn progress_list(
    size: f32,
    plan: Vec<(String, PlanMark)>,
    mine: Vec<(String, bool)>,
    key: usize,
    on_toggle: ItemHandler,
    input: AnyElement,
) -> Div {
    let empty = plan.is_empty() && mine.is_empty();
    let row_text = |t: String, mark: PlanMark| {
        let c = match mark {
            PlanMark::Done => TEXT_PLACEHOLDER,
            PlanMark::Doing => TEXT,
            PlanMark::Todo => TEXT_PROSE,
        };
        let d = div()
            .flex_1()
            .min_w_0()
            .font_family(ui_font())
            .text_size(u(size))
            .line_height(gpui::relative(1.4))
            .text_color(color(c))
            .whitespace_normal()
            .child(SharedString::from(t));
        if mark == PlanMark::Done {
            d.line_through()
        } else {
            d
        }
    };
    let plan_rows = plan.into_iter().enumerate().map(|(i, (t, m))| {
        div()
            .flex()
            .items_start()
            .gap(u(9.))
            .px(u(10.))
            .py(u(4.))
            .child(progress_mark(m, key.wrapping_add(i)))
            .child(row_text(t, m))
            .into_any_element()
    });
    let own_rows = mine.into_iter().enumerate().map(|(i, (t, done))| {
        let on = on_toggle.clone();
        let mark = if done { PlanMark::Done } else { PlanMark::Todo };
        div()
            .id(("own-step", i))
            .debug_selector(move || format!("own-step-{i}"))
            .flex()
            .items_start()
            .gap(u(9.))
            .px(u(10.))
            .py(u(4.))
            .cursor_pointer()
            .child(progress_mark(mark, key.wrapping_add(1000 + i)))
            .child(row_text(t, mark))
            .on_click(move |_, w, cx| on(i, w, cx))
            .into_any_element()
    });
    let content: AnyElement = if empty {
        div()
            .mx(u(10.))
            .my(u(8.))
            .font_family(ui_font())
            .text_size(u(size))
            .line_height(gpui::relative(1.5))
            .text_color(color(TEXT_PLACEHOLDER))
            .whitespace_normal()
            .child("No progress yet.")
            .into_any_element()
    } else {
        div()
            .w_full()
            .flex()
            .flex_col()
            .py(u(2.))
            .children(plan_rows)
            .children(own_rows)
            .into_any_element()
    };
    let input_box = div()
        .mx(u(10.))
        .mt(u(4.))
        .mb(u(12.))
        .px(u(10.))
        .py(u(7.))
        .rounded(u(8.))
        .bg(color(WINDOW_RAISED))
        .child(input);
    div()
        .w_full()
        .flex()
        .flex_col()
        .px(u(6.))
        .py(u(10.))
        .child(content)
        .child(input_box)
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

/// The quiet "Progress · 2/5" line that stands for a dismissed or pinned plan card. It is the
/// whole click target (artifact `.tplan`).
/// Floating top-right expandable progress pill inside a chat body (UX `.plan-pill`, M41/M42).
pub fn plan_pill(
    id: impl Into<ElementId>,
    done: usize,
    total: usize,
    current: &str,
    open: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let frac = if total > 0 {
        done as f32 / total as f32
    } else {
        0.
    };
    div()
        .id(id)
        .debug_selector(|| "plan-pill".to_string())
        .flex()
        .items_center()
        .gap(u(8.))
        .px(u(10.))
        .py(u(5.))
        .rounded(u(8.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(WINDOW_HAIRLINE))
        .cursor_pointer()
        .hover(|s| s.bg(color(WINDOW_RAISED)))
        .on_click(move |_, w, cx| on_toggle(w, cx))
        .child(
            div()
                .flex_none()
                .size(u(12.))
                .child(crate::shapes::progress_ring(
                    frac,
                    color(KEYCAP_BORDER),
                    color(TOOL_OK),
                )),
        )
        .child(
            mono(TYPE_META, TEXT)
                .font_weight(WEIGHT_MEDIUM)
                .whitespace_nowrap()
                .child(SharedString::from(format!("{done}/{total}"))),
        )
        .when(!current.is_empty(), |d| {
            d.child(
                text(TYPE_META, TEXT_SECONDARY)
                    .max_w(u(190.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(current.to_string())),
            )
        })
        .child(if open {
            icon(Icon::ChevronDown, u(12.), color(TEXT_HINT))
                .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5)))
        } else {
            icon(Icon::ChevronDown, u(12.), color(TEXT_HINT))
        })
}

pub fn plan_note(size: f32, done: usize, total: usize) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(7.))
        .px(u(size * 0.5))
        .py(u(3.))
        .rounded(u(5.))
        .child(
            mono(size * 0.92, TEXT_PROSE)
                .font_weight(WEIGHT_MEDIUM)
                .child("Progress"),
        )
        .child(
            mono(size * 0.92, TEXT_PLACEHOLDER)
                .child(SharedString::from(format!("· {done}/{total}"))),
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
