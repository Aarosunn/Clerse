//! Folder-tab windows, folded items, tab stacks, sections.

use super::*;
use crate::icons::{Icon, icon};
use crate::shapes::{self, FadeEdge, TabGeom, TabStyle};
use gpui::{
    AnyElement, App, Bounds, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled,
    Window, canvas, div, point, px, size,
};

/// Design px per px at the current rem size (chrome-drawn shapes work in pixels).
fn k(window: &Window) -> f32 {
    f32::from(window.rem_size()) / 16.
}

fn tab_style(selected: bool, k: f32) -> TabStyle {
    if selected {
        TabStyle::selected(k)
    } else {
        TabStyle::unselected(k)
    }
}

/// A folder tab: a flow-sized box (so the width follows its content) with the tab shape painted
/// behind it. `selected` is the solid accent tab, the only one on screen. `plain` is a tab with
/// no outline in the raised grey (the composer's branch tab).
#[derive(IntoElement)]
pub struct FolderTab {
    height: f32,
    selected: bool,
    plain: bool,
    pad_left: f32,
    pad_right: Option<f32>,
    gap: f32,
    children: Vec<AnyElement>,
}

pub fn folder_tab(height: f32, selected: bool) -> FolderTab {
    FolderTab {
        height,
        selected,
        plain: false,
        pad_left: 12.,
        pad_right: None,
        gap: 7.,
        children: vec![],
    }
}

impl FolderTab {
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }
    pub fn pad_left(mut self, p: f32) -> Self {
        self.pad_left = p;
        self
    }
    /// Right padding, including the slant. Default fits a window tab.
    pub fn pad_right(mut self, p: f32) -> Self {
        self.pad_right = Some(p);
        self
    }
    pub fn gap(mut self, g: f32) -> Self {
        self.gap = g;
        self
    }
}

impl ParentElement for FolderTab {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FolderTab {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (selected, plain, h) = (self.selected, self.plain, self.height);
        let slant = TabGeom::for_height(px(h)).slant_width(px(h));
        let shape = canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, _| {
                let k = k(window);
                let mut style = tab_style(selected, k);
                if plain {
                    style = TabStyle {
                        fill: color(PILL),
                        outline: None,
                        outline_width: px(1.),
                    };
                }
                let g = TabGeom::for_height(bounds.size.height);
                shapes::paint_tab(window, bounds, &g, &style);
            },
        );
        // The shape covers the whole box; padding lives on an inner box so it never shifts the shape.
        div()
            .relative()
            .h(u(h))
            .flex_none()
            .child(shape.absolute().size_full())
            .child(
                div()
                    .h_full()
                    .pl(u(self.pad_left))
                    .pr(u(self.pad_right.unwrap_or(f32::from(slant) + 0.62 * h)))
                    .flex()
                    .items_center()
                    .gap(u(self.gap))
                    .children(self.children),
            )
    }
}

/// Tab label parts: dot, title, meta, in the sizes of the selected (main) or other windows.
fn tab_label(selected: bool, state: DotState, title: &str, meta: Option<&str>) -> Vec<AnyElement> {
    let (dsize, tsize) = if selected { (8., 15.) } else { (6.5, 13.) };
    let state = if selected && state != DotState::None {
        DotState::OnAccent
    } else {
        state
    };
    let mut v: Vec<AnyElement> = vec![];
    if state != DotState::None {
        v.push(dot(state, dsize).into_any_element());
    }
    v.push(
        text_w(tsize, TEXT, WEIGHT_SEMIBOLD)
            .child(SharedString::from(title.to_string()))
            .into_any_element(),
    );
    if let Some(m) = meta {
        v.push(
            text(
                12.,
                if selected {
                    TAB_META_ON_ACCENT
                } else {
                    TEXT_HINT
                },
            )
            .child(SharedString::from(m.to_string()))
            .into_any_element(),
        );
    }
    v
}

/// Window: tab on the top-left, body below with radius 0 / 14 / 14 / 14, a hairline border and
/// scroll fades at both ends. Fill the parent; children are the body content.
#[derive(IntoElement)]
pub struct WindowFrame {
    selected: bool,
    dot: DotState,
    title: SharedString,
    meta: Option<SharedString>,
    controls: bool,
    children: Vec<AnyElement>,
}

pub fn window_frame(selected: bool, title: impl Into<SharedString>) -> WindowFrame {
    WindowFrame {
        selected,
        dot: DotState::None,
        title: title.into(),
        meta: None,
        controls: true,
        children: vec![],
    }
}

impl WindowFrame {
    pub fn dot(mut self, d: DotState) -> Self {
        self.dot = d;
        self
    }
    pub fn meta(mut self, m: impl Into<SharedString>) -> Self {
        self.meta = Some(m.into());
        self
    }
    pub fn controls(mut self, c: bool) -> Self {
        self.controls = c;
        self
    }
}

