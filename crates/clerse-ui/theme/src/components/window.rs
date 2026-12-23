use super::window_head::{Acts, Buttons, Does, Head};
use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, MouseDownEvent,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

#[derive(Clone, Copy)]
pub(super) struct HeadLook {
    pub tab: f32,
    pub pad_left: f32,
    pub glyph: f32,
    pub gap: f32,
    right: f32,
    keep: f32,
    pub ink: u32,
    /// Padding and corner radius of each control's hover box, and the room under the controls (0:
    /// centred in the head).
    btn_pad: f32,
    btn_radius: f32,
    bottom: f32,
    hit: Option<f32>,
}

impl HeadLook {
    pub(super) fn of(selected: bool, tile: bool) -> Self {
        match (tile, selected) {
            (true, _) => HeadLook {
                tab: TILE_TAB,
                pad_left: 14.,
                glyph: 12.,
                gap: 12.,
                right: 8.,
                keep: 44.,
                ink: TEXT_HINT,
                btn_pad: 0.,
                btn_radius: 0.,
                bottom: 0.,
                hit: None,
            },
            (_, true) => HeadLook {
                tab: TAB_SELECTED,
                pad_left: 15.,
                glyph: 14.,
                gap: 14.,
                right: 2.,
                keep: 58.,
                ink: TEXT_HINT,
                btn_pad: 0.,
                btn_radius: 0.,
                bottom: 0.,
                hit: None,
            },
            _ => HeadLook {
                tab: TAB_WINDOW,
                pad_left: 12.,
                glyph: 11.,
                gap: 10.,
                right: 2.,
                keep: 44.,
                ink: TEXT_HINT,
                btn_pad: 0.,
                btn_radius: 0.,
                bottom: 0.,
                hit: None,
            },
        }
    }

    pub(super) fn thread(tile: bool) -> Self {
        let (tab, pad_left, gap, right, bottom, keep) = if tile {
            (TILE_TAB, 14., 12., 8., 4., 82.)
        } else {
            (TAB_SELECTED, 20., 14., 12., 11., 84.)
        };
        HeadLook {
            tab,
            pad_left,
            glyph: WIN_CTL_GLYPH,
            gap,
            right,
            keep,
            ink: TEXT_HINT,
            btn_pad: WIN_CTL_PAD,
            btn_radius: WIN_CTL_RADIUS,
            bottom,
            hit: None,
        }
    }

    pub(super) fn card() -> Self {
        HeadLook {
            tab: VIEW_CARD_TAB_H,
            pad_left: 9.,
            glyph: 14.,
            gap: 2.,
            right: 8.,
            keep: VIEW_CARD_KEEP,
            ink: TEXT_HINT,
            btn_pad: 0.,
            btn_radius: 0.,
            bottom: 0.,
            hit: Some(VIEW_CARD_BTN),
        }
    }

    pub(super) fn clay(mut self, on: bool) -> Self {
        if on {
            self.ink = CLAY_CONTROL;
        }
        self
    }
}

pub(super) const fn fold_expand_tips(view: bool, folded: bool) -> (&'static str, &'static str) {
    match (view, folded) {
        (true, _) => ("Minimise to its tab", "Expand"),
        (_, true) => ("Unfold", "Expand"),
        _ => ("Fold", "Expand"),
    }
}

