//! A workspace's saved canvas (V010-SPEC 1): window placements and the camera, as the daemon
//! stores them (`canvas.get` / `canvas.set`, `CanvasLayout`). Pure: no gpui.
//!
//! Derive draws every window where the row layout puts it, then [`apply`] moves the ones with a
//! stored placement. A placement with `w` or `h` of 0 keeps the derived size (a dragged window:
//! a branch keeps growing with its thread); Tidy's tiles store their size.
//! Ids: a chat's root node (`chat`), a branch's head node (`branch`), and for a Viewer its window
//! id (`view`; tagged with bit 62, so never a node or View id).
// ponytail: Viewers are not daemon Views yet (G2's migration); once they are, their windows key
// by View id and the stale tagged ids are simply skipped as unknown.

use std::collections::HashMap;

use clerse_protocol::{CanvasLayout, WindowKind, WindowPlacement};

use crate::scene::{Rect, Win, WinId, WinKind};

/// Move windows that have a stored placement; ids that are not on the canvas are skipped.
pub fn apply(layout: &CanvasLayout, windows: &mut [Win]) {
    for p in &layout.windows {
        if p.kind == WindowKind::Unknown {
            continue;
        }
        let Some(w) = windows.iter_mut().find(|w| w.id == p.id as WinId) else {
            continue;
        };
        (w.rect.x, w.rect.y) = (p.x as f32, p.y as f32);
        if p.w > 0. && p.h > 0. {
            (w.rect.w, w.rect.h) = (p.w as f32, p.h as f32);
        }
    }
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
        let kind = match w.kind {
            WinKind::Thread if is_root(w.id) => WindowKind::Chat,
            WinKind::Thread => WindowKind::Branch,
            _ => WindowKind::View,
        };
        out.windows.retain(|p| p.id != w.id as i64);
        out.windows.push(WindowPlacement {
            kind,
            id: w.id as i64,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Body, TabStatus};

    fn win(id: WinId, kind: WinKind) -> Win {
        Win {
            id,
            section: None,
            kind,
            title: String::new(),
            meta: None,
            status: TabStatus::None,
            turn_time: None,
            folded: false,
            stack: None,
            dimmed: false,
            scroll_end: false,
            tabs: vec![],
            scale: 1.,
            branch: None,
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
            win(1 << 62, WinKind::Diff),
        ];
        let r = |x, y, w, h| Rect { x, y, w, h };
        let rects: HashMap<WinId, Rect> = [
            (1, r(10., 20., 0., 0.)),
            (5, r(30., 40., 0., 0.)),
            (1 << 62, r(50., 60., 400., 100.)),
        ]
        .into();
        let l = place(&CanvasLayout::default(), &wins, &rects, |id| id == 1);
        let kinds: Vec<_> = l.windows.iter().map(|p| (p.kind, p.id)).collect();
        assert_eq!(
            kinds,
            [
                (WindowKind::Chat, 1),
                (WindowKind::Branch, 5),
                (WindowKind::View, 1 << 62)
            ]
        );
        // Placing a window again replaces its placement.
        let l = place(&l, &wins[..1], &[(1, r(11., 21., 0., 0.))].into(), |_| true);
        assert_eq!(l.windows.len(), 3);
        let mut out = wins.clone();
        out.push(win(9, WinKind::Thread));
        apply(&l, &mut out);
        assert_eq!(out[0].rect, r(11., 21., 300., 220.));
        assert_eq!(out[2].rect, r(50., 60., 400., 100.));
        assert_eq!(
            out[3].rect,
            r(1., 2., 300., 220.),
            "no placement: untouched"
        );
    }

    #[test]
    fn camera_round_trips() {
        let c = camera_out((-120., 48.), 0.8);
        assert_eq!(camera_in(&c), ((-120., 48.), 0.8));
        assert!(!camera_moved(Some(&c), (-120.2, 48.), 0.8));
        assert!(camera_moved(Some(&c), (-130., 48.), 0.8));
        assert!(camera_moved(None, (0., 0.), 1.));
    }
}
