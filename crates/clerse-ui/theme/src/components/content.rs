use super::md_table::TextWidth;
use super::over_words::OverWords;
use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled,
    StyledText, TextRun, Window, div, prelude::FluentBuilder,
};

/// A gpui `TextRun` has no font size: inline code is drawn at the size of the text around it.
#[derive(IntoElement)]
pub struct Prose {
    size: f32,
    color: u32,
    agent: AgentLook,
    fade: Option<Fade>,
    line: f32,
    weight: FontWeight,
    pad_right: bool,
    parts: Vec<Part>,
    trail: Option<Trail>,
    slot: Option<TextSlot>,
}

struct Part {
    text: SharedString,
    code: bool,
    bold: bool,
    italic: bool,
    strike: bool,
    link: Option<SharedString>,
}

pub fn prose(size: f32) -> Prose {
    Prose {
        size,
        color: TEXT_PROSE,
        agent: AgentLook::Claude,
        fade: None,
        line: PROSE_LINE,
        weight: WEIGHT_REGULAR,
        pad_right: true,
        parts: vec![],
        trail: None,
        slot: None,
    }
}

impl Prose {
    pub fn color(mut self, c: u32) -> Self {
        self.color = c;
        self
    }
    pub fn agent(mut self, agent: AgentLook) -> Self {
        self.agent = agent;
        self
    }
    pub fn line(mut self, l: f32) -> Self {
        self.line = l;
        self
    }
    pub fn fade(mut self, f: Option<Fade>) -> Self {
        self.fade = f;
        self
    }
    pub fn inlines(mut self, inlines: &[Inline]) -> Self {
        for i in inlines.iter().filter(|i| !i.text.is_empty()) {
            self.parts.push(Part {
                text: i.text.clone().into(),
                code: i.code,
                bold: i.bold,
                italic: i.italic,
                strike: i.strike,
                link: i.link.clone().map(Into::into),
            });
        }
        self
    }
    pub fn weight(mut self, w: FontWeight) -> Self {
        self.weight = w;
        self
    }
    pub fn flush(mut self) -> Self {
        self.pad_right = false;
        self
    }
    pub fn trail(mut self, t: Option<Trail>) -> Self {
        self.trail = t;
        self
    }

    pub(super) fn noted(mut self, slot: Option<TextSlot>) -> Self {
        self.slot = slot;
        self
    }

    fn code_edges(&self, runs: &[TextRun]) -> Vec<usize> {
        let (mut edges, mut end) = (vec![], 0);
        for (part, run) in self.parts.iter().zip(runs) {
            if part.code {
                edges.extend([end, end + run.len - CODE_EDGE.len_utf8()]);
            }
            end += run.len;
        }
        edges
    }

