use super::basic::breathing_dot;
use super::folders::{
    ICON_ONLY_W, PILL_H, POPUP_AT, SNAP, icon_pill, over_pill, pill_words, shadow,
};
use super::popover::{backdrop, close_fade, panel_box, unroll};
use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Div, ElementId, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Window, container_query, div, prelude::FluentBuilder, size,
};
use std::{cell::Cell, rc::Rc};

pub(super) const AFTER_FOLDERS: f32 = 2.;

const BRANCH_TYPE: f32 = 12.5;
const LONG_WORDS: [&str; 2] = ["Separate copy:", "separate copies"];
const SHORT_WORDS: [&str; 2] = ["Copy:", "copies"];
const PILL_CHARS: usize = 24;
const ROW_CHARS: usize = 46;
const LINE_CHARS: usize = 40;

const POPUP_W: f32 = 500.;
const POPUP_PAD: f32 = 5.;
const ROWS_SHOWN: usize = 5;
const HEADING_TYPE: f32 = 12.;
const HEADING_LINE: f32 = 16.;
const HEADING_PAD: (f32, f32) = (8., 5.);
const ROW_MIN_H: f32 = 52.;
const ROW_PAD_Y: f32 = 7.;
const ROW_LINE: f32 = 18.;
const ROW_LINE_GAP: f32 = 2.;
const FACT_TYPE: f32 = 12.5;
const ARROW: f32 = 11.;
const WORKS_DOT: f32 = 7.;
const WORD_SPACE: f32 = 3.5;

