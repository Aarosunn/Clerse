//! Windows: the folder-tab window frame, its controls and scrollbar.

use super::name_field::NAME_FIELD_PAD;
use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use std::rc::Rc;

/// How a window's head is drawn: its tab's height and its controls.
#[derive(Clone, Copy)]
pub(super) struct HeadLook {
    tab: f32,
    pad_left: f32,
    /// Size of a control's glyph, the room between two, and from the last to the window's edge.
    glyph: f32,
    gap: f32,
    right: f32,
    /// What the two usual glyphs take of the head, with a little air.
    keep: f32,
    /// The controls' colour.
    ink: u32,
    /// Padding and corner radius of each control's hover box (0: a bare glyph), and the room
    /// under the controls to the head's bottom (0: centred in the head).
    btn_pad: f32,
    btn_radius: f32,
    bottom: f32,
    /// Each control sits in a hover box of this size (a View card's buttons).
    hit: Option<f32>,
}

impl HeadLook {
    /// Selected window: 14 px glyphs, centres 28 apart; other windows 11 px, 21 apart (canvas-1).
    /// A tile's head is the same selected or not (UX page `.insec .cwin-ctl`).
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

    /// A chat's or branch's head (UX page `.play .ctab`, `.cwin-ctl`): a 50 px tab selected or
    /// not, title 20 px in, 11 px gaps; 13 px glyphs in 4 px hover boxes, 14 apart, 12 px from
    /// the right edge and 11 px above the body. Tiled (`.insec`): the 26 px tab, controls 12
    /// apart, 8 px in and 4 px up. The tile's tab ends 20 px before them (`.cwin-head` gap 12,
    /// `.cwin-ctl` padding 8).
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

    /// A View card's head (UX `.tview .vhead`): 26 px buttons, 2 px apart, 8 px from the edge.
    fn card() -> Self {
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

    /// The controls of a chat that is not the selected one are clay (see `CLAY_INK`).
    fn clay(mut self, on: bool) -> Self {
        if on {
            self.ink = CLAY_CONTROL;
        }
        self
    }
}

/// The tooltips of a window head's fold and expand buttons: a chat or branch folds ("Fold",
/// `#win-min`, `.bw-fold`; folded "Unfold") and a View card minimises to its tab (`.tv-min`).
pub(super) const fn fold_expand_tips(view: bool, folded: bool) -> (&'static str, &'static str) {
    match (view, folded) {
        (true, _) => ("Minimise to its tab", "Expand"),
        (_, true) => ("Unfold", "Expand"),
        _ => ("Fold", "Expand"),
    }
}

/// The close control's tooltip: x closes a chat (`.ccls`) or a View (`.tv-x`).
pub(super) const fn close_tip(view: bool) -> &'static str {
    if view {
        "Close this View (u undoes)"
    } else {
        "Close this chat (u undoes)"
    }
}

/// Which of a head's two buttons are drawn and what each says on hover.
#[derive(Clone, Copy)]
pub(super) struct HeadButtons {
    pub fold: bool,
    /// It is folded: a square stands in the dash's place.
    pub folded: bool,
    pub arrows: bool,
    pub tips: (&'static str, &'static str),
}

