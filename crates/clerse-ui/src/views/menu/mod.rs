//! The menu screens (menu-1..4) and the two overlays (misc-5, misc-7) as one root view.
//!
//! Layout contract: `MenuView` draws the top bar, sidebar, the main card (rounded `MENU_CARD`
//! surface), the optional side card and the status line. The main card's content gets 28 px side
//! padding and 22 px top padding from here; a side card's content gets NONE (it pads itself, so
//! its tab divider can run edge to edge). Each screen module returns only that content.

use crate::menu::*;
use crate::menu_fixtures;
use crate::menu_live::{Click, SheetAction, SheetUi};
use crate::views::Workbench;
use crate::views::canvas::size_f;
use crate::views::fit::{self, MenuFit};
use clerse_theme::components::*;
use clerse_theme::motion;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, SharedString, Styled, WeakEntity, Window, div,
};

pub mod home;
pub mod inbox;
pub mod organize;
pub mod palette;
pub mod settings;
pub mod shell;
pub mod table;

impl gpui::EventEmitter<Click> for MenuView {}

pub struct MenuView {
    scene: MenuScene,
    /// The canvas-1 scene behind the palette (misc-5).
    canvas: Option<Entity<Workbench>>,
    /// What the settings sheet keeps by itself (fixture controls, the slider while dragged).
    local: SheetUi,
    /// Collapsed sidebar: the row under the pointer, and its list's scroll.
    side_on: (Option<usize>, Option<usize>),
    side_scroll: gpui::ScrollHandle,
    /// Counts collapse/expand toggles; `None` until the first, so a fresh menu does not animate.
    side_slide: Option<(u64, std::time::Instant)>,
    /// The same for the side card (`i`, its chevron).
    details_slide: Option<(u64, std::time::Instant)>,
}

/// A toggle's serial while its slide can still be playing: the animation's state is dropped when
/// its element is not drawn, so an old serial would replay on reopen or resize. Afterwards `None`.
fn playing(s: Option<(u64, std::time::Instant)>) -> Option<u64> {
    s.filter(|(_, at)| at.elapsed() < std::time::Duration::from_millis(motion::SIDEBAR_MS + 50))
        .map(|(n, _)| n)
}

/// `&str` to `SharedString`, for the screens.
fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}
/// How the screens report a mouse click. A click for the model (`Click`) is emitted as an event;
/// the workbench hands it to `Model::menu_click` -> `menu_live::click` -> `Action`, the same
/// actions the keys produce. A click on a control the model knows nothing of
/// (the sheet's fixture toggles, the slider while it moves) is applied to this view's own
/// [`SheetUi`].
#[derive(Clone)]
pub struct Tx {
    me: WeakEntity<MenuView>,
    /// The collapsed sidebar row the pointer is on (its bulge shows), see `shell::icon_sidebar`.
    pub hot: Option<usize>,
    /// The collapsed sidebar list's scroll, so the bulge follows its row.
    pub scroll: gpui::ScrollHandle,
    /// The sidebar was just collapsed or expanded: animate its width (the serial restarts it).
    pub slide: Option<u64>,
    /// The side card was just collapsed or opened: animate it.
    pub details_slide: Option<u64>,
}

impl Tx {
    /// Send `c` to the model (emitted; delivered after the event being handled finishes).
    pub fn send(&self, c: Click, _: &mut Window, cx: &mut App) {
        self.me.update(cx, |_, cx| cx.emit(c)).ok();
    }

    /// A click handler that sends `c`.
    pub fn on(&self, c: Click) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let tx = self.clone();
        move |_, w, cx| tx.send(c.clone(), w, cx)
    }

    /// The pointer entered or left sidebar row `i` (`on_bulge`: its bulge rather than its icon).
    /// The row is open while the pointer is on either, tracked apart so the order two hover events
    /// arrive in (leave the icon, enter the bulge) does not matter.
    pub fn hover(&self, i: usize, on: bool, on_bulge: bool, cx: &mut App) {
        self.me
            .update(cx, |v, cx| {
                let was = v.side_hot();
                let slot = if on_bulge {
                    &mut v.side_on.1
                } else {
                    &mut v.side_on.0
                };
                match (on, *slot) {
                    (true, _) => *slot = Some(i),
                    (false, Some(h)) if h == i => *slot = None,
                    _ => {}
                }
                if v.side_hot() != was {
                    cx.notify();
                }
            })
            .ok();
    }

    /// Change the sheet's own state.
    pub fn sheet(&self, a: SheetAction, cx: &mut App) {
        self.me
            .update(cx, |v, cx| {
                v.local.apply(a);
                cx.notify();
            })
            .ok();
    }
}

impl MenuView {
    pub fn new(scene: MenuScene, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let canvas = (scene.backdrop == Backdrop::Canvas1)
            .then(|| crate::fixtures::load("canvas-1"))
            .flatten()
            .map(|s| cx.new(|cx| Workbench::new(s, window, cx)));
        Self {
            scene,
            canvas,
            local: SheetUi::default(),
            // Shots have no pointer: `CLERSE_SHOT_HOT=<row>` (fixtures only) opens that row's bulge.
            side_on: (
                std::env::var("CLERSE_SHOT_HOT")
                    .ok()
                    .and_then(|v| v.parse().ok()),
                None,
            ),
            side_scroll: Default::default(),
            side_slide: None,
            details_slide: None,
        }
    }

