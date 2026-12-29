use super::popover::{backdrop, close_fade, panel_box, unroll};
use super::tooltip::TIP_MAX_W;
use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::{
    Anchor, App, AvailableSpace, BoxShadow, Div, ElementId, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
    anchored, container_query, deferred, div, point, prelude::FluentBuilder, px, relative, size,
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

const TEXT_LINE: f32 = 1.5;
const PILL_H: f32 = 25.5;
const PILL_PAD: f32 = 6.;
const PILL_GAP: f32 = 6.;
const ICON: f32 = 14.;
pub(super) const ICON_ONLY_W: f32 = ICON + 2. * PILL_PAD;
const NAMED_MIN_W: f32 = 72.;
const SNAP: Pixels = px(1.);
const ARROW: f32 = 12.;
const ARROW_GAP: f32 = 3.;

const TIP_AT: (f32, f32) = (16., 8.);
const TIP_LINE: f32 = 1.3;
const TIP_FILL: Grey = SIDE_CHIP_ON;

const POPUP_AT: (f32, f32) = (-8., 6.);
const POPUP_W: f32 = 215.;
const POPUP_PAD: f32 = 5.;
const ROW_H: f32 = 33.5;
const ROWS_SHOWN: usize = 5;
const RULE_MARGIN: f32 = 5.;
const REMOVE: f32 = 22.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub path: SharedString,
    pub there: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderHit {
    Pill,
    Dismiss,
    Remove(SharedString),
    Add,
}

pub(super) type FolderHandler = Rc<dyn Fn(FolderHit, &mut Window, &mut App)>;

fn names(folders: &[Folder]) -> Vec<SharedString> {
    let paths: Vec<&str> = folders.iter().map(|f| f.path.as_ref()).collect();
    folder_names(&paths)
}

pub fn folder_names(folders: &[&str]) -> Vec<SharedString> {
    let paths: Vec<Vec<_>> = (folders.iter())
        .map(|path| Path::new(path).components().collect())
        .collect();
    let end = |i: usize, parts: usize| {
        let path = &paths[i];
        &path[path.len().saturating_sub(parts)..]
    };
    let name = |i: usize| {
        let taken = |parts| (0..paths.len()).any(|j| j != i && end(j, parts) == end(i, parts));
        let whole = paths[i].len();
        let parts = (1..whole).find(|&parts| !taken(parts)).unwrap_or(whole);
        let name: PathBuf = end(i, parts).iter().collect();
        name.display().to_string().into()
    };
    (0..paths.len()).map(name).collect()
}

fn popup_h(folders: usize) -> f32 {
    let rule = if folders > 0 {
        2. * RULE_MARGIN + 1.
    } else {
        0.
    };
    (folders.min(ROWS_SHOWN) + 1) as f32 * ROW_H + rule + 2. * POPUP_PAD + 2.
}

#[derive(IntoElement)]
pub struct FolderPill {
    id: ElementId,
    folders: Rc<[Folder]>,
    open: bool,
    agent: AgentLook,
    on_hit: Option<FolderHandler>,
}

pub fn folder_pill(
    id: impl Into<ElementId>,
    folders: Rc<[Folder]>,
    open: bool,
    agent: AgentLook,
) -> FolderPill {
    FolderPill {
        id: id.into(),
        folders,
        open,
        agent,
        on_hit: None,
    }
}

impl FolderPill {
    pub fn on_hit(mut self, f: impl Fn(FolderHit, &mut Window, &mut App) + 'static) -> Self {
        self.on_hit = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for FolderPill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (folders, open, agent, on) = (self.folders, self.open, self.agent, self.on_hit);
        let label = match folders.len() {
            0 => "No repo".into(),
            1 => names(&folders).remove(0),
            n => format!("{n} repos").into(),
        };
        let ink = if folders.is_empty() {
            TEXT_SECONDARY
        } else {
            TEXT
        };
        let roomy = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let unseen = icon_pill().child(pill_words(label.clone(), ink));
        let whole = unseen
            .into_any_element()
            .layout_as_root(roomy, window, cx)
            .width;
        let named_from = u(NAMED_MIN_W).to_pixels(window.rem_size()).min(whole);

        let over = window.use_keyed_state((self.id.clone(), "over"), cx, |_, _| false);
        let tells = *over.read(cx) && folders.len() > 1 && !open;
        let tip: f32 = motion::glide(
            (self.id.clone(), "tip"),
            if tells { 1. } else { 0. },
            motion::HINT,
            window,
            cx,
        );
        let tip = (tip > 0. && !open).then(|| {
            let tip = folder_tip(&folders, agent).opacity(tip);
            over_pill(TIP_AT, tip)
        });

        let fade = close_fade(&self.id, open, window, cx);
        let on_popup = on.clone().filter(|_| open);
        let popup = (open || fade.is_some()).then(|| {
            let panel = popup(&folders, open, agent, &on_popup);
            over_pill(POPUP_AT, unroll(panel, popup_h(folders.len()), fade))
        });
        let backdrop =
            on_popup.map(|f| backdrop(move |w, cx| f(FolderHit::Dismiss, w, cx), window));

        let pill = container_query(move |room, _, _| {
            let lit = color(agent.grey(CHAT_CONTROL));
            let named = room.width >= named_from;
            icon_pill()
                .id("pill")
                .debug_selector(|| "folder-pill".into())
                .map(|d| match named {
                    true => d.w(room.width).child(pill_words(label, ink)),
                    false => d.w(u(ICON_ONLY_W)),
                })
                .when(open, |d| d.bg(lit))
                .on_hover(move |on, _, cx| {
                    over.update(cx, |over, cx| {
                        *over = *on;
                        cx.notify();
                    });
                })
                .when_some(on, |d, f| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(lit))
                        .on_click(move |_, w, cx| f(FolderHit::Pill, w, cx))
                })
        });
        div()
            .id(self.id)
            .relative()
            .flex()
            .min_w(u(ICON_ONLY_W))
            .child(pill.w(whole + SNAP).min_w(u(ICON_ONLY_W)).h(u(PILL_H)))
            .children(tip)
            .children(backdrop)
            .children(popup)
    }
}