/// Window controls (`-` and the maximise glyph) on the right of the tab row, after `lead` (a
/// chat's mode pill, artifact `.cwin-ctl`). `shown`: the `-` and the arrows; an expanded window
/// does not fold (artifact `.cwin.maxed #win-min`), a loose View card has neither (UX `.vcard`).
pub(super) fn controls(
    lead: Option<AnyElement>,
    height: f32,
    look: HeadLook,
    id: &Option<ElementId>,
    min: &Option<ClickHandler>,
    max: &Option<ClickHandler>,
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
    let btn =
        |i: Icon, name: &'static str, tip: &'static str, h: &Option<ClickHandler>| -> AnyElement {
            // A card's dash is a pixel smaller than its other glyphs (`.tv-min svg`).
            let size = if hit.is_some() && i == Icon::Minus {
                isz - 1.
            } else {
                isz
            };
            let b = ctl_box(look).child(
                icon(i, u(size), color(ink)).group_hover(name, |s| s.text_color(color(TEXT))),
            );
            match (id, h) {
                (Some(win), Some(h)) => {
                    let h = h.clone();
                    let sel = format!("{name}-{win}");
                    b.id(name)
                        .debug_selector(move || sel.clone())
                        .group(name)
                        .cursor_pointer()
                        .tooltip(text_tip(tip))
                        .on_mouse_down(gpui::MouseButton::Left, keep_press)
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

/// One control's box: a View card button's rounded hover box (`hit`), a chat's padded rounded
/// box that fills on hover (UX page `.cwin-ctl button { padding: 4px; border-radius: 5px }`,
/// `look.btn_pad`), or the bare glyph.
fn ctl_box(look: HeadLook) -> Div {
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

/// A tab control keeps its press: the window under it would select on it, and a selected tab
/// draws its controls bigger and elsewhere, so the release would miss and the first click do
/// nothing (Verify A, B). The control acts on its click without selecting the window.
fn keep_press(_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// Window: tab on the top-left, body below with radius 0 / 12 / 12 / 12, a 2 px border and a
/// 14 px scroll fade at both ends (messages fade out under the top one). Fill the parent; children are the body content.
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
    /// A third control after maximise: close a chat (x) or delete a branch (bin).
    on_close: Option<(Icon, ClickHandler)>,
    /// The chips before the mode pill, for the window's agents and shells.
    side_chips: Vec<(SideChip, RingHandler)>,
    /// An arrow before the other controls, to the window this one belongs to (tooltip, click).
    on_owner: Option<(SharedString, ClickHandler)>,
    /// What the dash and the x say, when it is not what a chat's or a card's say.
    head_tips: Option<(&'static str, &'static str)>,
    /// A chat's permission-mode pill before the glyphs, and what its click does.
    mode_pill: Option<(ModePill, RingHandler)>,
    /// A View's chain: lit when linked; click toggles, hover previews.
    chain: Option<bool>,
    on_tab: Option<ClickHandler>,
    on_head_down: Option<DownHandler>,
    on_tab_down: Option<DownHandler>,
    on_title_dbl: Option<ClickHandler>,
    /// A branch's chip in its tab: the message it forks (tooltip text, click).
    on_from: Option<(SharedString, ClickHandler)>,
    /// What stands there once that message is gone (label, tooltip text).
    cut_from: Option<(SharedString, SharedString)>,
    label_opacity: f32,
    title_field: Option<NameField>,
    /// A row of tabs in place of the folder tab.
    tab_row: Option<TabRow>,
    scroll: Option<(f32, f32)>,
    floating_scroll_v: Option<AnyElement>,
    floating_scroll_h: Option<AnyElement>,
    viewer: bool,
    picked: bool,
    tile: bool,
    small_title: bool,
    /// The body's fill, when it is not a chat's.
    fill: Option<u32>,
    /// Folded to its head and a strip of its body.
    folded: bool,
    /// In full screen: no fold control, the canvas colour behind the head row, a deep shadow.
    expanded: bool,
    /// A View card opened from the window that is selected: a quiet brick head.
    own: bool,
    /// Nothing to minimise it to: no `-`.
    fixed: bool,
    /// A loose View card: its chain and x only.
    loose: bool,
    /// A View card tiled inside a Views window: its chain and minimise (`-`) only.
    tiled_view: bool,
    /// A window of a chat that is not the selected one (see `CLAY_INK`).
    clay: bool,
    /// Waits for the user without a pill on its tab (a tile's): the frame still lights.
    waiting: bool,
    /// How strongly it is lit after a jump to it (0: not).
    lit: f32,
    /// How strongly its body shows while that comes in.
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
        small_title: false,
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
    /// The window waits for the user (lights its frame) even with no waiting pill on its tab.
    pub fn waiting(mut self, on: bool) -> Self {
        self.waiting = on;
        self
    }
    /// Recoloured to clay: the window belongs to a chat that is not the selected one.
    pub fn clay(mut self, on: bool) -> Self {
        self.clay = on;
        self
    }
    /// A View card loose on the canvas (UX `.vcard`): no minimise and no maximise, only its
    /// chain and x.
    pub fn loose(mut self, on: bool) -> Self {
        self.loose = on;
        self
    }

    /// A View card tiled inside a Views window (UX `.insec`): chain and minimise only (no expand
    /// icon or close x; double-click on the head still fills the Views window).
    pub fn tiled_view(mut self, on: bool) -> Self {
        self.tiled_view = on;
        self
    }
    /// The View look: grey header tab, strip-grey frame fill, code-dark content.
    pub fn viewer(mut self) -> Self {
        self.viewer = true;
        self
    }
    /// The selected View (the one clicked last): its tab a step lighter.
    pub fn picked(mut self, on: bool) -> Self {
        self.picked = on;
        self
    }
    /// A window tiled in a section: a low tab stretched up to the controls.
    pub fn tile(mut self, on: bool) -> Self {
        self.tile = on;
        self
    }
    /// The title in a tile's size on the high tab.
    pub fn small_title(mut self, on: bool) -> Self {
        self.small_title = on;
        self
    }
    /// The body's fill instead of a chat's [`WINDOW`] (a token colour).
    pub fn fill(mut self, c: u32) -> Self {
        self.fill = Some(c);
        self
    }
    /// Folded to its head and a strip of its body (UX page `.cwin.min`); its dash is a square.
    pub fn folded(mut self, on: bool) -> Self {
        self.folded = on;
        self
    }
    /// A chat window in full screen (artifact `.cwin.maxed`, index.html 416-417): its fold
    /// control goes away, the canvas colour fills behind its head row so nothing shows through
    /// beside the tab, and it casts a deep shadow over what it covers.
    pub fn expanded(mut self, on: bool) -> Self {
        self.expanded = on;
        self
    }
    /// A View card opened from the window that is selected now (UX `.tview.own`).
    pub fn own(mut self, on: bool) -> Self {
        self.own = on;
        self
    }
    /// It cannot be minimised (the empty project's "New chat"): no `-`.
    pub fn fixed(mut self, on: bool) -> Self {
        self.fixed = on;
        self
    }
    /// A View's chain before the close x, lit while `linked`. It lights under the pointer and
    /// does nothing else: linking from it is off.
    pub fn chain(mut self, linked: bool) -> Self {
        self.chain = Some(linked);
        self
    }
    /// Scope for the control handlers; required for `on_minimize` / `on_maximize` to be attached.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    /// Kind icon before the title (diff, terminal, PDF); chats have none.
    pub fn icon(mut self, i: Icon) -> Self {
        self.lead = TabLead::Icon(i);
        self
    }
    pub fn meta(mut self, m: impl Into<SharedString>) -> Self {
        self.meta = Some(m.into());
        self
    }
    /// Draw the meta word as a status pill (a chat that is live, waiting, failed or stopped).
    pub fn pill(mut self, p: Pill) -> Self {
        self.pill = Some(p);
        self
    }
    /// A running turn's time so far ("12s"), drawn after the status.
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
    /// The permission-mode pill before the controls (a chat's or branch's window). Needs `id`.
    pub fn mode_pill(
        mut self,
        pill: ModePill,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.mode_pill = Some((pill, Rc::new(on_click)));
        self
    }
    /// Chips before the mode pill (as wide as their words: they are never cut). Needs `id`.
    pub fn side_chips(mut self, chips: Vec<(SideChip, RingHandler)>) -> Self {
        self.side_chips = chips;
        self
    }
    /// An arrow before the other controls: a click shows the window this one belongs to. Needs
    /// `id`.
    pub fn on_owner(
        mut self,
        tip: impl Into<SharedString>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_owner = Some((tip.into(), Rc::new(f)));
        self
    }
    /// The tooltips of the dash and of the close control.
    pub fn head_tips(mut self, dash: &'static str, close: &'static str) -> Self {
        self.head_tips = Some((dash, close));
        self
    }
    /// A third control, `i` (x = close a chat, bin = delete a branch). Needs `id`.
    pub fn on_close(
        mut self,
        i: Icon,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some((i, Rc::new(f)));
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
    /// A double click on the title text (not the rest of the tab; it is not passed on to
    /// `on_tab_click`). Needs `id`.
    pub fn on_title_double_click(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_title_dbl = Some(Rc::new(f));
        self
    }
    /// The branch point chip after the tab's label: an arrow up and left; a click goes to the
    /// message this branch forks. `tip` is its tooltip ("Show the message this branch forks"). Needs `id`.
    pub fn branch_point(
        mut self,
        tip: impl Into<SharedString>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_from = Some((tip.into(), Rc::new(f)));
        self
    }
    /// In the place of [`WindowFrame::branch_point`] when the message is gone: `label` says what
    /// the branch was forked from, `tip` why there is nothing to go to. Needs `id`.
    pub fn cut_from(
        mut self,
        label: impl Into<SharedString>,
        tip: impl Into<SharedString>,
    ) -> Self {
        self.cut_from = Some((label.into(), tip.into()));
        self
    }
    /// How strongly [`WindowFrame::branch_point`] or [`WindowFrame::cut_from`] shows, while one
    /// takes the other's place.
    pub fn label_opacity(mut self, o: f32) -> Self {
        self.label_opacity = o;
        self
    }
    /// Edit the name in the tab: `field` in place of all the tab shows, its text where the name
    /// starts. It ends before the tab's slope (the tab's own right padding).
    pub fn title_field(mut self, field: NameField) -> Self {
        self.title_field = Some(field);
        self
    }
    /// The head is `row` instead of the folder tab and its title: a tab for each thing the window
    /// can show. The row takes every press on the head's free part itself
    /// ([`TabRowHit::Hold`]), so [`WindowFrame::on_head_down`] is not used. For a tile, whose
    /// head is as high as the row.
    pub fn tab_row(mut self, row: TabRow) -> Self {
        self.tab_row = Some(row);
        self
    }
    /// A left press on the head (a window drag starts here): the row along the window's top,
    /// the tab and the free space after it up to the controls (artifact `.cwin-head`, a flex
    /// row the width of the window). It shows the grab cursor (`HitZone::Head`). The controls
    /// and the title field keep their own presses, so they never start a drag. Needs `id`.
    pub fn on_head_down(
        mut self,
        f: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_head_down = Some(Rc::new(f));
        self
    }
    /// A left press on the tab itself (needs [`WindowFrame::on_head_down`] too): the handler
    /// takes it instead of the head's, so the tab and the rest of the head can do different
    /// things (a chat's tab moves it in its section, the rest of the head moves the section).
    pub fn on_tab_down(
        mut self,
        f: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab_down = Some(Rc::new(f));
        self
    }
    /// Show a floating pill scrollbar outside the window's right edge: `top` and `height` as
    /// fractions (0..1) of the track (C38).
    pub fn scrolled(mut self, top: f32, height: f32) -> Self {
        self.scroll = Some((top, height));
        self
    }
    /// Attach an interactive vertical floating pill scrollbar outside the window's right edge
    /// (C38): a [`FloatingScrollbar`], or an element over the whole window that puts the pills of
    /// both edges there. It is drawn after the content.
    pub fn floating_scroll_v(mut self, bar: impl IntoElement) -> Self {
        self.floating_scroll_v = Some(bar.into_any_element());
        self
    }
    /// The body at `strength` (0..1), on its way in (UX `tfSwap`).
    pub fn body_in(mut self, strength: f32) -> Self {
        self.body_in = strength;
        self
    }
    /// Light the window at `strength` (0..1) after a jump to it: a View card's line and
    /// ring (UX `bFlashM`), else a branch window's brick ring (`bFlash` / `bFlashW`).
    pub fn lit(mut self, strength: f32) -> Self {
        self.lit = strength;
        self
    }

    /// Attach an interactive horizontal floating pill scrollbar outside the window's bottom edge (C38).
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

/// Soft dark drop shadow under an open window (not a glow): darkens the canvas just below it.
pub fn window_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(WINDOW_SHADOW_A),
        offset: gpui::point(px(0.), px(8.)),
        blur_radius: px(20.),
        spread_radius: px(-2.),
    }]
}

/// The shadow under a window body on the canvas, scaled with the canvas zoom `k` (design px per
/// px) like the rest of the window: artifact `.cwin-body`, `0 10px 28px rgba(0, 0, 0, .45)` in
/// world px. `window_shadow` stays for chrome that does not zoom (sheet, popovers).
pub fn body_shadow(k: f32) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(WINDOW_SHADOW_A),
        offset: gpui::point(px(0.), px(BODY_SHADOW_Y * k)),
        blur_radius: px(BODY_SHADOW_BLUR * k),
        spread_radius: px(0.),
    }]
}

/// The lower shadow of a folded chat's strip ([`FOLD_SHADOW_A`]), scaled like [`body_shadow`].
fn fold_shadow(k: f32) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(FOLD_SHADOW_A),
        offset: gpui::point(px(0.), px(FOLD_SHADOW_Y * k)),
        blur_radius: px(FOLD_SHADOW_BLUR * k),
        spread_radius: px(0.),
    }]
}

