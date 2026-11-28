//! Folder-tab windows, folded items, tab stacks, sections.

use super::*;
use crate::icons::{Icon, icon};
use crate::shapes::{self, FadeEdge, TabGeom, TabStyle};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, px,
};
use std::rc::Rc;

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
    two_sided: bool,
    reader: bool,
    strong: bool,
    back: bool,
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
        two_sided: false,
        reader: false,
        strong: false,
        back: false,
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
    /// Slant on both sides (inner tabs of a stack).
    pub fn two_sided(mut self) -> Self {
        self.two_sided = true;
        self
    }
    /// The Reader view's big title tab (`TabGeom::reader`: tighter corner and shoulder).
    pub fn reader(mut self) -> Self {
        self.reader = true;
        self
    }
    /// Grey tab with the strong accent outline (the front tab of a Reader stack).
    pub fn strong(mut self, on: bool) -> Self {
        self.strong = on;
        self
    }
    /// A tab behind the front one in a Reader stack: a fainter outline.
    pub fn back(mut self, on: bool) -> Self {
        self.back = on;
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
        let (selected, plain, two_sided, reader, strong, back, h) = (
            self.selected,
            self.plain,
            self.two_sided,
            self.reader,
            self.strong,
            self.back,
            self.height,
        );
        let slant = TabGeom::for_height(px(h)).slant_width(px(h));
        let shape = canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, _| {
                let k = k(window);
                let mut style = tab_style(selected, k);
                if strong {
                    style.outline = Some(color(ACCENT_OUTLINE));
                    style.fill = color(TAB_FRONT);
                }
                if back {
                    style.outline = Some(color_a(ACCENT_OUTLINE_BACK_A));
                }
                if plain {
                    style = TabStyle {
                        fill: color(PILL),
                        outline: None,
                        outline_width: px(1.),
                    };
                }
                let mut g = if reader {
                    TabGeom::reader(bounds.size.height)
                } else {
                    TabGeom::for_height(bounds.size.height)
                };
                g.two_sided = two_sided;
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

/// What sits before a tab title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabLead {
    /// A status dot (nothing for `DotState::None`).
    Dot(DotState),
    /// A kind icon: diff, terminal output, PDF.
    Icon(Icon),
}

/// Tab label parts: lead, title, meta, in the sizes of the selected (main) or other windows.
fn tab_label(selected: bool, lead: TabLead, title: &str, meta: Option<&str>) -> Vec<AnyElement> {
    let tsize = if selected {
        TYPE_WINDOW_TITLE
    } else {
        TYPE_LABEL
    };
    tab_label_at(selected, tsize, lead, title, meta)
}

fn tab_label_at(
    selected: bool,
    tsize: f32,
    lead: TabLead,
    title: &str,
    meta: Option<&str>,
) -> Vec<AnyElement> {
    let mut v: Vec<AnyElement> = vec![];
    let hover = if selected { TEXT } else { TEXT_SECONDARY };
    match lead {
        TabLead::Dot(d) => {
            let d = if selected && d != DotState::None {
                DotState::OnAccent
            } else {
                d
            };
            if d != DotState::None {
                v.push(dot(d).into_any_element());
            }
        }
        TabLead::Icon(i) => v.push(
            icon(
                i,
                u(15.),
                color(if selected {
                    TAB_META_ON_ACCENT
                } else {
                    TEXT_HINT
                }),
            )
            .group_hover(TAB_GROUP, move |s| s.text_color(color(hover)))
            .into_any_element(),
        ),
    }
    v.push(
        text_w(tsize, TEXT, WEIGHT_SEMIBOLD)
            .child(SharedString::from(title.to_string()))
            .into_any_element(),
    );
    if let Some(m) = meta {
        v.push(
            text(
                if selected { TYPE_META } else { TYPE_TAB_META },
                if selected {
                    TAB_META_ON_ACCENT
                } else {
                    TEXT_HINT
                },
            )
            .group_hover(TAB_GROUP, move |s| s.text_color(color(hover)))
            .child(SharedString::from(m.to_string()))
            .into_any_element(),
        );
    }
    v
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Group name of a clickable tab: its meta text and kind icon brighten on hover.
pub const TAB_GROUP: &str = "clerse-tab";

/// `tab` with a click handler (pointer cursor, hover group), when it has one and an id scope.
fn clickable_tab(tab: Div, id: &Option<ElementId>, on: &Option<ClickHandler>) -> AnyElement {
    match (id, on) {
        (Some(_), Some(h)) => {
            let h = h.clone();
            tab.id("win-tab")
                .group(TAB_GROUP)
                .cursor_pointer()
                .on_click(move |e, w, cx| h(e, w, cx))
                .into_any_element()
        }
        _ => tab.into_any_element(),
    }
}

/// Window controls (`-` and the maximise glyph) on the right of the tab row.
fn controls(
    height: f32,
    selected: bool,
    id: &Option<ElementId>,
    min: &Option<ClickHandler>,
    max: &Option<ClickHandler>,
) -> Div {
    // Selected window: 14 px glyphs, centres 28 apart; other windows 11 px, 21 apart (canvas-1).
    let (isz, gap) = if selected { (14., 14.) } else { (11., 10.) };
    controls_sized(height, isz, gap, 2., id, min, max)
}

/// Window controls with `isz` px glyphs, `gap` apart, `right` px in from the right edge.
fn controls_sized(
    height: f32,
    isz: f32,
    gap: f32,
    right: f32,
    id: &Option<ElementId>,
    min: &Option<ClickHandler>,
    max: &Option<ClickHandler>,
) -> Div {
    let btn = |i: Icon, name: &'static str, h: &Option<ClickHandler>| -> AnyElement {
        let b = div().child(
            icon(i, u(isz), color(TEXT_HINT)).group_hover(name, |s| s.text_color(color(TEXT))),
        );
        match (id, h) {
            (Some(_), Some(h)) => {
                let h = h.clone();
                b.id(name)
                    .group(name)
                    .cursor_pointer()
                    .on_click(move |e, w, cx| h(e, w, cx))
                    .into_any_element()
            }
            _ => b.into_any_element(),
        }
    };
    div()
        .absolute()
        .top_0()
        .right(u(right))
        .h(u(height))
        .flex()
        .items_center()
        .gap(u(gap))
        .child(btn(Icon::Minus, "win-min", min))
        .child(btn(Icon::Maximize2, "win-max", max))
}

/// Thin scrollbar thumb for a scrolled body: `top` and `height` are fractions of the body.
fn scrollbar(top: f32, height: f32) -> Div {
    div()
        .absolute()
        .right(u(3.))
        .top(gpui::relative(top))
        .h(gpui::relative(height))
        .w(u(4.))
        .rounded_full()
        .bg(color(CHECKBOX_BORDER))
}

/// Window: tab on the top-left, body below with radius 0 / 14 / 14 / 14, a hairline border and
/// scroll fades at both ends. Fill the parent; children are the body content.
#[derive(IntoElement)]
pub struct WindowFrame {
    id: Option<ElementId>,
    selected: bool,
    lead: TabLead,
    title: SharedString,
    meta: Option<SharedString>,
    show_controls: bool,
    on_min: Option<ClickHandler>,
    on_max: Option<ClickHandler>,
    on_tab: Option<ClickHandler>,
    scroll: Option<(f32, f32)>,
    tab_pads: Option<(f32, f32, f32)>,
    big_controls: bool,
    children: Vec<AnyElement>,
}

pub fn window_frame(selected: bool, title: impl Into<SharedString>) -> WindowFrame {
    WindowFrame {
        id: None,
        selected,
        lead: TabLead::Dot(DotState::None),
        title: title.into(),
        meta: None,
        show_controls: true,
        on_min: None,
        on_max: None,
        on_tab: None,
        scroll: None,
        tab_pads: None,
        big_controls: false,
        children: vec![],
    }
}

impl WindowFrame {
    /// Scope for the control handlers; required for `on_minimize` / `on_maximize` to be attached.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    pub fn dot(mut self, d: DotState) -> Self {
        self.lead = TabLead::Dot(d);
        self
    }
    /// Kind icon before the title (diff, terminal, PDF) instead of a dot.
    pub fn icon(mut self, i: Icon) -> Self {
        self.lead = TabLead::Icon(i);
        self
    }
    pub fn meta(mut self, m: impl Into<SharedString>) -> Self {
        self.meta = Some(m.into());
        self
    }
    pub fn controls(mut self, c: bool) -> Self {
        self.show_controls = c;
        self
    }
    pub fn on_minimize(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_min = Some(Rc::new(f));
        self
    }
    pub fn on_maximize(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_max = Some(Rc::new(f));
        self
    }
    /// A click on the tab (double clicks too: see `ClickEvent::click_count`). Needs `id`.
    pub fn on_tab_click(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab = Some(Rc::new(f));
        self
    }
    /// Tab label padding: `left`, icon-to-title `gap`, and `extra` px added to the right side
    /// (the Reader's side windows line up with its folded items).
    pub fn tab_pads(mut self, left: f32, gap: f32, extra: f32) -> Self {
        self.tab_pads = Some((left, gap, extra));
        self
    }
    /// Larger, wider-spaced `-` / maximise glyphs (Reader side windows: 15 px, centres 27 apart).
    pub fn big_controls(mut self) -> Self {
        self.big_controls = true;
        self
    }
    /// Show a scrollbar thumb: `top` and `height` as fractions (0..1) of the body.
    pub fn scrolled(mut self, top: f32, height: f32) -> Self {
        self.scroll = Some((top, height));
        self
    }
}