impl ParentElement for WindowFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for WindowFrame {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (th, pad) = if self.selected {
            (42., 15.)
        } else {
            (31., 12.)
        };
        let tab = folder_tab(th, self.selected)
            .pad_left(pad)
            .gap(if self.selected { 9. } else { 7. })
            .children(tab_label(
                self.selected,
                self.dot,
                &self.title,
                self.meta.as_ref().map(|m| m.as_ref()),
            ));
        let border = if self.selected {
            SELECTED_BODY_BORDER
        } else {
            WINDOW_HAIRLINE
        };
        let body = div()
            .relative()
            .flex_1()
            .mt(u(th))
            .bg(color(WINDOW))
            .border_1()
            .border_color(color(border))
            .rounded_tr(u(WINDOW_RADIUS))
            .rounded_br(u(WINDOW_RADIUS))
            .rounded_bl(u(WINDOW_RADIUS))
            .overflow_hidden()
            .child(div().size_full().children(self.children))
            .child(shapes::scroll_fade(FadeEdge::Top, u(10.), color(WINDOW)))
            .child(shapes::scroll_fade(FadeEdge::Bottom, u(14.), color(WINDOW)));
        let controls = self.controls.then(|| {
            div()
                .absolute()
                .top_0()
                .right(u(6.))
                .h(u(th))
                .flex()
                .items_center()
                .gap(u(14.))
                .child(icon(Icon::Minus, u(13.), color(TEXT_HINT)))
                .child(icon(Icon::Maximize2, u(13.), color(TEXT_HINT)))
        });
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(body)
            // Tab last: its fill covers the body's top border under it.
            .child(div().absolute().top_0().left_0().child(tab))
            .children(controls)
    }
}

/// A folded item (parked or context): tab over a thin body sliver, chevron at the right.
/// `leading` is the dot or icon before the title.
pub fn folded(leading: AnyElement, title: &str, meta: &str) -> Div {
    let tab_h = 32.;
    let shape = canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let k = k(window);
            let style = TabStyle::unselected(k);
            shapes::paint_folded(
                window,
                bounds,
                bounds.size.width - px(26. * k),
                px(tab_h * k),
                px(6. * k),
                &style,
                color(WINDOW),
                color(WINDOW_HAIRLINE),
            );
        },
    );
    div()
        .relative()
        .w_full()
        .h(u(46.))
        .child(shape.absolute().size_full())
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(u(tab_h))
                .pl(u(17.))
                .pr(u(5.))
                .flex()
                .items_center()
                .gap(u(10.))
                .child(leading)
                .child(
                    text_w(13., TEXT, WEIGHT_SEMIBOLD).child(SharedString::from(title.to_string())),
                )
                .child(text(11., TEXT_HINT).child(SharedString::from(meta.to_string())))
                .child(div().flex_1())
                .child(icon(Icon::ChevronRight, u(14.), color(TEXT_HINT))),
        )
}

/// Stack of same-kind windows: offset folder tabs, each one step lower, front body below.
/// `tabs` are (left offset, width, label) in design px.
pub fn tab_stack(width: f32, tabs: &[(f32, f32, &str)], body_height: f32) -> Div {
    let (h, step) = (34., 38.);
    let n = tabs.len() as f32;
    let rects: Vec<(f32, f32)> = tabs.iter().map(|t| (t.0, t.1)).collect();
    let shape = canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let k = k(window);
            let un = TabStyle::unselected(k);
            let tabs: Vec<(Pixels, Pixels)> =
                rects.iter().map(|&(x, w)| (px(x * k), px(w * k))).collect();
            let front = (rects.len() as f32 - 1.) * step + h;
            shapes::paint_body(
                window,
                Bounds::new(
                    bounds.origin + point(px(0.), px(front * k)),
                    size(px(width * k), px(body_height * k)),
                ),
                gpui::Corners {
                    top_left: px(14. * k),
                    top_right: px(10. * k),
                    bottom_right: px(10. * k),
                    bottom_left: px(10. * k),
                },
                color(WINDOW),
                color(WINDOW_HAIRLINE),
                px(1.),
            );
            shapes::paint_tab_stack(
                window,
                bounds.origin,
                px(width * k),
                &tabs,
                px(h * k),
                px(step * k),
                px(10. * k),
                &[un],
                color(WINDOW),
                color(WINDOW_HAIRLINE),
            );
        },
    );
    let labels = tabs.iter().enumerate().map(|(i, &(x, w, l))| {
        div()
            .absolute()
            .left(u(x))
            .top(u(step * i as f32))
            .w(u(w * 0.8))
            .h(u(h))
            .pl(u(if i == 0 { 14. } else { 30. }))
            .flex()
            .items_center()
            .child(text_w(13., TEXT, WEIGHT_SEMIBOLD).child(SharedString::from(l.to_string())))
    });
    div()
        .relative()
        .w(u(width))
        .h(u((n - 1.) * step + h + body_height))
        .child(shape.absolute().size_full())
        .children(labels)
}

/// Section: label (and count) above a very subtle fill, no border. Fill the parent's width;
/// children go inside the fill.
pub fn section(label: &str, count: Option<u32>) -> Div {
    let mut head = div()
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(17.))
        .mb(u(16.))
        .px(u(6.))
        .child(text(13., TEXT_SECONDARY).child(SharedString::from(label.to_string())));
    if let Some(n) = count {
        head = head.child(text(12., TEXT_FAINT).child(SharedString::from(n.to_string())));
    }
    div().flex().flex_col().child(head)
}

/// The fill box of a section; put it as the last child of [`section`].
pub fn section_fill() -> Div {
    div()
        .flex_1()
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A))
        .p(u(14.))
}
