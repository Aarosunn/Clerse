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
            folded: false,
            stack: None,
            dimmed: false,
            scroll_end: false,
            picked: false,
            linked: false,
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

    #[test]
    fn camera_round_trips() {
        let c = camera_out((-120., 48.), 0.8);
        assert_eq!(camera_in(&c), ((-120., 48.), 0.8));
        assert!(!camera_moved(Some(&c), (-120.2, 48.), 0.8));
        assert!(camera_moved(Some(&c), (-130., 48.), 0.8));
        assert!(camera_moved(None, (0., 0.), 1.));
    }
}