impl ParentElement for WindowFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// Soft dark drop shadow under an open window (not a glow): darkens the canvas just below it.
pub fn window_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(WINDOW_SHADOW_A),
        offset: gpui::point(px(0.), px(8.)),
        blur_radius: px(20.),
        spread_radius: px(-2.),
    }]
}

fn window_body(selected: bool) -> Div {
    div()
        .relative()
        .shadow(window_shadow())
        .flex_1()
        .bg(color(WINDOW))
        .border_1()
        .border_color(color(if selected {
            SELECTED_BODY_BORDER
        } else {
            WINDOW_HAIRLINE
        }))
        .rounded_tr(u(WINDOW_RADIUS))
        .rounded_br(u(WINDOW_RADIUS))
        .rounded_bl(u(WINDOW_RADIUS))
        .overflow_hidden()
}

impl RenderOnce for WindowFrame {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (th, pad) = if self.selected {
            (TAB_SELECTED, 15.)
        } else {
            (TAB_WINDOW, 12.)
        };
        let mut tab = folder_tab(th, self.selected)
            .pad_left(pad)
            .gap(if self.selected { 9. } else { 7. });
        if let Some((l, g, extra)) = self.tab_pads {
            let slant = f32::from(TabGeom::for_height(px(th)).slant_width(px(th)));
            tab = tab.pad_left(l).gap(g).pad_right(slant + 0.62 * th + extra);
        }
        let tab = tab.children(tab_label(
            self.selected,
            self.lead,
            &self.title,
            self.meta.as_ref().map(|m| m.as_ref()),
        ));
        let body = window_body(self.selected)
            .mt(u(th))
            .child(div().size_full().children(self.children))
            .child(
                shapes::scroll_fade(FadeEdge::Top, u(10.), color(WINDOW))
                    .rounded_tr(u(WINDOW_RADIUS)),
            )
            .child(
                shapes::scroll_fade(FadeEdge::Bottom, u(14.), color(WINDOW))
                    .rounded_bl(u(WINDOW_RADIUS))
                    .rounded_br(u(WINDOW_RADIUS)),
            )
            .children(self.scroll.map(|(t, h)| scrollbar(t, h)));
        let big = self.big_controls;
        let ctl = self.show_controls.then(|| {
            if big {
                controls_sized(th, 15., 12., 3.5, &self.id, &self.on_min, &self.on_max)
            } else {
                controls(th, self.selected, &self.id, &self.on_min, &self.on_max)
            }
        });
        let content = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(body)
            // Tab last: its fill covers the body's top border under it.
            .child(clickable_tab(
                div().absolute().top_0().left_0().child(tab),
                &self.id,
                &self.on_tab,
            ))
            .children(ctl);
        match self.id {
            Some(id) => div().id(id).size_full().child(content).into_any_element(),
            None => content.into_any_element(),
        }
    }
}

