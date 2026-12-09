//! Gallery page 3: the shared canvas pieces added in port run 2 batch C0 (component map:
//! `docs/plans/component-map.md`). Open with `clerse --fixture gallery-parts`.

use super::*;
use gpui::{Bounds, point, size};

/// A stand-in window body: the chat's fill and hairline, so pieces that attach to a window edge
/// have something to attach to.
fn mock_window(r: R) -> Div {
    at(r)
        .bg(color(WINDOW))
        .border(u(2.))
        .border_color(color(WINDOW_HAIRLINE))
        .rounded(u(12.))
}

/// The hit zones of a window at `r` (design px), outlined, each with its cursor's name.
fn hit_zones_demo(r: R, spec: &HandleSpec, head_h: f32) -> Div {
    let rect = Bounds::new(point(r.0, r.1), size(r.2, r.3));
    let mut d = div().absolute().size_full().child(mock_window(r));
    let mut zones: Vec<(HitZone, (f32, f32, f32, f32))> = spec
        .rects(rect)
        .iter()
        .map(|(z, b)| (*z, (b.origin.x, b.origin.y, b.size.width, b.size.height)))
        .collect();
    zones.push((HitZone::Head, (r.0, r.1, r.2, head_h)));
    for (z, b) in zones {
        d = d.child(at(b).border(u(1.)).border_color(color(ACCENT_OUTLINE)));
        let (x, y) = match z {
            HitZone::Right => (b.0 + 14., b.1 + b.3 / 2.),
            HitZone::Bottom => (b.0 + b.2 / 2. - 40., b.1 + 14.),
            HitZone::Corner => (b.0 + 26., b.1 + 4.),
            HitZone::Head => (b.0 + 10., b.1 + 8.),
        };
        d = d.child(at((x, y, 160., 14.)).child(caption(&format!("{:?}", z.cursor()))));
    }
    d
}

pub(super) fn parts_page() -> impl IntoElement {
    div()
        .relative()
        .size_full()
        .child(at((40., 24., 600., 16.)).child(caption(
            "C0 shared pieces: hit zones, left popup, arc fan, suggestion list, attempts, mode pill",
        )))
        .child(at((40., 640., 400., 16.)).child(caption("hit zones: chat (head 34)")))
        .child(hit_zones_demo(
            (40., 670., 300., 220.),
            &HandleSpec::CHAT,
            34.,
        ))
}
