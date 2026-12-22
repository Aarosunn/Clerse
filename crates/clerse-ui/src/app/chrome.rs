//! Frame chrome around the canvas: clay frame notches, rail, crumb, bottom bar, minimap and the
//! "sample data" tag. Chrome does not zoom; geometry is design px of the window (rem 16).

use clerse_theme::{
    components::{self as ui, BarAction, FrameNotch, MapMark, TileState},
    tokens::*,
};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, IntoElement, MouseButton, WeakEntity, Window, div, prelude::*,
};

use super::workbench::{ADD_ROWS, Toggle, Workbench};

use crate::canvas::fit::{
    self, BAR_DEPTH, CRUMB_DEPTH, MAP_H, MAP_TAB_H, MAP_TAB_W, MapFit, Popouts, popout_start,
};
use crate::canvas::paint::Camera;
use crate::canvas::scene::{Rect, Scene, WinId};

/// Largest minimap world-to-map scale (canvas-1: the 511 px main window is a 31 px tile).
const MAP_SCALE: f32 = 0.06;
/// Room kept round the minimap's content inside its body (artifact `drawMap` `pad`).
const MAP_PAD: f32 = 4.;

pub use fit::canvas_rect;

pub fn notches(c: Rect, p: Popouts) -> Vec<FrameNotch> {
    let mut v = vec![
        ui::top_popout(popout_start(c, p.crumb_len), p.crumb_len, CRUMB_DEPTH),
        ui::bottom_popout(popout_start(c, p.bar_len), p.bar_len, BAR_DEPTH),
    ];
    match p.minimap {
        MapFit::Open { w } => v.push(ui::corner_popout(w, MAP_H)),
        MapFit::Tab => v.push(ui::corner_tab_popout(MAP_TAB_W, MAP_TAB_H)),
        MapFit::None => {}
    }
    v
}

pub fn crumb_text(scene: &Scene, i: usize) -> String {
    scene
        .crumb
        .get(i)
        .map(|c| c.text.clone())
        .unwrap_or_default()
}

/// A click that the workbench answers.
fn click(
    on: &WeakEntity<Workbench>,
    f: impl Fn(&mut Workbench, &mut Window, &mut Context<Workbench>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let on = on.clone();
    move |w, cx| {
        on.update(cx, |t, cx| f(t, w, cx)).ok();
    }
}

/// The rail's Add drawer.
#[derive(Clone, Copy, PartialEq)]
pub enum Drawer {
    Closed,
    Open,
    /// It slides back into the rail.
    Leaving,
}

#[derive(PartialEq)]
pub struct RailShows {
    pub inbox: u32,
    pub offline: bool,
    pub logo_turn: u64,
    pub drawer: Drawer,
    /// Its buttons do something.
    pub live: bool,
}

pub fn rail(s: &RailShows, on: &WeakEntity<Workbench>, _: &mut Window, _: &mut App) -> AnyElement {
    let rail = ui::rail((s.inbox > 0).then_some(s.inbox))
        .disconnected(s.offline)
        .logo_turn(s.logo_turn);
    let rail = match s.drawer {
        Drawer::Closed => rail,
        Drawer::Open => {
            let pick = on.clone();
            rail.add_drawer(
                ADD_ROWS.to_vec(),
                move |i, w, cx| {
                    pick.update(cx, |t, cx| t.add_pick(i, w, cx)).ok();
                },
                click(on, |t, _, cx| t.close_add(cx)),
            )
        }
        Drawer::Leaving => rail.add_drawer_leaving(ADD_ROWS.to_vec()),
    };
    if !s.live {
        return rail.into_any_element();
    }
    let on = on.clone();
    rail.on_action(move |a, w, cx| {
        on.update(cx, |t, cx| t.rail(a, w, cx)).ok();
    })
    .into_any_element()
}

#[derive(PartialEq)]
pub struct CrumbShows {
    /// Workspace, chat, branch.
    pub texts: [String; 3],
    /// What stands in the chat's title while `/clear` plays, if not its name, and how strongly.
    pub title: (Option<gpui::SharedString>, f32),
    pub canvas: Rect,
    pub len: f32,
    pub switcher_open: bool,
    /// The workspace and the chat's title are buttons.
    pub live: bool,
}

/// `field`: the chat's name being edited in its place.
pub fn crumb(
    s: &CrumbShows,
    field: Option<ui::NameField>,
    on: &WeakEntity<Workbench>,
) -> AnyElement {
    let [workspace, chat, branch] = &s.texts;
    let mut crumb = ui::crumb(
        workspace,
        s.title.0.as_ref().map_or(chat.as_str(), |t| t.as_str()),
        branch,
    )
    .max_w(s.len)
    .switcher_open(s.switcher_open)
    .title_opacity(s.title.1)
    .title_field(field);
    if s.live {
        // The menu's home is where the workspace list lives.
        crumb = crumb.on_workspace(click(on, |t, w, cx| t.crumb_home(w, cx)));
        let on = on.clone();
        crumb = crumb.on_thread(move |clicks, w, cx| {
            on.update(cx, |t, cx| t.switcher_clicked(clicks, w, cx))
                .ok();
        });
    }
    // Occlude: a window drawn under the crumb must not take its presses (Verify A item 3).
    let at = s.canvas.x + popout_start(s.canvas, s.len);
    ui::popout((at, s.canvas.y, s.len, CRUMB_DEPTH))
        .id("crumb-popout")
        .occlude()
        .child(crumb)
        .into_any_element()
}

/// How the minimap draws the world (artifact `drawMap`): every drawn window and the visible
/// world fit its body with [`MAP_PAD`] round them, centred, at a scale of at most [`MAP_SCALE`].
/// Map points are relative to the body's top-left corner, which sits at `body` on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapProjection {
    body: Rect,
    scale: f32,
    /// The map point of world (0, 0).
    origin: (f32, f32),
}