    /// A menu drawing live data: the scene comes from `menu_live::scene(&live, &state)` and is
    /// replaced with [`MenuView::set_scene`] whenever either changes. Keys go to
    /// `menu_live::key` in the caller, which performs the returned `Action`; this view only draws.
    pub fn live(scene: MenuScene) -> Self {
        Self {
            scene,
            canvas: None,
            local: SheetUi::default(),
            side_on: (None, None),
            side_scroll: Default::default(),
            side_slide: None,
            details_slide: None,
        }
    }

    /// The sidebar row whose bulge shows.
    pub(crate) fn side_hot(&self) -> Option<usize> {
        self.side_on.0.or(self.side_on.1)
    }

    /// Redraw once the slide window ends: `playing` stops answering then, and the wrapper only
    /// leaves the tree (changing every id under it, which loses a pending press) on a render.
    /// An idle menu would not render until the next press.
    fn redraw_after_slide(cx: &mut Context<Self>) {
        let wait = std::time::Duration::from_millis(motion::SIDEBAR_MS + 60);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    /// The workbench left the menu: gpui sends no "left" to elements that stop being drawn, so
    /// the hovered row would still be open when the menu comes back.
    pub fn leave(&mut self) {
        self.side_on = (None, None);
    }

    pub fn set_scene(&mut self, scene: MenuScene, cx: &mut Context<Self>) {
        if self.scene != scene {
            let timeout = |s: &MenuScene| match &s.overlay {
                Some(Overlay::Settings(x)) => Some(x.timeout.value),
                _ => None,
            };
            match (timeout(&scene), timeout(&self.scene)) {
                (Some(now), Some(before)) => self.local.scene_changed(now, before),
                (None, _) => self.local = SheetUi::default(),
                _ => {}
            }
            let collapsed = |s: &MenuScene| s.screen.as_ref().map(|s| s.shell.sidebar.collapsed);
            if collapsed(&scene).is_some()
                && collapsed(&self.scene).is_some()
                && collapsed(&scene) != collapsed(&self.scene)
            {
                self.side_slide = Some((
                    self.side_slide.map_or(0, |(n, _)| n + 1),
                    std::time::Instant::now(),
                ));
                Self::redraw_after_slide(cx);
                // The row under the pointer is not the one it was.
                self.side_on = (None, None);
            }
            let open = |s: &MenuScene| s.screen.as_ref().map(|s| s.side_open);
            let has_side = |s: &MenuScene| s.screen.as_ref().is_some_and(|s| s.side.is_some());
            if has_side(&scene) && has_side(&self.scene) && open(&scene) != open(&self.scene) {
                self.details_slide = Some((
                    self.details_slide.map_or(0, |(n, _)| n + 1),
                    std::time::Instant::now(),
                ));
                Self::redraw_after_slide(cx);
            } else if !has_side(&scene) {
                // Gone for good: a card that comes back later must not replay the last slide.
                self.details_slide = None;
            }
            self.scene = scene;
            cx.notify();
        }
    }
}

/// An overlay in a `w` x `h` window: at its mockup place at 1600 x 1000 (palette 360,132;
/// settings 240,84), centred and at most the window minus margins otherwise (`fit::overlay`).
///
/// `behind`: the menu screen's layout when one is drawn behind. The palette then drops from the
/// top bar (`fit::palette_drop`) with a reveal from the top instead of the centred rise.
fn overlay_at(
    o: &Overlay,
    (w, h): (f32, f32),
    behind: Option<&MenuFit>,
    tx: &Tx,
    local: &SheetUi,
) -> AnyElement {
    if let (Overlay::Palette(p), Some(m)) = (o, behind) {
        let r = fit::palette_drop(h, m);
        let panel = div()
            .absolute()
            .left(u(r.x))
            .top(u(r.y))
            .w(u(r.w))
            .overflow_hidden()
            .occlude()
            .debug_selector(|| "menu-palette-drop".into())
            .child(palette::overlay(p, (r.w, r.h), tx));
        // 200 ms: the clip grows from the top edge while it fades from .4 to 1.
        return motion::animate(panel, "menu-palette-drop", motion::dur(200), move |d, t| {
            d.h(u(r.h * t)).opacity(0.4 + 0.6 * t)
        });
    }
    let (r, el) = match o {
        Overlay::Palette(p) => {
            let r = fit::overlay(w, h, palette::SIZE, 132.);
            (r, palette::overlay(p, (r.w, r.h), tx))
        }
        Overlay::Settings(s) => {
            let r = fit::overlay(w, h, settings::SIZE, 84.);
            let mut s = (**s).clone();
            local.apply_to(&mut s);
            (r, settings::overlay(&s, (r.w, r.h), tx, local))
        }
    };
    // `occlude`: a click on the panel is the panel's, not the scrim's behind it. Motion: the
    // palette fades in and rises a few px (FAST), the sheet fades in (BASE). Keys and clicks act
    // on the final state at once; only the drawing eases.
    let (palette, d) = match o {
        Overlay::Palette(_) => (true, motion::fast()),
        Overlay::Settings(_) => (false, motion::base()),
    };
    let panel = div().absolute().left(u(r.x)).occlude().child(el);
    motion::animate(panel, "menu-overlay", d, move |p, t| {
        let rise = if palette { motion::RISE * (1. - t) } else { 0. };
        p.top(u(r.y + rise)).opacity(t)
    })
}

fn card() -> gpui::Div {
    div()
        .mb(u(17.))
        .flex()
        .flex_col()
        .rounded(u(20.))
        .bg(color(MENU_CARD))
        .overflow_hidden()
}

/// Side card widths from the mockups: menu-1/3/4 side 352, misc-6 request pane 692.
fn side_w(s: &Screen) -> Option<f32> {
    s.side.as_ref().map(|side| match side {
        Side::Request(_) => 692.,
        _ => 352.,
    })
}

fn side_w_opt(s: &Screen) -> Option<f32> {
    side_w(s)
}

/// A request pane cannot be collapsed.
fn side_open(s: &Screen) -> bool {
    s.side_open || matches!(s.side, Some(Side::Request(_)))
}

fn fit_of(s: &Screen, w: f32) -> MenuFit {
    fit::menu_with(w, side_w(s), s.shell.sidebar.collapsed, side_open(s))
}

/// `s` in a window `w` px wide.
fn screen(s: &Screen, w: f32, tx: &Tx) -> AnyElement {
    let m: MenuFit = fit_of(s, w);
    // The card's slide starts from what the opposite state drew; if that was never on screen
    // (too narrow for the card) there is nothing to slide from.
    let before = fit::menu_with(w, side_w_opt(s), s.shell.sidebar.collapsed, !side_open(s));
    let mut tx = tx.clone();
    if !(before.side || before.strip) {
        tx.details_slide = None;
    }
    let tx = &tx;
    let inner = m.main_w - fit::MAIN_PAD;
    let main = match &s.main {
        Main::Home(h) => home::main(h, inner, tx),
        Main::Organize(o) => organize::main(o, inner),
        Main::Inbox(i) => inbox::main(i, tx),
    };
    let side = s
        .side
        .as_ref()
        .filter(|_| m.side || m.strip)
        .map(|side| match side {
            Side::Workspace(w) => home::side(w, tx),
            Side::Move(m) => organize::side(m),
            Side::Request(r) => inbox::side(r, tx),
        });
    let side_w = side_w(s).unwrap_or(0.);
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(color(MENU_APP))
        .child(shell::top_bar(
            &s.shell.top,
            &m,
            fit::top_ctl_w(&m, side_w),
            tx.slide.map(|_| {
                let open = side_open(s);
                fit::menu_with(w, side_w_opt(s), !s.shell.sidebar.collapsed, open).sidebar_w
            }),
            tx,
        ))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(sidebar_slid(
                    shell::sidebar(&s.shell.sidebar, m.icons, tx)
                        .debug_selector(|| "menu-sidebar".into()),
                    (
                        w,
                        s.side.as_ref().map(|_| side_w),
                        s.shell.sidebar.collapsed,
                        side_open(s),
                    ),
                    m.sidebar_w,
                    tx,
                ))
                .child(
                    card()
                        .debug_selector(|| "menu-main-card".into())
                        .flex_1()
                        .min_w_0()
                        .child({
                            let pad = div().flex_1().min_h_0().px(u(28.)).pt(u(22.)).pb(u(21.));
                            // Padding does not clip: the inner box ends where rows must cut.
                            pad.child(div().size_full().overflow_hidden().child(main))
                        })
                        .child(shell::status(&s.shell.status, m.main_w)),
                )
                .children(side.map(|side| {
                    let can_toggle = !matches!(s.side, Some(Side::Request(_)));
                    side_card(side, side_w, m.side, can_toggle, tx)
                }))
                .when_no_side(side_w == 0. || !(m.side || m.strip)),
        )
        .into_any_element()
}

