//! The menu screens (menu-1..4) and the two overlays (misc-5, misc-7) as one root view.
//!
//! Layout contract: `MenuView` draws the top bar, sidebar, the main card (rounded `MENU_CARD`
//! surface), the optional side card and the status line. The main card's content gets 28 px side
//! padding and 22 px top padding from here; a side card's content gets NONE (it pads itself, so
//! its tab divider can run edge to edge). Each screen module returns only that content.

use crate::menu::*;
use crate::menu_fixtures;
use crate::views::Workbench;
use crate::views::canvas::size_f;
use crate::views::fit::{self, MenuFit};
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, div,
};

pub mod columns;
pub mod files;
pub mod home;
pub mod inbox;
pub mod organize;
pub mod palette;
pub mod settings;
pub mod shell;
pub mod table;

pub struct MenuView {
    scene: MenuScene,
    /// The canvas-1 scene behind the palette (misc-5).
    canvas: Option<Entity<Workbench>>,
}

impl MenuView {
    pub fn new(scene: MenuScene, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let canvas = (scene.backdrop == Backdrop::Canvas1)
            .then(|| crate::fixtures::load("canvas-1"))
            .flatten()
            .map(|s| cx.new(|cx| Workbench::new(s, window, cx)));
        Self { scene, canvas }
    }

    /// A menu drawing live data: the scene comes from `menu_live::scene(&live, &state)` and is
    /// replaced with [`MenuView::set_scene`] whenever either changes. Keys go to
    /// `menu_live::key` in the caller, which performs the returned `Action`; this view only draws.
    pub fn live(scene: MenuScene) -> Self {
        Self {
            scene,
            canvas: None,
        }
    }

    pub fn set_scene(&mut self, scene: MenuScene, cx: &mut Context<Self>) {
        if self.scene != scene {
            self.scene = scene;
            cx.notify();
        }
    }
}

/// An overlay in a `w` x `h` window: at its mockup place at 1600 x 1000 (palette 360,132;
/// settings 240,84), centred and at most the window minus margins otherwise (`fit::overlay`).
fn overlay_at(o: &Overlay, (w, h): (f32, f32)) -> AnyElement {
    let (r, el) = match o {
        Overlay::Palette(p) => {
            let r = fit::overlay(w, h, palette::SIZE, 132.);
            (r, palette::overlay(p, (r.w, r.h)))
        }
        Overlay::Settings(s) => {
            let r = fit::overlay(w, h, settings::SIZE, 84.);
            (r, settings::overlay(s, (r.w, r.h)))
        }
    };
    div()
        .absolute()
        .left(u(r.x))
        .top(u(r.y))
        .child(el)
        .into_any_element()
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

/// `s` in a window `w` px wide.
fn screen(s: &Screen, w: f32) -> AnyElement {
    let m: MenuFit = fit::menu(w, side_w(s));
    // Columns is full-bleed: it pads its own header.
    let bleed = matches!(s.main, Main::Columns(_));
    let inner = if bleed {
        m.main_w
    } else {
        m.main_w - fit::MAIN_PAD
    };
    let main = match &s.main {
        Main::Home(h) => home::main(h, inner),
        Main::Columns(c) => columns::main(c, inner),
        Main::Files(f) => files::main(f, inner),
        Main::Organize(o) => organize::main(o, inner),
        Main::Inbox(i) => inbox::main(i),
    };
    let side = s.side.as_ref().filter(|_| m.side).map(|side| match side {
        Side::Workspace(w) => home::side(w),
        Side::File(f) => files::side(f),
        Side::Move(m) => organize::side(m),
        Side::Request(r) => inbox::side(r),
    });
    let side_w = side_w(s).unwrap_or(0.);
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(color(MENU_APP))
        .child(shell::top_bar(&s.shell.top, m.icons))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(
                    shell::sidebar(&s.shell.sidebar, m.icons)
                        .debug_selector(|| "menu-sidebar".into()),
                )
                .child(
                    card()
                        .debug_selector(|| "menu-main-card".into())
                        .flex_1()
                        .min_w_0()
                        .child({
                            let pad = div().flex_1().min_h_0();
                            let pad = if bleed {
                                pad
                            } else {
                                pad.px(u(28.)).pt(u(22.)).pb(u(21.))
                            };
                            // Padding does not clip: the inner box ends where rows must cut.
                            pad.child(div().size_full().overflow_hidden().child(main))
                        })
                        .child(shell::status(&s.shell.status, m.main_w)),
                )
                .children(side.map(|side| {
                    card()
                        .w(u(side_w))
                        .debug_selector(|| "menu-side-card".into())
                        .flex_none()
                        .ml(u(12.))
                        .mr(u(16.))
                        .child(side)
                }))
                .when_no_side(side_w == 0. || !m.side),
        )
        .into_any_element()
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
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let size = size_f(window.viewport_size());
        let root = div().size_full().relative();
        if self.scene.backdrop == Backdrop::Live {
            // Over a live screen, or (no screen) over whatever the caller draws behind: the
            // canvas, so no background of our own.
            let root = match &self.scene.screen {
                Some(s) => root
                    .bg(color(MENU_APP))
                    .child(screen(s, size.0))
                    .child(menu_scrim()),
                None => root.child(canvas_scrim()),
            };
            return root.children(self.scene.overlay.as_ref().map(|o| overlay_at(o, size)));
        }
        let root = root.bg(color(MENU_APP));
        match (&self.scene.screen, &self.scene.overlay) {
            (Some(s), _) => root.child(screen(s, size.0)),
            (None, overlay) => {
                let back = match (self.scene.backdrop, &self.canvas) {
                    (Backdrop::Menu1, _) => menu_fixtures::load("menu-1")
                        .and_then(|m| m.screen)
                        .map(|s| screen(&s, size.0)),
                    (Backdrop::Canvas1, Some(c)) => Some(c.clone().into_any_element()),
                    _ => None,
                };
                root.children(back)
                    .child(if self.scene.backdrop == Backdrop::Canvas1 {
                        canvas_scrim()
                    } else {
                        menu_scrim()
                    })
                    .children(overlay.as_ref().map(|o| overlay_at(o, size)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, px, size};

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
}
