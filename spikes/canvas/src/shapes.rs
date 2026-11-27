//! Vector shapes painted with `PathBuilder` + `Window::paint_path`. gpui tessellates with lyon
//! and rasterises paths with 4x MSAA on Linux/blade by default (`ZED_PATH_SAMPLE_COUNT`,
//! blade_renderer.rs:1012), so curves are anti-aliased without any extra work.
//! All inputs are screen pixels (already zoomed); callers multiply design sizes by zoom.

use gpui::{Bounds, Path, PathBuilder, Pixels, Point, point, px};

/// Folder tab: rounded top-left, flat top, right edge an S-shaped slant down to the body.
/// `slant` is the horizontal run of the slant; it extends *beyond* `b`'s right edge so the
/// label area keeps the full width.
pub fn folder_tab(b: Bounds<Pixels>, radius: Pixels, slant: Pixels) -> Option<Path<Pixels>> {
    let (l, t, r, btm) = (b.left(), b.top(), b.right(), b.bottom());
    let mut p = PathBuilder::fill();
    p.move_to(point(l, btm));
    p.line_to(point(l, t + radius));
    p.arc_to(
        point(radius, radius),
        px(0.),
        false,
        true,
        point(l + radius, t),
    );
    p.line_to(point(r, t));
    // S-curve: leaves the top horizontally, lands on the body horizontally.
    let half = slant * 0.5;
    // gpui's argument order is (to, ctrl_a, ctrl_b) — not lyon's (ctrl_a, ctrl_b, to).
    p.cubic_bezier_to(
        point(r + slant, btm),
        point(r + half, t),
        point(r + half, btm),
    );
    p.close();
    p.build().ok()
}

/// A frame "popout" hanging from a horizontal frame edge at `edge_y`, spanning `x0..x1`,
/// `depth` deep, with convex bottom corners (`corner`) and concave fillets (`fillet`) where it
/// meets the edge. `down = false` grows upward (bottom bar).
pub fn popout(
    edge_y: Pixels,
    x0: Pixels,
    x1: Pixels,
    depth: Pixels,
    corner: Pixels,
    fillet: Pixels,
    down: bool,
) -> Option<Path<Pixels>> {
    // Build growing downward, then mirror y around edge_y if needed.
    let s = if down { 1.0 } else { -1.0 };
    let y = |d: Pixels| edge_y + d * s;
    let (f, c) = (point(fillet, fillet), point(corner, corner));
    let mut p = PathBuilder::fill();
    p.move_to(point(x0 - fillet, y(px(0.))));
    p.arc_to(f, px(0.), false, down, point(x0, y(fillet)));
    p.line_to(point(x0, y(depth - corner)));
    p.arc_to(c, px(0.), false, !down, point(x0 + corner, y(depth)));
    p.line_to(point(x1 - corner, y(depth)));
    p.arc_to(c, px(0.), false, !down, point(x1, y(depth - corner)));
    p.line_to(point(x1, y(fillet)));
    p.arc_to(f, px(0.), false, down, point(x1 + fillet, y(px(0.))));
    p.close();
    p.build().ok()
}

/// Boxy connector: horizontal out of `from`, vertical at `lane_x`, horizontal into `to`,
/// right angles rounded with circular arcs of `radius` (shrunk if the run is too short).
pub fn boxy_line(
    from: Point<Pixels>,
    to: Point<Pixels>,
    lane_x: Pixels,
    radius: Pixels,
    width: Pixels,
) -> Option<Path<Pixels>> {
    let mut p = PathBuilder::stroke(width);
    p.move_to(from);
    let dy = to.y - from.y;
    let r = radius
        .min(dy.abs() / 2.)
        .min(lane_x - from.x)
        .min(to.x - lane_x)
        .max(px(0.));
    if r < px(0.5) {
        p.line_to(point(lane_x, from.y));
        p.line_to(point(lane_x, to.y));
    } else {
        let down = dy > px(0.);
        let sy = if down { r } else { -r };
        let rr = point(r, r);
        p.line_to(point(lane_x - r, from.y));
        p.arc_to(rr, px(0.), false, down, point(lane_x, from.y + sy));
        p.line_to(point(lane_x, to.y - sy));
        p.arc_to(rr, px(0.), false, !down, point(lane_x + r, to.y));
    }
    p.line_to(to);
    p.build().ok()
}