/// Folded tabs hug their text 7 px tighter than window tabs (canvas-2 Ideas grid).
fn folded_pad_right(h: f32) -> f32 {
    f32::from(TabGeom::for_height(px(h)).slant_width(px(h))) + 0.62 * h - 7.
}

/// A folded item (parked or context): a tab that hugs its title and meta, over a thin body
/// sliver, chevron at the right. `lead` is the dot or icon before the title.
pub fn folded(lead: TabLead, title: &str, meta: &str) -> Div {
    folded_pad(lead, title, meta, 0.)
}

/// [`folded`] whose tab reaches `extra` px further right (Reader side columns).
pub fn folded_pad(lead: TabLead, title: &str, meta: &str, extra: f32) -> Div {
    let tab_h = 32.;
    div()
        .relative()
        .w_full()
        .h(u(46.))
        .child(
            // Body sliver, rounded 0 / 6 / 6 / 6; the tab's fill covers its top border.
            div()
                .absolute()
                .top(u(tab_h))
                .left_0()
                .right_0()
                .bottom_0()
                .bg(color(WINDOW))
                .border_1()
                .border_color(color(WINDOW_HAIRLINE))
                .rounded_tr(u(6.))
                .rounded_br(u(6.))
                .rounded_bl(u(6.)),
        )
        .child(
            div().absolute().top_0().left_0().child(
                folder_tab(tab_h, false)
                    .pad_right(folded_pad_right(tab_h) + extra)
                    .pad_left(if matches!(lead, TabLead::Icon(_)) {
                        19.
                    } else {
                        17.
                    })
                    .gap(if matches!(lead, TabLead::Icon(_)) {
                        7.
                    } else {
                        9.
                    })
                    .children(tab_label(false, lead, title, Some(meta))),
            ),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .right(u(3.))
                .h(u(tab_h))
                .flex()
                .items_center()
                // A folded window opens again: a plus (owner's preview), not a chevron.
                .child(icon(Icon::Plus, u(14.), color(TEXT_HINT))),
        )
}