const LEADS_TO_A_CHAT: &str = "leads-to-a-chat";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copies {
    pub folder: SharedString,
    pub own: Vec<SharedString>,
    pub rows: Vec<CopyRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyRow {
    pub branch: SharedString,
    pub chats: Vec<CopyWorker>,
    pub facts: Vec<SharedString>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyWorker {
    pub who: Who,
    pub works_now: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    ThisChat,
    Chat { id: i64, name: SharedString },
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopiesHit {
    Pill,
    Dismiss,
    Chat(i64),
}

pub(super) type CopiesHandler = Rc<dyn Fn(CopiesHit, &mut Window, &mut App)>;

pub fn cut_middle(words: &str, most: usize) -> SharedString {
    let count = words.chars().count();
    if count <= most {
        return words.to_owned().into();
    }
    let head = words.chars().take(most / 2);
    let tail = words.chars().skip(count - (most - 1) / 2);
    head.chain(['\u{2026}'])
        .chain(tail)
        .collect::<String>()
        .into()
}

fn whole_if_cut(words: &SharedString, most: usize) -> Option<SharedString> {
    (words.chars().count() > most).then(|| words.clone())
}

fn row_h(row: &CopyRow) -> f32 {
    let lines = row.chats.len().max(1) as f32;
    let words = ROW_LINE + lines * (ROW_LINE_GAP + ROW_LINE);
    (words + 2. * ROW_PAD_Y).max(ROW_MIN_H)
}

fn list_h(rows: &[CopyRow]) -> f32 {
    rows.iter().take(ROWS_SHOWN).map(row_h).sum()
}

fn popup_h(rows: &[CopyRow]) -> f32 {
    let heading = HEADING_PAD.0 + HEADING_LINE + HEADING_PAD.1;
    heading + list_h(rows) + 2. * POPUP_PAD + 2.
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Room {
    boxed: f32,
    from_pill: f32,
}

impl Room {
    fn of(boxed: Bounds<Pixels>, pill: Bounds<Pixels>, window: &Window) -> Room {
        let unit = u(1.).to_pixels(window.rem_size());
        Room {
            boxed: boxed.size.width / unit,
            from_pill: (boxed.right() - pill.left()) / unit,
        }
    }

    fn popup(self) -> (f32, f32) {
        if self == Room::default() {
            return (POPUP_AT.0, POPUP_W);
        }
        let width = POPUP_W.min(self.boxed);
        (POPUP_AT.0.min(self.from_pill - width), width)
    }
}

#[derive(IntoElement)]
pub(super) struct CopyPill {
    id: ElementId,
    copies: Rc<Copies>,
    open: bool,
    agent: AgentLook,
    boxed: Rc<Cell<Bounds<Pixels>>>,
    on_hit: Option<CopiesHandler>,
}

pub(super) fn copy_pill(
    id: impl Into<ElementId>,
    copies: Rc<Copies>,
    open: bool,
    agent: AgentLook,
    boxed: Rc<Cell<Bounds<Pixels>>>,
    on_hit: Option<CopiesHandler>,
) -> CopyPill {
    CopyPill {
        id: id.into(),
        copies,
        open,
        agent,
        boxed,
        on_hit,
    }
}

impl Copies {
    fn pill(&self, [of_one, of_more]: [&str; 2]) -> Div {
        let (words, branch) = match &self.own[..] {
            [branch] => (of_one.to_owned(), Some(cut_middle(branch, PILL_CHARS))),
            more => (format!("{} {of_more}", more.len()), None),
        };
        let all = branch
            .iter()
            .fold(words.clone(), |all, b| format!("{all} {b}"));
        let arrow = div().debug_selector(|| "copy-arrow".into());
        let line = div()
            .debug_selector(|| format!("copy-pill: {all}"))
            .flex()
            .items_center()
            .gap(u(WORD_SPACE))
            .child(text(TYPE_LABEL, TEXT).child(words))
            .children(branch.map(|branch| mono(BRANCH_TYPE, TEXT).child(branch)));
        icon_pill(Icon::Folders).child(pill_words(line, arrow, TEXT))
    }

    fn hint(&self, names: bool) -> SharedString {
        let (own, folder) = (&self.own, &self.folder);
        let copies = match own.len() {
            1 => format!("its own copy of {folder}"),
            n => format!("{n} copies of {folder}"),
        };
        let says =
            format!("This chat works in {copies}. Your files don't change until you add them.");
        let names = own.iter().filter(|_| names);
        names
            .fold(says, |says, own| format!("{says}\n{own}"))
            .into()
    }
}

impl RenderOnce for CopyPill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (copies, open, agent, on) = (self.copies, self.open, self.agent, self.on_hit);
        let roomy = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let [whole, short] = [LONG_WORDS, SHORT_WORDS].map(|words| {
            let mut pill = copies.pill(words).into_any_element();
            pill.layout_as_root(roomy, window, cx).width
        });
        let room = window.use_keyed_state((self.id.clone(), "room"), cx, |_, _| {
            Rc::new(Cell::new(Room::default()))
        });
        let room = room.read(cx).clone();

        let fade = close_fade(&self.id, open, window, cx);
        let on_popup = on.clone().filter(|_| open);
        let popup = (open || fade.is_some()).then(|| {
            let (left, width) = room.get().popup();
            let panel = popup(&copies, width, open, agent, &on_popup);
            let panel = unroll(panel, popup_h(&copies.rows), fade);
            over_pill((left, POPUP_AT.1), panel)
        });
        let backdrop =
            on_popup.map(|f| backdrop(move |w, cx| f(CopiesHit::Dismiss, w, cx), window));

        let long_name = |own: &SharedString| whole_if_cut(own, PILL_CHARS).is_some();
        let cut = copies.own.iter().any(long_name);
        let pill = container_query(move |room, _, _| {
            let lit = color(agent.grey(CHAT_CONTROL));
            let words = match room.width {
                room if room >= whole => Some(LONG_WORDS),
                room if room >= short => Some(SHORT_WORDS),
                _ => None,
            };
            let tip = copies.hint(cut || words.is_none());
            let pill = match words {
                Some(words) => copies.pill(words).flex_none(),
                None => icon_pill(Icon::Folders).w(u(ICON_ONLY_W)),
            };
            pill.id("pill")
                .debug_selector(|| "copy-pill".into())
                .when(open, |d| d.bg(lit))
                .when(!open, |d| d.tooltip(text_tip(tip)))
                .when_some(on, |d, f| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(lit))
                        .on_click(move |_, w, cx| f(CopiesHit::Pill, w, cx))
                })
        });
        let boxed = self.boxed;
        let measure = gpui::canvas(
            move |pill, window, _| {
                let now = Room::of(boxed.get(), pill, window);
                if room.replace(now) != now && open {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        );
        div()
            .id(self.id)
            .relative()
            .flex()
            .min_w(u(ICON_ONLY_W))
            .child(measure.absolute().top_0().left_0().size_full())
            .child(pill.w(whole + SNAP).min_w(u(ICON_ONLY_W)).h(u(PILL_H)))
            .children(backdrop)
            .children(popup)
    }
}

fn popup(
    copies: &Copies,
    width: f32,
    open: bool,
    agent: AgentLook,
    on: &Option<CopiesHandler>,
) -> impl IntoElement + use<> {
    let of = format!("copies-of: {}", copies.folder);
    let heading = text(HEADING_TYPE, TEXT_PLACEHOLDER)
        .debug_selector(|| of)
        .flex_none()
        .line_height(u(HEADING_LINE))
        .pt(u(HEADING_PAD.0))
        .px(u(10.))
        .pb(u(HEADING_PAD.1))
        .truncate()
        .child(format!("Copies of {}", copies.folder));
    let rows = copies.rows.iter().enumerate();
    let list = div()
        .id("list")
        .debug_selector(|| "copies-list".into())
        .flex()
        .flex_col()
        .max_h(u(list_h(&copies.rows)))
        .overflow_y_scroll()
        .children(rows.map(|(i, row)| copy_row(i, row, on)));
    let column = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .p(u(POPUP_PAD))
        .child(heading)
        .child(scroll_list("copies-scroll", div().flex_none(), list));
    panel_box("panel".into(), open, agent)
        .debug_selector(|| "copies-popup".into())
        .w(u(width))
        .bg(color(agent.grey(CHAT_RAISED)))
        .border_color(color(agent.grey(CHAT_LIFTED)))
        .shadow(shadow(EXPANDED_SHADOW_A, 12., 26.))
        .child(column)
}

fn copy_row(i: usize, row: &CopyRow, on: &Option<CopiesHandler>) -> Div {
    let named = format!("copy-row: {}", row.branch);
    let branch = mono(TYPE_LABEL, TEXT)
        .font_weight(WEIGHT_MEDIUM)
        .line_height(u(ROW_LINE))
        .id(("branch", i))
        .truncate()
        .when_some(whole_if_cut(&row.branch, ROW_CHARS), |d, tip| {
            d.tooltip(text_tip(tip))
        })
        .child(cut_middle(&row.branch, ROW_CHARS));
    let line = || {
        text(FACT_TYPE, TEXT_SECONDARY)
            .line_height(u(ROW_LINE))
            .h(u(ROW_LINE))
            .mt(u(ROW_LINE_GAP))
            .flex()
            .items_center()
    };
    let mut workers = (row.chats.iter().enumerate()).map(|(n, chat)| worker(i, n, chat, on));
    let facts = row.facts.iter().enumerate().map(|(n, fact)| {
        let follows = n > 0 || !row.chats.is_empty();
        let named = format!("copy-fact: {fact}");
        let dot = || text(FACT_TYPE, TEXT_HINT).mx(u(7.)).child("\u{b7}");
        div()
            .debug_selector(|| named)
            .flex_none()
            .flex()
            .children(follows.then(dot))
            .child(fact.clone())
    });
    let first = line().children(workers.next()).children(facts);
    let words = div()
        .flex_1()
        .min_w_0()
        .child(branch)
        .child(first)
        .children(workers.map(|worker| line().child(worker)));
    div()
        .debug_selector(|| named)
        .flex_none()
        .flex()
        .items_center()
        .gap(u(14.))
        .min_h(u(ROW_MIN_H))
        .py(u(ROW_PAD_Y))
        .pl(u(10.))
        .pr(u(8.))
        .child(words)
}

fn worker(row: usize, n: usize, chat: &CopyWorker, on: &Option<CopiesHandler>) -> AnyElement {
    let dot = chat.works_now.then(|| {
        div()
            .debug_selector(|| "copy-works-now".into())
            .flex_none()
            .size(u(WORKS_DOT))
            .ml(u(1.))
            .mr(u(6.))
            .child(breathing_dot(color(AGENT_DOT_LIVE)))
    });
    let (id, name) = match &chat.who {
        Who::Chat { id, name } => (*id, name.clone()),
        Who::ThisChat => return plain_worker("this chat", dot).into_any_element(),
        Who::Gone => return plain_worker("a chat that is gone", None).into_any_element(),
    };
    let tip = match chat.works_now {
        true => format!("Works there now. Go to {name}"),
        false => format!("Go to {name}"),
    };
    let named = format!("copy-chat: {name}");
    let sign = match dot {
        Some(dot) => dot,
        None => div().flex_none().mr(u(5.)).child(arrow(ARROW)),
    };
    let link = div()
        .id(ElementId::Name(format!("worker-{row}-{n}").into()))
        .debug_selector(|| named)
        .min_w_0()
        .flex()
        .items_center()
        .child(sign)
        .child(chat_name(name))
        .tooltip(text_tip(tip));
    let on = on.clone();
    leads_to(
        link,
        on.map(|f| -> GoHandler { Rc::new(move |w, cx| f(CopiesHit::Chat(id), w, cx)) }),
    )
}

fn plain_worker(words: &'static str, dot: Option<Div>) -> Div {
    div()
        .debug_selector(|| format!("copy-chat: {words}"))
        .flex_none()
        .flex()
        .items_center()
        .children(dot)
        .child(words)
}

fn arrow(size: f32) -> gpui::Svg {
    icon(Icon::ArrowUpLeft, u(size), color(TEXT_PLACEHOLDER))
        .group_hover(LEADS_TO_A_CHAT, |s| s.text_color(color(CRUMB_TITLE_HOVER)))
}

fn chat_name(name: SharedString) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_weight(WEIGHT_MEDIUM)
        .text_color(color(TEXT))
        .group_hover(LEADS_TO_A_CHAT, |s| s.text_color(color(CRUMB_TITLE_HOVER)))
        .child(name)
}

pub type GoHandler = Rc<dyn Fn(&mut Window, &mut App)>;

fn leads_to(link: Stateful<Div>, on: Option<GoHandler>) -> AnyElement {
    link.when_some(on, |d, on| {
        d.group(LEADS_TO_A_CHAT)
            .cursor_pointer()
            .keeps_press()
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on(w, cx);
            })
    })
    .into_any_element()
}