pub(super) const fn close_tip(view: bool) -> &'static str {
    if view {
        "Close this View (u undoes)"
    } else {
        "Close this chat (u undoes)"
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct HeadButtons {
    pub fold: bool,
    pub folded: bool,
    pub arrows: bool,
    pub tips: (&'static str, &'static str),
}

/// `lead`: a chat's mode pill. `shown`: the `-` and the arrows.
pub(super) fn controls<F: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    lead: Option<AnyElement>,
    height: f32,
    look: HeadLook,
    id: &Option<ElementId>,
    min: Option<F>,
    max: Option<F>,
    shown: HeadButtons,
) -> Div {
    let HeadButtons {
        fold,
        folded,
        arrows,
        tips: (min_tip, max_tip),
    } = shown;
    let HeadLook {
        glyph: isz,
        gap,
        right,
        ink,
        bottom,
        hit,
        ..
    } = look;
    let btn = |i: Icon, name: &'static str, tip: &'static str, h: Option<F>| -> AnyElement {
        let size = if hit.is_some() && i == Icon::Minus {
            isz - 1.
        } else {
            isz
        };
        let b = ctl_box(look)
            .child(icon(i, u(size), color(ink)).group_hover(name, |s| s.text_color(color(TEXT))));
        match (id, h) {
            (Some(win), Some(h)) => {
                let sel = format!("{name}-{win}");
                b.id(name)
                    .debug_selector(move || sel.clone())
                    .group(name)
                    .cursor_pointer()
                    .tooltip(text_tip(tip))
                    .on_mouse_down(gpui::MouseButton::Left, keep_press)
                    .on_click(h)
                    .into_any_element()
            }
            _ => b.into_any_element(),
        }
    };
    div()
        .h(u(height))
        .pr(u(right))
        .flex()
        .justify_end()
        .when(bottom > 0., |d| d.items_end().pb(u(bottom)))
        .when(bottom == 0., |d| d.items_center())
        .gap(u(gap))
        .children(lead)
        .children(fold.then(|| {
            let i = if folded { Icon::Unfold } else { Icon::Minus };
            btn(i, "win-min", min_tip, min)
        }))
        .children(arrows.then(|| btn(Icon::Maximize2, "win-max", max_tip, max)))
}

pub(super) fn ctl_box(look: HeadLook) -> Div {
    if let Some(size) = look.hit {
        return div()
            .size(u(size))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(7.))
            .hover(|s| s.bg(color(VIEWS_WIN_BTN_HOVER_BG)));
    }
    let b = div().flex_none();
    if look.btn_pad == 0. {
        return b;
    }
    b.p(u(look.btn_pad))
        .rounded(u(look.btn_radius))
        .hover(|s| s.bg(color(WIN_CTL_HOVER)))
}