/// One tab of a [`TabStack`].
pub struct StackTab {
    pub lead: TabLead,
    pub title: SharedString,
    pub meta: Option<SharedString>,
}

/// Stack of same-kind windows: folder tabs offset to the right and one step lower each; the last
/// tab is the front window, whose body (children) and controls show. Offsets come from here.
#[derive(IntoElement)]
pub struct TabStack {
    tabs: Vec<StackTab>,
    row: Option<(Vec<f32>, bool)>,
    on_tab: Option<TabHandler>,
    on_min: Option<ClickHandler>,
    on_max: Option<ClickHandler>,
    children: Vec<AnyElement>,
}

type TabHandler = Rc<dyn Fn(usize, &ClickEvent, &mut Window, &mut App)>;

pub fn tab_stack(tabs: Vec<StackTab>) -> TabStack {
    TabStack {
        tabs,
        row: None,
        on_tab: None,
        on_min: None,
        on_max: None,
        children: vec![],
    }
}

impl TabStack {
    /// A click on tab `i` (back to front, as given). Call inside an id scope.
    pub fn on_tab(
        mut self,
        f: impl Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab = Some(Rc::new(f));
        self
    }
    /// The front window's `-` and maximise controls (stepped form only).
    pub fn on_controls(
        mut self,
        min: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        max: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_min = Some(Rc::new(min));
        self.on_max = Some(Rc::new(max));
        self
    }
    /// Reader form (reading-2): every tab on one row, the FIRST tab is the front window and
    /// overlaps the next; `offsets` are each tab's left edge from the stack's left (design px).
    /// No stepped strips and no window controls. `strong`: the front tab gets the strong outline
    /// (the column's current stack; reading-2's diff stack).
    pub fn row(mut self, offsets: Vec<f32>, strong: bool) -> Self {
        self.row = Some((offsets, strong));
        self
    }
}