impl MapProjection {
    /// Fit world `rects` and the visible world `view` into map body `body` (screen px).
    pub fn fit(body: Rect, rects: impl IntoIterator<Item = Rect>, view: Rect) -> Self {
        let (mut l, mut t, mut r, mut b) = (view.x, view.y, view.x + view.w, view.y + view.h);
        for w in rects {
            (l, t) = (l.min(w.x), t.min(w.y));
            (r, b) = (r.max(w.x + w.w), b.max(w.y + w.h));
        }
        let scale = MAP_SCALE
            .min((body.w - 2. * MAP_PAD) / (r - l))
            .min((body.h - 2. * MAP_PAD) / (b - t));
        let origin = (
            (body.w - (r - l) * scale) / 2. - l * scale,
            (body.h - (b - t) * scale) / 2. - t * scale,
        );
        MapProjection {
            body,
            scale,
            origin,
        }
    }

    /// World rect `r` on the map (relative to the body).
    pub fn to_map(&self, r: Rect) -> (f32, f32, f32, f32) {
        (
            self.origin.0 + r.x * self.scale,
            self.origin.1 + r.y * self.scale,
            r.w * self.scale,
            r.h * self.scale,
        )
    }

    /// The pan that centres canvas `c` (at `zoom`) on the world point drawn at screen point
    /// `at` on the map.
    pub fn pan_to(&self, c: Rect, zoom: f32, at: (f32, f32)) -> (f32, f32) {
        let world = (
            (at.0 - self.body.x - self.origin.0) / self.scale,
            (at.1 - self.body.y - self.origin.1) / self.scale,
        );
        (
            c.x + c.w / 2. - world.0 * zoom,
            c.y + c.h / 2. - world.1 * zoom,
        )
    }
}

#[derive(PartialEq)]
pub struct BarShows {
    /// Always the same one, so a new zoom is no other bar.
    pub percent: ui::Percent,
    pub focus: bool,
    pub canvas: Rect,
    pub len: f32,
}

