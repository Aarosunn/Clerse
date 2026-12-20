//! Settings > Cost daily bar chart painter and pure layout geometry (artifact/menu.js 596-646,
//! menu.css 460-485; Claude-only).

use crate::tokens::*;
use gpui::{Bounds, BoxShadow, Corners, Pixels, Window, bounds, fill, point, px, size};

/// Column geometry for `n` daily columns inside a plot of width `plot_w` and column area height
/// `cols_h`, in design px (or any consistent coordinate space).
#[derive(Debug, Clone, PartialEq)]
pub struct CostBarGeom {
    pub col_w: f32,
    pub gap: f32,
    /// `(left, block_height)` per day; `block_height == 0.0` when `usd <= 0.0`.
    pub cols: Vec<(f32, f32)>,
}

impl CostBarGeom {
    /// Lay out daily `usd` values into `cols_h` height with `gap` between columns and `min_h`
    /// floor for any positive day (menu.js 596-599).
    pub fn layout(
        usd: &[f64],
        max_usd: f64,
        plot_w: f32,
        cols_h: f32,
        gap: f32,
        min_h: f32,
    ) -> Self {
        let n = usd.len();
        if n == 0 || plot_w <= 0.0 || cols_h <= 0.0 {
            return Self {
                col_w: 0.0,
                gap,
                cols: vec![],
            };
        }
        let total_gaps = gap * (n.saturating_sub(1)) as f32;
        let col_w = ((plot_w - total_gaps) / n as f32).max(1.0);
        let cols = usd
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let left = i as f32 * (col_w + gap);
                let h = if v > 0.0 && max_usd > 0.0 {
                    ((v / max_usd) as f32 * cols_h).round().clamp(min_h, cols_h)
                } else {
                    0.0
                };
                (left, h)
            })
            .collect();
        Self { col_w, gap, cols }
    }

    /// Column index whose horizontal centre is closest to `rel_x` (relative to plot left,
    /// menu.js 635).
    pub fn nearest(&self, rel_x: f32) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (i, &(left, _)) in self.cols.iter().enumerate() {
            let d = (left + self.col_w * 0.5 - rel_x).abs();
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    }
}

/// Place the day summary tooltip beside column `i` (right of it in the left half, left of it past
/// the middle), level with its top and clamped inside the plot card (menu.js 642-645).
/// Returns `(left, top)` in design px relative to `.cs-plot` (`plot_w` x `plot_h`).
pub fn cost_tip_position(
    geom: &CostBarGeom,
    i: usize,
    plot_w: f32,
    plot_h: f32,
    tip_w: f32,
    tip_h: f32,
) -> (f32, f32) {
    let Some(&(col_left, block_h)) = geom.cols.get(i) else {
        return (0.0, 0.0);
    };
    let col_right = col_left + geom.col_w;
    let col_mid = col_left + geom.col_w * 0.5;
    let raw_x = if col_mid < plot_w * 0.5 {
        col_right + COST_TIP_GAP
    } else {
        col_left - COST_TIP_GAP - tip_w
    };
    let left = raw_x.clamp(0.0, (plot_w - tip_w).max(0.0));
    let block_top = plot_h - block_h;
    let top = (block_top - 4.0).clamp(-8.0, (plot_h - tip_h).max(-8.0));
    (left, top)
}

/// Drop shadow of `.cs-tip` (menu.css 473: `0 12px 32px rgba(0,0,0,.5), 0 2px 6px rgba(0,0,0,.3)`).
pub fn cost_tip_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: color_a(COST_TIP_SHADOW_A),
            offset: point(px(0.), px(12.)),
            blur_radius: px(32.),
            spread_radius: px(0.),
        },
        BoxShadow {
            color: color_a(COST_TIP_SHADOW_NEAR_A),
            offset: point(px(0.), px(2.)),
            blur_radius: px(6.),
            spread_radius: px(0.),
        },
    ]
}

