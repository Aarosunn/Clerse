//! Frame chrome around the canvas: clay frame notches, rail, crumb, bottom bar, minimap and the
//! "sample data" tag. Chrome does not zoom; geometry is design px of the window (rem 16).

use clerse_theme::{
    components::{self as ui, BarAction, FrameNotch, TileState},
    tokens::*,
};
use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, MouseButton, Pixels, Point, Window, div, prelude::*};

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

fn crumb_text(scene: &Scene, i: usize) -> String {
    scene
        .crumb
        .get(i)
        .map(|c| c.text.clone())
        .unwrap_or_default()
}

/// A chrome click.
pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// `on_workspace`: a click on the workspace name; `on_thread`: a click on the chat title;
/// `field`: the chat's name being edited in its place; `title`: what stands in the chat's title
/// while `/clear` plays, if not the scene's, and how strongly.
pub fn crumb(
    scene: &Scene,
    c: Rect,
    len: f32,
    on_workspace: Option<Handler>,
    (on_thread, switcher_open): (Option<ui::ThreadHandler>, bool),
    field: Option<ui::NameField>,
    title: (Option<gpui::SharedString>, f32),
) -> AnyElement {
    let mut crumb = ui::crumb(
        &crumb_text(scene, 0),
        &(title.0).map_or_else(|| crumb_text(scene, 1), String::from),
        &crumb_text(scene, 2),
    )
    .max_w(len)
    .switcher_open(switcher_open)
    .title_opacity(title.1)
    .title_field(field);
    if let Some(f) = on_workspace {
        crumb = crumb.on_workspace(move |w, cx| f(w, cx));
    }
    if let Some(f) = on_thread {
        crumb = crumb.on_thread(move |n, w, cx| f(n, w, cx));
    }
    // Occlude: a window drawn under the crumb must not take its presses (Verify A item 3).
    ui::popout((c.x + popout_start(c, len), c.y, len, CRUMB_DEPTH))
        .id("crumb-popout")
        .occlude()
        .child(crumb)
        .into_any_element()
}

/// A press on the minimap at a screen point, with the projection the map was drawn with.
pub type MapPressHandler = Rc<dyn Fn(Point<Pixels>, MapProjection, &mut Window, &mut App)>;

/// Minimap clicks: the header's dash folds it (on the tab, the whole tab opens it); a press on
/// the map centres the canvas there, through the projection it was drawn with (the workbench
/// keeps that one frozen in `frozen` while the drag that starts with it goes on, C13).
pub struct MinimapInput {
    pub toggle: Handler,
    pub press: MapPressHandler,
    /// While dragging on the map, freeze the drawn projection to the one captured on press
    /// (`docs/artifact/ux.html` `drawMap`: `if (mapDrag) ({ S, ox, oy } = mapDrag)`).
    pub frozen: Option<MapProjection>,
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

pub fn bottom_bar(
    zoom_percent: u32,
    focus: bool,
    c: Rect,
    p: Popouts,
    on: impl Fn(BarAction, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let len = p.bar_len;
    ui::popout((
        c.x + popout_start(c, len),
        c.y + c.h - BAR_DEPTH,
        len,
        BAR_DEPTH,
    ))
    .child(ui::bottom_bar(zoom_percent).focus(focus).on_action(on))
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

/// Minimap, by its fit `p.minimap`: open, the header and the tiles of the drawn windows with
/// the visible world's outline ([`MapProjection`]); folded, its "Map +" tab.
/// `rects`: this frame's drawn window rects (`select::drawn_rects`).
pub fn minimap(
    scene: &Scene,
    rects: &[(WinId, Rect)],
    camera: Camera,
    c: Rect,
    p: Popouts,
    on: Option<MinimapInput>,
) -> Vec<AnyElement> {
    let (right, bottom) = (c.x + c.w, c.y + c.h);
    let (toggle, press, frozen) = on.map_or((None, None, None), |on| {
        (Some(on.toggle), Some(on.press), on.frozen)
    });
    let w = match p.minimap {
        MapFit::Open { w } => w,
        MapFit::Tab => {
            // The whole tab is the button (UX page `.pmap.mini` onclick); its "Map" label sits
            // centred in the 76 x 44 tab (`.pmap.mini .pmap-hd`).
            let tab = (right - MAP_TAB_W, bottom - MAP_TAB_H, MAP_TAB_W, MAP_TAB_H);
            return vec![
                ui::popout(tab)
                    .child(ui::minimap_header_on(true, toggle).size_full().py(u(11.)))
                    .into_any_element(),
            ];
        }
        MapFit::None => return vec![],
    };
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
    let mut body = div()
        .absolute()
        .left(u(clip.x))
        .top(u(clip.y))
        .w(u(clip.w))
        .h(u(clip.h))
        .overflow_hidden();
    let by_id: std::collections::HashMap<WinId, &crate::canvas::scene::Win> =
        scene.windows.iter().map(|w| (w.id, w)).collect();
    for &(id, r) in rects {
        let Some(w) = by_id.get(&id) else {
            continue;
        };
        if w.folded {
            let (x, y, ww, _) = proj.to_map(r);
            body = body.child(ui::minimap_lines(x, ww, &[y]));
            continue;
        }
        // Tiles start below the tab; the selected window is the bright one, every other the
        // same (artifact `i.a` / `i.v`).
        let (tab, state) = if scene.selected == Some(id) {
            (TAB_SELECTED, TileState::Active)
        } else {
            (TAB_WINDOW, TileState::InView)
        };
        let body_rect = Rect {
            y: r.y + tab,
            h: (r.h - tab).max(1. / proj.scale),
            ..r
        };
        body = body.child(ui::minimap_tile(proj.to_map(body_rect), state));
    }
    body = body.child(ui::minimap_viewport(proj.to_map(view)));
    let body = match press {
        Some(press) => body
            .id("minimap")
            .cursor(gpui::CursorStyle::Crosshair)
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                cx.stop_propagation();
                press(e.position, proj, w, cx)
            })
            .into_any_element(),
        None => body.into_any_element(),
    };
    vec![
        // Artifact `.pmap-hd`: 18 in, 10 down, 38 narrower than the map.
        ui::popout((right - w + 18., bottom - MAP_H + 10., w - 38., 22.))
            .justify_between()
            .child(ui::minimap_header_on(false, toggle).w_full())
            .into_any_element(),
        body,
    ]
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