pub fn bottom_bar(
    s: &BarShows,
    on: &WeakEntity<Workbench>,
    _: &mut Window,
    _: &mut App,
) -> AnyElement {
    let (c, on) = (s.canvas, on.clone());
    let act = move |a: BarAction, w: &mut Window, cx: &mut App| {
        on.update(cx, |t, cx| match a {
            BarAction::ZoomIn => t.zoom_step(1., w, cx),
            BarAction::ZoomOut => t.zoom_step(-1., w, cx),
            BarAction::ZoomReset => t.zoom_step(0., w, cx),
            BarAction::Focus => t.toggle(Toggle::Focus, cx),
        })
        .ok();
    };
    ui::popout((
        c.x + popout_start(c, s.len),
        c.y + c.h - BAR_DEPTH,
        s.len,
        BAR_DEPTH,
    ))
    .child(
        ui::bottom_bar(s.percent.clone())
            .focus(s.focus)
            .on_action(act),
    )
    .into_any_element()
}

pub fn sample_tag() -> AnyElement {
    div()
        .absolute()
        .top(u(31.))
        .right(u(36.))
        .child(ui::text(TYPE_TAB_META, TEXT_FAINT).child("sample data"))
        .into_any_element()
}

/// The minimap's header, or its folded "Map +" tab.
#[derive(PartialEq)]
pub struct MapHeadShows {
    /// The canvas's bottom right corner.
    pub corner: (f32, f32),
    /// The open map's width.
    pub open: Option<f32>,
    /// A click on the header's dash, or on the tab, folds or opens the map. With no room it stays
    /// a tab (artifact `toggleMap`).
    pub flips: bool,
}

pub fn map_head(
    s: &MapHeadShows,
    on: &WeakEntity<Workbench>,
    _: &mut Window,
    _: &mut App,
) -> AnyElement {
    let ((right, bottom), flips) = (s.corner, s.flips);
    let toggle: ui::Handler = Rc::new(click(on, move |t, _, cx| {
        if flips {
            t.toggle(Toggle::Minimap, cx);
        }
    }));
    match s.open {
        // Artifact `.pmap-hd`: 18 in, 10 down, 38 narrower than the map.
        Some(w) => ui::popout((right - w + 18., bottom - MAP_H + 10., w - 38., 22.))
            .justify_between()
            .child(ui::minimap_header_on(false, Some(toggle)).w_full()),
        // The whole tab is the button (UX page `.pmap.mini` onclick); its "Map" label sits
        // centred in the 76 x 44 tab (`.pmap.mini .pmap-hd`).
        None => ui::popout((right - MAP_TAB_W, bottom - MAP_TAB_H, MAP_TAB_W, MAP_TAB_H)).child(
            ui::minimap_header_on(true, Some(toggle))
                .size_full()
                .py(u(11.)),
        ),
    }
    .into_any_element()
}

