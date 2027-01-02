use super::perm_steps::CommandWords;
use super::*;
use crate::tokens::DIM_OPACITY;
use crate::{Icon, icon};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, Window, div,
    prelude::FluentBuilder,
};

pub fn perm_timeout_soon(seconds_left: Option<u32>) -> bool {
    seconds_left.is_some_and(|left| left <= 10)
}

pub fn perm_timeout_label(seconds_left: Option<u32>, keys: CardKeys) -> String {
    let how = match keys {
        CardKeys::Work => None,
        CardKeys::InBox => Some("Esc for keys".to_owned()),
        CardKeys::Elsewhere => Some("click to answer".to_owned()),
    };
    let left = seconds_left.map(|left| format!("times out in {left}s"));
    let parts: Vec<_> = how.into_iter().chain(left).collect();
    parts.join(" \u{b7} ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKeys {
    Work,
    InBox,
    Elsewhere,
}

pub struct CardKey {
    pub key: SharedString,
    pub primary: bool,
    pub off: bool,
    pub agent: AgentLook,
}

fn lit_key(agent: AgentLook) -> (u32, u32) {
    match agent {
        AgentLook::Claude | AgentLook::Other => (MODE_REQUEST, MODE_REQUEST_TEXT),
        AgentLook::Codex | AgentLook::Antigravity => {
            let own = agent.colours();
            (own.key, own.key_ink)
        }
    }
}

fn perm_kbd(of: CardKey) -> Div {
    let (bg, fg) = if of.primary {
        lit_key(of.agent)
    } else {
        (of.agent.grey(WAIT_KBD), PERM_CARD_TEXT)
    };
    div()
        .flex_none()
        .min_w(u(20.))
        .h(u(20.))
        .px(u(4.))
        .rounded(u(5.))
        .bg(color(bg))
        .when(of.off, |d| d.opacity(DIM_OPACITY))
        .flex()
        .items_center()
        .justify_center()
        .child(match of.key.as_ref() {
            "enter" => icon(Icon::CornerDownLeft, u(11.), color(fg)).into_any_element(),
            _ => (mono(12., fg).font_weight(WEIGHT_SEMIBOLD).child(of.key)).into_any_element(),
        })
}

const PERM_PAD_X: f32 = 13.;
pub(super) const PERM_BORDER: f32 = 1.;
const PERM_KEY_BESIDE: f32 = 3. + 20. + 6. + 8.;

pub fn perm_key_fits(label: &str, column: f32) -> bool {
    let row = column - PERM_INDENT - 2. * (PERM_PAD_X + PERM_BORDER);
    PERM_KEY_BESIDE + label.chars().count() as f32 * TYPE_PERM_KEY * 0.5 <= row
}

pub fn perm_key_button(
    id: impl Into<ElementId>,
    key: CardKey,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .group("perm-key")
        .flex_none()
        .max_w_full()
        .flex()
        .items_center()
        .gap(u(6.))
        .pl(u(3.))
        .pr(u(8.))
        .py(u(3.))
        .rounded(u(7.))
        .cursor_pointer()
        .hover(|s| s.bg(color_a(PERM_HOVER)))
        .on_click(on_click)
        .child(perm_kbd(key))
        .child(
            text(TYPE_PERM_KEY, PERM_MUTED)
                .min_w_0()
                .whitespace_normal()
                .group_hover("perm-key", |s| s.text_color(color(CREAM)))
                .child(label.into()),
        )
}

pub fn question_option(
    id: impl Into<ElementId>,
    key: CardKey,
    label: impl Into<SharedString>,
    picked: Option<bool>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let agent = key.agent;
    div()
        .id(id)
        .group("question-option")
        .w_full()
        .flex()
        .items_center()
        .gap(u(9.))
        .pl(u(5.))
        .pr(u(9.))
        .py(u(5.))
        .rounded(u(7.))
        .cursor_pointer()
        .hover(|s| s.bg(color_a(PERM_HOVER)))
        .on_click(on_click)
        .child(perm_kbd(key))
        .children(picked.map(|on| super::markdown::task_box(on, TYPE_PERM, agent)))
        .child(
            text(TYPE_PERM, QUESTION_OPTION)
                .min_w_0()
                .whitespace_normal()
                .group_hover("question-option", |s| s.text_color(color(CREAM)))
                .child(label.into()),
        )
}

pub fn question_field(key: impl Into<SharedString>, input: AnyElement, agent: AgentLook) -> Div {
    let key = CardKey {
        key: key.into(),
        primary: true,
        off: false,
        agent,
    };
    div()
        .debug_selector(|| "question-field".into())
        .w_full()
        .flex()
        .items_center()
        .gap(u(9.))
        .pl(u(5.))
        .child(perm_kbd(key))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(u(10.))
                .py(u(5.))
                .rounded(u(7.))
                .bg(color_a(WAIT_REPLY_A))
                .font_family(ui_font())
                .text_size(u(TYPE_PERM))
                .text_color(color(TEXT))
                .child(input),
        )
}

