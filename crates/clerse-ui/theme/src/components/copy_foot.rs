use super::basic::breathing_dot;
use super::content::tool_spinner;
use super::*;
use crate::icons::{Icon, icon};
use crate::motion::{self, Motion};
use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

const PAD: (f32, f32) = (12., 14.);
const GAP: (f32, f32) = (12., 8.);
const BUTTON_H: f32 = 30.;
const OFF: f32 = 0.5;
const TYPE: f32 = 12.5;
const LINE: f32 = 18.;
const CODE: f32 = 12.;
const WORD: f32 = 3.5;
const DOT: f32 = 6.;
const NAME_CHARS: usize = 40;
const HINT_NAMES: usize = 40;
const SPINNER: f32 = 11. / TOOL_SPIN;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyFoot {
    Adding,
    Added {
        into: Option<SharedString>,
        kept: Option<SharedString>,
    },
    Gone(SharedString),
    Off(Vec<WhyNot>),
    LooksAgain(Vec<CopySays>),
    Ready(Vec<CopySays>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WhyNot {
    WorksHere(SharedString),
    Says(SharedString),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopySays {
    Deletes {
        ignored: Arc<[SharedString]>,
        all_known: bool,
    },
    ChangedOnBothSides(Vec<(usize, SharedString)>),
    Words(SharedString),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyFootHit {
    Add,
    File(usize),
}

pub type CopyFootHandler = Rc<dyn Fn(CopyFootHit, &mut Window, &mut App)>;

enum Word {
    Plain(SharedString),
    Code(SharedString),
    More(SharedString, SharedString),
    File(usize, SharedString, &'static str),
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn all_names(ignored: &[SharedString], all_known: bool) -> SharedString {
    let names = ignored.iter().take(HINT_NAMES);
    let mut names = names
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    match ignored.len().saturating_sub(HINT_NAMES) {
        0 => {}
        more if all_known => names += &format!(" and {more} more"),
        more => names += &format!(" and at least {more} more"),
    }
    names.into()
}

fn deletes(ignored: &[SharedString], all_known: bool) -> Vec<Word> {
    let plain = |words: &'static str| Word::Plain(words.into());
    let first = match ignored {
        [] => return vec![plain("Deletes the copy. No undo.")],
        [first, ..] => Word::Code(first.clone()),
    };
    let mut words = vec![plain("Deletes the copy with"), first];
    match ignored {
        [_] => {}
        [_, second] => words.extend([plain("and"), Word::Code(second.clone())]),
        _ => {
            let least = if all_known { "" } else { "at least " };
            let more = format!("and {least}{} more", ignored.len() - 1);
            words.push(Word::More(more.into(), all_names(ignored, all_known)));
        }
    }
    words.push(plain(". No undo."));
    words
}

impl CopySays {
    fn words(&self) -> Vec<Word> {
        match self {
            CopySays::Deletes { ignored, all_known } => deletes(ignored, *all_known),
            CopySays::Words(words) => vec![Word::Plain(words.clone())],
            CopySays::ChangedOnBothSides(files) => {
                let last = files.len() - 1;
                let named = files.iter().enumerate().map(|(i, (file, path))| {
                    let after = if i == last { "" } else { "," };
                    Word::File(*file, path.clone(), after)
                });
                let both = Word::Plain("changed on both sides".into());
                named.chain([both]).collect()
            }
        }
    }
}

impl Word {
    fn is_end(&self) -> bool {
        matches!(self, Word::Plain(words) if words.starts_with('.'))
    }

    fn says(&self) -> String {
        match self {
            Word::Plain(words) | Word::Code(words) | Word::More(words, _) => words.to_string(),
            Word::File(_, path, after) => format!("{}{after}", file_name(path)),
        }
    }

    fn draw(self, i: usize, on: &CopyFootHandler) -> AnyElement {
        let code = |words: &SharedString| {
            mono(CODE, TEXT_PROSE)
                .id(("copy-word", i))
                .line_height(u(LINE))
                .min_w_0()
                .truncate()
                .child(cut_middle(words, NAME_CHARS))
        };
        match self {
            Word::Plain(words) => div().min_w_0().child(words).into_any_element(),
            Word::Code(words) => code(&words)
                .when(words.chars().count() > NAME_CHARS, |d| {
                    d.tooltip(text_tip(words))
                })
                .into_any_element(),
            Word::More(words, all) => div()
                .id(("copy-word", i))
                .flex_none()
                .tooltip(text_tip(all))
                .child(words)
                .into_any_element(),
            Word::File(file, path, after) => {
                let name: SharedString = file_name(&path).to_owned().into();
                let (named, on) = (format!("copy-clash: {name}"), on.clone());
                let link = code(&name)
                    .debug_selector(|| named)
                    .font_weight(WEIGHT_MEDIUM)
                    .text_color(color(DIFF_BANNER_BAD_INK))
                    .cursor_pointer()
                    .keeps_press()
                    .tooltip(text_tip(path))
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        on(CopyFootHit::File(file), w, cx);
                    });
                let with = div().min_w_0().flex().child(link);
                with.children((!after.is_empty()).then_some(after))
                    .into_any_element()
            }
        }
    }
}

fn sentence(words: &[Word]) -> String {
    let join = |all: String, word: &Word| match all.is_empty() || word.is_end() {
        true => all + &word.says(),
        false => format!("{all} {}", word.says()),
    };
    words.iter().fold(String::new(), join)
}

fn line(says: &CopySays, on: &CopyFootHandler) -> Div {
    let words = says.words();
    let named = format!("copy-says: {}", sentence(&words));
    let bad = matches!(says, CopySays::ChangedOnBothSides(_));
    let mut drawn: Vec<AnyElement> = vec![];
    for (i, word) in words.into_iter().enumerate() {
        let ends = word.is_end();
        let word = word.draw(i, on);
        match drawn.pop_if(|_| ends) {
            Some(last) => drawn.push(
                (div().min_w_0().flex().child(last))
                    .child(div().flex_none().child(word))
                    .into_any_element(),
            ),
            None => drawn.push(word),
        }
    }
    div()
        .debug_selector(|| named)
        .flex_grow(1.)
        .min_w_0()
        .max_w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(u(WORD))
        .whitespace_normal()
        .when(bad, |d| d.text_color(color(DIFF_BANNER_BAD_INK)))
        .children(drawn)
}

fn lines(says: &[CopySays], on: &CopyFootHandler) -> Div {
    div()
        .flex_grow(1.)
        .min_w_0()
        .max_w_full()
        .flex()
        .flex_col()
        .children(says.iter().map(|says| div().w_full().child(line(says, on))))
}

fn why_not(why: &[WhyNot]) -> Div {
    let says = |why: &WhyNot| match why {
        WhyNot::WorksHere(name) => format!("{name} works here"),
        WhyNot::Says(words) => words.to_string(),
    };
    let all: Vec<String> = why.iter().map(says).collect();
    let named = format!("copy-says: {}", all.join(" \u{b7} "));
    let draw = |(i, why): (usize, &WhyNot)| {
        let between = (i > 0).then(|| {
            div()
                .flex_none()
                .w(u(17.))
                .flex()
                .justify_center()
                .text_color(color(TEXT_HINT))
                .child("\u{b7}")
        });
        let words = match why {
            WhyNot::Says(words) => div().min_w_0().whitespace_normal().child(words.clone()),
            WhyNot::WorksHere(name) => div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(u(5.))
                .child(
                    div()
                        .flex_none()
                        .size(u(DOT))
                        .mt(u(1.))
                        .child(breathing_dot(color(AGENT_DOT_LIVE))),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(WEIGHT_MEDIUM)
                        .text_color(color(TEXT))
                        .child(name.clone()),
                )
                .child(div().flex_none().child("works here")),
        };
        between.into_iter().chain([words])
    };
    div()
        .debug_selector(|| named)
        .min_w_0()
        .max_w_full()
        .flex()
        .items_center()
        .children(why.iter().enumerate().flat_map(draw))
}

fn added(into: Option<&SharedString>, kept: Option<&SharedString>) -> Div {
    let place = into.map_or_else(|| "your project".into(), |b| cut_middle(b, NAME_CHARS));
    let mut named = format!("copy-says: Added to {place}");
    if let Some(kept) = kept {
        named += &format!(". {kept}");
    }
    let place = match into {
        Some(_) => mono(CODE, TEXT_PROSE).line_height(u(LINE)).child(place),
        None => div().child(place),
    };
    let words = div()
        .flex()
        .flex_wrap()
        .gap_x(u(WORD))
        .font_weight(WEIGHT_MEDIUM)
        .text_color(color(TEXT))
        .child("Added to")
        .child(place);
    let sign = icon(Icon::Check, u(13.), color(TOOL_OK)).mt(u(2.5));
    div()
        .debug_selector(|| named)
        .flex()
        .items_start()
        .gap(u(9.))
        .child(sign)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(words)
                .children(kept.map(|kept| div().whitespace_normal().child(kept.clone()))),
        )
}

fn button(foot: &CopyFoot, hint: String, on: &CopyFootHandler) -> impl IntoElement + use<> {
    let (adding, ready) = (
        *foot == CopyFoot::Adding,
        matches!(foot, CopyFoot::Ready(_)),
    );
    let named = match (ready, adding) {
        (true, _) => "copy-add",
        (_, true) => "copy-adding",
        _ => "copy-add-off",
    };
    let on = on.clone();
    let lit = color(VIEW_TAB_PICKED);
    text(TYPE_LABEL, TEXT)
        .id("add")
        .debug_selector(|| named.into())
        .flex_none()
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(BUTTON_H))
        .px(u(12.))
        .rounded(u(7.))
        .bg(color(CHAT_LIFTED.claude))
        .font_weight(WEIGHT_MEDIUM)
        .keeps_press()
        .tooltip(text_tip(hint))
        .when(!ready && !adding, |d| d.opacity(OFF))
        .when(ready, |d| {
            d.cursor_pointer()
                .hover(move |s| s.bg(lit))
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on(CopyFootHit::Add, w, cx);
                })
        })
        .children(adding.then(|| tool_spinner(SPINNER, AgentLook::Claude)))
        .child(if adding {
            "Adding\u{2026}"
        } else {
            "Add to my project"
        })
}

