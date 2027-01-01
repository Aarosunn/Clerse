use super::*;
use gpui::{Bounds, Hsla, Pixels, Point, Window, point, px};

pub fn ring_arc(c: P, r: f32, frac: f32) -> Option<Outline> {
    let frac = frac.clamp(0., 1.);
    if frac <= 0. {
        return None;
    }
    let at = |t: f32| {
        let a = (t - 0.25) * std::f32::consts::TAU;
        point(c.x + r * a.cos(), c.y + r * a.sin())
    };
    let n = (frac * 4.).ceil() as usize;
    let segs = (1..=n)
        .map(|i| Seg::Arc {
            to: at(frac * i as f32 / n as f32),
            radius: r,
            sweep: true,
        })
        .collect();
    Some(Outline {
        start: at(0.),
        segs,
        closed: false,
    })
}

pub fn progress_ring(frac: f32, track: Hsla, fill: Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let d = f(b.size.width.min(b.size.height));
            let w = (d * 0.16).max(1.);
            let c = point(f(b.center().x), f(b.center().y));
            let r = (d - w) / 2.;
            paint_outline(window, ring_arc(c, r, 1.), Some(px(w)), track);
            paint_outline(window, ring_arc(c, r, frac), Some(px(w)), fill);
        },
    )
    .size_full()
}

const DOT_SIZE: f32 = 2.5;
const DOT_MOST_OF_STEP: f32 = 0.53;

fn dot_size(step: f32) -> f32 {
    DOT_SIZE.min(step * DOT_MOST_OF_STEP)
}

pub fn dot_step(zoom: f32) -> Option<f32> {
    let step = crate::tokens::DOT_GRID * zoom;
    (step > 0. && step.is_finite()).then_some(step)
}

pub fn paint_dot_grid(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    zoom: f32,
    color: Hsla,
) {
    let Some(step) = dot_step(zoom) else {
        return;
    };
    let dot_before = |lo: Pixels, o: Pixels| o + px(((lo - o) / px(step)).floor() * step);
    let corner = point(
        dot_before(bounds.left(), origin.x),
        dot_before(bounds.top(), origin.y),
    );
    let k = window.scale_factor();
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        window.paint_quad(gpui::fill(
            Bounds::from_corners(corner, bounds.bottom_right()),
            gpui::pattern_dots(color, dot_size(step) * k, step * k),
        ));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dots_stand_a_grid_step_apart_at_every_zoom() {
        assert_eq!(dot_step(1.), Some(24.));
        assert!((dot_step(0.2).unwrap() - 4.8).abs() < 1e-4);
        assert_eq!((dot_step(0.), dot_step(f32::INFINITY)), (None, None));
    }

    #[test]
    fn the_dots_keep_their_size_down_to_20_percent_and_never_touch() {
        let size = |zoom| dot_size(dot_step(zoom).unwrap());
        assert_eq!([2., 1., 0.2].map(size), [DOT_SIZE; 3]);
        for zoom in [0.19, 0.13, 0.1] {
            assert!(size(zoom) < dot_step(zoom).unwrap() * 0.6, "{zoom}");
        }
    }
}
