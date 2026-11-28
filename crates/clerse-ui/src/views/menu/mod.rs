//! The menu screens (menu-1..4) and the two overlays (misc-5, misc-7) as one root view.
//!
//! Layout contract: `MenuView` draws the top bar, sidebar, the main card (rounded `MENU_CARD`
//! surface), the optional side card and the status line. The main card's content gets 28 px side
//! padding and 22 px top padding from here; a side card's content gets NONE (it pads itself, so
//! its tab divider can run edge to edge). Each screen module returns only that content.

use crate::menu::*;
use crate::menu_fixtures;
use crate::views::Workbench;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window,
    div,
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

/// An overlay at its mockup origin (design px), sized by its module.
fn overlay_at(o: &Overlay) -> AnyElement {
    let (x, y, el) = match o {
        Overlay::Palette(p) => (360., 132., palette::overlay(p)),
        Overlay::Settings(s) => (240., 84., settings::overlay(s)),
    };
    div()
        .absolute()
        .left(u(x))
        .top(u(y))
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

fn screen(s: &Screen) -> AnyElement {
    let main = match &s.main {
        Main::Home(h) => home::main(h),
        Main::Columns(c) => columns::main(c),
        Main::Files(f) => files::main(f),
        Main::Organize(o) => organize::main(o),
        Main::Inbox(i) => inbox::main(i),
    };
    let side = s.side.as_ref().map(|side| match side {
        Side::Workspace(w) => home::side(w),
        Side::File(f) => files::side(f),
        Side::Move(m) => organize::side(m),
        Side::Request(r) => inbox::side(r),
    });
    // Card widths from the mockups: menu-1/3/4 side 352, misc-6 request pane 692.
    let side_w = if matches!(s.side, Some(Side::Request(_))) {
        692.
    } else {
        352.
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(color(MENU_APP))
        .child(shell::top_bar(&s.shell.top))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(shell::sidebar(&s.shell.sidebar))
                .child(
                    card()
                        .flex_1()
                        .min_w_0()
                        .child({
                            // Columns is full-bleed: it pads its own header.
                            let bleed = matches!(s.main, Main::Columns(_));
                            let pad = div().flex_1().min_h_0();
                            let pad = if bleed {
                                pad
                            } else {
                                pad.px(u(28.)).pt(u(22.)).pb(u(21.))
                            };
                            // Padding does not clip: the inner box ends where rows must cut.
                            pad.child(div().size_full().overflow_hidden().child(main))
                        })
                        .child(shell::status(&s.shell.status)),
                )
                .children(side.map(|side| {
                    card()
                        .w(u(side_w))
                        .flex_none()
                        .ml(u(12.))
                        .mr(u(16.))
                        .child(side)
                }))
                .when_no_side(s.side.is_none()),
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
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().relative();
        if self.scene.backdrop == Backdrop::Live {
            // Over a live screen, or (no screen) over whatever the caller draws behind: the
            // canvas, so no background of our own.
            let root = match &self.scene.screen {
                Some(s) => root
                    .bg(color(MENU_APP))
                    .child(screen(s))
                    .child(menu_scrim()),
                None => root.child(canvas_scrim()),
            };
            return root.children(self.scene.overlay.as_ref().map(overlay_at));
        }
        let root = root.bg(color(MENU_APP));
        match (&self.scene.screen, &self.scene.overlay) {
            (Some(s), _) => root.child(screen(s)),
            (None, overlay) => {
                let back = match (self.scene.backdrop, &self.canvas) {
                    (Backdrop::Menu1, _) => menu_fixtures::load("menu-1")
                        .and_then(|m| m.screen)
                        .map(|s| screen(&s)),
                    (Backdrop::Canvas1, Some(c)) => Some(c.clone().into_any_element()),
                    _ => None,
                };
                root.children(back)
                    .child(if self.scene.backdrop == Backdrop::Canvas1 {
                        canvas_scrim()
                    } else {
                        menu_scrim()
                    })
                    .children(overlay.as_ref().map(overlay_at))
            }
        }
    }
}