/// The deep shadow of a window in full screen, over everything it covers (artifact `.cwin.maxed`:
/// `0 18px 60px rgba(0, 0, 0, .55)`).
pub fn expanded_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(EXPANDED_SHADOW_A),
        offset: gpui::point(px(0.), px(18.)),
        blur_radius: px(60.),
        spread_radius: px(0.),
    }]
}

/// The top of a chat's message list (UX page `.cwin-bar` + `.cwin-msgs` mask): a 14 px band
/// that never scrolls, then messages fading out over 28 px under it. `fill`: the body's colour.
/// Lay it over the list, at the list's top.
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

/// A window body at canvas zoom `k` (design px per px, the rem size / 16). Its 2 px border is in
/// design px, so it thins with the zoom like the artifact's (`.cwin-body { border: 2px }` inside
/// the zoomed world): at 60% it is 1.2 px, not a fixed 2 px.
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

impl WindowFrame {
    /// The folder tab a window's head is: its title with what stands around it.
    fn folder_head(&mut self, look: HeadLook, waiting: bool) -> impl IntoElement + use<> {
        let full_tab = self.tile || self.expanded;
        let card = self.viewer;
        // A tile's (or expanded chat's) label is the same size selected or not; a chat's or
        // branch's full tab is the big one selected or not (UX page `.play .ctab`).
        let big = !full_tab && (self.selected || !self.viewer);
        let tab = folder_tab(look.tab, self.selected)
            .waiting(waiting)
            .viewer(self.viewer)
            .picked(self.picked)
            .tile(full_tab)
            .window(!full_tab && !card)
            .clay(self.clay)
            .card(card)
            .own(self.own)
            .pad_left(look.pad_left)
            .when(!full_tab && !card, |t| t.pad_right(WINDOW_TAB_TAIL))
            .gap(match (self.viewer, big) {
                (false, true) => 11.,
                (_, true) => 9.,
                _ => 7.,
            });
        let tsize = if big && !self.small_title {
            TYPE_WINDOW_TITLE
        } else {
            TYPE_LABEL
        };
        let mut label = if card {
            // A card's head is its file name alone, quiet mono.
            let ink = if self.own {
                VIEW_CARD_OWN_TEXT
            } else {
                VIEW_CARD_TAB_TEXT
            };
            mono(TYPE_MONO_SMALL, ink)
                .font_weight(WEIGHT_MEDIUM)
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(self.title.clone())
        } else {
            title_text(tsize, &self.title)
        };
        if !card {
            label = label.font_weight(WEIGHT_BOLD);
        }
        if self.clay {
            label = label.text_color(color(CLAY_INK));
        } else if !self.viewer {
            // Cream on the brick tab and on the grey one (UX page `.ctab { color: var(--cream) }`).
            label = label.text_color(color(CREAM));
        }
        let editing = self.title_field.is_some();
        let title = match (
            self.title_field.take(),
            self.id.is_some(),
            &self.on_title_dbl,
        ) {
            (Some(f), _, _) => div()
                .ml(u(-NAME_FIELD_PAD))
                .min_w_0()
                .child(f)
                .into_any_element(),
            (None, true, Some(h)) => {
                let h = h.clone();
                label
                    .id("win-title")
                    .debug_selector(|| "win-title".to_string())
                    .on_click(move |e, w, cx| {
                        if e.click_count() == 2 {
                            cx.stop_propagation();
                            h(e, w, cx);
                        }
                    })
                    .into_any_element()
            }
            _ => {
                let sel = format!("tab-title-{}", self.title);
                label.debug_selector(move || sel.clone()).into_any_element()
            }
        };
        // A chat's or branch's age: quiet mono on the tab (UX page `.ctab span`, `.bw-meta[idle]`).
        let age = (!self.viewer && self.pill.is_none())
            .then(|| self.meta.clone())
            .flatten();
        let meta = if age.is_some() {
            None
        } else {
            self.meta.as_ref()
        };
        if card {
            // The curve takes the right end of the tab: the name stops before it.
            // Whose card it is gives way first.
            tab.pad_right(30.)
                .gap(5.)
                .child(title)
                .children(self.meta.as_ref().map(|m| {
                    let ink = if self.own {
                        VIEW_CARD_OWN_OWNER
                    } else {
                        VIEW_CARD_OWNER
                    };
                    let owner = text_w(TYPE_VIEW_CARD_OWNER, ink, gpui::FontWeight::NORMAL)
                        .debug_selector(|| "card-owner".to_string())
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .map(|mut d| {
                            d.style().flex_shrink = Some(META_SHRINK);
                            d
                        })
                        .child(m.clone());
                    let tip = format!("Opened from {m}");
                    owner.id("card-owner").tooltip(text_tip(tip))
                }))
        } else if editing {
            tab.child(title)
        } else {
            tab.children(tab_label_with(
                big,
                self.lead,
                (self.title.as_ref(), title),
                meta.map(|m| m.as_ref()),
                self.pill,
                self.clay,
            ))
            .children(age.map(|m| {
                mono(if full_tab { TYPE_TAB_META } else { TYPE_META }, TAB_AGE)
                    .when(self.clay, |d| d.text_color(color(CLAY_INK)))
                    .opacity(TAB_AGE_OPACITY)
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .map(|mut d| {
                        d.style().flex_shrink = Some(META_SHRINK);
                        d
                    })
                    .child(m)
            }))
            .children(self.time.as_ref().map(|t| {
                let t = tab_time(big, t);
                if self.clay {
                    t.text_color(color(CLAY_INK))
                } else {
                    t
                }
            }))
            .children(
                self.on_from
                    .clone()
                    .filter(|_| self.id.is_some())
                    .map(|(tip, h)| {
                        let sel = format!("win-from-{}", self.id.clone().unwrap_or("frame".into()));
                        div()
                            .id("win-from")
                            .opacity(self.label_opacity)
                            .debug_selector(move || sel.clone())
                            .flex_none()
                            .h(u(18.))
                            .px(u(6.))
                            // 3 px after the title, whichever gap the tab has.
                            .ml(u(if big { -7. } else { -4. }))
                            .flex()
                            .items_center()
                            .rounded(u(6.))
                            .bg(color_a(BRANCH_CHIP_FILL_A))
                            .hover(|s| s.bg(color_a(BRANCH_CHIP_HOVER_A)))
                            .cursor_pointer()
                            .tooltip(text_tip(tip))
                            .on_mouse_down(gpui::MouseButton::Left, keep_press)
                            .on_click(move |e, w, cx| h(e, w, cx))
                            .child(icon(Icon::ArrowUpLeft, u(12.), color(BRANCH_CHIP_ICON)))
                    }),
            )
            .children(
                self.cut_from
                    .clone()
                    .filter(|_| self.id.is_some())
                    .map(|(label, tip)| {
                        let sel = format!("win-cut-{}", self.id.clone().unwrap_or("frame".into()));
                        mono(TYPE_TAB_META, CREAM)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .id("win-cut")
                            .opacity(self.label_opacity)
                            .debug_selector(move || sel.clone())
                            .min_w_0()
                            .h(u(18.))
                            .line_height(u(18.))
                            .px(u(6.))
                            // 4 px after the title, whichever gap the tab has.
                            .ml(u(if big { -7. } else { -3. }))
                            .rounded(u(6.))
                            .bg(color_a(BRANCH_CHIP_FILL_A))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .tooltip(text_tip(tip))
                            .child(label)
                    }),
            )
        }
    }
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
        // A chat that waits for the user lights its whole frame, not just the pill.
        let waiting = self.waiting || self.pill == Some(Pill::Waiting);
        // No fades over the whole body: a chat's message list fades under its own top band
        // ([`list_fade`]), and View cards have none (UX page `.cwin-msgs` mask only).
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
        let pill = self
            .mode_pill
            .clone()
            .filter(|_| self.show_controls && self.id.is_some());
        let named = self.show_controls && self.id.is_some();
        let chips: Vec<_> = (std::mem::take(&mut self.side_chips).into_iter())
            .filter(|_| named)
            .collect();
        let pill_w = pill
            .as_ref()
            .map_or(0., |(p, _)| mode_pill_width(&p.label) + look.gap)
            + (chips.iter())
                .map(|(c, _)| side_chip_width(&c.text) + look.gap)
                .sum::<f32>();
        let pill = pill.map(|(p, on)| {
            mode_pill(
                format!("win-mode-{}", self.id.clone().unwrap_or("frame".into())),
                p.label,
                p.tone,
                Some(p.tip),
                on,
            )
            .into_any_element()
        });
        let owner = self.on_owner.take().filter(|_| named).map(|(tip, h)| {
            ctl_box(look)
                .id("win-owner")
                .debug_selector(|| "win-owner".to_string())
                .group("win-owner")
                .cursor_pointer()
                .tooltip(text_tip(tip))
                .on_mouse_down(gpui::MouseButton::Left, keep_press)
                .on_click(move |e, w, cx| h(e, w, cx))
                .child(
                    icon(Icon::ArrowUpLeft, u(look.glyph), color(look.ink))
                        .group_hover("win-owner", |s| s.text_color(color(TEXT))),
                )
                .into_any_element()
        });
        let has_owner = owner.is_some();
        let lead: Vec<AnyElement> = (chips.into_iter())
            .map(|(c, on)| side_chip(c, on))
            .chain(pill)
            .chain(owner)
            .collect();
        let lead = (!lead.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(u(look.gap))
                .children(lead)
                .into_any_element()
        });
        let ink = look.ink;
        let isz = look.glyph;
        let (chain_on, chain_off) = if card {
            (VIEW_CHAIN_ON, VIEW_CHAIN_OFF)
        } else {
            (TEXT, ink)
        };
        let mut link_el = self.chain.filter(|_| self.id.is_some()).map(|on| {
            ctl_box(look)
                .id("win-link")
                .debug_selector(|| "win-link".to_string())
                .group("win-link")
                .on_mouse_down(gpui::MouseButton::Left, keep_press)
                .child(
                    icon(
                        Icon::Link,
                        u(isz),
                        color(if on { chain_on } else { chain_off }),
                    )
                    .when(!on, |i| {
                        i.group_hover("win-link", |s| s.text_color(color(TEXT)))
                    }),
                )
                .into_any_element()
        });
        let lead = if self.tiled_view {
            link_el.take().or(lead)
        } else {
            lead
        };
        let view = self.loose || self.tiled_view;
        let fold = !self.expanded && !self.fixed && !self.loose;
        let arrows = !self.loose && !self.tiled_view;
        let ctl = self.show_controls.then(|| {
            controls(
                lead,
                th,
                look,
                &self.id,
                &self.on_min,
                &self.on_max,
                HeadButtons {
                    fold,
                    folded: self.folded,
                    arrows,
                    tips: match (self.head_tips, fold_expand_tips(view, self.folded)) {
                        (Some((dash, _)), (_, max)) => (dash, max),
                        (None, tips) => tips,
                    },
                },
            )
        });
        let close = self
            .on_close
            .clone()
            .filter(|_| self.id.is_some() && !self.tiled_view && !self.expanded);
        let ctl = if !self.tiled_view {
            match (ctl, link_el) {
                (Some(c), Some(l)) => Some(c.child(l)),
                (c, _) => c,
            }
        } else {
            ctl
        };
        let close_says = (self.head_tips).map_or(close_tip(view), |t| t.1);
        let ctl = match (ctl, &close) {
            (Some(c), Some((i, h))) => {
                let h = h.clone();
                let sel = format!("win-close-{}", self.id.clone().unwrap_or("frame".into()));
                Some(
                    c.child(
                        ctl_box(look)
                            .id("win-close")
                            .debug_selector(move || sel.clone())
                            .group("win-close")
                            .cursor_pointer()
                            .tooltip(text_tip(close_says))
                            .on_mouse_down(gpui::MouseButton::Left, keep_press)
                            .on_click(move |e, w, cx| h(e, w, cx))
                            .child(
                                icon(*i, u(isz), color(ink))
                                    .group_hover("win-close", |s| s.text_color(color(TEXT))),
                            ),
                    ),
                )
            }
            (c, _) => c,
        };
        let has_link = self.chain.is_some() && self.id.is_some();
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
            // A folder tab's slope may run under the buttons; a row stops where they start.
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
            let drags = self.id.is_some() && self.on_head_down.is_some();
            // A press on the tab itself, when it has its own handler, does not reach the head.
            let tab = self.folder_head(look, waiting);
            let tab = match self.on_tab_down.clone().filter(|_| drags) {
                Some(down) => div()
                    .debug_selector({
                        let sel = format!("win-tab-{}", self.id.clone().unwrap_or("frame".into()));
                        move || sel.clone()
                    })
                    .child(tab)
                    .on_mouse_down(MouseButton::Left, move |e, w, cx| down(e, w, cx)),
                None => div().child(tab),
            };
            let head = tab_slot(
                clickable_tab(tab, &self.id, &self.on_tab, drags),
                controls_keep,
                full_tab || card,
            )
            .when(card, |d| d.min_w(u(VIEW_CARD_TAB_MIN)));
            // The slot spans from the left edge to the controls: the whole free head is the drag zone.
            match self.on_head_down.clone().filter(|_| drags) {
                Some(down) => head
                    .id("win-head")
                    .debug_selector({
                        let sel = format!("win-head-{}", self.id.clone().unwrap_or("frame".into()));
                        move || sel.clone()
                    })
                    .cursor(HitZone::Head.cursor())
                    .on_mouse_down(MouseButton::Left, move |e, w, cx| down(e, w, cx))
                    .into_any_element(),
                None => head.into_any_element(),
            }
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
            // The tab before the body, as on the UX page (`.cwin-head` comes before `.cwin-body`):
            // the body's top border runs along the tab's foot, and its shadow darkens the tab's
            // lower part (part of the tab's own fill, `TabStyle::shade`: gpui orders a
            // shadow by its box, so the body's own would stay under the tab).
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

