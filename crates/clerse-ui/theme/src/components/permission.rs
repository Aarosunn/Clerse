use super::*;
use crate::tokens::DIM_OPACITY;
use crate::{Icon, icon};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};

pub fn perm_timeout_soon(seconds_left: Option<u32>) -> bool {
    seconds_left.is_some_and(|left| left <= 10)
}

/// What answers the card, when that is no key, stands before the countdown. A card without a
/// deadline (`None`) says only that.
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
    /// They answer it.
    Work,
    /// They are text: the caret is in the chat's text box.
    InBox,
    /// They answer another card, or none.
    Elsewhere,
}

fn perm_kbd(key: SharedString, primary: bool, off: bool) -> Div {
    let (bg, fg) = if primary {
        (MODE_REQUEST, MODE_REQUEST_TEXT)
    } else {
        (WAIT_KBD, PERM_CARD_TEXT)
    };
    div()
        .flex_none()
        .min_w(u(20.))
        .h(u(20.))
        .px(u(4.))
        .rounded(u(5.))
        .bg(color(bg))
        .when(off, |d| d.opacity(DIM_OPACITY))
        .flex()
        .items_center()
        .justify_center()
        .child(match key.as_ref() {
            "enter" => icon(Icon::CornerDownLeft, u(11.), color(fg)).into_any_element(),
            _ => (mono(12., fg).font_weight(WEIGHT_SEMIBOLD).child(key)).into_any_element(),
        })
}

/// Padding of a card and its border, a side.
const PERM_PAD_X: f32 = 13.;
const PERM_BORDER: f32 = 1.;
/// What an answer's button has beside its label: padding, keycap and gap.
const PERM_KEY_BESIDE: f32 = 3. + 20. + 6. + 8.;

/// Whether an answer named `label` stands on one line of a card in a text column `column` wide. By
/// the count of its letters, half an em each: they differ in width.
pub fn perm_key_fits(label: &str, column: f32) -> bool {
    let row = column - PERM_INDENT - 2. * (PERM_PAD_X + PERM_BORDER);
    PERM_KEY_BESIDE + label.chars().count() as f32 * TYPE_PERM_KEY * 0.5 <= row
}

/// `off`: its key does nothing now, only the click.
pub fn perm_key_button(
    id: impl Into<ElementId>,
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    off: bool,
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
        .child(perm_kbd(key.into(), primary, off))
        .child(
            text(TYPE_PERM_KEY, PERM_MUTED)
                .min_w_0()
                .whitespace_normal()
                .group_hover("perm-key", |s| s.text_color(color(CREAM)))
                .child(label.into()),
        )
}

/// `picked`: whether it is ticked, where several can be. `off`: as in [`perm_key_button`].
pub fn question_option(
    id: impl Into<ElementId>,
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    off: bool,
    picked: Option<bool>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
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
        .child(perm_kbd(key.into(), primary, off))
        .children(picked.map(|on| super::markdown::task_box(on, TYPE_PERM)))
        .child(
            text(TYPE_PERM, QUESTION_OPTION)
                .min_w_0()
                .whitespace_normal()
                .group_hover("question-option", |s| s.text_color(color(CREAM)))
                .child(label.into()),
        )
}

pub fn question_field(key: impl Into<SharedString>, input: AnyElement) -> Div {
    div()
        .debug_selector(|| "question-field".into())
        .w_full()
        .flex()
        .items_center()
        .gap(u(9.))
        .pl(u(5.))
        .child(perm_kbd(key.into(), true, false))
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

fn perm_time(time_left: &str, soon: bool) -> Div {
    mono(TYPE_META, if soon { WAIT_COUNTDOWN } else { PERM_MUTED })
        .debug_selector(|| "perm-time".into())
        .flex_none()
        .whitespace_nowrap()
        .child(SharedString::from(time_left.to_string()))
}

fn perm_header(title: &str, command: &str, time_left: &str, soon: bool) -> Div {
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
                .flex_wrap()
                .gap_x(u(6.))
                .gap_y(u(3.))
                .child(
                    text(TYPE_PERM, PERM_CARD_TEXT)
                        .min_w_0()
                        .line_height(relative(PERM_LINE))
                        .whitespace_normal()
                        .child(SharedString::from(title.to_string())),
                )
                .when(!command.is_empty(), |d| {
                    d.child(
                        mono(TYPE_PERM_CODE, CREAM)
                            .px(u(6.))
                            .py(u(2.))
                            .rounded(u(4.))
                            .bg(color_a(PERM_CODE_BG))
                            .min_w_0()
                            .line_height(relative(PERM_LINE))
                            .whitespace_normal()
                            .child(SharedString::from(command.to_string())),
                    )
                }),
        )
        .when(!time_left.is_empty(), |d| {
            let time = perm_time(time_left, soon).pt(u(PERM_TIME_DROP));
            d.child(time.flex_initial().min_w_0().whitespace_normal())
        })
}

