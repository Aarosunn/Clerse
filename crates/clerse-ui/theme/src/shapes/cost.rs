use crate::tokens::*;
use gpui::{Bounds, BoxShadow, Corners, Pixels, Window, bounds, fill, point, px, size};

#[derive(Debug, Clone, PartialEq)]
pub struct CostBarGeom {
    pub col_w: f32,
    pub gap: f32,
    pub cols: Vec<(f32, f32)>,
}

impl CostBarGeom {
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
                    ((v / max_usd) as f32 * cols_h)
                        .round()
                        .clamp(min_h.min(cols_h), cols_h)
                } else {
                    0.0
                };
                (left, h)
            })
            .collect();
        Self { col_w, gap, cols }
    }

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

pub fn cost_tip_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: color_a(COST_TIP_SHADOW_A),
            offset: point(px(0.), px(12.)),
            blur_radius: px(32.),
            spread_radius: px(0.),
            inset: false,
        },
        BoxShadow {
            color: color_a(COST_TIP_SHADOW_NEAR_A),
            offset: point(px(0.), px(2.)),
            blur_radius: px(6.),
            spread_radius: px(0.),
            inset: false,
        },
    ]
}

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

    if let Some(hi) = hovered
        && let Some(&(left, block_h)) = geom.cols.get(hi)
    {
        let pad = COST_HALO_PAD * scale;
        let top = oy + h - block_h;
        let mut halo = fill(
            bounds(
                point(px(ox + left - pad), px(top - pad)),
                size(px(geom.col_w + pad * 2.0), px(block_h + pad * 2.0)),
            ),
            color_a(PAGE_ROW_FOCUS_A),
        );
        halo.corner_radii = Corners::all(px((COST_HALO_RADIUS + COST_HALO_PAD) * scale));
        window.paint_quad(halo);
    }

    let base_col = color(ACCENT_OUTLINE);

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
        q.corner_radii = Corners::all(px(geom.col_w.min(block_h) / 2.));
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
        assert!((g.col_w - 100.0).abs() < 1e-4);
        assert_eq!(g.cols[0], (0.0, 0.0));
        assert_eq!(g.cols[1], (104.0, 4.0));
        assert_eq!(g.cols[2], (208.0, 105.0));
        assert_eq!(g.cols[3], (312.0, 210.0));
    }

    #[test]
    fn a_plot_lower_than_the_least_column_draws_each_day_at_its_full_height() {
        let g = CostBarGeom::layout(&[0.01, 10.0], 10.0, 100.0, 3.0, 4.0, 4.0);
        assert_eq!(g.cols[0].1, 3.0);
        assert_eq!(g.cols[1].1, 3.0);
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
        assert!((ly - 22.0).abs() < 1e-4);

        let (rx, _) = cost_tip_position(&g, 25, 774.0, 236.0, 256.0, 112.0);
        let (c25_left, _) = g.cols[25];
        assert!(
            rx + 256.0 < c25_left,
            "right-half column puts tooltip to its left: rx={rx}"
        );

        let mut z = usd;
        z[0] = 0.0;
        let gz = CostBarGeom::layout(&z, 10.0, 774.0, 210.0, 4.0, 4.0);
        let (_, zy) = cost_tip_position(&gz, 0, 774.0, 236.0, 256.0, 112.0);
        assert!((zy - 124.0).abs() < 1e-4);
    }
}
