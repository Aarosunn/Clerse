//! A workspace's saved camera, as the daemon stores it (`canvas.get` / `canvas.set`,
//! `CanvasLayout::camera`). Pure: no gpui. The windows' places are their sections'
//! (`canvas::section`, `CanvasLayout::sections`) and a loose View's own (`View::place`).

use crate::canvas::scene::Rect;

/// The stored camera as (pan, zoom) in window px, from the canvas point at the top-left.
pub fn camera_in(c: &clerse_protocol::Camera) -> ((f32, f32), f32) {
    let z = c.zoom as f32;
    ((-c.x as f32 * z, -c.y as f32 * z), z)
}

/// The stored camera as a workspace opens (`c`: the canvas area in window px), inside the user's
/// zoom range ([`ZOOM_MIN`]..=[`ZOOM_MAX`]; text is real text at any of those). A saved zoom out
/// of range is brought into it about the canvas centre, so the saved centre stays in the middle;
/// garbage (0, NaN) opens at [`FIT_MIN_ZOOM`].
///
/// [`ZOOM_MIN`]: crate::canvas::camera::ZOOM_MIN
/// [`ZOOM_MAX`]: crate::canvas::camera::ZOOM_MAX
/// [`FIT_MIN_ZOOM`]: crate::canvas::fit::FIT_MIN_ZOOM
pub fn camera_restored(cam: &clerse_protocol::Camera, c: Rect) -> ((f32, f32), f32) {
    use crate::canvas::camera::{ZOOM_MAX, ZOOM_MIN};
    let (pan, z) = camera_in(cam);
    if !(z.is_finite() && z > 0.) {
        return (pan, crate::canvas::fit::FIT_MIN_ZOOM); // no centre to keep
    }
    let to = z.clamp(ZOOM_MIN, ZOOM_MAX);
    if to == z {
        return (pan, z);
    }
    let (sx, sy) = (c.x + c.w / 2., c.y + c.h / 2.);
    let pan = (sx - (sx - pan.0) / z * to, sy - (sy - pan.1) / z * to);
    (pan, to)
}

/// (pan, zoom) as the stored camera.
pub fn camera_out(pan: (f32, f32), zoom: f32) -> clerse_protocol::Camera {
    clerse_protocol::Camera {
        x: (-pan.0 / zoom) as f64,
        y: (-pan.1 / zoom) as f64,
        zoom: zoom as f64,
    }
}

/// How much of world rect `r` the canvas `c` shows at camera (pan, zoom), in square pixels.
pub fn seen(r: Rect, (pan, zoom): ((f32, f32), f32), c: Rect) -> f32 {
    let along = |at: f32, len: f32, from: f32, room: f32| {
        ((at + len * zoom).min(from + room) - at.max(from)).max(0.)
    };
    along(pan.0 + r.x * zoom, r.w, c.x, c.w) * along(pan.1 + r.y * zoom, r.h, c.y, c.h)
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

    /// Probe 2026-12-11 (c) raised a saved 50% camera because low zoom drew grey sketch lines;
    /// text is now text at every zoom (owner 2026-12-20), so a saved camera in the user's range
    /// comes back as stored and only one outside it is brought in, about its centre.
    #[test]
    fn a_restored_camera_stays_in_the_zoom_range_and_keeps_its_centre() {
        use crate::canvas::camera::{ZOOM_MAX, ZOOM_MIN};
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
        // A low but valid saved camera comes back exactly as stored.
        assert_eq!(camera_restored(&low, c), camera_in(&low));
        let fine = camera_out((-120., 48.), 0.8);
        assert_eq!(camera_restored(&fine, c), camera_in(&fine));
        // Out of range: brought in about the centre.
        for (zoom, to) in [(0.05, ZOOM_MIN), (5., ZOOM_MAX)] {
            let cam = clerse_protocol::Camera { zoom, ..low };
            let got = camera_restored(&cam, c);
            assert_eq!(got.1, to);
            let (a, b) = (centre(got), centre(camera_in(&cam)));
            assert!(
                (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01,
                "{a:?} vs {b:?}"
            );
        }
        // Garbage zoom (0, NaN) falls back to the fit minimum instead of dividing by it.
        for zoom in [0., f64::NAN] {
            assert_eq!(
                camera_restored(&clerse_protocol::Camera { zoom, ..low }, c).1,
                crate::canvas::fit::FIT_MIN_ZOOM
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
}