    pub(super) fn width(&self, window: &Window) -> TextWidth {
        let (text, runs) = self.styled();
        let size = u(self.size).to_pixels(window.rem_size());
        let system = window.text_system();
        let lines = system.shape_text(text.into(), size, &runs, None, None);
        let mut widest = TextWidth::default();
        for line in lines.unwrap_or_default() {
            let shaped = &line.unwrapped_layout;
            let (mut before, mut from, mut to) = ('\0', gpui::px(0.), gpui::px(0.));
            for (_, c, x) in shaped.graphemes(&line.text) {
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

    fn styled(&self) -> (String, Vec<TextRun>) {
        let mut whole = String::new();
        let mut runs = vec![];
        for part in &self.parts {
            let t: SharedString = if part.code {
                format!("{CODE_EDGE}{}{CODE_EDGE}", part.text).into()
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
            // Geist has no italic face and gpui makes none up: italic is one step dimmer.
            let c = if part.link.is_some() {
                ACCENT_TEXT
            } else if part.italic && !part.code {
                TEXT_SECONDARY
            } else {
                self.color
            };
            runs.push(TextRun {
                len: t.len(),
                font,
                color: color(c),
                background_color: part.code.then(|| color(self.agent.grey(CHAT_RAISED))),
                underline: part.link.is_some().then(|| gpui::UnderlineStyle {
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (mut whole, runs) = self.styled();
        let code_edges = self.slot.is_some().then(|| self.code_edges(&runs));
        let mut end = 0;
        let links: Vec<_> = (self.parts.iter().zip(&runs))
            .filter_map(|(part, run)| {
                end += run.len;
                Some((end - run.len..end, part.link.clone()?))
            })
            .collect();
        let mut runs = match self.fade {
            Some(f) => fade_runs(&whole, runs, f),
            None => runs,
        };
        let end = whole.len();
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
        if let Some((slot, code_edges)) = self.slot.zip(code_edges) {
            let links = links.iter().map(|(range, _)| range.clone());
            slot.fill(
                &layout,
                window.text_style().text_align,
                code_edges,
                links.collect(),
            );
        }
        let on_press = cx.try_global::<OnLinkPress>().filter(|_| !links.is_empty());
        let links = on_press.map(|on| {
            let on = on.clone();
            let (places, addresses): (Vec<_>, Vec<_>) = links.into_iter().unzip();
            OverWords::new(layout.clone(), places, move |i, row, place| {
                let (on, address) = (on.clone(), addresses[i].clone());
                place
                    .debug_selector(move || format!("md-link-{i}-{row}"))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| on.0(address.clone(), cx))
                    .into_any_element()
            })
        });
        let size = self.size;
        let trail = trail.map(|el| TrailAt {
            layout,
            at: end,
            first: gpui::px(size * MONO_ADVANCE * f32::from(window.rem_size()) / 16.),
            child: div()
                .h(u(size * self.line))
                .flex()
                .items_center()
                .child(el)
                .into_any_element(),
        });
        let d = div()
            .relative()
            .w_full()
            .pr(u(if self.pad_right { 3. } else { 0. }))
            .font_family(ui_font())
            .text_size(u(self.size))
            .line_height(gpui::relative(self.line));
        d.child(styled).children(links).children(trail)
    }
}

pub const FADE_PIECES: usize = 13;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fade {
    pieces: [(usize, f32); FADE_PIECES],
}

impl Fade {
    pub fn new(pieces: impl Iterator<Item = (usize, f32)>) -> Self {
        let mut f = Fade::default();
        for p in pieces {
            f.pieces.rotate_left(1);
            f.pieces[FADE_PIECES - 1] = p;
        }
        f
    }

    pub fn before(mut self, bytes: usize) -> Option<Self> {
        let mut after = bytes;
        for p in self.pieces.iter_mut().rev() {
            let cut = after.min(p.0);
            p.0 -= cut;
            after -= cut;
        }
        self.pieces().next().is_some().then_some(self)
    }

    pub fn pieces(&self) -> impl Iterator<Item = (usize, f32)> {
        self.pieces.into_iter().filter(|p| p.0 > 0)
    }
}

pub fn fade_runs(whole: &str, runs: Vec<TextRun>, f: Fade) -> Vec<TextRun> {
    let boundary = |mut c: usize| {
        while !whole.is_char_boundary(c) {
            c += 1;
        }
        c
    };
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
            if let Some(line) = part.underline.as_mut().and_then(|u| u.color.as_mut()) {
                line.a *= piece.1;
            }
            if let Some(line) = part.strikethrough.as_mut().and_then(|s| s.color.as_mut()) {
                line.a *= piece.1;
            }
            out.push(part);
            pos = to;
        }
    }
    out
}

pub fn hidden_reply_margins(after_bubble: bool) -> [f32; 2] {
    [if after_bubble { -33. } else { -21. }, -8.]
}

pub const HIDDEN_REPLY_TIP: &str = "Hidden reply: click to open";

pub fn hidden_reply_line(
    id: usize,
    after_bubble: bool,
    agent: AgentLook,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    let [top, bottom] = hidden_reply_margins(after_bubble);
    div()
        .id(("hidden-reply", id))
        .debug_selector(move || format!("hidden-reply-{id}"))
        .w_full()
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
                .bg(color(agent.grey(CHAT_LINE)))
                .group_hover("rfold", |s| s.bg(color(TEXT_PLACEHOLDER))),
        )
}

pub fn reply_edit_mark(
    id: usize,
    showing_edit: bool,
    agent: AgentLook,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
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
        .when(showing_edit, |d| d.bg(color(agent.grey(RMARK_ON_FILL))))
        .hover(move |s| s.bg(color(agent.grey(RMARK_HOVER))))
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

pub const BUBBLE_MAX: f32 = 0.82;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageMark {
    Bar,
    Outline,
}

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

pub fn bubble_capped(
    content: impl IntoElement,
    size: f32,
    mark: Option<MessageMark>,
    agent: AgentLook,
    max_w: f32,
) -> Div {
    bubble_box(content, size, mark, agent).max_w(u(max_w))
}

pub fn bubble_fit(
    content: impl IntoElement,
    size: f32,
    mark: Option<MessageMark>,
    agent: AgentLook,
) -> Div {
    bubble_box(content, size, mark, agent).max_w(gpui::relative(BUBBLE_MAX))
}

pub(super) fn bubble_box(
    content: impl IntoElement,
    size: f32,
    mark: Option<MessageMark>,
    agent: AgentLook,
) -> Div {
    let k = size / TYPE_BUBBLE;
    div()
        .relative()
        .min_w_0()
        .px(u(BUBBLE_PAD_X * k))
        .py(u(BUBBLE_PAD_Y * k))
        .rounded(u(BUBBLE_RADIUS * k))
        .bg(color(agent.grey(BUBBLE_FILL)))
        .font_family(ui_font())
        .text_size(u(size))
        .line_height(gpui::relative(BUBBLE_LINE))
        .text_color(color(TEXT))
        .child(content)
        .children(mark.map(message_mark))
}

pub fn sent_files(files: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(u(6.))
        .mb(u(8.))
        .children(files)
}

pub fn around_open_text(files: Div, panel: impl IntoElement, words: Option<AnyElement>) -> Div {
    let at_the_right = |part: Div| part.col_start(2).min_w_0();
    div()
        .grid()
        .grid_cols(1)
        .child(at_the_right(files))
        .child(
            div()
                .col_start(1)
                .col_end(3)
                .min_w_0()
                .when(words.is_some(), |d| d.mb(u(8.)))
                .child(panel),
        )
        .children(words.map(|words| at_the_right(div().child(words))))
}

pub fn sent_file(name: SharedString, glyph: Icon, agent: AgentLook) -> Div {
    sent_chip(glyph, sent_name(TYPE_META, TEXT, name), agent)
}

pub fn sent_text(name: &SharedString, agent: AgentLook) -> Div {
    sent_chip(text_glyph(name), text_name(name), agent)
}

fn sent_chip(glyph: Icon, name: Div, agent: AgentLook) -> Div {
    div()
        .flex_none()
        .h(u(24.))
        .flex()
        .items_center()
        .gap(u(6.))
        .px(u(8.))
        .rounded(u(6.))
        .bg(color(agent.grey(SENT_FILE_FILL)))
        .child(icon(glyph, u(11.), color(TEXT_PLACEHOLDER)))
        .child(name)
}

pub fn sent_picture(
    name: SharedString,
    picture: Option<std::sync::Arc<gpui::RenderImage>>,
    (w, h): (f32, f32),
    agent: AgentLook,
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
        .bg(color(agent.grey(SENT_FILE_FILL)))
        .child(match picture {
            Some(p) => place.child(gpui::img(p).w(u(w)).h(u(h)).rounded(u(SENT_PICTURE_RADIUS))),
            None => place,
        })
        .child(sent_name(TYPE_SENT_PICTURE, TEXT_PLACEHOLDER, name).px(u(2.)))
}

pub(super) fn sent_name(size: f32, c: u32, name: SharedString) -> Div {
    mono(size, c)
        .max_w(u(CHIP_NAME_MAX_W))
        .overflow_hidden()
        .text_ellipsis()
        .child(name)
}

pub const BEFORE_COUNT: &str = " \u{b7} ";

fn count_at(name: &str) -> Option<usize> {
    name.rfind(BEFORE_COUNT).filter(|at| {
        let mut words = name[at + BEFORE_COUNT.len()..].split(' ');
        let count = words.next().is_some_and(|n| n.parse::<usize>().is_ok());
        count && words.next().is_some_and(|w| w.starts_with("line"))
    })
}

pub(super) fn text_glyph(name: &str) -> Icon {
    match count_at(name) {
        Some(_) => Icon::ShellPrompt,
        None => Icon::File,
    }
}

pub(super) fn text_name(name: &SharedString) -> Div {
    let Some(at) = count_at(name) else {
        return sent_name(TYPE_META, TEXT, name.clone());
    };
    let (named, count) = name.split_at(at);
    mono(TYPE_META, TEXT)
        .max_w(u(CHIP_COUNTED_NAME_MAX_W))
        .overflow_hidden()
        .flex()
        .child(div().min_w_0().truncate().child(named.to_string()))
        .child(
            div()
                .debug_selector(|| "chip-lines".into())
                .flex_none()
                .whitespace_nowrap()
                .child(count.to_string()),
        )
}

pub const UNSENT_TIP: &str = "Not sent yet: type the message below";

pub fn bubble_unsent(bubble: Div, agent: AgentLook) -> Stateful<Div> {
    bubble
        .bg(gpui::transparent_black())
        .border_1()
        .border_color(color(agent.grey(UNSENT_LINE)))
        .text_color(color(UNSENT_TEXT))
        .id("unsent")
        .debug_selector(|| "unsent".into())
        .tooltip(text_tip(UNSENT_TIP))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolMark {
    Running,
    Done,
    Failed,
    Stopped,
    Waiting,
}

pub fn status_glyph(size: f32, k: f32, mark: ToolMark) -> Div {
    let glyph = match mark {
        ToolMark::Done => {
            icon(Icon::Check, u(size * TOOL_CHECK), color(TOOL_OK)).into_any_element()
        }
        ToolMark::Failed => icon(Icon::X, u(size * TOOL_CROSS), color(TOOL_BAD)).into_any_element(),
        ToolMark::Stopped => (div().relative().flex_none())
            .top(u(size * TOOL_SQUARE_DROP))
            .size(u(size * TOOL_SQUARE))
            .bg(color(TEXT_HINT))
            .into_any_element(),
        ToolMark::Waiting | ToolMark::Running => {
            mono(size, TEXT_HINT).child("\u{2026}").into_any_element()
        }
    };
    div()
        .flex_none()
        .w(u(TOOL_TAIL_MARK_W * k))
        .flex()
        .items_center()
        .justify_center()
        .child(glyph)
}

pub(super) fn tool_spinner(k: f32, agent: AgentLook) -> Div {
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
                .border_color(color(agent.grey(TOOL_SPIN_TRACK))),
        )
        .child(
            crate::motion::turning(Icon::SpinArc, crate::motion::SPINNER, color(ACCENT_TEXT))
                .absolute()
                .size_full(),
        )
}

const SHORT_NOTE: usize = 32;

#[derive(Clone, Copy, Default)]
pub struct ToolText<'a> {
    pub lead: &'a str,
    pub rest: &'a str,
    pub counts: &'a str,
    pub note: &'a str,
    pub command: Option<CommandHead<'a>>,
}

pub fn also_edited_line(size: f32, text: &str) -> Div {
    mono(size * 0.92, WARN_AMBER)
        .flex_none()
        .max_w(gpui::relative(0.5))
        .truncate()
        .cursor_pointer()
        .border_b_1()
        .border_dashed()
        .border_color(color(WARN_AMBER))
        .hover(|s| s.text_color(color(WARN_AMBER_HOVER)))
        .child(SharedString::from(text.to_string()))
}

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

const NOTE_LEAST: f32 = 16.;

fn is_path(lead: &str, rest: &str) -> bool {
    let first = rest.split_whitespace().next().unwrap_or("");
    match lead {
        "Read" | "Edit" | "Write" | "Reading" | "Editing" => true,
        "$" | "Search" | "Searching" | ASKED => false,
        _ => first.contains('/') && !first.contains("://"),
    }
}

fn after_counts(note: &str) -> (&str, &str) {
    let is_count = |w: &&str| w.starts_with(['+', '\u{2212}']);
    let counts = note.split_inclusive(' ').take_while(is_count);
    note.split_at(counts.map(str::len).sum())
}

pub const ASKED: &str = "Asked:";

pub fn tool_row_warned(
    (size, agent): (f32, AgentLook),
    wrench: Option<u32>,
    text: ToolText,
    dash: Option<AnyElement>,
    mark: ToolMark,
    warn: Option<AnyElement>,
) -> Div {
    let s = |x: &str| SharedString::from(x.to_string());
    let ToolText {
        lead,
        rest,
        counts,
        note: note_full,
        command,
    } = text;
    let (described, cant_tell) = match command.map(|c| c.says) {
        Some(CommandSays::Described(words)) => (Some(words), false),
        Some(CommandSays::AsWritten { cant_tell }) => (None, *cant_tell),
        None => (None, false),
    };
    let (note, subline) = match note_full.split_once('\n') {
        Some((a, b)) => (a, Some(b)),
        None => (note_full, None),
    };
    let k = size / TOOL_ROW_TYPE;
    let failed = mark == ToolMark::Failed;
    let mark: AnyElement = match mark {
        ToolMark::Running => tool_spinner(k, agent).into_any_element(),
        m => status_glyph(size, k, m).into_any_element(),
    };
    let (lead_c, rest_c) = if failed {
        (TOOL_FAILED_TEXT, TOOL_FAILED_TEXT)
    } else {
        (TEXT_PROSE, TEXT_SECONDARY)
    };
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
    let long = note.chars().count() > SHORT_NOTE;
    let gives_way = failed && long;
    let row = div()
        .group("tool-line")
        .px(u(8. * k))
        .mx(u(-8. * k))
        .py(u(5. * k))
        .rounded(u(6.))
        .flex()
        .items_center()
        .gap(u(9. * k))
        .map(|d| match command {
            Some(c) => d.child(fold_arrow(size, c.is_open)),
            None => d.children(wrench.map(|c| icon(Icon::Wrench, u(size), color(c)))),
        })
        .children(described.is_none().then(|| {
            mono(size, lead_c)
                .font_weight(WEIGHT_SEMIBOLD)
                .flex_none()
                .child(s(lead))
        }))
        .child(
            div()
                .flex_grow_1()
                .flex_shrink_1()
                .min_w_0()
                .when(!gives_way, |d| d.flex_basis(u(0.)))
                .flex()
                .gap(u(9. * k))
                .children(described.map(|words| {
                    super::text(TYPE_COMMAND_SAYS * k, lead_c)
                        .debug_selector(|| "tool-says".to_string())
                        .min_w_0()
                        .truncate()
                        .child(s(words))
                }))
                .children((described.is_none() && !rest.is_empty()).then(|| {
                    let target = mono(size, rest_c)
                        .debug_selector(|| "tool-target".to_string())
                        .min_w_0();
                    let room = div()
                        .debug_selector(|| "tool-target-box".to_string())
                        .min_w_0()
                        .overflow_hidden()
                        .flex();
                    room.child(if lead == ASKED {
                        target.whitespace_normal().child(s(rest))
                    } else if is_path(lead, rest) {
                        target.flex().child(super::path_text::PathText {
                            text: s(rest),
                            size,
                            ink: color(rest_c),
                            lit: 0..0,
                            lit_ink: color(rest_c),
                        })
                    } else {
                        target.truncate().child(s(rest))
                    })
                }))
                .children(
                    command
                        .and_then(|c| c.risk)
                        .map(|risk| risk_mark(k, risk, "tool-risk")),
                )
                .children(cant_tell.then(|| cant_summarize(k)))
                .children(counts)
                .children(warn),
        )
        .children(dash)
        .child(
            div()
                .debug_selector(|| "tool-note".to_string())
                .flex()
                .min_w_0()
                .overflow_hidden()
                .map(|mut d| {
                    let line = |t: &str| mono(12. * k, TEXT_HINT).min_w_0().truncate().child(s(t));
                    d.style().flex_shrink = Some(if gives_way { 1000. } else { 1. });
                    if gives_way {
                        return d
                            .min_w(u(NOTE_LEAST * 12. * k * MONO_ADVANCE))
                            .child(line(note));
                    }
                    let (counts, said) = if long { after_counts(note) } else { (note, "") };
                    d.gap(u(size * 0.6))
                        .children(words(counts, 12. * k))
                        .children((!said.is_empty()).then(|| line(said)))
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
    match subline {
        Some(said) => div().flex().flex_col().child(row).child(
            div().pl(u(19.)).pt(u(2.)).pb(u(4.)).child(
                super::text(size, TOOL_SAID)
                    .whitespace_normal()
                    .child(s(said)),
            ),
        ),
        None => row,
    }
}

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

pub fn failed_retry(size: f32, agent: AgentLook) -> Div {
    let k = size / TOOL_ROW_TYPE;
    div()
        .flex_none()
        .flex()
        .items_center()
        .px(u(9. * k))
        .py(u(2. * k))
        .rounded(u(6.))
        .border_1()
        .border_color(color(agent.grey(FAILED_RETRY_LINE)))
        .cursor_pointer()
        .hover(move |s| s.bg(color(agent.grey(FAILED_RETRY_HOVER))))
        .child(mono(12. * k, TEXT_PROSE).child("Retry"))
}

pub fn account_line(k: f32, words: impl Into<SharedString>, agent: AgentLook) -> Div {
    let rule = || {
        div()
            .flex_1()
            .min_w(u(12.))
            .h(gpui::px(1.))
            .bg(color(agent.grey(CHAT_LINE)))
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

pub type PlanDismiss = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

pub type ItemHandler = std::rc::Rc<dyn Fn(usize, &mut Window, &mut App)>;

pub fn tool_dash(size: f32, agent: AgentLook) -> Div {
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
        .hover(move |s| s.bg(color(agent.grey(TOOL_FOLD_HOVER))))
        .child(
            icon(Icon::Minus, u(size), color(TEXT_PLACEHOLDER))
                .group_hover("tool-dash", |s| s.text_color(color(TEXT))),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rows(f32, ToolMark);

    impl gpui::Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let Self(size, mark) = *self;
            let text = ToolText {
                lead: "$",
                rest: "ls",
                note: "0.1s",
                ..Default::default()
            };
            let row = tool_row_warned((size, AgentLook::Claude), None, text, None, mark, None);
            let glyph = status_glyph(size, size / TOOL_ROW_TYPE, mark);
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(row.debug_selector(|| "row".into()))
                .child(glyph.debug_selector(|| "mark".into()))
        }
    }

    #[gpui::test]
    fn a_tool_row_is_as_large_with_every_mark(cx: &mut gpui::TestAppContext) {
        cx.use_text_system(gpui_platform::headless().text_system());
        cx.update(crate::fonts::register);
        let (rows, cx) = cx.add_window_view(|_, _| Rows(TOOL_ROW_TYPE, ToolMark::Waiting));
        let mut sizes = |size: f32, mark| {
            rows.update(cx, |rows, cx| {
                *rows = Rows(size, mark);
                cx.notify();
            });
            cx.run_until_parked();
            let row = cx.debug_bounds("row").unwrap().size;
            (row, cx.debug_bounds("mark").unwrap().size.width)
        };
        for size in [TOOL_ROW_TYPE * 0.2, TOOL_ROW_TYPE, TOOL_ROW_TYPE * 2.] {
            let written = sizes(size, ToolMark::Waiting);
            for mark in [ToolMark::Done, ToolMark::Failed, ToolMark::Stopped] {
                assert_eq!(sizes(size, mark), written, "{mark:?} at {size}");
            }
        }
    }

    struct Denied(String, f32);

    impl gpui::Render for Denied {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let note = format!("denied with a reply\nyou: \u{201c}{}\u{201d}", self.0);
            let text = ToolText {
                lead: "$",
                rest: "ls",
                note: &note,
                ..Default::default()
            };
            let look = (TOOL_ROW_TYPE, AgentLook::Claude);
            let row = tool_row_warned(look, None, text, None, ToolMark::Failed, None);
            let column = div().w(gpui::px(self.1)).flex().flex_col();
            div()
                .flex()
                .items_start()
                .child(column.child(row).debug_selector(|| "column".into()))
        }
    }

    #[gpui::test]
    fn a_long_reason_for_a_no_wraps_inside_its_column(cx: &mut gpui::TestAppContext) {
        cx.use_text_system(gpui_platform::headless().text_system());
        cx.update(crate::fonts::register);
        let (view, cx) = cx.add_window_view(|_, _| Denied(String::new(), 0.));
        let mut height = |reason: &str, width: f32| {
            view.update(cx, |view, cx| {
                *view = Denied(reason.into(), width);
                cx.notify();
            });
            cx.run_until_parked();
            cx.debug_bounds("column").unwrap().size.height
        };
        let one_line = height("Use rg.", 420.);
        let sentence = "Use rg and leave the build folder out, it is large. ".repeat(3);
        let path = "crates/clerse-ui/".repeat(9);
        for long in [sentence.trim(), &path] {
            assert_eq!(height(long, 4000.), one_line, "room for all of {long}");
            let wrapped = height(long, 420.);
            assert!(wrapped > one_line, "cut at 420 px: {long}");
            assert!(height(long, 210.) > wrapped, "cut at 210 px: {long}");
        }
    }

    #[test]
    fn a_text_that_ends_in_a_count_of_lines_has_the_mark_of_a_terminal() {
        let of_a_terminal = [
            "cargo test \u{b7} 200 lines, 143 left out",
            "ls \u{b7} 1 line",
        ];
        for name in of_a_terminal {
            assert_eq!(text_glyph(name), Icon::ShellPrompt, "{name}");
        }
        for name in [
            "a.rs",
            "",
            "a \u{b7} b.txt",
            "200 lines",
            "a \u{b7} 3 files",
        ] {
            assert_eq!(text_glyph(name), Icon::File, "{name}");
        }
    }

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

    #[test]
    fn each_piece_of_the_fade_has_one_opacity() {
        let whole = "Done. I made a text file.";
        let runs = || vec![run(17), run(whole.len() - 17)];
        let f = Fade::new([(5, 0.8), (5, 0.25)].into_iter());
        let out: Vec<_> = fade_runs(whole, runs(), f)
            .iter()
            .map(|r| (r.len, r.color.a))
            .collect();
        assert_eq!(out, [(15, 1.), (2, 0.8), (3, 0.8), (5, 0.25)]);
        let f = Fade::new([(100, 0.8), (5, 0.25)].into_iter());
        let out: Vec<_> = fade_runs(whole, vec![run(whole.len())], f)
            .iter()
            .map(|r| (r.len, r.color.a))
            .collect();
        assert_eq!(out, [(20, 0.8), (5, 0.25)]);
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

    #[test]
    fn the_lines_of_a_run_fade_with_its_words() {
        let underline = gpui::UnderlineStyle {
            thickness: gpui::px(1.),
            color: Some(color(ACCENT)),
            wavy: false,
        };
        let strikethrough = gpui::StrikethroughStyle {
            thickness: gpui::px(1.),
            color: Some(color(TEXT)),
        };
        let whole = "see https://example.com";
        let lined = TextRun {
            underline: Some(underline),
            strikethrough: Some(strikethrough),
            ..run(whole.len())
        };
        let f = Fade::new([(5, 0.8), (5, 0.25)].into_iter());
        let faded = |len, strength| TextRun {
            len,
            color: color(TEXT).opacity(strength),
            underline: Some(gpui::UnderlineStyle {
                color: Some(color(ACCENT).opacity(strength)),
                ..underline
            }),
            strikethrough: Some(gpui::StrikethroughStyle {
                color: Some(color(TEXT).opacity(strength)),
                ..strikethrough
            }),
            ..run(len)
        };
        assert_eq!(
            fade_runs(whole, vec![lined], f),
            [faded(13, 1.), faded(5, 0.8), faded(5, 0.25)]
        );

        let follows_the_text = TextRun {
            underline: Some(gpui::UnderlineStyle {
                color: None,
                ..underline
            }),
            strikethrough: Some(gpui::StrikethroughStyle {
                color: None,
                ..strikethrough
            }),
            ..run(whole.len())
        };
        for part in fade_runs(whole, vec![follows_the_text.clone()], f) {
            assert_eq!(part.underline, follows_the_text.underline);
            assert_eq!(part.strikethrough, follows_the_text.strikethrough);
        }
    }
}