fn perm_time(time_left: &str, soon: bool, agent: AgentLook) -> Div {
    let ink = if soon {
        agent.grey(PERM_LAST_SECONDS)
    } else {
        PERM_MUTED
    };
    mono(TYPE_META, ink)
        .debug_selector(|| "perm-time".into())
        .flex_none()
        .whitespace_nowrap()
        .child(SharedString::from(time_left.to_string()))
}

fn perm_header(ask: &PermAsk, command: Option<OneText>) -> Div {
    let several = command.is_some() && ask.command.contains('\n');
    let time_left = ask.time_left;
    div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap_x(u(10.))
        .gap_y(u(6.))
        .child(
            div()
                .debug_selector(|| "perm-title".into())
                .flex_1()
                .min_w(u(PERM_TITLE_MIN))
                .flex()
                .items_center()
                .when(several, Styled::items_start)
                .flex_wrap()
                .gap_x(u(6.))
                .gap_y(u(PERM_BOX_UNDER_TITLE))
                .child(
                    text(TYPE_PERM, PERM_CARD_TEXT)
                        .debug_selector(|| "perm-words".into())
                        .when(several, |d| {
                            d.mt(u(TITLE_TO_FIRST_LINE)).mb(u(-TITLE_TO_FIRST_LINE))
                        })
                        .min_w_0()
                        .line_height(relative(PERM_LINE))
                        .whitespace_normal()
                        .child(SharedString::from(ask.title.to_string())),
                )
                .when_some(command, |d, command| {
                    d.child(
                        ask.tracked(mono(TYPE_PERM_CODE, command.ink))
                            .px(u(PERM_CODE_PAD_X))
                            .py(u(PERM_CODE_PAD_Y))
                            .rounded(u(PERM_CODE_RADIUS))
                            .bg(color_a(PERM_CODE_BG))
                            .min_w_0()
                            .line_height(relative(PERM_LINE))
                            .whitespace_normal()
                            .child(command.words.drawn()),
                    )
                })
                .children(
                    (ask.asked.and_then(AskedCommand::beside_the_title))
                        .map(|notes| notes.when(several, |d| d.mt(u(PERM_CODE_PAD_Y)))),
                ),
        )
        .when(!time_left.is_empty(), |d| {
            let time = perm_time(time_left, ask.soon, ask.agent).pt(u(PERM_TIME_DROP));
            d.child(time.flex_initial().min_w_0().whitespace_normal())
        })
}

fn perm_box(agent: AgentLook) -> Div {
    div()
        .debug_selector(|| "perm-card".into())
        .w_full()
        .px(u(PERM_PAD_X))
        .py(u(11.))
        .flex()
        .flex_col()
        .gap(u(PERM_GAP))
        .rounded(u(9.))
        .bg(color(agent.grey(PERM_CARD_BG)))
        .border_1()
        .border_color(color(agent.grey(PERM_CARD_LINE)))
}

fn perm_place(card: Div) -> Div {
    div()
        .w_full()
        .mt(u(PERM_CARD_ABOVE))
        .mb(u(4.))
        .pl(u(PERM_INDENT))
        .child(card)
}

pub fn permission_card_with_soon(ask: PermAsk, buttons: Vec<AnyElement>) -> Div {
    let answers = div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_x(u(6.))
        .gap_y(u(4.))
        .children(buttons);
    perm_ask(ask, AnswerRow(answers))
}

const TITLE_TO_FIRST_LINE: f32 =
    (TYPE_PERM_CODE * PERM_LINE + 2. * PERM_CODE_PAD_Y - TYPE_PERM * PERM_LINE) / 2.;

