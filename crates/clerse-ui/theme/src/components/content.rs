//! Window content: prose, user bubble, tool line, attachment buttons.

use super::md_table::TextWidth;
use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, TextRun,
    Window, div, prelude::FluentBuilder,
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
    parts: Vec<Part>,
    trail: Option<Trail>,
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
        parts: vec![],
        trail: None,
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
    /// An element after the last word (see [`Trail`]): on the last line when it fits there,
    /// else at the start of a line of its own.
    pub fn trail(mut self, t: Option<Trail>) -> Self {
        self.trail = t;
        self
    }

    /// How wide its text is, in text sizes.
    pub(super) fn width(&self, window: &Window) -> TextWidth {
        let (text, runs) = self.styled();
        // The size it is drawn at, so that what is shaped here is not shaped again.
        let size = u(self.size).to_pixels(window.rem_size());
        let system = window.text_system();
        let lines = system.shape_text(text.into(), size, &runs, None, None);
        let mut widest = TextWidth::default();
        for line in lines.unwrap_or_default() {
            let shaped = &line.unwrapped_layout;
            let glyphs = shaped.runs.iter().flat_map(|run| &run.glyphs);
            let (mut before, mut from, mut to) = ('\0', gpui::px(0.), gpui::px(0.));
            for glyph in glyphs {
                let x = glyph.position.x;
                let c = line.text[glyph.index..].chars().next().unwrap_or_default();
                // The space after a word hangs over the edge.
                if before != ' ' {
                    to = x;
                }
                if gpui::breaks_before(before, c) {
                    widest.word = widest.word.max((to - from) / size);
                    from = x;
                }
                before = c;
            }
            widest.word = widest.word.max((shaped.width - from) / size);
            widest.line = widest.line.max(shaped.width / size);
        }
        widest
    }

    /// Its text and the runs that say how it looks.
    fn styled(&self) -> (String, Vec<TextRun>) {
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
        (whole, runs)
    }
}

impl RenderOnce for Prose {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let (mut whole, runs) = self.styled();
        let mut runs = match self.fade {
            Some(f) => fade_runs(&whole, runs, f),
            None => runs,
        };
        let end = whole.len();
        // A trail's room: invisible mono characters after the text (see `trail::placeholder`).
        let trail = self.trail.map(|t| {
            let keep = placeholder(t.w, self.size);
            runs.push(TextRun {
                len: keep.len(),
                font: gpui::font(mono_font()),
                color: gpui::transparent_black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            whole.push_str(&keep);
            t.el
        });
        let styled = StyledText::new(whole).with_runs(runs);
        let layout = styled.layout().clone();
        let size = self.size;
        let trail = trail.map(|el| TrailAt {
            layout: layout.clone(),
            at: end,
            first: gpui::px(size * MONO_ADVANCE * f32::from(window.rem_size()) / 16.),
            child: div()
                .h(u(size * self.line))
                .flex()
                .items_center()
                .child(el)
                .into_any_element(),
        });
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
        d.child(styled).children(caret).children(trail)
    }
}

/// The most words, or groups of words that landed together, that fade at a time in one [`Fade`]:
/// enough that it reads smooth, few enough that a paragraph stays a handful of runs.
pub const FADE_PIECES: usize = 13;

/// The newest text of a reply being revealed, fading in (ux.html `.cwin .prose .w`: each word
/// fades in over 0.34 s as it lands): its last bytes in pieces of one opacity each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fade {
    /// (bytes, opacity), the newest last; the ones not used come first and are empty.
    pieces: [(usize, f32); FADE_PIECES],
}

impl Fade {
    /// `pieces`: (bytes, opacity) up to the end of the text, the newest last. Of more than
    /// [`FADE_PIECES`] the oldest show in full.
    pub fn new(pieces: impl Iterator<Item = (usize, f32)>) -> Self {
        let mut f = Fade::default();
        for p in pieces {
            f.pieces.rotate_left(1);
            f.pieces[FADE_PIECES - 1] = p;
        }
        f
    }

