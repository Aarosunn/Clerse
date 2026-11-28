//! Frame chrome around the canvas: clay frame notches, rail, crumb, bottom bar, minimap and the
//! "sample data" tag. Chrome does not zoom; geometry is design px of the window (rem 16).

use clerse_theme::{
    components::{self as ui, BarAction, FrameNotch, TileState},
    tokens::*,
};
use gpui::{AnyElement, App, IntoElement, Window, div, prelude::*};

use super::canvas::{Camera, intersects};
use crate::scene::{Rect, Scene, WinId};

/// Measured from canvas-1 (see `clerse_theme::shapes` header).
const POPOUT_LEN: f32 = 500.;
/// The bottom bar narrows in the focus stage: one Focus control instead of Section and Tidy
/// (canvas-5: 617..1037).
const FOCUS_BAR_LEN: f32 = 420.;
const CRUMB_DEPTH: f32 = 50.;
const BAR_DEPTH: f32 = 54.;
const MAP_W: f32 = 250.;
const MAP_H: f32 = 148.;
/// Minimap world-to-map scale (canvas-1: the 511 px main window is a 31 px tile).
const MAP_SCALE: f32 = 0.06;

/// The canvas rect inside the frame, in window px: rail on the left, frame elsewhere.
pub fn canvas_rect(w: f32, h: f32) -> Rect {
    Rect {
        x: RAIL_WIDTH,
        y: FRAME_THICKNESS,
        w: w - RAIL_WIDTH - FRAME_THICKNESS,
        h: h - 2. * FRAME_THICKNESS,
    }
}

/// Popouts are centred on the canvas rect; `start` is from its left edge.
fn popout_start(c: Rect, len: f32) -> f32 {
    c.w / 2. - len / 2.
}

fn bar_len(focus: bool) -> f32 {
    if focus { FOCUS_BAR_LEN } else { POPOUT_LEN }
}

pub fn notches(c: Rect, minimap: bool, focus: bool) -> Vec<FrameNotch> {
    let (s, bl) = (popout_start(c, POPOUT_LEN), bar_len(focus));
    let mut v = vec![
        ui::top_popout(s, POPOUT_LEN, CRUMB_DEPTH),
        ui::bottom_popout(popout_start(c, bl), bl, BAR_DEPTH),
    ];
    if minimap {
        v.push(ui::corner_popout(MAP_W, MAP_H));
    }
    v
}

/// Pan step (dx, dy) that brings world rect `r` fully into the canvas's clear part: inside the
/// canvas, below the crumb popout and above the bottom bar and the minimap where they overlap it
/// horizontally. (0, 0) when it already is. A rect too big for that shows its top-left.
pub fn reveal(r: Rect, camera: Camera, c: Rect, minimap: bool, focus: bool) -> (f32, f32) {
    const MARGIN: f32 = 16.;
    // Move [a, b] into [lo, hi]; the low end wins when it cannot fit.
    let fit = |a: f32, b: f32, lo: f32, hi: f32| {
        if a < lo {
            lo - a
        } else if b > hi {
            (hi - b).max(lo - a)
        } else {
            0.
        }
    };
    let z = camera.zoom;
    let (x0, y0) = (camera.pan.x + r.x * z, camera.pan.y + r.y * z);
    let (x1, y1) = (x0 + r.w * z, y0 + r.h * z);
    let dx = fit(x0, x1, c.x + MARGIN, c.x + c.w - MARGIN);
    let under = |start: f32, len: f32| x0 + dx < c.x + start + len && c.x + start < x1 + dx;
    let mut top = c.y + MARGIN;
    if under(popout_start(c, POPOUT_LEN), POPOUT_LEN) {
        top = c.y + CRUMB_DEPTH + MARGIN;
    }
    let mut bottom = c.y + c.h - MARGIN;
    let bl = bar_len(focus);
    if under(popout_start(c, bl), bl) {
        bottom = bottom.min(c.y + c.h - BAR_DEPTH - MARGIN);
    }
    if minimap && under(c.w - MAP_W, MAP_W) {
        bottom = bottom.min(c.y + c.h - MAP_H - MARGIN);
    }
    (dx, fit(y0, y1, top, bottom))
}