fn perm_box() -> Div {
    div()
        .debug_selector(|| "perm-card".into())
        .w_full()
        .px(u(PERM_PAD_X))
        .py(u(11.))
        .flex()
        .flex_col()
        .gap(u(9.))
        .rounded(u(9.))
        .bg(color(PERM_CARD_BG))
        .border_1()
        .border_color(color(PERM_CARD_LINE))
}

fn perm_place(card: Div) -> Div {
    div()
        .w_full()
        .mt(u(6.))
        .mb(u(4.))
        .pl(u(PERM_INDENT))
        .child(card)
}

pub fn permission_card_with_soon(ask: PermAsk, buttons: Vec<AnyElement>) -> Div {
    perm_place(
        perm_box()
            .child(perm_header(ask.title, ask.command, ask.time_left, ask.soon))
            .children(ask.preview)
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x(u(6.))
                    .gap_y(u(4.))
                    .children(buttons),
            ),
    )
}

fn perm_texts(texts: Vec<SharedString>) -> Div {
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

/// `whole`: what it is about, if the head does not say it. `details`: what else the answer covers.
pub fn perm_facts(whole: Option<SharedString>, details: Vec<SharedString>, files: Vec<Div>) -> Div {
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
        .gap(u(4.))
        .children(whole.map(|w| perm_texts(vec![w])))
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

/// `time_left` is empty for a question nobody waits for.
pub fn question_card(
    question: &str,
    several: Option<CardKeys>,
    time_left: &str,
    soon: bool,
    rows: Vec<AnyElement>,
) -> Div {
    perm_place(
        perm_box()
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
                        d.child(perm_time(time_left, soon).pt(u(PERM_TIME_DROP)))
                    }),
            )
            .children(several.map(|keys| {
                let hint = match keys {
                    CardKeys::Work => "Pick one or more: 1-9 or Space, then Enter",
                    CardKeys::InBox | CardKeys::Elsewhere => "Pick one or more, then done",
                };
                text(TYPE_PERM_KEY, PERM_MUTED).child(hint)
            }))
            .child(div().flex().flex_col().gap(u(3.)).children(rows)),
    )
}

/// What a card asks about.
pub struct PermAsk<'a> {
    pub title: &'a str,
    pub command: &'a str,
    pub time_left: &'a str,
    pub soon: bool,
    pub preview: Option<AnyElement>,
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
        .child(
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
                    perm_button("Back", false)
                        .id("perm-reply-back")
                        .on_click(move |_, w, cx| on_back(w, cx)),
                )
                .child(
                    perm_button("Send and deny", true)
                        .id("perm-reply-send")
                        .on_click(move |_, w, cx| on_send(w, cx)),
                ),
        );
    perm_place(
        perm_box()
            .child(perm_header(ask.title, ask.command, ask.time_left, ask.soon))
            .children(ask.preview)
            .child(reply_box),
    )
}

/// Asks about what a folder brings along for a CLI. Its answers have no keycaps: only a click gives
/// one.
pub fn folder_card(
    title: &'static str,
    parts: impl Iterator<Item = (SharedString, Vec<SharedString>)>,
    question: SharedString,
    buttons: impl IntoIterator<Item = AnyElement>,
    note: &'static str,
) -> Div {
    let line = |ink, size, words: SharedString| {
        text(size, ink)
            .line_height(relative(PERM_LINE))
            .whitespace_normal()
            .child(words)
    };
    perm_place(
        perm_box()
            .child(line(PERM_CARD_TEXT, TYPE_PERM, title.into()))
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x(u(6.))
                    .gap_y(u(4.))
                    .children(buttons),
            )
            .child(line(PERM_MUTED, TYPE_PERM_KEY, note.into())),
    )
}

pub fn perm_button(label: &'static str, go: bool) -> Div {
    let b = div()
        .flex_none()
        .px(u(10.))
        .py(u(4.))
        .rounded(u(6.))
        .cursor_pointer();
    if go {
        b.bg(color(MODE_REQUEST))
            .child(text_w(TYPE_PERM_KEY, MODE_REQUEST_TEXT, WEIGHT_MEDIUM).child(label))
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