/// A window selects on a press, and a selected one draws its controls elsewhere: the release would
/// miss them.
pub(super) fn keep_press(_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// Fill the parent; children are the body content.
#[derive(IntoElement)]
pub struct WindowFrame {
    id: Option<ElementId>,
    selected: bool,
    lead: TabLead,
    title: SharedString,
    meta: Option<SharedString>,
    pill: Option<Pill>,
    time: Option<SharedString>,
    show_controls: bool,
    on_min: Option<ClickHandler>,
    on_max: Option<ClickHandler>,
    /// Close a chat (x) or delete a branch (bin).
    on_close: Option<(Icon, ClickHandler)>,
    side_chips: Vec<(SideChip, RingHandler)>,
    /// An arrow to the window this one belongs to (tooltip, click).
    on_owner: Option<(SharedString, ClickHandler)>,
    head_tips: Option<(&'static str, &'static str)>,
    mode_pill: Option<(ModePill, RingHandler)>,
    /// A View's chain, and whether it is linked.
    chain: Option<bool>,
    on_tab: Option<ClickHandler>,
    on_head_down: Option<DownHandler>,
    on_tab_down: Option<DownHandler>,
    on_title_dbl: Option<ClickHandler>,
    /// The message this branch forks (tooltip, click).
    on_from: Option<(SharedString, ClickHandler)>,
    /// What stands there once that message is gone (label, tooltip).
    cut_from: Option<(SharedString, SharedString)>,
    label_opacity: f32,
    title_field: Option<NameField>,
    tab_row: Option<TabRow>,
    scroll: Option<(f32, f32)>,
    floating_scroll_v: Option<AnyElement>,
    floating_scroll_h: Option<AnyElement>,
    viewer: bool,
    picked: bool,
    tile: bool,
    fill: Option<u32>,
    folded: bool,
    expanded: bool,
    /// A View card opened from the selected window.
    own: bool,
    /// It cannot be minimised.
    fixed: bool,
    /// A View card loose on the canvas: its chain and x only.
    loose: bool,
    /// A View card tiled inside a Views window: its chain and `-` only.
    tiled_view: bool,
    /// A window of a chat that is not the selected one.
    clay: bool,
    /// It waits for the user, also without a waiting pill on its tab.
    waiting: bool,
    /// 0..1, after a jump to it.
    lit: f32,
    /// 0..1, while the body comes in.
    body_in: f32,
    children: Vec<AnyElement>,
}

pub fn window_frame(selected: bool, title: impl Into<SharedString>) -> WindowFrame {
    WindowFrame {
        id: None,
        selected,
        lead: TabLead::Dot(DotState::None),
        title: title.into(),
        meta: None,
        pill: None,
        time: None,
        show_controls: true,
        on_min: None,
        on_max: None,
        on_close: None,
        side_chips: vec![],
        on_owner: None,
        head_tips: None,
        mode_pill: None,
        chain: None,
        on_tab: None,
        on_head_down: None,
        on_tab_down: None,
        on_title_dbl: None,
        on_from: None,
        cut_from: None,
        label_opacity: 1.,
        title_field: None,
        tab_row: None,
        scroll: None,
        floating_scroll_v: None,
        floating_scroll_h: None,
        viewer: false,
        picked: false,
        tile: false,
        fill: None,
        folded: false,
        expanded: false,
        fixed: false,
        own: false,
        loose: false,
        tiled_view: false,
        clay: false,
        waiting: false,
        lit: 0.,
        body_in: 1.,
        children: vec![],
    }
}

impl WindowFrame {
    pub fn waiting(mut self, on: bool) -> Self {
        self.waiting = on;
        self
    }
    pub fn clay(mut self, on: bool) -> Self {
        self.clay = on;
        self
    }
    /// A View card loose on the canvas: its chain and x only.
    pub fn loose(mut self, on: bool) -> Self {
        self.loose = on;
        self
    }

    /// A View card tiled inside a Views window: its chain and `-` only.
    pub fn tiled_view(mut self, on: bool) -> Self {
        self.tiled_view = on;
        self
    }
    pub fn viewer(mut self) -> Self {
        self.viewer = true;
        self
    }
    /// The View clicked last.
    pub fn picked(mut self, on: bool) -> Self {
        self.picked = on;
        self
    }
    pub fn tile(mut self, on: bool) -> Self {
        self.tile = on;
        self
    }
    pub fn fill(mut self, c: u32) -> Self {
        self.fill = Some(c);
        self
    }
    pub fn folded(mut self, on: bool) -> Self {
        self.folded = on;
        self
    }
    pub fn expanded(mut self, on: bool) -> Self {
        self.expanded = on;
        self
    }
    /// A View card opened from the selected window.
    pub fn own(mut self, on: bool) -> Self {
        self.own = on;
        self
    }
    /// It cannot be minimised.
    pub fn fixed(mut self, on: bool) -> Self {
        self.fixed = on;
        self
    }
    /// A View's chain before the close x, lit while `linked`.
    pub fn chain(mut self, linked: bool) -> Self {
        self.chain = Some(linked);
        self
    }
    /// The scope of the control handlers: without it none is attached.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    pub fn icon(mut self, i: Icon) -> Self {
        self.lead = TabLead::Icon(i);
        self
    }
    pub fn meta(mut self, m: impl Into<SharedString>) -> Self {
        self.meta = Some(m.into());
        self
    }
    pub fn pill(mut self, p: Pill) -> Self {
        self.pill = Some(p);
        self
    }
    /// A running turn's time so far.
    pub fn time(mut self, t: impl Into<SharedString>) -> Self {
        self.time = Some(t.into());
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
    /// Needs `id`.
    pub fn mode_pill(
        mut self,
        pill: ModePill,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.mode_pill = Some((pill, Rc::new(on_click)));
        self
    }
    /// Needs `id`.
    pub fn side_chips(mut self, chips: Vec<(SideChip, RingHandler)>) -> Self {
        self.side_chips = chips;
        self
    }
    /// A click shows the window this one belongs to. Needs `id`.
    pub fn on_owner(
        mut self,
        tip: impl Into<SharedString>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_owner = Some((tip.into(), Rc::new(f)));
        self
    }
    pub fn head_tips(mut self, dash: &'static str, close: &'static str) -> Self {
        self.head_tips = Some((dash, close));
        self
    }
    /// A third control, `i`: x closes a chat, a bin deletes a branch. Needs `id`.
    pub fn on_close(
        mut self,
        i: Icon,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some((i, Rc::new(f)));
        self
    }
    /// Double clicks too: see `ClickEvent::click_count`. Needs `id`.
    pub fn on_tab_click(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab = Some(Rc::new(f));
        self
    }
    /// On the title's text alone; not passed on to `on_tab_click`. Needs `id`.
    pub fn on_title_double_click(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_title_dbl = Some(Rc::new(f));
        self
    }
    /// A click goes to the message this branch forks. Needs `id`.
    pub fn branch_point(
        mut self,
        tip: impl Into<SharedString>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_from = Some((tip.into(), Rc::new(f)));
        self
    }
    /// In the place of [`WindowFrame::branch_point`] when the message is gone. Needs `id`.
    pub fn cut_from(
        mut self,
        label: impl Into<SharedString>,
        tip: impl Into<SharedString>,
    ) -> Self {
        self.cut_from = Some((label.into(), tip.into()));
        self
    }
    /// Of [`WindowFrame::branch_point`] or [`WindowFrame::cut_from`], while one takes the other's
    /// place.
    pub fn label_opacity(mut self, o: f32) -> Self {
        self.label_opacity = o;
        self
    }
    /// `field` in place of all the tab shows.
    pub fn title_field(mut self, field: NameField) -> Self {
        self.title_field = Some(field);
        self
    }
    /// `row` instead of the folder tab. It takes every press on the head's free part itself
    /// ([`TabRowHit::Hold`]): [`WindowFrame::on_head_down`] is not used.
    pub fn tab_row(mut self, row: TabRow) -> Self {
        self.tab_row = Some(row);
        self
    }
    /// A left press on the head: the tab and the free space after it, not the controls or the title
    /// field. Needs `id`.
    pub fn on_head_down(
        mut self,
        f: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_head_down = Some(Rc::new(f));
        self
    }
    /// Takes a left press on the tab instead of [`WindowFrame::on_head_down`], which it needs.
    pub fn on_tab_down(
        mut self,
        f: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab_down = Some(Rc::new(f));
        self
    }
    /// `top` and `height`: fractions (0..1) of the track.
    pub fn scrolled(mut self, top: f32, height: f32) -> Self {
        self.scroll = Some((top, height));
        self
    }
    /// A [`FloatingScrollbar`], or an element over the whole window that puts the pills of both
    /// edges there.
    pub fn floating_scroll_v(mut self, bar: impl IntoElement) -> Self {
        self.floating_scroll_v = Some(bar.into_any_element());
        self
    }
    pub fn body_in(mut self, strength: f32) -> Self {
        self.body_in = strength;
        self
    }
    /// `strength`: 0..1, after a jump to it.
    pub fn lit(mut self, strength: f32) -> Self {
        self.lit = strength;
        self
    }

    pub fn floating_scroll_h(mut self, bar: impl IntoElement) -> Self {
        self.floating_scroll_h = Some(bar.into_any_element());
        self
    }
}

impl ParentElement for WindowFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

pub fn window_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(WINDOW_SHADOW_A),
        offset: gpui::point(px(0.), px(8.)),
        blur_radius: px(20.),
        spread_radius: px(-2.),
    }]
}