pub struct SameFileLine {
    pub file: SharedString,
    pub more: usize,
    pub branch: SharedString,
    pub by: Option<(SharedString, Option<GoHandler>)>,
}

pub fn same_file_line(k: f32, key: &str, line: SameFileLine) -> Div {
    let says = |words: &'static str| div().flex_none().child(words);
    let code = |words: SharedString| mono(BRANCH_TYPE * k, TEXT_PROSE).child(words);
    let more = (line.more > 0).then(|| div().child(format!("and {} more", line.more)));
    let verb = match line.more {
        0 => "is also changed in",
        _ => "are also changed in",
    };
    let branch = code(cut_middle(&line.branch, LINE_CHARS))
        .id(SharedString::from(format!("same-file-branch-{key}")))
        .when_some(whole_if_cut(&line.branch, LINE_CHARS), |d, tip| {
            d.tooltip(text_tip(tip))
        });
    let by = line.by.map(|(name, on)| {
        let named = format!("same-file-chat: {name}");
        let chat = div()
            .id(SharedString::from(format!("same-file-chat-{key}")))
            .debug_selector(|| named)
            .min_w_0()
            .flex()
            .items_center()
            .gap(u(4. * k))
            .child(arrow(ARROW * k))
            .child(chat_name(name.clone()))
            .tooltip(text_tip(format!("Go to {name}")));
        [says("by").into_any_element(), leads_to(chat, on)]
    });
    let words = text(TYPE_LABEL * k, TEXT_SECONDARY)
        .line_height(u(20. * k))
        .flex_1()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(u(WORD_SPACE * k))
        .child(code(line.file).truncate())
        .children(more)
        .child(says(verb))
        .child(branch)
        .children(by.into_iter().flatten());
    let sign = icon(Icon::TriangleAlert, u(13. * k), color(WARN_AMBER)).mt(u(3.5 * k));
    div()
        .w_full()
        .my(u(-2. * k))
        .flex()
        .items_start()
        .gap(u(9. * k))
        .child(sign)
        .child(words)
}

#[cfg(test)]
mod tests;
