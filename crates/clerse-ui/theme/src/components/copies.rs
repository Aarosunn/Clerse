use super::basic::breathing_dot;
use super::folders::{over_pill, shadow};
use super::popover::{backdrop, close_fade, panel_box, unroll};
use super::tooltip::named_tip;
use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, Bounds, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use std::{cell::Cell, rc::Rc};

pub(super) const AFTER_FOLDERS: f32 = 9.;

const PILL: f32 = 24.;

const POPUP_AT: (f32, f32) = (-8., 2.5);
const POPUP_W: f32 = 360.;
const POPUP_PAD: f32 = 5.;
const LIST_MAX_H: f32 = 264.;
const HEADING_TYPE: f32 = 12.;
const HEADING_LINE: f32 = 16.;
const HEADING_PAD: (f32, f32) = (8., 7.);

const ROW_H: f32 = 52.;
const ROW_PAD: f32 = 10.;
const ROW_GAP: f32 = 16.;
const BRANCH_LINE: f32 = 18.;
const BRANCH_CHAR_W: f32 = 7.85;
const SMALL_TYPE: f32 = 12.5;
const SMALL_LINE: f32 = 16.;
const SMALL_CHAR_W: f32 = 7.;
const WORKS_DOT: f32 = 6.;
const TO_CHANGES: f32 = 13.;
const BEFORE_ARROW: f32 = 8.;
const HEADING: &str = "See what a copy changed";

const LINE_CHARS: usize = 40;
const ARROW: f32 = 11.;
const WORD_SPACE: f32 = 3.5;

const PILL_GROUP: &str = "copy-pill";
const LEADS_TO_A_CHAT: &str = "leads-to-a-chat";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copies {
    pub folder: SharedString,
    pub own: SharedString,
    pub rows: Vec<CopyRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyRow {
    pub path: SharedString,
    pub branch: SharedString,
    pub chats: Vec<Who>,
    pub works_now: bool,
    pub files: Option<u32>,
    pub shown: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    ThisChat,
    Chat { id: i64, name: SharedString },
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopiesHit {
    Pill,
    Dismiss,
    Changes(SharedString),
}

pub(super) type CopiesHandler = Rc<dyn Fn(CopiesHit, &mut Window, &mut App)>;

pub fn cut_middle(words: &str, most: usize) -> SharedString {
    let count = words.chars().count();
    if count <= most {
        return words.to_owned().into();
    }
    let head = words.chars().take(most / 2);
    let tail = words.chars().skip(count - (most - 1) / 2);
    (head.chain(['\u{2026}']).chain(tail))
        .collect::<String>()
        .into()
}

pub(super) fn whole_if_cut(words: &SharedString, most: usize) -> Option<SharedString> {
    (words.chars().count() > most).then(|| words.clone())
}

fn popup_h(rows: usize) -> f32 {
    let heading = HEADING_PAD.0 + HEADING_LINE + HEADING_PAD.1;
    heading + (rows as f32 * ROW_H).min(LIST_MAX_H) + 2. * POPUP_PAD + 2.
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
    fn hint(&self) -> String {
        format!(
            "This chat works in its own copy of {}. \
             Your files don't change until you add them.",
            self.folder
        )
    }
}

impl RenderOnce for CopyPill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (copies, open, agent, on) = (self.copies, self.open, self.agent, self.on_hit);
        let room = window.use_keyed_state((self.id.clone(), "room"), cx, |_, _| {
            Rc::new(Cell::new(Room::default()))
        });
        let room = room.read(cx).clone();

        let fade = close_fade(&self.id, open, window, cx);
        let on_popup = on.clone().filter(|_| open);
        let popup = (open || fade.is_some()).then(|| {
            let (left, width) = room.get().popup();
            let panel = popup(&copies, width, open, agent, &on_popup);
            let panel = unroll(panel, popup_h(copies.rows.len()), fade);
            over_pill((left, POPUP_AT.1), panel)
        });
        let backdrop =
            on_popup.map(|f| backdrop(move |w, cx| f(CopiesHit::Dismiss, w, cx), window));

        let lit = color(agent.grey(CHAT_CONTROL));
        let named = format!("copy-pill: {}", copies.own);
        let ink = if open { TEXT } else { TEXT_SECONDARY };
        let sign = icon(Icon::Folders, u(14.), color(ink))
            .mt(u(1.))
            .when(on.is_some(), |sign| {
                sign.group_hover(PILL_GROUP, |s| s.text_color(color(TEXT)))
            });
        let pill = div()
            .id("pill")
            .group(PILL_GROUP)
            .debug_selector(|| named)
            .size(u(PILL))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(5.))
            .when(open, |d| d.bg(lit))
            .when(!open, |d| {
                d.tooltip(named_tip(copies.own.clone(), copies.hint()))
            })
            .when_some(on, |d, f| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(lit))
                    .on_click(move |_, w, cx| f(CopiesHit::Pill, w, cx))
            })
            .child(sign);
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
            .debug_selector(|| "copy-pill".into())
            .relative()
            .flex_none()
            .child(measure.absolute().top_0().left_0().size_full())
            .child(pill)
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
    let heading = text(HEADING_TYPE, TEXT_PLACEHOLDER)
        .debug_selector(|| format!("copies-heading: {HEADING}"))
        .flex_none()
        .line_height(u(HEADING_LINE))
        .pt(u(HEADING_PAD.0))
        .px(u(ROW_PAD))
        .pb(u(HEADING_PAD.1))
        .truncate()
        .child(HEADING);
    let rows = copies.rows.iter().enumerate();
    let list = div()
        .id("list")
        .debug_selector(|| "copies-list".into())
        .flex()
        .flex_col()
        .max_h(u(LIST_MAX_H))
        .overflow_y_scroll()
        .children(rows.map(|(i, row)| copy_row(i, row, width, agent, on)));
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

