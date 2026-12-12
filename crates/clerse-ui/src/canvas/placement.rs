//! A workspace's saved canvas (V010-SPEC 1): window placements and the camera, as the daemon
//! stores them (`canvas.get` / `canvas.set`, `CanvasLayout`). Pure: no gpui.
//!
//! Derive draws every window where the row layout puts it, then [`apply`] moves the ones with a
//! stored placement. A placement with `w` or `h` of 0 keeps the derived size (a dragged window:
//! a chat or branch keeps the size it was made with, `UiState::chat_size`); Tidy's tiles store
//! their size.
//! Ids: a chat's root node (`chat`), a branch's head node (`branch`), a View's id (`view`; its
//! window id is `viewer::view_win`). Run 6 saved Viewer window ids (bit 62) as `view` ids: they
//! match no View window and are skipped like any unknown id. Pinned files are not saved.

use std::collections::HashMap;

use clerse_protocol::{CanvasLayout, WindowKind, WindowPlacement};

use crate::canvas::scene::{Rect, Win, WinId, WinKind};

/// Move windows that have a stored placement; ids that are not on the canvas are skipped.
pub fn apply(layout: &CanvasLayout, windows: &mut [Win]) {
    for p in &layout.windows {
        if p.kind == WindowKind::Unknown {
            continue;
        }
        let id = match p.kind {
            WindowKind::View => crate::viewer::view_win(p.id),
            _ => p.id as WinId,
        };
        if p.kind == WindowKind::View && crate::viewer::view_of_win(id) != Some(p.id) {
            continue; // not a View id (an old Viewer window id)
        }
        let Some(w) = windows.iter_mut().find(|w| w.id == id) else {
            continue;
        };
        (w.rect.x, w.rect.y) = (p.x as f32, p.y as f32);
        if p.w > 0. && p.h > 0. {
            (w.rect.w, w.rect.h) = (p.w as f32, p.h as f32);
        }
    }
}

/// The stored placement of window `id`, if any.
pub fn find(layout: &CanvasLayout, id: WinId) -> Option<&WindowPlacement> {
    let view = crate::viewer::view_of_win(id);
    layout.windows.iter().find(|p| match view {
        Some(v) => p.kind == WindowKind::View && p.id == v,
        None => p.kind != WindowKind::View && p.id == id as i64,
    })
}

/// `layout` with these windows placed at `rects` (a size of 0 keeps the derived one): replaces
/// their old placements. `is_root(id)`: a thread window that is a chat (else a branch).
pub fn place(
    layout: &CanvasLayout,
    windows: &[Win],
    rects: &HashMap<WinId, Rect>,
    is_root: impl Fn(WinId) -> bool,
) -> CanvasLayout {
    let mut out = layout.clone();
    for w in windows {
        let Some(r) = rects.get(&w.id) else {
            continue;
        };
        let (kind, id) = match (w.kind, crate::viewer::view_of_win(w.id)) {
            (WinKind::Thread, _) if is_root(w.id) => (WindowKind::Chat, w.id as i64),
            (WinKind::Thread, _) => (WindowKind::Branch, w.id as i64),
            (_, Some(v)) => (WindowKind::View, v),
            _ => continue, // a pinned file: not saved
        };
        out.windows
            .retain(|p| (p.kind == WindowKind::View) != (kind == WindowKind::View) || p.id != id);
        out.windows.push(WindowPlacement {
            kind,
            id,
            x: r.x as f64,
            y: r.y as f64,
            w: r.w as f64,
            h: r.h as f64,
        });
    }
    out
}

/// The stored camera as (pan, zoom) in window px, from the canvas point at the top-left.
pub fn camera_in(c: &clerse_protocol::Camera) -> ((f32, f32), f32) {
    let z = c.zoom as f32;
    ((-c.x as f32 * z, -c.y as f32 * z), z)
}

/// The stored camera as a workspace opens (`c`: the canvas area in window px): never below
/// `LOD_ZOOM`, where windows turn into sketch lines (a fit never goes there either). A lower
/// saved zoom is raised about the canvas centre, so the saved centre stays in the middle.
pub fn camera_restored(cam: &clerse_protocol::Camera, c: Rect) -> ((f32, f32), f32) {
    let lod = crate::chat::window::LOD_ZOOM;
    let (pan, z) = camera_in(cam);
    if z >= lod {
        return (pan, z);
    }
    if !(z.is_finite() && z > 0.) {
        return (pan, lod); // no centre to keep
    }
    let (sx, sy) = (c.x + c.w / 2., c.y + c.h / 2.);
    let pan = (sx - (sx - pan.0) / z * lod, sy - (sy - pan.1) / z * lod);
    (pan, lod)
}