/// `k`: the canvas zoom. [`window_shadow`] is for chrome that does not zoom.
pub fn body_shadow(k: f32) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(WINDOW_SHADOW_A),
        offset: gpui::point(px(0.), px(BODY_SHADOW_Y * k)),
        blur_radius: px(BODY_SHADOW_BLUR * k),
        spread_radius: px(0.),
    }]
}

fn fold_shadow(k: f32) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(FOLD_SHADOW_A),
        offset: gpui::point(px(0.), px(FOLD_SHADOW_Y * k)),
        blur_radius: px(FOLD_SHADOW_BLUR * k),
        spread_radius: px(0.),
    }]
}

pub fn expanded_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(EXPANDED_SHADOW_A),
        offset: gpui::point(px(0.), px(18.)),
        blur_radius: px(60.),
        spread_radius: px(0.),
    }]
}

/// Lay it over the list, at the list's top. `fill`: the body's colour.
pub fn list_fade(fill: u32) -> Div {
    let c = color(fill);
    let height = LIST_BAND + LIST_FADE;
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(u(height))
        .bg(gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(c, LIST_BAND / height),
            gpui::linear_color_stop(c.alpha(0.), 1.),
        ))
}

/// `k`: design px per px. The border is in design px too, so it thins with the zoom.
pub(super) fn window_body(fill: u32, k: f32) -> Div {
    let mut d = div();
    d.style().border_widths = gpui::EdgesRefinement {
        top: Some(u(WINDOW_BORDER).into()),
        right: Some(u(WINDOW_BORDER).into()),
        bottom: Some(u(WINDOW_BORDER).into()),
        left: Some(u(WINDOW_BORDER).into()),
    };
    d.relative()
        .shadow(body_shadow(k))
        .flex_1()
        .bg(color(fill))
        .border_color(color(WINDOW_HAIRLINE))
        .rounded_tr(u(WINDOW_RADIUS))
        .rounded_br(u(WINDOW_RADIUS))
        .rounded_bl(u(WINDOW_RADIUS))
        .overflow_hidden()
}