/// While the sidebar collapses or expands, a clipping box whose width tweens from the old width
/// to the new one; the sidebar inside keeps its final layout and width (labels are clipped away or
/// revealed, never reflowed mid-slide). `(w, side, collapsed)` is the window and the new state:
/// the old width is what the opposite state would have been.
fn sidebar_slid(
    side: gpui::Div,
    (w, side_w, collapsed, side_open): (f32, Option<f32>, bool, bool),
    to: f32,
    tx: &Tx,
) -> AnyElement {
    let from = fit::menu_with(w, side_w, !collapsed, side_open).sidebar_w;
    match tx.slide {
        Some(n) if from != to => motion::animate_eased(
            div().h_full().flex_none().overflow_hidden().child(side),
            ("menu-sidebar-slide", n as usize),
            motion::sidebar(),
            motion::ease_in_out,
            move |d, t| d.w(u(from + (to - from) * t)),
        ),
        _ => side.into_any_element(),
    }
}

/// Play `f(el, k)` over the sidebar's time on its curve (`k` is the eased progress).
pub(super) fn tween_eased(
    el: gpui::Div,
    id: (&'static str, usize),
    f: impl Fn(gpui::Div, f32) -> gpui::Div + 'static,
) -> AnyElement {
    motion::animate_eased(el, id, motion::sidebar(), motion::ease_in_out, f)
}

/// Play `f(el, t)` over the sidebar's 280 ms (linear `t`; `f` shapes it) when `slide` is set,
/// else draw `f(el, 1.)`.
fn tween(
    el: gpui::Div,
    id: &'static str,
    slide: Option<u64>,
    f: impl Fn(gpui::Div, f32) -> gpui::Div + 'static,
) -> AnyElement {
    match slide {
        Some(n) => motion::animate_eased(el, (id, n as usize), motion::sidebar(), |t| t, f),
        None => f(el, 1.).into_any_element(),
    }
}

/// The side card: `open` at its width, or the 40 px strip with an open button. Opening and
/// closing tween the width and margins (280 ms, the sidebar's curve) while the card keeps its
/// surface and only its contents fade: out in the first 110 ms of a close, in during the last
/// 120 ms of an open. The contents keep their final width inside a clipping box (never reflowed).
fn side_card(
    content: AnyElement,
    side_w: f32,
    open: bool,
    can_toggle: bool,
    tx: &Tx,
) -> AnyElement {
    let slide = tx.details_slide.filter(|_| can_toggle);
    let ms = motion::SIDEBAR_MS as f32;
    // Opacity of the contents at progress `t`; the strip's button is the other way round.
    let body = move |t: f32| {
        if open {
            ((t * ms - (ms - 120.)) / 140.).clamp(0., 1.)
        } else {
            (1. - t * ms / 110.).clamp(0., 1.)
        }
    };
    let mut card = card()
        .debug_selector(|| "menu-side-card".into())
        .flex_none();
    if open || slide.is_some() {
        let inner = div()
            .relative()
            .w(u(side_w))
            .h_full()
            .flex_none()
            .child(content)
            .children(can_toggle.then(|| shell::details_toggle(true, tx)));
        card = card.child(tween(inner, "menu-details-body", slide, move |d, t| {
            d.opacity(body(t))
        }));
    }
    if !open {
        let button = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(shell::details_toggle(false, tx));
        card = card.child(tween(button, "menu-details-open", slide, move |d, t| {
            d.opacity(1. - body(t))
        }));
    }
    let strip = (fit::STRIP_W, 8., 8.);
    let full = (side_w, 12., 16.);
    let (from, to) = if open { (strip, full) } else { (full, strip) };
    tween(card, "menu-details-slide", slide, move |d, t| {
        let k = motion::ease_in_out(t);
        let l = |a: f32, b: f32| u(a + (b - a) * k);
        d.w(l(from.0, to.0)).ml(l(from.1, to.1)).mr(l(from.2, to.2))
    })
}

/// Right margin when there is no side card.
trait NoSide {
    fn when_no_side(self, none: bool) -> Self;
}
impl NoSide for gpui::Div {
    fn when_no_side(self, none: bool) -> Self {
        if none { self.pr(u(16.)) } else { self }
    }
}

impl Render for MenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = size_f(window.viewport_size());
        let tx = Tx {
            me: cx.entity().downgrade(),
            hot: self.side_hot(),
            scroll: self.side_scroll.clone(),
            slide: playing(self.side_slide),
            details_slide: playing(self.details_slide),
        };
        let local = self.local.clone();
        // The screen behind an overlay, for the palette's drop.
        let behind = match (&self.scene.screen, self.scene.backdrop) {
            (Some(s), _) => Some(fit_of(s, size.0)),
            (None, Backdrop::Menu1) => menu_fixtures::load("menu-1")
                .and_then(|m| m.screen)
                .map(|s| fit_of(&s, size.0)),
            _ => None,
        };
        let root = div().size_full().relative();
        if self.scene.backdrop == Backdrop::Live {
            // Over a live screen, or (no screen) over whatever the caller draws behind: the
            // canvas, so no background of our own.
            let root = match &self.scene.screen {
                Some(s) => {
                    // The scrim takes the clicks aimed at the screen behind it; a click on it
                    // closes the palette or the sheet.
                    let dismiss = tx.clone();
                    let scrim = menu_scrim()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            dismiss.send(Click::Dismiss, w, cx)
                        });
                    let scrim =
                        motion::animate(scrim, "menu-scrim", motion::base(), |s, t| s.opacity(t));
                    root.bg(color(MENU_APP))
                        .child(screen(s, size.0, &tx))
                        .child(if self.scene.overlay.is_some() {
                            scrim
                        } else {
                            div().into_any_element()
                        })
                }
                None => {
                    // A click beside the palette closes it, as over a screen.
                    let dismiss = tx.clone();
                    root.on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        dismiss.send(Click::Dismiss, w, cx)
                    })
                    .child(canvas_scrim())
                }
            };
            return root.children(
                self.scene
                    .overlay
                    .as_ref()
                    .map(|o| overlay_at(o, size, behind.as_ref(), &tx, &local)),
            );
        }
        let root = root.bg(color(MENU_APP));
        match (&self.scene.screen, &self.scene.overlay) {
            (Some(s), _) => root.child(screen(s, size.0, &tx)),
            (None, overlay) => {
                let back = match (self.scene.backdrop, &self.canvas) {
                    (Backdrop::Menu1, _) => menu_fixtures::load("menu-1")
                        .and_then(|m| m.screen)
                        .map(|s| screen(&s, size.0, &tx)),
                    (Backdrop::Canvas1, Some(c)) => Some(c.clone().into_any_element()),
                    _ => None,
                };
                root.children(back)
                    .child(if self.scene.backdrop == Backdrop::Canvas1 {
                        canvas_scrim()
                    } else {
                        menu_scrim()
                    })
                    .children(
                        overlay
                            .as_ref()
                            .map(|o| overlay_at(o, size, behind.as_ref(), &tx, &local)),
                    )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, px, size};

    #[gpui::test]
    fn the_side_card_and_the_sidebar_give_way_as_the_window_narrows(cx: &mut TestAppContext) {
        let scene = menu_fixtures::load("menu-1").unwrap();
        let (_, cx) = cx.add_window_view(|w, cx| MenuView::new(scene, w, cx));
        for (w, h, side, sidebar_w) in [
            (2240., 1300., true, fit::SIDEBAR_W),
            (1600., 1000., true, fit::SIDEBAR_W),
            (1280., 800., true, fit::SIDEBAR_W),
            (1000., 640., false, fit::SIDEBAR_W),
            (fit::MIN_W, fit::MIN_H, false, fit::SIDEBAR_ICONS_W),
        ] {
            cx.simulate_resize(size(px(w), px(h)));
            cx.run_until_parked();
            // (gpui keeps a selector's last bounds after it stops drawing: check the main card.)
            let m = fit::menu(w, Some(352.));
            assert_eq!(m.side, side, "{w}");
            let main = cx.debug_bounds("menu-main-card").expect("main card");
            assert_eq!(main.size.width, px(m.main_w), "{w}");
            if side {
                let b = cx.debug_bounds("menu-side-card").expect("side card");
                assert_eq!(b.origin.x + b.size.width, px(w - 16.), "{w}");
            }
            let b = cx.debug_bounds("menu-sidebar").expect("sidebar");
            assert_eq!(b.size.width, px(sidebar_w), "{w}");
        }
    }

    #[gpui::test]
    fn new_and_the_workspaces_plus_both_ask_for_a_new_workspace(cx: &mut TestAppContext) {
        let scene = menu_fixtures::load("menu-1").unwrap();
        let (view, cx) = cx.add_window_view(|w, cx| MenuView::new(scene, w, cx));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        let got = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
        let sink = got.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, c: &Click, _| {
                sink.borrow_mut().push(c.clone())
            })
            .detach()
        });
        for sel in ["menu-new", "menu-ws-add"] {
            let at = cx.debug_bounds(sel).expect(sel).center();
            cx.simulate_click(at, Modifiers::default());
            cx.run_until_parked();
        }
        assert_eq!(*got.borrow(), [Click::New, Click::New]);
    }

    #[gpui::test]
    fn the_search_bar_centres_over_the_main_card_in_both_sidebar_states(cx: &mut TestAppContext) {
        for fixture in ["menu-1", "menu-1-collapsed"] {
            let scene = menu_fixtures::load(fixture).unwrap();
            let (_, cx) = cx.add_window_view(|w, cx| MenuView::new(scene, w, cx));
            for (w, h) in [
                (2240., 1300.),
                (1600., 1000.),
                (1280., 800.),
                (fit::MIN_W, fit::MIN_H),
            ] {
                cx.simulate_resize(size(px(w), px(h)));
                cx.run_until_parked();
                let m = fit::menu_with(w, Some(352.), fixture.ends_with("collapsed"), true);
                let bar = cx.debug_bounds("menu-search").expect("search bar");
                assert!(bar.size.width <= px(560.), "{fixture} {w}");
                if m.side {
                    let main = cx.debug_bounds("menu-main-card").expect("main card");
                    let (a, b) = (bar.center().x, main.center().x);
                    assert!((a - b).abs() < px(0.5), "{fixture} {w}: {a:?} vs {b:?}");
                    assert_eq!(bar.size.width, px(560.), "{fixture} {w}");
                }
            }
        }
    }

    use crate::state::{Model, View};
    use clerse_protocol::{Call, Project};
    use serde_json::json;

    /// A connected model with two workspaces, the menu open.
    fn open_menu(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut gpui::VisualTestContext) {
        cx.update(crate::views::bind_keys);
        let mut m = Model::new("/w");
        m.on_connected();
        let ps: Vec<Project> = [(1, "alpha"), (2, "beta")]
            .iter()
            .map(|&(id, name)| Project {
                id,
                path: format!("/{name}"),
                name: name.into(),
                created_at: id,
                ..Default::default()
            })
            .collect();
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!(ps)),
        );
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("tab");
        wb.update(cx, |t, _| t.live_mut().unwrap().outbox.clear());
        (wb, cx)
    }

    fn center(cx: &mut gpui::VisualTestContext, sel: &'static str) -> gpui::Point<gpui::Pixels> {
        cx.debug_bounds(sel).expect(sel).center()
    }

    #[gpui::test]
    fn the_rail_wordmark_opens_the_hub_like_the_logo(cx: &mut TestAppContext) {
        let (wb, cx) = open_menu(cx);
        cx.simulate_keystrokes("tab");
        assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas);
        let at = center(cx, "rail-wordmark");
        cx.simulate_click(at, Modifiers::default());
        assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Menu);
    }

    #[gpui::test]
    fn rail_search_opens_the_palette_over_the_canvas_and_esc_or_a_click_beside_returns(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open_menu(cx);
        cx.simulate_resize(size(px(1600.), px(1000.)));
        let hub_drawn = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
            wb.read_with(cx, |t, _| {
                let l = t.live_ref().unwrap();
                crate::menu_live::scene(&l.model.menu_live(0), &l.model.menu)
                    .screen
                    .is_some()
            })
        };
        for close in ["escape", "click"] {
            cx.simulate_keystrokes("tab");
            assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas);
            let at = center(cx, "rail-Search");
            cx.simulate_click(at, Modifiers::default());
            let layer = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.layer);
            assert_eq!(layer, crate::menu_live::Layer::Palette);
            assert!(!hub_drawn(&wb, cx), "no Hub screen behind the palette");
            if close == "escape" {
                cx.simulate_keystrokes("escape");
            } else {
                cx.run_until_parked();
                cx.simulate_click(gpui::point(px(800.), px(900.)), Modifiers::default());
            }
            assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas, "{close}");
            cx.simulate_keystrokes("tab");
        }
        // The Hub's own ctrl-k keeps the Hub behind the palette.
        cx.simulate_keystrokes("ctrl-k");
        assert!(hub_drawn(&wb, cx));
    }

    #[gpui::test]
    fn dd_trashes_the_cursor_workspace_and_u_ctrl_r_undo_and_redo_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_menu(cx);
        let sent = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
            wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox))
        };
        let state = |s| Call::ProjectUpdate {
            project_id: 2,
            starred: None,
            collection: None,
            state: Some(s),
        };
        // Rows newest first: beta (2) has the cursor.
        cx.simulate_keystrokes("d d");
        assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Trashed)]);
        cx.simulate_keystrokes("u");
        assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Active)]);
        let toast = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.toast.clone());
        assert_eq!(toast.as_deref(), Some("undid trash beta"));
        cx.simulate_keystrokes("ctrl-r");
        assert_eq!(sent(&wb, cx), [state(clerse_protocol::ItemState::Trashed)]);
        assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Menu);
    }

    #[gpui::test]
    fn a_click_moves_the_cursor_then_opens_and_a_ui_control_sends_nothing(cx: &mut TestAppContext) {
        let (wb, cx) = open_menu(cx);
        let ws = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.ws)
        };
        // Rows: newest first, so row 1 is alpha (project 1).
        let at = center(cx, "ws-row-1");
        cx.simulate_click(at, Modifiers::default());
        assert_eq!(ws(&wb, cx), Some(1), "first click: the cursor");
        assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Menu);
        // A filter chip opens its dropdown; nothing goes to the daemon.
        let chip = center(cx, "filter-chip-0");
        cx.simulate_click(chip, Modifiers::default());
        let (open, sent) = wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            (
                l.model.menu.ui.open.is_some(),
                std::mem::take(&mut l.outbox),
            )
        });
        assert!(open);
        assert!(sent.is_empty(), "{sent:?}");
        // Click outside closes it; a second click on the cursor row opens the workspace.
        cx.simulate_keystrokes("escape");
        let at = center(cx, "ws-row-1");
        cx.simulate_click(at, Modifiers::default());
        assert_eq!(wb.read_with(cx, |t, _| t.view()), View::Canvas);
    }

    #[gpui::test]
    fn b_and_the_chevron_collapse_the_sidebar_and_the_choice_is_saved(cx: &mut TestAppContext) {
        let (wb, cx) = open_menu(cx);
        let file =
            std::env::temp_dir().join(format!("clerse-ui-prefs-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        wb.update(cx, |t, _| {
            t.live_mut().unwrap().model.load_prefs(file.clone())
        });
        let width = |cx: &mut gpui::VisualTestContext| {
            cx.debug_bounds("menu-sidebar").expect("sidebar").size.width
        };
        let saved = || crate::prefs::UiPrefs::load(&file).sidebar_collapsed;
        assert_eq!(width(cx), px(fit::SIDEBAR_W));
        cx.simulate_keystrokes("b");
        assert_eq!(width(cx), px(fit::SIDEBAR_ICONS_W));
        assert!(saved());
        // The chevron sits past the icon column and expands it again. (The brand block slides
        // with the sidebar: let it land first, animations run on the real clock.)
        std::thread::sleep(std::time::Duration::from_millis(400));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let at = center(cx, "menu-sidebar-toggle");
        cx.simulate_click(at, Modifiers::default());
        assert_eq!(width(cx), px(fit::SIDEBAR_W));
        assert!(!saved());
        let _ = std::fs::remove_file(&file);
    }

    #[gpui::test]
    fn i_and_the_chevrons_collapse_the_side_card_to_a_strip_and_the_choice_is_saved(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open_menu(cx);
        let file =
            std::env::temp_dir().join(format!("clerse-ui-details-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        wb.update(cx, |t, _| {
            t.live_mut().unwrap().model.load_prefs(file.clone())
        });
        let saved = || crate::prefs::UiPrefs::load(&file).details_collapsed;
        // Let a slide finish: the card's width is at its end only once the clock has run.
        let settle = |cx: &mut gpui::VisualTestContext| {
            // (gpui animations run on the real clock, not the executor's.)
            std::thread::sleep(std::time::Duration::from_millis(400));
            cx.update(|w, _| w.refresh());
            cx.run_until_parked();
        };
        let width = |cx: &mut gpui::VisualTestContext| {
            cx.debug_bounds("menu-side-card").expect("card").size.width
        };
        // Home has a side card once a workspace is under the cursor (alpha, from the model).
        assert_eq!(width(cx), px(352.));
        assert!(
            cx.debug_bounds("menu-details-toggle").is_some(),
            "hide button"
        );
        cx.simulate_keystrokes("i");
        settle(cx);
        assert_eq!(width(cx), px(fit::STRIP_W));
        assert!(saved());
        // The strip's button opens it again.
        let at = center(cx, "menu-details-toggle");
        cx.simulate_click(at, Modifiers::default());
        settle(cx);
        assert_eq!(width(cx), px(352.));
        assert!(!saved());
        // The card's own chevron closes it; typing `i` into the filter is text, not the toggle.
        let at = center(cx, "menu-details-toggle");
        cx.simulate_click(at, Modifiers::default());
        settle(cx);
        assert_eq!(width(cx), px(fit::STRIP_W));
        cx.simulate_keystrokes("i");
        settle(cx);
        cx.simulate_keystrokes("/ i");
        settle(cx);
        assert_eq!(
            width(cx),
            px(352.),
            "the first i opened it; the typed one did not close it"
        );
        let _ = std::fs::remove_file(&file);
    }

    #[gpui::test]
    fn the_palette_drops_from_the_top_bar_over_a_live_screen(cx: &mut TestAppContext) {
        let (_, cx) = open_menu(cx);
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.simulate_keystrokes("ctrl-k");
        // (gpui animations run on the real clock: let the 200 ms reveal finish.)
        std::thread::sleep(std::time::Duration::from_millis(300));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let want = fit::palette_drop(1000., &fit::menu(1600., Some(352.)));
        let b = cx.debug_bounds("menu-palette-drop").expect("palette");
        assert_eq!(
            (b.origin.x, b.origin.y, b.size.width, b.size.height),
            (px(want.x), px(want.y), px(want.w), px(want.h))
        );
    }

    #[gpui::test]
    fn hovering_a_collapsed_row_opens_its_bulge_and_leaving_closes_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_menu(cx);
        cx.simulate_keystrokes("b");
        // Let the slide end first: its wrapper leaving the tree resets the bulge's hover state,
        // which made this test flaky.
        std::thread::sleep(std::time::Duration::from_millis(450));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(450));
        cx.run_until_parked();
        assert!(cx.debug_bounds("menu-bulge").is_none());
        // Row 1 is the first workspace.
        let row = cx.debug_bounds("menu-icon-row-1").expect("row").center();
        cx.simulate_mouse_move(row, None, Modifiers::default());
        let b = cx.debug_bounds("menu-bulge").expect("bulge open");
        // Its body starts at the sidebar's right edge (after the 12 px lead) and is 52 px tall
        // plus the two fillets.
        assert_eq!(b.origin.x + px(BULGE_LEAD), px(fit::SIDEBAR_ICONS_W));
        assert_eq!(b.size.height, px(BULGE_H + 2. * BULGE_FILLET));
        // The pointer can walk from the icon onto the bulge without it closing.
        let onto = gpui::point(px(fit::SIDEBAR_ICONS_W + 20.), row.y);
        cx.simulate_mouse_move(onto, None, Modifiers::default());
        cx.run_until_parked();
        // (`debug_bounds` keeps the last drawn box, so it cannot show the bulge is still there:
        // ask the view whose row is open.)
        let hot = |wb: &Entity<Workbench>, cx: &mut gpui::VisualTestContext| {
            wb.read_with(cx, |t, cx| {
                t.menu_view.as_ref().unwrap().read(cx).side_hot()
            })
        };
        assert_eq!(hot(&wb, cx), Some(1));
        // Out over the main card: closed.
        let away = gpui::point(px(700.), px(500.));
        cx.simulate_mouse_move(away, None, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(hot(&wb, cx), None);
    }

    #[gpui::test]
    fn a_finished_slide_does_not_replay_and_a_stale_hot_row_is_dropped(cx: &mut TestAppContext) {
        let (wb, cx) = open_menu(cx);
        cx.simulate_keystrokes("b");
        std::thread::sleep(std::time::Duration::from_millis(450));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        // Any later redraw (reopen, a resize that un-draws the animated element) draws the settled
        // layout at once, not from 240 again.
        cx.simulate_resize(size(px(1600.), px(900.)));
        cx.simulate_keystrokes("tab tab");
        cx.run_until_parked();
        let card = cx.debug_bounds("menu-main-card").expect("card");
        assert_eq!(card.origin.x, px(fit::SIDEBAR_ICONS_W), "reopened");
        cx.simulate_resize(size(px(900.), px(900.)));
        cx.run_until_parked();
        cx.simulate_resize(size(px(1600.), px(900.)));
        cx.run_until_parked();
        let card = cx.debug_bounds("menu-main-card").expect("card");
        assert_eq!(
            card.origin.x,
            px(fit::SIDEBAR_ICONS_W),
            "resized across 960"
        );
        // A hot row left over from before the menu closed is dropped, wherever the pointer is.
        let row = cx.debug_bounds("menu-icon-row-1").expect("row").center();
        cx.simulate_mouse_move(row, None, Modifiers::default());
        let view = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
        assert_eq!(view.read_with(cx, |v, _| v.side_hot()), Some(1));
        cx.simulate_keystrokes("tab");
        cx.simulate_mouse_move(gpui::point(px(200.), px(300.)), None, Modifiers::default());
        cx.simulate_keystrokes("tab");
        assert_eq!(view.read_with(cx, |v, _| v.side_hot()), None);
    }

    #[gpui::test]
    fn the_details_card_does_not_slide_from_a_card_that_was_never_drawn(cx: &mut TestAppContext) {
        let (_, cx) = open_menu(cx);
        cx.simulate_resize(size(px(1000.), px(800.)));
        cx.run_until_parked();
        // 1000 px with the full sidebar: the card does not fit, the strip does.
        cx.simulate_keystrokes("i");
        let w = cx.debug_bounds("menu-side-card").expect("card").size.width;
        assert!(w <= px(352.), "{w:?}");
        assert!(
            cx.debug_bounds("menu-main-card").expect("main").size.width >= px(560.),
            "the main card is never squeezed below its minimum"
        );
    }

    #[gpui::test]
    fn a_click_on_the_bulge_does_not_also_click_the_table_row_under_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_menu(cx);
        cx.simulate_keystrokes("b");
        // Let the collapse slide end first (its wrapper leaves the tree when it does, which
        // would swallow a click that straddles it).
        std::thread::sleep(std::time::Duration::from_millis(450));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        // Every Click the menu emits, to check the bulge's click is the only one.
        let got = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
        let sink = got.clone();
        let menu = wb.read_with(cx, |t, _| t.menu_view.clone().unwrap());
        cx.update(|_, cx| {
            cx.subscribe(&menu, move |_, c: &Click, _| {
                sink.borrow_mut().push(c.clone())
            })
            .detach()
        });
        let mut seen = vec![];
        // Rewritten: the sidebar has four nav rows (Home, Starred, Archive, Trash), so the
        // first two workspaces are rows 4 and 5. Rewritten again: a workspace row now opens its
        // canvas on one click, so the Hub is reopened before the second row, and the check is
        // on the emitted clicks rather than the cursor the click used to leave behind.
        for row in [4, 5] {
            // Back to Home (the table), then hover sidebar row `row` and click its bulge.
            if wb.read_with(cx, |t, _| t.view()) != View::Menu {
                cx.simulate_keystrokes("tab");
            }
            wb.update(cx, |t, _| {
                let l = t.live_mut().unwrap();
                l.model.menu.screen = crate::menu_live::MenuScreen::Home;
            });
            cx.run_until_parked();
            let at = cx
                .debug_bounds(["menu-icon-row-4", "menu-icon-row-5"][row - 4])
                .expect("row")
                .center();
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.run_until_parked();
            let b = cx.debug_bounds("menu-bulge").expect("bulge open");
            // Over the bulge's body, to the right of the label's start: inside the main card,
            // where the workspace table's rows are.
            // (Row 5's bulge body overlaps the first table row from its middle down.)
            let on = gpui::point(b.origin.x + px(BULGE_LEAD + 30.), b.center().y + px(15.));
            got.borrow_mut().clear();
            cx.simulate_click(on, Modifiers::default());
            cx.run_until_parked();
            // Only the sidebar row's click: had it fallen through to the table row beneath, a
            // `Click::Row` would follow it.
            assert_eq!(*got.borrow(), [Click::Nav(row)], "row {row}");
            let (view, project) =
                wb.read_with(cx, |t, _| (t.view(), t.live_ref().unwrap().model.project));
            assert_eq!(view, View::Canvas, "row {row} opens its workspace");
            seen.push(project);
        }
        assert_ne!(seen[0], seen[1], "{seen:?}");
    }
}