#[derive(IntoElement)]
struct Foot {
    id: ElementId,
    foot: CopyFoot,
    into: Option<SharedString>,
    on: CopyFootHandler,
}

pub fn copy_foot(
    id: impl Into<ElementId>,
    foot: CopyFoot,
    into: Option<SharedString>,
    on: CopyFootHandler,
) -> impl IntoElement {
    Foot {
        id: id.into(),
        foot,
        into,
        on,
    }
}

const GROWS: Motion = Motion {
    ms: 220,
    ..motion::CARD_SWAP
};

impl RenderOnce for Foot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Foot { id, foot, into, on } = self;
        let high = window.use_keyed_state((id.clone(), "high"), cx, |_, _| {
            Rc::new(Cell::new(None::<f32>))
        });
        let high = high.read(cx).clone();
        let hint = match &into {
            Some(branch) => format!("Merges into {branch}"),
            None => "Merges into your project".into(),
        };
        let inner = match &foot {
            CopyFoot::Added { into, kept } => added(into.as_ref(), kept.as_ref()),
            CopyFoot::Gone(words) => {
                let named = format!("copy-says: {words}");
                let line = div().debug_selector(|| named).whitespace_normal();
                line.child(words.clone())
            }
            CopyFoot::Adding | CopyFoot::Off(_) | CopyFoot::LooksAgain(_) | CopyFoot::Ready(_) => {
                let words = match &foot {
                    CopyFoot::Off(why) => Some(why_not(why)),
                    CopyFoot::LooksAgain(says) | CopyFoot::Ready(says) => Some(lines(says, &on)),
                    _ => None,
                };
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(u(GAP.0))
                    .gap_y(u(GAP.1))
                    .child(button(&foot, hint, &on))
                    .children(words)
            }
        };
        let rem = window.rem_size();
        let grows = high.get().map(|target| {
            let key = (id.clone(), "grows");
            motion::glide(ElementId::from(key), target, GROWS, window, cx)
        });
        let measure = gpui::canvas(
            move |inner, window, _| {
                let now = Some((inner.size.height / rem * 16.).round());
                if high.replace(now) != now {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        );
        let inner = div()
            .flex_none()
            .relative()
            .w_full()
            .px(u(PAD.1))
            .py(u(PAD.0))
            .child(measure.absolute().top_0().left_0().size_full())
            .child(inner);
        text(TYPE, TEXT_SECONDARY)
            .id(id)
            .debug_selector(|| "copy-foot".into())
            .line_height(u(LINE))
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_color(color(WINDOW_HAIRLINE))
            .border_t(u(1.))
            .when_some(grows, |d, high| d.h(u(high + 1.)))
            .child(inner)
    }
}