impl RenderOnce for WindowFrame {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let k = f32::from(window.rem_size()) / 16.;
        let full_tab = self.tile || self.expanded;
        let card = self.viewer;
        let look = if card {
            HeadLook::card()
        } else {
            HeadLook::thread(full_tab).clay(self.clay)
        };
        let th = look.tab;
        let waiting = self.waiting || self.pill == Some(Pill::Waiting);
        let fill = (self.fill).unwrap_or(if card { VIEWER_SURFACE } else { WINDOW });
        let body = window_body(fill, k)
            .when(self.clay && !card, |d| d.border_color(color(CLAY_HAIRLINE)))
            .when(self.body_in < 1., |d| d.opacity(self.body_in))
            .when(self.folded, |d| {
                d.shadow(fold_shadow(k))
                    .rounded_tr(u(FOLD_RADIUS))
                    .rounded_br(u(FOLD_RADIUS))
                    .rounded_bl(u(FOLD_RADIUS))
            })
            .mt(u(th))
            .child(
                div()
                    .size_full()
                    .children(std::mem::take(&mut self.children)),
            );
        let body = if waiting {
            waiting_frame(body)
        } else {
            body.into_any_element()
        };
        let named = self.show_controls && self.id.is_some();
        let pill = (self.mode_pill.as_ref().filter(|_| named)).map(|m| m.0.clone());
        let chips: Vec<_> = (std::mem::take(&mut self.side_chips).into_iter())
            .filter(|_| named)
            .collect();
        let pill_w = pill
            .as_ref()
            .map_or(0., |p| mode_pill_width(&p.label) + look.gap)
            + (chips.iter())
                .map(|(c, _)| side_chip_width(&c.text) + look.gap)
                .sum::<f32>();
        let has_owner = self.on_owner.is_some() && named;
        let has_link = self.chain.is_some() && self.id.is_some();
        let view = self.loose || self.tiled_view;
        let fold = !self.expanded && !self.fixed && !self.loose;
        let arrows = !self.loose && !self.tiled_view;
        let close = self
            .on_close
            .as_ref()
            .filter(|_| self.id.is_some() && !self.tiled_view && !self.expanded)
            .map(|c| c.0);
        let acts = Acts::of(
            &self.id,
            Does {
                tab: self.on_tab.take(),
                tab_down: self.on_tab_down.take(),
                head_down: self.on_head_down.take(),
                title_dbl: self.on_title_dbl.take(),
                from: self.on_from.as_ref().map(|f| f.1.clone()),
                min: self.on_min.take(),
                max: self.on_max.take(),
                close: self.on_close.as_ref().map(|c| c.1.clone()),
                owner: self.on_owner.as_ref().map(|o| o.1.clone()),
                mode: self.mode_pill.as_ref().map(|m| m.1.clone()),
                chips: chips.iter().map(|c| c.1.clone()).collect(),
            },
            window,
        );
        let ctl = self.show_controls.then(|| {
            let buttons = Buttons {
                id: self.id.clone(),
                card,
                full: full_tab,
                clay: self.clay,
                chips: chips.iter().map(|c| c.0.clone()).collect(),
                pill,
                owner: (self.on_owner.take().filter(|_| named)).map(|o| o.0),
                chain: self.chain.filter(|_| self.id.is_some()),
                tiled_view: self.tiled_view,
                close,
                close_says: (self.head_tips).map_or(close_tip(view), |t| t.1),
                shown: HeadButtons {
                    fold,
                    folded: self.folded,
                    arrows,
                    tips: match (self.head_tips, fold_expand_tips(view, self.folded)) {
                        (Some((dash, _)), (_, max)) => (dash, max),
                        (None, tips) => tips,
                    },
                },
                acts: acts.clone(),
            };
            (div().absolute().top_0().left_0().right_0()).child(buttons.kept())
        });
        let controls_keep = if !self.show_controls {
            0.
        } else if card {
            look.keep
        } else {
            look.keep
                + pill_w
                + if close.is_some() { WIN_CLOSE_SLOT } else { 0. }
                + if has_link { WIN_CLOSE_SLOT } else { 0. }
        };
        let head = if let Some(row) = self.tab_row.take() {
            let shown = [fold, arrows, close.is_some(), has_link, has_owner];
            let n = shown.iter().filter(|&&b| b && self.show_controls).count() as f32;
            let keep = look.right + n * (look.glyph + 2. * look.btn_pad + look.gap) - look.gap;
            tab_slot(
                row.into_any_element(),
                keep.max(0.) + pill_w + super::tab_row::ROW_CLEAR,
                true,
            )
            .into_any_element()
        } else {
            let folder = Head {
                id: self.id.clone(),
                selected: self.selected,
                card,
                full: full_tab,
                picked: self.picked,
                own: self.own,
                clay: self.clay,
                waiting,
                lead: self.lead,
                title: self.title,
                meta: self.meta,
                pill: self.pill,
                time: self.time,
                from: self.on_from.map(|f| f.0),
                cut_from: self.cut_from,
                label_opacity: self.label_opacity,
                acts,
            };
            div()
                .absolute()
                .top_0()
                .left_0()
                .right(u(controls_keep))
                .when(card, |d| d.min_w(u(VIEW_CARD_TAB_MIN)))
                .child(folder.kept(self.title_field))
                .into_any_element()
        };
        let scroll_v = self.floating_scroll_v.or_else(|| {
            self.scroll.map(|(t, h)| {
                let id = ElementId::Name(
                    format!("cwsb-v-{}", self.id.clone().unwrap_or("win".into())).into(),
                );
                let opacity = scroll_pill_opacity(&id, (t, h), window, cx);
                floating_scrollbar_frac(id, ScrollAxis::Vertical, t, h)
                    .opacity(opacity)
                    .into_any_element()
            })
        });
        let content = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .children(flash_layers(self.lit, card, th))
            .child(head)
            .child(body)
            .children(ctl)
            .children(scroll_v)
            .children(self.floating_scroll_h);
        let content = if self.expanded {
            content.bg(color(CANVAS)).shadow(expanded_shadow())
        } else {
            content
        };
        match self.id {
            Some(id) => div().id(id).size_full().child(content).into_any_element(),
            None => content.into_any_element(),
        }
    }
}