/// The corners of a lit card (UX page `.bflash:not(.bwin)`).
const CARD_FLASH_RADIUS: f32 = 7.;
/// How wide the ring around a lit branch's body is.
const BODY_RING: f32 = 5.;

/// What lies behind a lit window, at `strength`: a card's fill, seen beside its tab and through its
/// body while that comes in, and round it a 2 px line on an 8 px ring; a branch's fill over its box, a 6 px ring outside it and a 5 px
/// one around its body, which begins `tab` below its top.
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

    /// Artifact `bFlashW`: the body's ring stands 5 px outside it on every side, square at the
    /// corner under the tab. (As a shadow without blur it was never drawn.)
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

    /// Artifact `bFlashM`: `background: rgba(180, 71, 58, .3)` under the card, `box-shadow:
    /// 0 0 0 2px #D0604F, 0 0 0 8px rgba(180, 71, 58, .28)` round it, the line over the ring.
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

    /// Artifact `.cwin-body` (index.html 368, measured in Chromium 2026-12-11): border 2 px,
    /// radius 0 12 12 12 and shadow 0 10 28 rgba(0,0,0,.45), all in world px, so they zoom with
    /// the canvas. The app drew a fixed 2 px border and an 8/20 px shadow at every zoom, and a
    /// 14 px radius: at 60% the border was 2 px against the artifact's 1.2.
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