/// Paint the 4 faint horizontal quarter gridlines, the optional hover halo, and the daily Claude
/// cost blocks inside `cols_bounds` (the 210 px `.cs-cols` region).
pub fn paint_cost_chart(
    cols_bounds: Bounds<Pixels>,
    usd: &[f64],
    max_usd: f64,
    hovered: Option<usize>,
    dims: &[f32],
    window: &mut Window,
) {
    let scale = f32::from(window.rem_size()) / 16.0;
    let ox = f32::from(cols_bounds.origin.x);
    let oy = f32::from(cols_bounds.origin.y);
    let w = f32::from(cols_bounds.size.width);
    let h = f32::from(cols_bounds.size.height);
    if w <= 0.0 || h <= 0.0 {
        return;
    }

    // 4 horizontal gridlines at 0%, 25%, 50%, 75% (menu.css 462).
    let grid_color = color_a(COST_GRIDLINE_A);
    let line_h = px(1.);
    for q in 0..4 {
        let y = oy + (q as f32 * 0.25 * h).round();
        window.paint_quad(fill(
            bounds(point(px(ox), px(y)), size(px(w), line_h)),
            grid_color,
        ));
    }

    let geom = CostBarGeom::layout(
        usd,
        max_usd,
        w,
        h,
        COST_COL_GAP * scale,
        COST_BLOCK_MIN_H * scale,
    );

    // Faint band behind the hovered day (`.cs-col.on`, menu.css 467).
    if let Some(hi) = hovered
        && let Some(&(left, block_h)) = geom.cols.get(hi)
    {
        let pad = COST_HALO_PAD * scale;
        let band_h = if block_h > 0.0 {
            block_h
        } else {
            COST_BLOCK_MIN_H * scale
        };
        let top = oy + h - band_h;
        let mut halo = fill(
            bounds(
                point(px(ox + left - pad), px(top - pad)),
                size(px(geom.col_w + pad * 2.0), px(band_h + pad * 2.0)),
            ),
            color_a(PAGE_ROW_FOCUS_A),
        );
        halo.corner_radii = Corners::all(px((COST_HALO_RADIUS + COST_HALO_PAD) * scale));
        window.paint_quad(halo);
    }

    // Daily blocks in Claude's warm terracotta block colour; non-hovered dim to 0.55 on hover
    // (`dims`: how far each column is into that).
    let base_col = color(COST_CLAUDE_BLOCK);
    let radius = px(COST_BLOCK_RADIUS * scale);

    for (i, &(left, block_h)) in geom.cols.iter().enumerate() {
        if block_h <= 0.0 {
            continue;
        }
        let dim = dims.get(i).copied().unwrap_or(0.);
        let mut col = base_col;
        col.a *= 1. - (1. - COST_DIM_OPACITY) * dim;
        let mut q = fill(
            bounds(
                point(px(ox + left), px(oy + h - block_h)),
                size(px(geom.col_w), px(block_h)),
            ),
            col,
        );
        q.corner_radii = Corners::all(radius);
        window.paint_quad(q);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_layout_scales_heights_floors_positive_days_and_skips_zero() {
        let usd = [0.0, 0.05, 5.0, 10.0];
        let g = CostBarGeom::layout(&usd, 10.0, 412.0, 210.0, 4.0, 4.0);
        // 4 cols, 3 gaps of 4 = 12 -> 400 / 4 = 100 each.
        assert!((g.col_w - 100.0).abs() < 1e-4);
        assert_eq!(g.cols[0], (0.0, 0.0));
        // Tiny positive day gets the 4 px minimum floor so it remains visible.
        assert_eq!(g.cols[1], (104.0, 4.0));
        assert_eq!(g.cols[2], (208.0, 105.0));
        assert_eq!(g.cols[3], (312.0, 210.0));
    }

    #[test]
    fn nearest_column_picks_closest_center_and_clamps_edges() {
        let usd = [1.0; 5];
        let g = CostBarGeom::layout(&usd, 1.0, 516.0, 210.0, 4.0, 4.0);
        assert_eq!(g.nearest(-10.0), Some(0));
        assert_eq!(g.nearest(50.0), Some(0));
        assert_eq!(g.nearest(154.0), Some(1));
        assert_eq!(g.nearest(999.0), Some(4));
    }

    #[test]
    fn tooltip_sits_right_of_left_columns_left_of_right_columns_and_clamps_inside_plot() {
        let usd = [10.0; 30];
        let g = CostBarGeom::layout(&usd, 10.0, 774.0, 210.0, 4.0, 4.0);
        let (lx, ly) = cost_tip_position(&g, 2, 774.0, 236.0, 256.0, 112.0);
        let (c2_left, _) = g.cols[2];
        assert!(
            lx > c2_left + g.col_w,
            "left-half column puts tooltip to its right: lx={lx}"
        );
        // Full-height bar top is at 236 - 210 = 26 -> top = 26 - 4 = 22.
        assert!((ly - 22.0).abs() < 1e-4);

        let (rx, _) = cost_tip_position(&g, 25, 774.0, 236.0, 256.0, 112.0);
        let (c25_left, _) = g.cols[25];
        assert!(
            rx + 256.0 < c25_left,
            "right-half column puts tooltip to its left: rx={rx}"
        );

        // Zero-height day clamps bottom inside plot_h - tip_h = 124.
        let mut z = usd;
        z[0] = 0.0;
        let gz = CostBarGeom::layout(&z, 10.0, 774.0, 210.0, 4.0, 4.0);
        let (_, zy) = cost_tip_position(&gz, 0, 774.0, 236.0, 256.0, 112.0);
        assert!((zy - 124.0).abs() < 1e-4);
    }
}