const CARD_FLASH_RADIUS: f32 = 7.;
const BODY_RING: f32 = 5.;

fn flash_layers(strength: f32, card: bool, tab: f32) -> Vec<Div> {
    if strength <= 0. {
        return vec![];
    }
    let around = |by: f32| {
        div()
            .absolute()
            .top(u(-by))
            .bottom(u(-by))
            .left(u(-by))
            .right(u(-by))
    };
    if card {
        return vec![
            around(0.)
                .rounded(u(CARD_FLASH_RADIUS))
                .bg(color_a(FLASH_CARD).opacity(strength)),
            ring(0., 8., CARD_FLASH_RADIUS)
                .border_color(color_a(FLASH_CARD_RING).opacity(strength)),
            ring(0., 2., CARD_FLASH_RADIUS).border_color(color(FLASH_CARD_LINE).opacity(strength)),
        ];
    }
    vec![
        ring(0., 6., 6.).border_color(color_a(FLASH_RING).opacity(strength)),
        around(0.)
            .rounded(u(6.))
            .bg(color_a(FLASH_FILL).opacity(strength)),
        ring(0., BODY_RING, WINDOW_RADIUS)
            .top(u(tab - BODY_RING))
            .rounded_tl(u(0.))
            .border_color(color_a(FLASH_BODY_RING).opacity(strength)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_buttons_carry_the_pages_titles() {
        assert_eq!(fold_expand_tips(false, false), ("Fold", "Expand"));
        assert_eq!(fold_expand_tips(false, true).0, "Unfold");
        assert_eq!(fold_expand_tips(true, false).0, "Minimise to its tab");
        assert_eq!(close_tip(false), "Close this chat (u undoes)");
        assert_eq!(close_tip(true), "Close this View (u undoes)");
    }

    #[test]
    fn a_lit_branch_has_a_ring_around_its_body() {
        use gpui::{AbsoluteLength, Styled};
        let mut layers = flash_layers(1., false, 42.);
        assert_eq!(layers.len(), 3);
        let s = layers[2].style().clone();
        assert_eq!(
            (s.inset.top, s.inset.left),
            (Some(u(37.).into()), Some(u(-5.).into()))
        );
        assert_eq!(s.border_widths.bottom, Some(AbsoluteLength::Rems(u(5.))));
        assert_eq!(s.corner_radii.top_left, Some(u(0.).into()));
        assert_eq!(s.corner_radii.top_right, Some(u(17.).into()));
        assert_eq!(s.border_color, Some(color_a(FLASH_BODY_RING)));
        assert!(flash_layers(0., false, 42.).is_empty());
    }

    #[test]
    fn a_lit_card_has_a_line_and_a_ring_round_it() {
        use gpui::{AbsoluteLength, Styled};
        let mut layers = flash_layers(1., true, 28.);
        let round: Vec<_> = (layers.iter_mut().skip(1))
            .map(|l| {
                let s = l.style();
                (s.inset.left, s.border_widths.left, s.border_color)
            })
            .collect();
        let at = |w: f32, c| {
            (
                Some(u(-w).into()),
                Some(AbsoluteLength::Rems(u(w))),
                Some(c),
            )
        };
        assert_eq!(
            round,
            [
                at(8., color_a(FLASH_CARD_RING)),
                at(2., color(FLASH_CARD_LINE))
            ]
        );
    }

    #[test]
    fn window_body_geometry_zooms_like_the_artifact() {
        use gpui::{AbsoluteLength, Styled};
        let mut body = window_body(WINDOW, 0.6);
        let w = body.style().border_widths.clone();
        for side in [w.top, w.right, w.bottom, w.left] {
            assert_eq!(
                side,
                Some(AbsoluteLength::Rems(u(2.))),
                "border in design px"
            );
        }
        assert_eq!(WINDOW_RADIUS, 12.);
        let s = &body_shadow(0.6)[0];
        let near = |a: gpui::Pixels, b: f32| (f32::from(a) - b).abs() < 1e-4;
        assert!(near(s.offset.y, 6.) && near(s.blur_radius, 16.8) && near(s.spread_radius, 0.));
        assert_eq!(s.color, color_a(WINDOW_SHADOW_A));
    }
}
