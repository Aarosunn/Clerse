//! Frame chrome around the canvas: clay frame notches, rail, crumb, bottom bar, minimap and the
//! "sample data" tag. Chrome does not zoom; geometry is design px of the window (rem 16).

use clerse_theme::{
    components::{self as ui, BarAction, FrameNotch, TileState},
    tokens::*,
};
use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, MouseButton, Pixels, Point, Window, div, prelude::*};

use crate::canvas::fit::{self, BAR_DEPTH, CRUMB_DEPTH, MAP_H, MAP_W, Popouts, popout_start};
use crate::canvas::paint::{Camera, intersects};
use crate::canvas::scene::{Rect, Scene, WinId};

/// Minimap world-to-map scale (canvas-1: the 511 px main window is a 31 px tile).
const MAP_SCALE: f32 = 0.06;

pub use fit::canvas_rect;

pub fn notches(c: Rect, p: Popouts) -> Vec<FrameNotch> {
    let mut v = vec![
        ui::top_popout(popout_start(c, p.crumb_len), p.crumb_len, CRUMB_DEPTH),
        ui::bottom_popout(popout_start(c, p.bar_len), p.bar_len, BAR_DEPTH),
    ];
    if p.minimap {
        v.push(ui::corner_popout(MAP_W, MAP_H));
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

/// `on_workspace`: a click on the workspace name; `on_thread`: a click on the chat title.
pub fn crumb(
    scene: &Scene,
    c: Rect,
    len: f32,
    on_workspace: Option<Handler>,
    on_thread: Option<ui::ThreadHandler>,
) -> AnyElement {
    let mut crumb = ui::crumb(
        &crumb_text(scene, 0),
        &crumb_text(scene, 1),
        &crumb_text(scene, 2),
    )
    .max_w(len);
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

/// A press at a screen point.
pub type PressHandler = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

/// Minimap clicks: the header's `m` / dash hides it; a press on the map centres the canvas there
/// (the workbench follows the drag that starts with it).
pub struct MinimapInput {
    pub hide: Handler,
    pub press: PressHandler,
}

/// The map's origin on screen: where world point (c.x, c.y) is drawn (see `minimap`).
fn map_origin(c: Rect) -> (f32, f32) {
    (c.x + c.w - 192., c.y + c.h - 104.)
}

/// The pan that centres the canvas on the world point drawn at minimap position `at` (screen).
pub fn minimap_pan(c: Rect, zoom: f32, at: (f32, f32)) -> (f32, f32) {
    let (ox, oy) = map_origin(c);
    let world = ((at.0 - ox) / MAP_SCALE + c.x, (at.1 - oy) / MAP_SCALE + c.y);
    (
        c.x + c.w / 2. - world.0 * zoom,
        c.y + c.h / 2. - world.1 * zoom,
    )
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
    .child(
        ui::bottom_bar(zoom_percent)
            .focus(focus)
            .icons_only(p.bar_icons)
            .on_action(on),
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

/// Minimap: header plus tiles drawn from the scene rects and the visible world rect.
/// World point (canvas left, canvas top) maps to the map origin, so at pan 0 / zoom 1 the viewport
/// outline sits where canvas-1 draws it.
/// `rects`: this frame's drawn window rects (`select::drawn_rects`).
pub fn minimap(
    scene: &Scene,
    rects: &[(WinId, Rect)],
    camera: Camera,
    c: Rect,
    on: Option<MinimapInput>,
) -> Vec<AnyElement> {
    let (right, bottom) = (c.x + c.w, c.y + c.h);
    // Clip box for the map body, below the header.
    let clip = Rect {
        x: right - MAP_W + 10.,
        y: bottom - MAP_H + 34.,
        w: MAP_W - 20.,
        h: MAP_H - 44.,
    };
    let (mx0, my0) = (map_origin(c).0 - clip.x, map_origin(c).1 - clip.y);
    let map = |r: Rect| {
        (
            mx0 + (r.x - c.x) * MAP_SCALE,
            my0 + (r.y - c.y) * MAP_SCALE,
            r.w * MAP_SCALE,
            r.h * MAP_SCALE,
        )
    };
    let view = camera.visible(c);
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
            let (x, y, ww, _) = map(r);
            body = body.child(ui::minimap_lines(x, ww, &[y]));
            continue;
        }
        // Tiles start below the tab.
        let tab = if scene.selected == Some(id) {
            TAB_SELECTED
        } else {
            TAB_WINDOW
        };
        let state = if scene.selected == Some(id) {
            TileState::Active
        } else if intersects(r, view) {
            TileState::InView
        } else {
            TileState::Outside
        };
        let body_rect = Rect {
            y: r.y + tab,
            h: (r.h - tab).max(1.),
            ..r
        };
        body = body.child(ui::minimap_tile(map(body_rect), state));
    }
    body = body.child(ui::minimap_viewport(map(view)));
    let (hide, body) = match on {
        Some(on) => {
            let press = on.press;
            (
                Some(on.hide),
                body.id("minimap")
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                        cx.stop_propagation();
                        press(e.position, w, cx)
                    })
                    .into_any_element(),
            )
        }
        None => (None, body.into_any_element()),
    };
    vec![
        ui::popout((right - MAP_W + 18., bottom - MAP_H + 10., MAP_W - 38., 22.))
            .justify_between()
            .child(ui::minimap_header_on(hide).w_full())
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

    #[test]
    fn a_click_on_the_minimap_centres_that_point() {
        let c = canvas_rect(1600., 1000.);
        // At pan 0 / zoom 1 the canvas centre's world point is drawn at the map origin plus half
        // the canvas, scaled: clicking it changes nothing.
        let (ox, oy) = map_origin(c);
        let at = (ox + c.w / 2. * MAP_SCALE, oy + c.h / 2. * MAP_SCALE);
        let (x, y) = minimap_pan(c, 1., at);
        assert!(x.abs() < 1e-3 && y.abs() < 1e-3, "{x} {y}");
        // 6 map px right is 100 world px: the canvas pans 100 px left (200 at zoom 2).
        let (x2, _) = minimap_pan(c, 1., (at.0 + 6., at.1));
        assert!((x2 + 100.).abs() < 1e-3, "{x2}");
        let (x3, _) = minimap_pan(c, 2., (at.0 + 6., at.1));
        let (x4, _) = minimap_pan(c, 2., at);
        assert!((x3 - x4 + 200.).abs() < 1e-3);
    }
}