fn perm_ask(ask: PermAsk, answers: impl IntoElement) -> Div {
    let text = ask.text();
    let room = ask.room.as_ref().filter(|_| text.is_some());
    let unmeasured = room.is_some_and(|room| !room.is_measured());
    let probe = (room.zip(text.as_ref()))
        .map(|(room, text)| room.clone().probe(text.measured(), ask.place));
    let has_box = room.is_some_and(|room| room.command.has_box());
    let in_a_box = |text| CommandBox {
        text,
        command: room.map_or_default(|room| room.command.clone()),
        place: ask.place,
        agent: ask.agent,
    };
    let (mut beside, mut below, mut in_box) = (None, None, None);
    match text {
        Some(CommandText::Steps(steps)) => in_box = Some(in_a_box(CommandText::Steps(steps))),
        Some(text) if has_box => in_box = Some(in_a_box(text)),
        Some(CommandText::One(one)) if ask.place == CommandPlace::Below => {
            let under = match ask.preview {
                Some(_) => PERM_FACTS_GAP - PERM_GAP,
                None => 0.,
            };
            let text = perm_texts([one.words.drawn()]).text_color(color(one.ink));
            below = Some(ask.tracked(text).mb(u(under)));
        }
        Some(CommandText::One(one)) if ask.place == CommandPlace::Quote => {
            let quote = perm_quote().mt(u(PERM_QUOTE_UNDER_TITLE - PERM_GAP));
            below = Some(ask.tracked(quote.child(one.words.drawn())));
        }
        Some(CommandText::One(one)) => beside = Some(one),
        None => {}
    }
    let header = perm_header(&ask, beside);
    perm_place(
        perm_box(ask.agent)
            .relative()
            .child(header)
            .children(in_box)
            .children(below)
            .children(ask.preview)
            .child(answers)
            .children(probe),
    )
    .when(unmeasured, Styled::invisible)
}

fn perm_texts(texts: impl IntoIterator<Item = impl IntoElement>) -> Div {
    mono(TYPE_PERM_CODE, CREAM)
        .debug_selector(|| "perm-whole".into())
        .w_full()
        .px(u(8.))
        .py(u(5.))
        .rounded(u(4.))
        .bg(color_a(PERM_CODE_BG))
        .line_height(relative(PERM_LINE))
        .whitespace_normal()
        .flex()
        .flex_col()
        .gap(u(5.))
        .children(texts.into_iter().map(|t| div().child(t)))
}

pub(super) fn perm_quote() -> Div {
    text(TYPE_PERM, PERM_CARD_TEXT)
        .debug_selector(|| "perm-quote".into())
        .w_full()
        .py(u(PERM_CODE_PAD_Y))
        .line_height(u(PERM_COMMAND_LINE))
        .whitespace_normal()
}