impl ParentElement for TabStack {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for TabStack {
    fn render(mut self, _: &mut Window, _: &mut App) -> impl IntoElement {
        if let Some((xs, strong)) = self.row.take() {
            return self.render_row(xs, strong).into_any_element();
        }
        let (h, step, x_step, r) = (TAB_STACK, STACK_STEP, 140., 10.);
        let n = self.tabs.len();
        let front = n.saturating_sub(1);
        let mut root = div().relative().size_full();
        for (i, t) in std::mem::take(&mut self.tabs).into_iter().enumerate() {
            let x = x_step * i as f32;
            let top = step * i as f32;
            // Stack tabs are main-size (canvas-2: 14 px titles, 13.5 px dot-to-title).
            let pad_right =
                f32::from(TabGeom::for_height(px(h)).slant_width(px(h))) + 0.62 * h + 8.;
            let mut tab = folder_tab(h, false)
                .pad_left(if i == 0 { 14. } else { 26. })
                .pad_right(pad_right)
                .gap(11.);
            if i > 0 {
                tab = tab.two_sided();
            }
            let tab = tab.children(tab_label_at(
                false,
                TYPE_BODY,
                t.lead,
                &t.title,
                t.meta.as_ref().map(|m| m.as_ref()),
            ));
            if i < front {
                // Strip down to where the next folder's body starts.
                root = root.child(
                    div()
                        .absolute()
                        .top(u(top + h))
                        .left_0()
                        .right_0()
                        .h(u(step + r))
                        .bg(color(WINDOW))
                        .border_1()
                        .border_color(color(WINDOW_HAIRLINE))
                        .rounded_tr(u(r))
                        .when(i > 0, |d| d.rounded_tl(u(r))),
                );
            } else {
                root = root.child(
                    window_body(false)
                        .absolute()
                        .top(u(top + h))
                        .left_0()
                        .right_0()
                        .rounded_tl(u(14.))
                        .child(
                            div()
                                .size_full()
                                .children(std::mem::take(&mut self.children)),
                        ),
                );
            }
            root = root.child(self.tab_at(i, div().absolute().top(u(top)).left(u(x)).child(tab)));
        }
        let id = (self.on_min.is_some() || self.on_max.is_some())
            .then(|| ElementId::from("stack-controls"));
        // The buttons' ids ("win-min", "win-max") live in the caller's id scope.
        root.child(controls(h, false, &id, &self.on_min, &self.on_max).top(u(step * front as f32)))
            .into_any_element()
    }
}

impl TabStack {
    fn render_row(mut self, xs: Vec<f32>, strong: bool) -> Div {
        let h = TAB_STACK;
        let pad_right = f32::from(TabGeom::for_height(px(h)).slant_width(px(h))) + 0.62 * h - 10.;
        let body = window_body(false)
            .absolute()
            .top(u(h))
            .left_0()
            .right_0()
            .bottom_0()
            .child(
                div()
                    .size_full()
                    .children(std::mem::take(&mut self.children)),
            );
        let mut root = div().relative().size_full().child(body);
        // Back to front: the rightmost tab first, so each tab's slant lies over its right neighbour.
        for (i, t) in std::mem::take(&mut self.tabs).into_iter().enumerate().rev() {
            let x = xs.get(i).copied().unwrap_or(0.);
            let tab = folder_tab(h, false)
                .strong(strong && i == 0)
                .back(i > 0)
                .pad_left(18.)
                .pad_right(pad_right)
                .gap(10.)
                .children(tab_label_at(
                    false,
                    TYPE_LABEL,
                    t.lead,
                    &t.title,
                    t.meta.as_ref().map(|m| m.as_ref()),
                ));
            root = root.child(self.tab_at(i, div().absolute().top_0().left(u(x)).child(tab)));
        }
        root
    }

    /// Tab `i`'s box, clickable when there is a handler.
    fn tab_at(&self, i: usize, tab: Div) -> AnyElement {
        match &self.on_tab {
            Some(h) => {
                let h = h.clone();
                tab.id(("stack-tab", i))
                    .group(TAB_GROUP)
                    .cursor_pointer()
                    .on_click(move |e, w, cx| h(i, e, w, cx))
                    .into_any_element()
            }
            None => tab.into_any_element(),
        }
    }
}

/// Section: label (and count) above a very subtle fill, no border. Fill the parent; its last
/// child should be [`section_fill`].
pub fn section(label: &str, count: Option<u32>) -> Div {
    let mut head = div()
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(17.))
        .mb(u(9.))
        .px(u(6.))
        .child(text(TYPE_LABEL, TEXT_SECONDARY).child(SharedString::from(label.to_string())));
    if let Some(n) = count {
        head = head.child(mono(TYPE_META, TEXT_FAINT).child(SharedString::from(n.to_string())));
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