/// The open minimap under its header, `w` wide: the drawn windows and the visible world's outline
/// ([`MapProjection`]). A press on it centres the canvas there.
/// `rects`: this frame's drawn window rects (`select::drawn_rects`). `frozen`: the projection the
/// drag on the map began with, kept while it goes on (C13; `docs/artifact/ux.html` `drawMap`:
/// `if (mapDrag) ({ S, ox, oy } = mapDrag)`).
pub fn minimap(
    scene: &Scene,
    rects: &[(WinId, Rect)],
    camera: Camera,
    c: Rect,
    w: f32,
    frozen: Option<MapProjection>,
    on: WeakEntity<Workbench>,
) -> AnyElement {
    let (right, bottom) = (c.x + c.w, c.y + c.h);
    // The body below the header (artifact `.pmap-body`: 10 in, 34 down, 104 tall).
    let clip = Rect {
        x: right - w + 10.,
        y: bottom - MAP_H + 34.,
        w: w - 20.,
        h: MAP_H - 44.,
    };
    let view = camera.visible(c);
    let proj =
        frozen.unwrap_or_else(|| MapProjection::fit(clip, rects.iter().map(|&(_, r)| r), view));
    let by_id: std::collections::HashMap<WinId, &crate::canvas::scene::Win> =
        scene.windows.iter().map(|w| (w.id, w)).collect();
    let mark = |&(id, r): &(WinId, Rect)| {
        if by_id.get(&id)?.folded {
            let (x, y, w, _) = proj.to_map(r);
            return Some(MapMark::Lines { x, w, ys: vec![y] });
        }
        // Tiles start below the tab; the selected window is the bright one, every other the
        // same (artifact `i.a` / `i.v`).
        let (tab, state) = if scene.selected == Some(id) {
            (TAB_SELECTED, TileState::Active)
        } else {
            (TAB_WINDOW, TileState::InView)
        };
        let body = Rect {
            y: r.y + tab,
            h: (r.h - tab).max(1. / proj.scale),
            ..r
        };
        Some(MapMark::Tile(proj.to_map(body), state))
    };
    let marks = rects.iter().filter_map(mark).collect();
    div()
        .absolute()
        .left(u(clip.x))
        .top(u(clip.y))
        .w(u(clip.w))
        .h(u(clip.h))
        .overflow_hidden()
        .child(ui::minimap_marks(marks, proj.to_map(view)))
        .id("minimap")
        .cursor(gpui::CursorStyle::Crosshair)
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            on.update(cx, |t, cx| {
                t.map_drag = Some(proj);
                t.minimap_to(e.position, proj, w, cx);
            })
            .ok();
        })
        .into_any_element()
}

/// Zoom label: the scene's percent at camera scale 1.0 (ADR 0004 D3), scaled by the camera.
pub fn zoom_label(scene: &Scene, camera: Camera) -> u32 {
    (scene.zoom_percent as f32 * camera.zoom).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn a_click_on_the_minimap_centres_that_point() {
        let c = canvas_rect(1600., 1000.);
        let body = rect(1300., 900., 230., 104.);
        // Small content: drawn at the largest scale, centred in the body.
        let view = rect(0., 0., 1000., 600.);
        let p = MapProjection::fit(body, [], view);
        let (x, y, w, h) = p.to_map(view);
        assert_eq!((w, h), (60., 36.));
        assert_eq!((x, y), ((230. - 60.) / 2., (104. - 36.) / 2.));
        // Clicking the view's centre on the map centres the canvas on the view's centre.
        let at = (body.x + x + w / 2., body.y + y + h / 2.);
        let (px, py) = p.pan_to(c, 1., at);
        assert!((px + 500. - (c.x + c.w / 2.)).abs() < 1e-3, "{px}");
        assert!((py + 300. - (c.y + c.h / 2.)).abs() < 1e-3, "{py}");
        // 6 map px right is 100 world px: the canvas pans 100 px left (200 at zoom 2).
        let (x2, _) = p.pan_to(c, 1., (at.0 + 6., at.1));
        assert!((x2 - px + 100.).abs() < 1e-3, "{x2}");
        let (x3, _) = p.pan_to(c, 2., (at.0 + 6., at.1));
        let (x4, _) = p.pan_to(c, 2., at);
        assert!((x3 - x4 + 200.).abs() < 1e-3);
    }

    /// C28 (artifact `drawMap`): windows far apart shrink the map's scale so every window and
    /// the visible world fit the body, 4 px in from its edges.
    #[test]
    fn the_minimap_fits_every_window_and_the_view() {
        let body = rect(0., 0., 230., 104.);
        let view = rect(0., 0., 1000., 600.);
        let far = rect(4000., 2000., 500., 400.);
        let p = MapProjection::fit(body, [far], view);
        let s = (222f32 / 4500.).min(96. / 2400.);
        let (x, y, w, h) = p.to_map(rect(0., 0., 4500., 2400.));
        assert!((w - 4500. * s).abs() < 1e-3 && (h - 2400. * s).abs() < 1e-3);
        assert!(
            (x - (230. - w) / 2.).abs() < 1e-3 && (y - 4.).abs() < 1e-3,
            "{x} {y}"
        );
    }
}