#[derive(Debug, Clone, PartialEq)]
pub struct PermOpening {
    pub rows: Vec<PermOpeningRow>,
    pub says: Vec<SharedString>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PermOpeningRow {
    pub label: &'static str,
    pub place: SharedString,
    pub is_path: bool,
}

fn perm_opening(opening: PermOpening) -> Div {
    let dim = |words: SharedString| {
        text(TYPE_PERM_KEY, PERM_MUTED)
            .line_height(u(PERM_COMMAND_LINE))
            .whitespace_normal()
            .child(words)
    };
    let row = |(i, row): (usize, PermOpeningRow)| {
        let place = match row.is_path {
            true => mono(TYPE_PERM_PATH, PERM_OPENING_PATH),
            false => text(TYPE_PERM_KEY, PERM_OPENING_PATH),
        };
        div()
            .debug_selector(move || format!("perm-opening-{i}"))
            .flex()
            .child(dim(row.label.into()).flex_none().w(u(PERM_OPENING_LABEL)))
            .child(
                place
                    .flex_1()
                    .min_w_0()
                    .line_height(u(PERM_COMMAND_LINE))
                    .whitespace_normal()
                    .child(row.place),
            )
    };
    let column = |basis: f32| {
        div()
            .flex_1()
            .flex_basis(u(basis))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(u(PERM_OPENING_ROW_GAP))
    };
    let rows = opening.rows.into_iter().enumerate().map(row);
    let has_rows = rows.len() > 0;
    div()
        .w_full()
        .mt(u(PERM_OPENING_ABOVE - PERM_GAP))
        .mb(u(PERM_OPENING_BELOW))
        .flex()
        .flex_wrap()
        .gap_x(u(PERM_OPENING_GAP))
        .gap_y(u(PERM_OPENING_ROW_GAP))
        .when(has_rows, |d| {
            d.child(column(PERM_OPENING_ROWS).children(rows))
        })
        .child(
            column(PERM_OPENING_SAYS)
                .debug_selector(|| "perm-opening-says".into())
                .children(opening.says.into_iter().map(dim)),
        )
}

pub fn perm_facts(
    opening: Option<PermOpening>,
    details: Vec<SharedString>,
    files: Vec<Div>,
) -> Div {
    let line = |(i, d): (usize, SharedString)| {
        text(TYPE_PERM_KEY, PERM_MUTED)
            .debug_selector(move || format!("perm-detail-{i}"))
            .line_height(relative(PERM_LINE))
            .whitespace_normal()
            .child(d)
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(u(PERM_FACTS_GAP))
        .children(opening.map(perm_opening))
        .children(details.into_iter().enumerate().map(line))
        .children(
            (files.into_iter().enumerate())
                .map(|(i, f)| f.debug_selector(move || format!("perm-file-{i}"))),
        )
}

pub fn perm_file(
    path: impl Into<SharedString>,
    change: Option<&'static str>,
    counts: Option<(usize, usize)>,
    diff: Option<Div>,
) -> Div {
    let count = |sign: &str, n: usize, ink| {
        mono(TYPE_PERM_DIFF, ink)
            .flex_none()
            .child(SharedString::from(format!("{sign}{n}")))
    };
    let head = div()
        .flex()
        .items_baseline()
        .gap(u(6.))
        .child(
            mono(TYPE_PERM_CODE, CREAM)
                .min_w_0()
                .line_height(relative(PERM_LINE))
                .whitespace_normal()
                .child(path.into()),
        )
        .children(change.map(|c| text(TYPE_PERM_KEY, PERM_MUTED).flex_none().child(c)))
        .children(counts.map(|(added, _)| count("+", added, PERM_DIFF_ADD)))
        .children(counts.map(|(_, removed)| count("\u{2212}", removed, PERM_DIFF_DEL)));
    div().w_full().flex().flex_col().child(head).children(diff)
}

pub fn question_card(
    question: &str,
    several: Option<CardKeys>,
    time_left: &str,
    soon: bool,
    rows: Vec<AnyElement>,
    agent: AgentLook,
) -> Div {
    perm_place(
        perm_box(agent)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(u(10.))
                    .child(
                        text(TYPE_PERM, PERM_CARD_TEXT)
                            .debug_selector(|| "question-text".into())
                            .flex_1()
                            .min_w_0()
                            .line_height(relative(PERM_LINE))
                            .whitespace_normal()
                            .child(SharedString::from(question.to_string())),
                    )
                    .when(!time_left.is_empty(), |d| {
                        d.child(perm_time(time_left, soon, agent).pt(u(PERM_TIME_DROP)))
                    }),
            )
            .children(several.map(|keys| {
                let hint = match keys {
                    CardKeys::Work => "Pick one or more: 1-9 or Space, then Enter",
                    CardKeys::InBox | CardKeys::Elsewhere => "Pick one or more, then done",
                };
                text(TYPE_PERM_KEY, PERM_MUTED).child(hint)
            }))
            .child(AnswerRow(div().flex().flex_col().gap(u(3.)).children(rows))),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandPlace {
    Beside,
    Below,
    Quote,
}

pub struct PermAsk<'a> {
    pub title: &'a str,
    pub command: &'a str,
    pub asked: Option<&'a AskedCommand>,
    pub on_part: Option<PartPress>,
    pub place: CommandPlace,
    pub time_left: &'a str,
    pub soon: bool,
    pub preview: Option<AnyElement>,
    pub agent: AgentLook,
    pub room: Option<PermRoom>,
}

impl PermAsk<'_> {
    fn text(&self) -> Option<CommandText> {
        let press = self.on_part.as_ref();
        let one = |words, ink| Some(CommandText::One(OneText { words, ink }));
        let as_written = |parts, press| {
            let text = StyledText::new(self.command.to_string());
            one(CommandWords::new(text, parts, 0, press), CREAM)
        };
        match self.asked {
            _ if self.command.is_empty() => None,
            None => as_written(&[].into(), None),
            Some(AskedCommand::AsWritten { parts, .. }) => as_written(parts, press),
            Some(AskedCommand::Steps(lines)) => match &lines[..] {
                [line] => one(line.words(0, press), CODE_TEXT),
                lines => {
                    let rows = lines.iter().enumerate();
                    let with_words =
                        |(n, line): (usize, &AskedLine)| (line.clone(), line.words(n, press));
                    Some(CommandText::Steps(rows.map(with_words).collect()))
                }
            },
        }
    }

    fn tracked(&self, text: Div) -> Stateful<Div> {
        match &self.room {
            Some(room) => room.command.tracks(text),
            None => text.id("perm-command"),
        }
    }
}

pub fn permission_card_reply(
    ask: PermAsk,
    input: AnyElement,
    on_back: impl Fn(&mut Window, &mut App) + 'static,
    on_send: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let reply_box = div()
        .debug_selector(|| "perm-reply-box".into())
        .flex()
        .flex_col()
        .gap(u(6.))
        .child(
            div()
                .min_h(u(38.))
                .px(u(10.))
                .py(u(8.))
                .rounded(u(7.))
                .bg(color_a(WAIT_REPLY_A))
                .font_family(ui_font())
                .text_size(u(TYPE_PERM))
                .text_color(color(TEXT))
                .child(input),
        )
        .child(AnswerRow(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(
                    mono(11., WAIT_CAPTION)
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child("Enter sends the reply and denies \u{b7} Esc backs out"),
                )
                .child(
                    perm_button("Back", false, ask.agent)
                        .id("perm-reply-back")
                        .on_click(move |_, w, cx| on_back(w, cx)),
                )
                .child(
                    perm_button("Send and deny", true, ask.agent)
                        .id("perm-reply-send")
                        .on_click(move |_, w, cx| on_send(w, cx)),
                ),
        ));
    perm_ask(ask, reply_box)
}

pub fn folder_card(
    title: impl Into<SharedString>,
    path: impl Into<SharedString>,
    parts: impl Iterator<Item = (SharedString, Vec<SharedString>)>,
    question: SharedString,
    buttons: impl IntoIterator<Item = AnyElement>,
    note: impl Into<SharedString>,
    agent: AgentLook,
) -> Div {
    let line = |ink, size, words: SharedString| {
        text(size, ink)
            .line_height(relative(PERM_LINE))
            .whitespace_normal()
            .child(words)
    };
    perm_place(
        perm_box(agent)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(PERM_FACTS_GAP))
                    .child(line(PERM_CARD_TEXT, TYPE_PERM, title.into()))
                    .child(
                        mono(TYPE_META, PERM_MUTED)
                            .line_height(relative(PERM_LINE))
                            .whitespace_normal()
                            .child(path.into()),
                    ),
            )
            .children(parts.map(|(label, texts)| {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .child(line(PERM_MUTED, TYPE_PERM_KEY, label))
                    .children((!texts.is_empty()).then(|| perm_texts(texts)))
            }))
            .child(line(PERM_CARD_TEXT, TYPE_PERM, question))
            .child(AnswerRow(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x(u(6.))
                    .gap_y(u(4.))
                    .children(buttons),
            ))
            .child(line(PERM_MUTED, TYPE_PERM_KEY, note.into())),
    )
}

pub fn perm_button(label: &'static str, go: bool, agent: AgentLook) -> Div {
    let b = div()
        .flex_none()
        .px(u(10.))
        .py(u(4.))
        .rounded(u(6.))
        .cursor_pointer();
    if go {
        let (fill, ink) = lit_key(agent);
        b.bg(color(fill))
            .child(text_w(TYPE_PERM_KEY, ink, WEIGHT_MEDIUM).child(label))
    } else {
        b.group("perm-back")
            .hover(|s| s.bg(color_a(PERM_HOVER)))
            .child(
                text(TYPE_PERM_KEY, PERM_MUTED)
                    .group_hover("perm-back", |s| s.text_color(color(CREAM)))
                    .child(label),
            )
    }
}