    /// What fades of a text that ends `bytes` before the one this is for; `None`: nothing.
    pub fn before(mut self, bytes: usize) -> Option<Self> {
        let mut after = bytes;
        for p in self.pieces.iter_mut().rev() {
            let cut = after.min(p.0);
            p.0 -= cut;
            after -= cut;
        }
        self.pieces().next().is_some().then_some(self)
    }

    /// (bytes, opacity) of what fades, the newest last.
    pub fn pieces(&self) -> impl Iterator<Item = (usize, f32)> {
        self.pieces.into_iter().filter(|p| p.0 > 0)
    }
}

/// `runs` over `whole` with its end split into the pieces of `f`, each drawn at its opacity (text
/// and its chip background alike).
pub fn fade_runs(whole: &str, runs: Vec<TextRun>, f: Fade) -> Vec<TextRun> {
    let boundary = |mut c: usize| {
        while !whole.is_char_boundary(c) {
            c += 1;
        }
        c
    };
    // Where each piece ends, and its opacity. The oldest may have begun before this text.
    let mut to_come: usize = f.pieces().map(|p| p.0).sum();
    let start = boundary(whole.len().saturating_sub(to_come));
    let mut ends = f.pieces().map(|(bytes, alpha)| {
        to_come -= bytes;
        (boundary(whole.len().saturating_sub(to_come)), alpha)
    });
    let mut piece = (start, 1.);
    let mut out = Vec::with_capacity(runs.len() + FADE_PIECES);
    let mut pos = 0;
    for run in runs {
        let end = pos + run.len;
        while pos < end {
            while piece.0 <= pos {
                piece = ends.next().unwrap_or((usize::MAX, 1.));
            }
            let to = piece.0.min(end);
            let mut part = TextRun {
                len: to - pos,
                ..run.clone()
            };
            part.color.a *= piece.1;
            if let Some(bg) = part.background_color.as_mut() {
                bg.a *= piece.1;
            }
            out.push(part);
            pos = to;
        }
    }
    out
}

/// A hidden reply's top and bottom margins (UX page `.cwin-msgs > .rfold { margin: -21px 0
/// -8px }`, `-33px` on top after a message of yours, which keeps 12 px of its own under it):
/// the line sits ~6 px under the message above and hidden lines stack 7 px apart.
pub fn hidden_reply_margins(after_bubble: bool) -> [f32; 2] {
    [if after_bubble { -33. } else { -21. }, -8.]
}

/// The hidden reply line's tooltip (UX `.rfold`).
pub const HIDDEN_REPLY_TIP: &str = "Hidden reply: click to open";