fn over_pill((left, above): (f32, f32), panel: impl IntoElement) -> Div {
    let panel = anchored()
        .anchor(Anchor::BottomLeft)
        .snap_to_window()
        .child(panel);
    div()
        .absolute()
        .left(u(left))
        .top(u(-above))
        .child(deferred(panel).with_priority(2))
}

fn icon_pill() -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(PILL_GAP))
        .h(u(PILL_H))
        .px(u(PILL_PAD))
        .rounded(u(6.))
        .child(icon(Icon::FolderClosed, u(ICON), color(TEXT_SECONDARY)).mt(u(1.)))
}

fn pill_words(label: SharedString, ink: u32) -> Div {
    let named = format!("folder-pill: {label}");
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(u(ARROW_GAP))
        .child(line(label, ink).debug_selector(|| named))
        .child(
            div()
                .debug_selector(|| "folder-arrow".into())
                .flex_none()
                .child(icon(Icon::ChevronDown, u(ARROW), color(ink))),
        )
}

fn line(words: SharedString, ink: u32) -> Div {
    text(TYPE_LABEL, ink)
        .line_height(relative(TEXT_LINE))
        .min_w_0()
        .truncate()
        .child(words)
}

fn shadow(colour: u32, y: f32, blur: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: color_a(colour),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }]
}

pub(crate) fn folder_tip(folders: &[Folder], agent: AgentLook) -> Div {
    let names = names(folders).into_iter().map(|name| {
        let named = format!("folder-tip: {name}");
        text(TYPE_SYMBOL_TIP, TEXT)
            .debug_selector(|| named)
            .line_height(relative(TIP_LINE))
            .max_w(u(TIP_MAX_W))
            .truncate()
            .child(name)
    });
    div()
        .debug_selector(|| "folder-tip".into())
        .flex()
        .flex_col()
        .gap(u(3.))
        .px(u(10.))
        .py(u(6.))
        .rounded(u(8.))
        .bg(color(agent.grey(TIP_FILL)))
        .shadow(shadow(WINDOW_SHADOW_A, 6., 16.))
        .children(names)
}

fn popup(
    folders: &[Folder],
    open: bool,
    agent: AgentLook,
    on: &Option<FolderHandler>,
) -> impl IntoElement + use<> {
    let edge = color(agent.grey(CHAT_LIFTED));
    let lit = color(agent.grey(CHAT_CONTROL));
    let rows = (folders.iter().zip(names(folders)).enumerate())
        .map(|(i, (folder, name))| popup_row(i, folder, name, agent, on));
    let list = div()
        .id("list")
        .debug_selector(|| "folder-list".into())
        .flex()
        .flex_col()
        .max_h(u(ROWS_SHOWN as f32 * ROW_H))
        .overflow_y_scroll()
        .children(rows);
    let rule = div()
        .debug_selector(|| "folder-rule".into())
        .flex_none()
        .h(px(1.))
        .mx(u(4.))
        .my(u(RULE_MARGIN))
        .bg(edge);
    let add = div()
        .id("add")
        .debug_selector(|| "folder-add".into())
        .flex_none()
        .flex()
        .items_center()
        .h(u(ROW_H))
        .px(u(10.))
        .rounded(u(6.))
        .when_some(on.clone(), |d, f| {
            d.cursor_pointer()
                .hover(move |s| s.bg(lit))
                .on_click(move |_, w, cx| f(FolderHit::Add, w, cx))
        })
        .child(line("Add folder\u{2026}".into(), TEXT));
    let column = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .p(u(POPUP_PAD))
        .when(!folders.is_empty(), |d| {
            let list = scroll_list("folder-scroll", div().flex_none(), list);
            d.child(list).child(rule)
        })
        .child(add);
    panel_box("panel".into(), open, agent)
        .debug_selector(|| "folder-popup".into())
        .w(u(POPUP_W))
        .bg(color(agent.grey(CHAT_RAISED)))
        .border_color(edge)
        .shadow(shadow(EXPANDED_SHADOW_A, 12., 26.))
        .child(column)
}

fn popup_row(
    i: usize,
    folder: &Folder,
    name: SharedString,
    agent: AgentLook,
    on: &Option<FolderHandler>,
) -> Div {
    let [row, words, x] = ["row", "name", "x"].map(|part| format!("folder-{part}: {name}"));
    let ink = if folder.there { TEXT } else { TEXT_HINT };
    let lit = color(agent.grey(CHAT_CONTROL));
    let path = folder.path.clone();
    let remove = div()
        .id(("remove", i))
        .debug_selector(|| x)
        .flex_none()
        .size(u(REMOVE))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(5.))
        .when_some(on.clone(), |d, f| {
            d.group("folder-remove")
                .cursor_pointer()
                .hover(move |s| s.bg(lit))
                .on_click(move |_, w, cx| f(FolderHit::Remove(path.clone()), w, cx))
        })
        .child(close_x(TEXT_PLACEHOLDER, "folder-remove").id("x"));
    div()
        .debug_selector(|| row)
        .flex_none()
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(ROW_H))
        .pl(u(10.))
        .pr(u(5.))
        .child(line(name, ink).flex_1().debug_selector(|| words))
        .child(remove)
}

#[cfg(test)]
mod tests;