/// (pan, zoom) as the stored camera.
pub fn camera_out(pan: (f32, f32), zoom: f32) -> clerse_protocol::Camera {
    clerse_protocol::Camera {
        x: (-pan.0 / zoom) as f64,
        y: (-pan.1 / zoom) as f64,
        zoom: zoom as f64,
    }
}

/// The stored camera differs from (pan, zoom) by more than float noise.
pub fn camera_moved(saved: Option<&clerse_protocol::Camera>, pan: (f32, f32), zoom: f32) -> bool {
    saved.is_none_or(|c| {
        let ((x, y), z) = camera_in(c);
        (x - pan.0).abs() > 0.5 || (y - pan.1).abs() > 0.5 || (z - zoom).abs() > 1e-4
    })
}

/// Where the Add menu puts a new View: its top-left in canvas units, centred on the screen
/// (`c` = the canvas area in window px, `pan` / `zoom` the camera). When windows (`taken`, canvas
/// units) are in the way, the nearest clear spot on a ring of half-View steps around the centre
/// that is fully on screen wins (the artifact's `addView`); none clear = the centre.
pub fn centre_spot(
    pan: (f32, f32),
    zoom: f32,
    c: Rect,
    size: (f32, f32),
    taken: &[Rect],
) -> (f32, f32) {
    const GAP: f32 = 32.;
    let (w, h) = size;
    let x = (c.x + c.w / 2. - pan.0) / zoom - w / 2.;
    let y = (c.y + c.h / 2. - pan.1) / zoom - h / 2.;
    let blocked = |x: f32, y: f32| {
        taken.iter().any(|r| {
            x < r.x + r.w + GAP && x + w + GAP > r.x && y < r.y + r.h + GAP && y + h + GAP > r.y
        })
    };
    let on_screen = |x: f32, y: f32| {
        let (sx, sy) = (pan.0 + x * zoom, pan.1 + y * zoom);
        sx >= c.x && sx + w * zoom <= c.x + c.w && sy >= c.y && sy + h * zoom <= c.y + c.h
    };
    // The centre, then rings of steps outward: the nearest clear spot wins.
    let mut steps = vec![(0., 0.)];
    for d in 1..=8 {
        let d = d as f32;
        steps.extend([
            (d, 0.),
            (-d, 0.),
            (0., d),
            (0., -d),
            (d, d),
            (-d, d),
            (d, -d),
            (-d, -d),
        ]);
    }
    steps
        .into_iter()
        .map(|(i, j)| (x + i * w / 2., y + j * h / 2.))
        .find(|&(x, y)| !blocked(x, y) && on_screen(x, y))
        .unwrap_or((x, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::{Body, TabStatus};

    fn win(id: WinId, kind: WinKind) -> Win {
        Win {
            id,
            section: None,
            kind,
            title: String::new(),
            meta: None,
            status: TabStatus::None,
            turn_time: None,
            mode: None,
            folded: false,
            stack: None,
            dimmed: false,
            scroll_end: false,
            picked: false,
            linked: false,
            tabs: vec![],
            about: None,
            agents: None,
            scale: 1.,
            branch: None,
            chat: false,
            rect: Rect {
                x: 1.,
                y: 2.,
                w: 300.,
                h: 220.,
            },
            body: Body::Empty,
        }
    }

    #[test]
    fn place_then_apply_round_trips_and_zero_size_keeps_the_derived_one() {
        let wins = vec![
            win(1, WinKind::Thread),
            win(5, WinKind::Thread),
            win(crate::viewer::view_win(3), WinKind::Diff),
            win(crate::derive::pinned_win(0), WinKind::File),
        ];
        let r = |x, y, w, h| Rect { x, y, w, h };
        let rects: HashMap<WinId, Rect> = [
            (1, r(10., 20., 0., 0.)),
            (5, r(30., 40., 0., 0.)),
            (crate::viewer::view_win(3), r(50., 60., 400., 100.)),
            (crate::derive::pinned_win(0), r(1., 1., 1., 1.)),
        ]
        .into();
        let l = place(&CanvasLayout::default(), &wins, &rects, |id| id == 1);
        let kinds: Vec<_> = l.windows.iter().map(|p| (p.kind, p.id)).collect();
        assert_eq!(
            kinds,
            [
                (WindowKind::Chat, 1),
                (WindowKind::Branch, 5),
                (WindowKind::View, 3)
            ]
        );
        // Run 6 saved Viewer window ids as `view` ids: skipped.
        let mut old = l.clone();
        old.windows[2].id = (1 << 62) | (2 << 16);
        let mut out = wins.clone();
        apply(&old, &mut out);
        assert_eq!(out[2].rect, wins[2].rect, "an old Viewer id moves nothing");
        // Placing a window again replaces its placement.
        let l = place(&l, &wins[..1], &[(1, r(11., 21., 0., 0.))].into(), |_| true);
        assert_eq!(l.windows.len(), 3);
        let mut out = wins.clone();
        out.push(win(9, WinKind::Thread));
        apply(&l, &mut out);
        assert_eq!(out[0].rect, r(11., 21., 300., 220.));
        assert_eq!(out[2].rect, r(50., 60., 400., 100.));
        assert_eq!(
            out[4].rect,
            r(1., 2., 300., 220.),
            "no placement: untouched"
        );
    }

    /// Probe 2026-12-11 (c): a saved 50% camera opened every window as grey sketch lines.
    #[test]
    fn a_restored_camera_is_never_below_the_sketch_zoom_and_keeps_its_centre() {
        let lod = crate::chat::window::LOD_ZOOM;
        let c = Rect {
            x: 72.,
            y: 10.,
            w: 1000.,
            h: 800.,
        };
        let centre = |(pan, z): ((f32, f32), f32)| {
            ((c.x + c.w / 2. - pan.0) / z, (c.y + c.h / 2. - pan.1) / z)
        };
        let low = clerse_protocol::Camera {
            x: -987.,
            y: 2812.,
            zoom: 0.5,
        };
        let got = camera_restored(&low, c);
        assert_eq!(got.1, lod);
        let (a, b) = (centre(got), centre(camera_in(&low)));
        assert!(
            (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01,
            "{a:?} vs {b:?}"
        );
        // A readable saved camera comes back exactly as stored.
        let fine = camera_out((-120., 48.), 0.8);
        assert_eq!(camera_restored(&fine, c), camera_in(&fine));
        // Garbage zoom (0, NaN) falls back to the sketch zoom instead of dividing by it.
        for zoom in [0., f64::NAN] {
            assert_eq!(
                camera_restored(&clerse_protocol::Camera { zoom, ..low }, c).1,
                lod
            );
        }
    }

    #[test]
    fn camera_round_trips() {
        let c = camera_out((-120., 48.), 0.8);
        assert_eq!(camera_in(&c), ((-120., 48.), 0.8));
        assert!(!camera_moved(Some(&c), (-120.2, 48.), 0.8));
        assert!(camera_moved(Some(&c), (-130., 48.), 0.8));
        assert!(camera_moved(None, (0., 0.), 1.));
    }
    const C: Rect = Rect {
        x: 72.,
        y: 0.,
        w: 1000.,
        h: 800.,
    };

    #[test]
    fn a_new_view_is_centred_on_the_screen() {
        // Camera at the origin, zoom 1: the canvas centre is (72 + 500, 400).
        let (x, y) = centre_spot((0., 0.), 1., C, (460., 460.), &[]);
        assert_eq!((x, y), (572. - 230., 400. - 230.));
        // Panned and zoomed: the same screen point, in canvas units.
        let (x, y) = centre_spot((-100., 50.), 2., C, (200., 100.), &[]);
        assert_eq!((x, y), ((572. + 100.) / 2. - 100., (400. - 50.) / 2. - 50.));
    }

    #[test]
    fn a_new_view_steps_off_a_window_in_the_way_and_stays_on_screen() {
        let size = (200., 200.);
        let (cx, cy) = centre_spot((0., 0.), 1., C, size, &[]);
        let in_the_way = Rect {
            x: cx,
            y: cy,
            w: size.0,
            h: size.1,
        };
        let (x, y) = centre_spot((0., 0.), 1., C, size, &[in_the_way]);
        assert_ne!((x, y), (cx, cy), "moved off the occupied centre");
        let (sx, sy) = (x, y);
        assert!(sx >= C.x && sx + size.0 <= C.x + C.w && sy >= C.y && sy + size.1 <= C.y + C.h);
        // Nothing clear on screen (a window covering everything): the centre.
        let all = Rect {
            x: -1e4,
            y: -1e4,
            w: 2e4,
            h: 2e4,
        };
        assert_eq!(centre_spot((0., 0.), 1., C, size, &[all]), (cx, cy));
    }
}