/// A hidden assistant reply collapsed to a 2 px hairline inside a 16 px click target (M25,
/// artifact `.play .rfold`). Click opens it. `after_bubble`: it follows a message of yours.
pub fn hidden_reply_line(
    id: usize,
    after_bubble: bool,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    let [top, bottom] = hidden_reply_margins(after_bubble);
    div()
        .id(("hidden-reply", id))
        .debug_selector(move || format!("hidden-reply-{id}"))
        .w_full()
        // In a list that scrolls it would give up its height.
        .flex_none()
        .h(u(16.))
        .mt(u(top))
        .mb(u(bottom))
        .flex()
        .items_center()
        .cursor_pointer()
        .group("rfold")
        .tooltip(text_tip(HIDDEN_REPLY_TIP))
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
    // UX page `drawEdited`: the toggle's title.
    let label = if showing_edit {
        "Edited for display (Claude still has the original). Click: show the original"
    } else {
        "Original reply. Click: show your edit"
    };
    div()
        .id(("reply-edit-mark", id))
        .debug_selector(move || format!("reply-edit-mark-{id}"))
        .flex_none()
        .group("rmark")
        .size(u(20.))
        .rounded(u(6.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(showing_edit, |d| d.bg(color(RMARK_ON_FILL)))
        .hover(|s| s.bg(color(RMARK_HOVER)))
        .tooltip(text_tip(label))
        .on_click(move |_, w, cx| on_toggle(w, cx))
        .child(
            icon(
                Icon::MsgEdit,
                u(12.),
                color(if showing_edit {
                    RMARK_ON
                } else {
                    TEXT_PLACEHOLDER
                }),
            )
            .group_hover("rmark", |s| s.text_color(color(TEXT))),
        )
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

/// A bubble beside its attempts switcher: as wide as its text up to `max_w` design px, with
/// no full-width row of its own (the switcher's row places it).
pub fn bubble_capped(
    content: impl IntoElement,
    size: f32,
    mark: Option<MessageMark>,
    max_w: f32,
) -> Div {
    bubble_box(content, size, mark).max_w(u(max_w))
}

/// [`bubble_with`], marked as the message j / k picked.
/// `size` is the text size: [`TYPE_BUBBLE`] gives the page's bubble, smaller sizes scale it.
pub fn bubble_marked(content: impl IntoElement, size: f32, mark: Option<MessageMark>) -> Div {
    div()
        .w_full()
        .flex()
        .justify_end()
        .child(bubble_fit(content, size, mark))
}

/// The bubble of [`bubble_marked`] without the row that puts it at the right edge.
pub fn bubble_fit(content: impl IntoElement, size: f32, mark: Option<MessageMark>) -> Div {
    bubble_box(content, size, mark).max_w(gpui::relative(BUBBLE_MAX))
}

/// The bubble itself, with no width cap.
fn bubble_box(content: impl IntoElement, size: f32, mark: Option<MessageMark>) -> Div {
    let k = size / TYPE_BUBBLE;
    div()
        .relative()
        .min_w_0()
        .px(u(BUBBLE_PAD_X * k))
        .py(u(BUBBLE_PAD_Y * k))
        .rounded(u(BUBBLE_RADIUS * k))
        .bg(color(BUBBLE_FILL))
        .font_family(ui_font())
        .text_size(u(size))
        .line_height(gpui::relative(BUBBLE_LINE))
        .text_color(color(TEXT))
        .child(content)
        .children(mark.map(message_mark))
}

/// The files of a sent message, over its text (UX page `.bfiles`).
pub fn sent_files(files: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(u(6.))
        .mb(u(8.))
        .children(files)
}

/// One of them (`.bfile`): `glyph` and its name.
pub fn sent_file(name: SharedString, glyph: Icon) -> Div {
    div()
        .flex_none()
        .h(u(24.))
        .flex()
        .items_center()
        .gap(u(6.))
        .px(u(8.))
        .rounded(u(6.))
        .bg(color(SENT_FILE_FILL))
        .child(icon(glyph, u(11.), color(TEXT_PLACEHOLDER)))
        .child(sent_name(TYPE_META, TEXT, name))
}

/// A picture of it (`.bfile.img`), drawn `w` x `h`, its name under it. `None`: its place is kept.
pub fn sent_picture(
    name: SharedString,
    picture: Option<std::sync::Arc<gpui::RenderImage>>,
    (w, h): (f32, f32),
) -> Div {
    let place = div().w(u(w)).h(u(h));
    div()
        .flex_none()
        .flex()
        .flex_col()
        .items_start()
        .gap(u(4.))
        .p(u(4.))
        .rounded(u(6.))
        .bg(color(SENT_FILE_FILL))
        .child(match picture {
            Some(p) => place.child(gpui::img(p).w(u(w)).h(u(h)).rounded(u(SENT_PICTURE_RADIUS))),
            None => place,
        })
        .child(sent_name(TYPE_SENT_PICTURE, TEXT_PLACEHOLDER, name).px(u(2.)))
}

fn sent_name(size: f32, c: u32, name: SharedString) -> Div {
    mono(size, c)
        .max_w(u(180.))
        .overflow_hidden()
        .text_ellipsis()
        .child(name)
}

/// Its tooltip (`.bdraft`'s `title`).
pub const UNSENT_TIP: &str = "Not sent yet: type the message below";

/// The first message of a branch before it is sent, where a counter shows it in place
/// (`.bdraft`): dimmed, in a thin line, no fill. The page's is italic too; Geist has no italic face
/// here (see the text element above). `bubble` is the message's own.
pub fn bubble_unsent(bubble: Div) -> Stateful<Div> {
    bubble
        .bg(gpui::transparent_black())
        .border_1()
        .border_color(color(UNSENT_LINE))
        .text_color(color(UNSENT_TEXT))
        .id("unsent")
        .debug_selector(|| "unsent".into())
        .tooltip(text_tip(UNSENT_TIP))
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
    /// Waits for your answer to its permission request: an ellipsis (UX page `.tst` "…").
    Waiting,
}

/// A tool's mark as the UX page writes it (`.tst`, text in the line's mono): `✓` green when done,
/// `✗` red when it failed, `■` grey when it never finished, `…` grey while it waits for you; a
/// 14 px wide box at type scale `k`, the glyph centred. A running tool has its ring instead
/// ([`tool_row`]). Geist Mono has none of these glyphs: like the page, the text falls back to
/// the system's monospace face.
pub fn status_glyph(size: f32, k: f32, mark: ToolMark) -> Div {
    let (glyph, c) = match mark {
        ToolMark::Done => ("\u{2713}", TOOL_OK),
        ToolMark::Failed => ("\u{2717}", TOOL_BAD),
        ToolMark::Stopped => ("\u{25a0}", TEXT_HINT),
        ToolMark::Waiting | ToolMark::Running => ("\u{2026}", TEXT_HINT),
    };
    mono(size, c)
        .flex_none()
        .w(u(TOOL_TAIL_MARK_W * k))
        .flex()
        .justify_center()
        .child(glyph)
}

/// The ring of a running tool (UX page `.tspin`): a 9 px circle, its 1.5 px track in
/// `TOOL_SPIN_TRACK` with a quarter in `ACCENT_TEXT` that turns. `k` scales it with the row. The
/// quarter paints alone in each frame: a command can run for hours in the background, and the
/// window it is in keeps its drawing.
pub(super) fn tool_spinner(k: f32) -> Div {
    let d = TOOL_SPIN * k;
    div()
        .relative()
        .flex_none()
        .size(u(d))
        .child(
            div()
                .absolute()
                .size_full()
                .rounded_full()
                .border(u(1.5 * k))
                .border_color(color(TOOL_SPIN_TRACK)),
        )
        .child(
            crate::motion::turning(Icon::SpinArc, crate::motion::SPINNER, color(ACCENT_TEXT))
                .absolute()
                .size_full(),
        )
}

/// The longest note of a tool line that keeps its room, in characters:
/// "12 failed, 1234 passed ·  123.4s".
const SHORT_NOTE: usize = 32;

/// One tool line of a thread (owner's preview): wrench, a bright `text[0]` ("Read 3 files", "$",
/// "Edit"), the quieter `text[1]` (command, path; cut with an ellipsis), then `text[2]` ("+22 −4",
/// "1.2s") and the status mark at the right end. `wrench: false` is a row under a summary
/// line: no icon, the caller indents it. `dash`: the minimise control of a finished line (left of the mark).
pub fn tool_row(
    size: f32,
    wrench: bool,
    text: [&str; 3],
    dash: Option<AnyElement>,
    mark: ToolMark,
) -> Div {
    let [lead, rest, note] = text;
    let text = [lead, rest, "", note];
    tool_row_warned(size, wrench.then_some(TEXT_HINT), text, dash, mark, None)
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

/// The fewest characters of a longer note that show.
const NOTE_LEAST: f32 = 16.;

/// Whether the target `rest` of a row that begins with `lead` is a path: the end of one says most,
/// the start of anything else does (a command, a pattern, an address).
fn is_path(lead: &str, rest: &str) -> bool {
    let first = rest.split_whitespace().next().unwrap_or("");
    match lead {
        "Read" | "Edit" | "Write" | "Reading" | "Editing" => true,
        "$" | "Search" | "Searching" | ASKED => false,
        _ => first.contains('/') && !first.contains("://"),
    }
}

/// What the row of a question that got no answer begins with. Its text goes on below.
pub const ASKED: &str = "Asked:";

/// [`tool_row`] with `text[2]` the counts of a summary line, right after its words (UX page
/// `.tsum .ta`; `text[3]` is the note at the end), and after them `warn` (an [`also_edited_line`],
/// or a [`warn_mark`] on a summary line). `wrench`: its colour (brick while the line's panel is
/// open).
pub fn tool_row_warned(
    size: f32,
    wrench: Option<u32>,
    text: [&str; 4],
    dash: Option<AnyElement>,
    mark: ToolMark,
    warn: Option<AnyElement>,
) -> Div {
    let s = |x: &str| SharedString::from(x.to_string());
    let [lead, rest, counts, note_full] = text;
    let (note, subline) = match note_full.split_once('\n') {
        Some((a, b)) => (a, Some(b)),
        None => (note_full, None),
    };
    // UX page `.trow` at 13 px: padded 5 / 8, 9 px gaps, 12 px times; other sizes scale it.
    let k = size / TOOL_ROW_TYPE;
    let failed = mark == ToolMark::Failed;
    let mark: AnyElement = match mark {
        ToolMark::Running => tool_spinner(k).into_any_element(),
        m => status_glyph(size, k, m).into_any_element(),
    };
    // A failed command's verb and target turn pink (UX page `.tcmd.failed .tk, .ta`).
    let (lead_c, rest_c) = if failed {
        (TOOL_FAILED_TEXT, TOOL_FAILED_TEXT)
    } else {
        (TEXT_PROSE, TEXT_SECONDARY)
    };
    // "+22 \u{2212}4" counts are green and red; a time stays hint grey.
    let words = |text: &str, size: f32| -> Vec<Div> {
        let word = |w: &str| {
            let c = match w.chars().next() {
                Some('+') => SUCCESS,
                Some('\u{2212}') => DANGER,
                _ => TEXT_HINT,
            };
            mono(size, c).child(s(w))
        };
        text.split_whitespace().map(word).collect()
    };
    let counts = (!counts.is_empty()).then(|| {
        div()
            .debug_selector(|| "tool-counts".to_string())
            .flex_none()
            .flex()
            .gap(u(size * 0.6))
            .children(words(counts, size))
    });
    // No width of its own: the negative margin widens it past the column, the fill (and the
    // mark) then sit level with the text on both sides.
    let row = div()
        .group("tool-line")
        .px(u(8. * k))
        .mx(u(-8. * k))
        .py(u(5. * k))
        .rounded(u(6.))
        .flex()
        .items_center()
        .gap(u(9. * k))
        .children(wrench.map(|c| icon(Icon::Wrench, u(size), color(c))))
        .child(
            mono(size, lead_c)
                .font_weight(WEIGHT_SEMIBOLD)
                .flex_none()
                .child(s(lead)),
        )
        .child(
            // A long path is cut at its start, so the file name stays (Verify B v1: "Write /tm").
            // Anything else says at its start what it is: cut at its end (UX page `.ta`). Both
            // with an ellipsis, never in the middle of a letter.
            // Sized by its text (not `flex_1`'s zero basis), so in a narrow row the note below
            // gives way first and the path keeps its room (W verify4 12: "Write txt").
            div()
                .flex_grow()
                .flex_shrink()
                .min_w_0()
                .flex()
                .gap(u(9. * k))
                .children((!rest.is_empty()).then(|| {
                    let target = mono(size, rest_c)
                        .debug_selector(|| "tool-target".to_string())
                        .min_w_0();
                    let room = div()
                        .debug_selector(|| "tool-target-box".to_string())
                        .min_w_0()
                        .overflow_hidden()
                        .flex();
                    room.child(if lead == ASKED {
                        // All of it: nothing else shows what was asked.
                        target.whitespace_normal().child(s(rest))
                    } else if is_path(lead, rest) {
                        target.flex().child(super::path_text::PathText {
                            text: s(rest),
                            size,
                            ink: color(rest_c),
                        })
                    } else {
                        target.truncate().child(s(rest))
                    })
                }))
                .children(counts)
                .children(warn),
        )
        // The fold dash sits before the time (UX page `.tfold + .tm`).
        .children(dash)
        .child(
            // Counts and times keep their room (UX page `.tm`: `flex: none`). A long status
            // ("did not apply · User denied in Clerse") is cut at its end before the path is.
            div()
                .debug_selector(|| "tool-note".to_string())
                .flex()
                .min_w_0()
                .overflow_hidden()
                .map(|mut d| {
                    let long = note.chars().count() > SHORT_NOTE;
                    d.style().flex_shrink = Some(if long { 1000. } else { 0. });
                    if long {
                        let note = mono(12. * k, TEXT_HINT).min_w_0().truncate().child(s(note));
                        d.min_w(u(NOTE_LEAST * 12. * k * MONO_ADVANCE)).child(note)
                    } else {
                        d.gap(u(size * 0.6)).children(words(note, 12. * k))
                    }
                }),
        )
        .child(
            div()
                .w(u(14. * k))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(mark),
        );
    // What you said with a denial (UX page `.tperm-said`: 13 px, `margin: 2px 0 4px 19px`).
    match subline {
        Some(said) => div().flex().flex_col().child(row).child(
            div()
                .pl(u(19.))
                .pt(u(2.))
                .pb(u(4.))
                .child(super::text(size, TOOL_SAID).child(s(said))),
        ),
        None => row,
    }
}

/// A failed turn's line (UX page `.terr`): read like a tool row, a 15 px alert, "Failed" in
/// semibold pink, the reason, and the caller adds [`failed_retry`] after it. The page cuts the
/// reason; its own is short. Here it is what a CLI said, so it goes on below, and `more` of it is the
/// reason's tip (with an id for that).
pub fn failed_row(size: f32, why: &str, more: Option<(ElementId, String)>) -> Div {
    let k = size / TOOL_ROW_TYPE;
    let why = mono(size, TEXT_SECONDARY)
        .debug_selector(|| "failed-why".into())
        .flex_1()
        .min_w_0()
        .whitespace_normal()
        .line_height(u(FAILED_WHY_LINE * k))
        .py(u((FAILED_LINE_H - FAILED_WHY_LINE) / 2. * k))
        .child(SharedString::from(why.to_string()));
    div()
        .w_full()
        .mt(u(2. * k))
        .mb(u(4. * k))
        .px(u(8. * k))
        .py(u(5. * k))
        .flex()
        .items_start()
        .gap(u(9. * k))
        .child(
            mono(size, FAILED_WORD)
                .font_weight(WEIGHT_SEMIBOLD)
                .flex_none()
                .h(u(FAILED_LINE_H * k))
                .flex()
                .items_center()
                .gap(u(9. * k))
                .child(icon(Icon::CircleAlert, u(15. * k), color(FAILED_ICON)))
                .child("Failed"),
        )
        .child(match more {
            Some((id, more)) => why.id(id).tooltip(text_tip(more)).into_any_element(),
            None => why.into_any_element(),
        })
}

/// The Retry button at the end of a [`failed_row`] (UX page `.terr button`).
pub fn failed_retry(size: f32) -> Div {
    let k = size / TOOL_ROW_TYPE;
    div()
        .flex_none()
        .flex()
        .items_center()
        .px(u(9. * k))
        .py(u(2. * k))
        .rounded(u(6.))
        .border_1()
        .border_color(color(FAILED_RETRY_LINE))
        .cursor_pointer()
        .hover(|s| s.bg(color(FAILED_RETRY_HOVER)))
        .child(mono(12. * k, TEXT_PROSE).child("Retry"))
}

/// The line above the first message that another account answers ("now on Codex"): thin and quiet,
/// nothing to click. Words too long for the window go on below: how much was left out stands last.
pub fn account_line(k: f32, words: impl Into<SharedString>) -> Div {
    let rule = || {
        div()
            .flex_1()
            .min_w(u(12.))
            .h(gpui::px(1.))
            .bg(color(WINDOW_HAIRLINE))
    };
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(u(10.))
        .min_h(u(SHELL_ROW_H))
        .child(rule())
        .child(
            text(TYPE_LABEL * k, TEXT_HINT)
                .min_w_0()
                .whitespace_normal()
                .text_center()
                .debug_selector(|| "account-line-words".into())
                .child(words.into()),
        )
        .child(rule())
}

/// "stopped · 12s" under a reply cut off by Stop: small, right-aligned, like the turn's time
/// (UX page `.tdur.stopped`: 11.5 px mono, warmed `#B8ABA5`). It tucks up under the reply
/// (`.tdur { margin: -18px 0 -8px; padding: 8px 0 }`): the margins sit inside the item's row,
/// so the row's measured height already has them.
pub fn stopped_row(size: f32, time: Option<&str>) -> Div {
    let k = size / TOOL_ROW_TYPE;
    let word = match time {
        Some(t) if !t.is_empty() => format!("stopped \u{b7} {t}"),
        _ => "stopped".to_string(),
    };
    div()
        .w_full()
        .mt(u(-18. * k))
        .mb(u(-8. * k))
        .py(u(8. * k))
        .flex()
        .justify_end()
        .child(mono(TYPE_TURN_TIME * k, STOPPED_TEXT).child(SharedString::from(word)))
}

/// Click handler of the plan card's x.
pub type PlanDismiss = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// A click on own item `i` of a progress tab.
pub type ItemHandler = std::rc::Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// The small minimise dash at the right of a finished tool line.
/// UX page `.tfold`: an 18 px box, radius 4, faint until the pointer is over its line; it fills
/// and brightens under the pointer.
pub fn tool_dash(size: f32) -> Div {
    let k = size / TOOL_ROW_TYPE;
    div()
        .flex_none()
        .size(u(18. * k))
        .flex()
        .items_center()
        .justify_center()
        .opacity(0.35)
        .group_hover("tool-line", |s| s.opacity(1.))
        .rounded(u(4.))
        .group("tool-dash")
        .hover(|s| s.bg(color(TOOL_FOLD_HOVER)))
        .child(
            icon(Icon::Minus, u(size), color(TEXT_PLACEHOLDER))
                .group_hover("tool-dash", |s| s.text_color(color(TEXT))),
        )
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

    /// The newest words fade, each as one: the runs keep their lengths in sum, and the text before
    /// them is untouched.
    #[test]
    fn each_piece_of_the_fade_has_one_opacity() {
        let whole = "Done. I made a text file.";
        let runs = || vec![run(17), run(whole.len() - 17)];
        let f = Fade::new([(5, 0.8), (5, 0.25)].into_iter());
        // "text " goes on over the end of a run.
        let out: Vec<_> = fade_runs(whole, runs(), f)
            .iter()
            .map(|r| (r.len, r.color.a))
            .collect();
        assert_eq!(out, [(15, 1.), (2, 0.8), (3, 0.8), (5, 0.25)]);
        // Older words than this text has are in the block before it.
        let f = Fade::new([(100, 0.8), (5, 0.25)].into_iter());
        let out: Vec<_> = fade_runs(whole, vec![run(whole.len())], f)
            .iter()
            .map(|r| (r.len, r.color.a))
            .collect();
        assert_eq!(out, [(20, 0.8), (5, 0.25)]);
        // The text before one of 7 bytes.
        let before = Fade::new([(5, 0.8), (5, 0.25)].into_iter()).before(7);
        let left: Vec<_> = before.unwrap().pieces().collect();
        assert_eq!(left, [(3, 0.8)]);
        assert_eq!(before.unwrap().before(3), None);
        let none = fade_runs(whole, runs(), Fade::default());
        assert_eq!(none.len(), 2, "nothing fades: the runs as they were");
    }

    #[test]
    fn the_fade_cuts_only_on_char_boundaries() {
        let whole = "\u{e9}".repeat(11);
        let f = Fade::new([(4, 0.7), (3, 0.5)].into_iter());
        let out = fade_runs(&whole, vec![run(whole.len())], f);
        let mut at = 0;
        for r in &out {
            at += r.len;
            assert!(whole.is_char_boundary(at), "{at}");
        }
        assert_eq!(at, whole.len());
    }
}