fn files_changed(files: u32) -> SharedString {
    match files {
        0 => "no changes yet".into(),
        1 => "1 file".into(),
        n => format!("{n} files").into(),
    }
}

fn branch_chars(width: f32, right: Option<&SharedString>) -> usize {
    let right = right.map_or(0., |words| {
        ROW_GAP + words.chars().count() as f32 * SMALL_CHAR_W + BEFORE_ARROW + TO_CHANGES
    });
    let room = width - 2. * (POPUP_PAD + 1. + ROW_PAD) - right;
    (room / BRANCH_CHAR_W) as usize
}

fn name_of(who: &Who) -> SharedString {
    match who {
        Who::ThisChat => "this chat".into(),
        Who::Chat { name, .. } => name.clone(),
        Who::Gone => "a chat that is gone".into(),
    }
}

fn copy_row(
    i: usize,
    row: &CopyRow,
    width: f32,
    agent: AgentLook,
    on: &Option<CopiesHandler>,
) -> Stateful<Div> {
    let named = format!("copy-row: {}", row.branch);
    let right = row.files.map(files_changed);
    let most = branch_chars(width, right.as_ref());
    let branch = mono(TYPE_LABEL, TEXT)
        .font_weight(WEIGHT_MEDIUM)
        .line_height(u(BRANCH_LINE))
        .id("branch")
        .debug_selector(|| "copy-branch".into())
        .truncate()
        .when_some(whole_if_cut(&row.branch, most), |d, tip| {
            d.tooltip(text_tip(tip))
        })
        .child(cut_middle(&row.branch, most));
    let small = || text(SMALL_TYPE, TEXT_PLACEHOLDER).line_height(u(SMALL_LINE));
    let names: Vec<SharedString> = row.chats.iter().map(name_of).collect();
    let more = names.len().saturating_sub(1);
    let all = names.join(", ");
    let chat = names.into_iter().next().map(|name| {
        let named = format!("copy-chat: {name}");
        let line = div().debug_selector(|| named).min_w_0().truncate();
        line.child(name)
    });
    let dot = row.works_now.then(|| {
        div()
            .debug_selector(|| "copy-works-now".into())
            .flex_none()
            .size(u(WORKS_DOT))
            .mt(u(1.))
            .child(breathing_dot(color(AGENT_DOT_LIVE)))
    });
    let chats = small()
        .id("chats")
        .mt(u(2.))
        .flex()
        .items_center()
        .gap(u(7.))
        .children(chat)
        .when(more > 0, |d| {
            let words = div().flex_none().ml(u(-3.));
            d.tooltip(text_tip(all))
                .child(words.child(format!("and {more} more")))
        })
        .children(dot);
    let opens = row.files != Some(0);
    let files = right.map(|words| {
        let named = format!("copy-files: {words}");
        small().debug_selector(|| named).flex_none().child(words)
    });
    let to_changes = div().flex_none().size(u(TO_CHANGES)).when(opens, |d| {
        let arrow = icon(Icon::ChevronRight, u(TO_CHANGES), color(TEXT_HINT));
        d.debug_selector(|| "copy-arrow".into()).child(arrow)
    });
    let right = div()
        .flex_none()
        .flex()
        .items_center()
        .gap(u(BEFORE_ARROW))
        .children(files)
        .child(to_changes);
    let lit = color(agent.grey(CHAT_CONTROL));
    div()
        .id(("copy", i))
        .debug_selector(|| named)
        .flex_none()
        .flex()
        .items_center()
        .gap(u(ROW_GAP))
        .h(u(ROW_H))
        .px(u(ROW_PAD))
        .rounded(u(7.))
        .when(row.shown && opens, |d| d.bg(lit))
        .when_some(on.clone().filter(|_| opens), |d, on| {
            let path = row.path.clone();
            d.cursor_pointer()
                .hover(move |s| s.bg(lit))
                .active(move |s| s.bg(lit))
                .on_click(move |_, w, cx| on(CopiesHit::Changes(path.clone()), w, cx))
        })
        .child(div().flex_1().min_w_0().child(branch).child(chats))
        .child(right)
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
    let code = |words: SharedString| mono(SMALL_TYPE * k, TEXT_PROSE).child(words);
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