fn crumb_text(scene: &Scene, i: usize) -> String {
    scene
        .crumb
        .get(i)
        .map(|c| c.text.clone())
        .unwrap_or_default()
}

pub fn crumb(scene: &Scene, c: Rect) -> AnyElement {
    ui::popout((
        c.x + popout_start(c, POPOUT_LEN),
        c.y,
        POPOUT_LEN,
        CRUMB_DEPTH,
    ))
    .child(
        ui::crumb(
            &crumb_text(scene, 0),
            &crumb_text(scene, 1),
            &crumb_text(scene, 2),
        )
        .max_w(POPOUT_LEN),
    )
    .into_any_element()
}

pub fn bottom_bar(
    zoom_percent: u32,
    focus: bool,
    c: Rect,
    on: impl Fn(BarAction, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let len = bar_len(focus);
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

/// Minimap: header plus tiles drawn from the scene rects and the visible world rect.
/// World point (canvas left, canvas top) maps to the map origin, so at pan 0 / zoom 1 the viewport
/// outline sits where canvas-1 draws it.
/// `rects`: this frame's drawn window rects (`select::drawn_rects`).
pub fn minimap(scene: &Scene, rects: &[(WinId, Rect)], camera: Camera, c: Rect) -> Vec<AnyElement> {
    let (right, bottom) = (c.x + c.w, c.y + c.h);
    // Clip box for the map body, below the header.
    let clip = Rect {
        x: right - MAP_W + 10.,
        y: bottom - MAP_H + 34.,
        w: MAP_W - 20.,
        h: MAP_H - 44.,
    };
    let (mx0, my0) = (right - 192. - clip.x, bottom - 104. - clip.y);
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
    let by_id: std::collections::HashMap<WinId, &crate::scene::Win> =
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
    vec![
        ui::popout((right - MAP_W + 18., bottom - MAP_H + 10., MAP_W - 38., 22.))
            .justify_between()
            .child(ui::minimap_header().w_full())
            .into_any_element(),
        body.into_any_element(),
    ]
}

/// Zoom label: the scene's percent at camera scale 1.0 (PLAN D3), scaled by the camera.
pub fn zoom_label(scene: &Scene, camera: Camera) -> u32 {
    (scene.zoom_percent as f32 * camera.zoom).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    const C: Rect = Rect {
        x: 72.,
        y: 18.,
        w: 1510.,
        h: 964.,
    };

    fn cam(x: f32, y: f32) -> Camera {
        Camera {
            pan: point(x, y),
            zoom: 1.,
        }
    }

    #[test]
    fn reveal_moves_only_what_is_out_of_view() {
        let main = Rect {
            x: 382.,
            y: 124.,
            w: 511.,
            h: 773.,
        };
        assert_eq!(reveal(main, cam(0., 0.), C, true, false), (0., 0.));
        // A window below the viewport, right of the bottom bar and under the minimap: its
        // bottom lands above the map.
        let low = Rect {
            x: 1100.,
            y: 900.,
            w: 420.,
            h: 300.,
        };
        let (dx, dy) = reveal(low, cam(0., 0.), C, true, false);
        assert_eq!(dx, 0.);
        assert_eq!(900. + 300. + dy, C.y + C.h - MAP_H - 16.);
        // Without the minimap only the canvas edge counts.
        let (_, dy) = reveal(low, cam(0., 0.), C, false, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - 16.);
        // One reaching under the bottom bar stops above the bar.
        let (_, dy) = reveal(Rect { x: 960., ..low }, cam(0., 0.), C, false, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - BAR_DEPTH - 16.);
        // Above the viewport and under the crumb: down to just below the crumb.
        let (_, dy) = reveal(main, cam(0., -400.), C, true, false);
        assert_eq!(124. - 400. + dy, C.y + CRUMB_DEPTH + 16.);
    }
}
