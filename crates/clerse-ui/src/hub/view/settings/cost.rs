//! The settings sheet's Cost page: the 30-day total, the daily bar chart with its hover
//! summary, and "Where it went".

use super::super::Tx;
use super::super::sh;
use crate::hub::live::{Click, SheetAction, SheetUi};
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::motion::{self, Tween};
use clerse_theme::shapes::{CostBarGeom, cost_tip_position, cost_tip_shadow, paint_cost_chart};
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    Bounds, Div, HighlightStyle, InteractiveElement, IntoElement, MouseMoveEvent, ParentElement,
    Pixels, RenderOnce, StatefulInteractiveElement, Styled, StyledText, canvas, div,
    prelude::FluentBuilder, relative,
};
use std::{cell::Cell, rc::Rc};

/// The Cost page (menu.js `costHtml` 589-648, menu.css 438-501; Claude only): 30-day headline
/// total, Claude 100% tile, 3-cell token card, custom-painted daily bar chart with hover tooltip,
/// and "Where it went" segmented table (Canvas / Section / Model). Without any price: the tokens
/// and the table.
pub(super) fn cost(c: &Cost, tx: &Tx, local: &SheetUi) -> Div {
    if c.empty {
        return settings_card()
            .border_color(color(SHEET_CARD_BORDER))
            .mt(u(22.))
            .debug_selector(|| "settings-cost-empty".into())
            .child(
                div().px(u(18.)).py(u(16.)).child(
                    text(TYPE_LABEL, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child("No cost yet. It appears after your first chat."),
                ),
            );
    }

    let total = div()
        .mt(u(22.))
        .mb(u(20.))
        .flex()
        .items_center()
        .gap(u(16.))
        .child(
            mono(TYPE_COST_BIG, TEXT)
                .font_weight(WEIGHT_SEMIBOLD)
                .line_height(relative(1.1))
                .debug_selector(|| "settings-cost-total".into())
                .child(sh(&c.total)),
        )
        .children(c.note.as_ref().map(|note| {
            text(TYPE_LABEL, TEXT_HINT)
                .line_height(relative(HUB_LINE_HEIGHT))
                .debug_selector(|| "settings-cost-note".into())
                .child(sh(note))
        }));

    let provider = div()
        .mb(u(16.))
        .flex()
        .flex_col()
        .debug_selector(|| "settings-cost-provider".into())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(7.))
                        .child(icon(Icon::AgentClaude, u(COST_ICON), color(CLAUDE_BRAND)))
                        .child(
                            text(TYPE_LABEL, TEXT_SECONDARY)
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .child("Claude Code"),
                        ),
                )
                .child(
                    mono(TYPE_LABEL, TEXT)
                        .font_weight(WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&c.total)),
                ),
        )
        .child(
            div()
                .w_full()
                .h(u(COST_PROV_BAR_H))
                .mt(u(8.))
                .mb(u(6.))
                .rounded(u(USAGE_BAR_RADIUS))
                .bg(color(STATUS_RULE))
                .overflow_hidden()
                .child(
                    div()
                        .size_full()
                        .rounded(u(USAGE_BAR_RADIUS))
                        .bg(color(ACCENT_OUTLINE)),
                ),
        )
        .child(
            text(TYPE_COST_SMALL, TEXT_FAINT)
                .line_height(relative(HUB_LINE_HEIGHT))
                .child(sh(&c.provider_sub)),
        );

    let tokens = settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .flex()
        .flex_row()
        .mb(u(12.))
        .debug_selector(|| "settings-cost-tokens".into())
        .children(c.token_cells.iter().enumerate().map(|(i, cell)| {
            div()
                .flex_1()
                .min_w_0()
                .px(u(16.))
                .py(u(12.))
                .flex()
                .flex_col()
                .gap(u(3.))
                .when(i > 0, |d| d.border_l_1().border_color(color(ROW_DIVIDER)))
                .child(
                    text(TYPE_COST_SMALL, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&cell.label)),
                )
                .child(
                    mono(TYPE_COST_TOK, TEXT)
                        .font_weight(WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&cell.value)),
                )
                .children((!cell.sub.is_empty()).then(|| {
                    text(TYPE_COST_SUB, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w_full()
                        .truncate()
                        .child(sh(&cell.sub))
                }))
        }));

    let chart = settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .pt(u(14.))
        .px(u(18.))
        .pb(u(10.))
        .debug_selector(|| "settings-cost-chart".into())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(12.))
                .mb(u(12.))
                .child(
                    text(TYPE_LABEL, TEXT_SECONDARY)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child("Daily cost"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(5.))
                        .child(icon(Icon::AgentClaude, u(COST_ICON), color(CLAUDE_BRAND)))
                        .child(
                            text(TYPE_COST_SMALL, TEXT_HINT)
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .child("Claude Code"),
                        ),
                ),
        )
        .child(CostPlot {
            y_max: c.y_max.clone(),
            max_day_usd: c.max_day_usd,
            avg_cents: c.avg_cents.clone(),
            days: c.days.clone(),
            hovered: local.cost_hover.filter(|&i| i < c.days.len()),
            tx: tx.clone(),
        })
        .child(
            div()
                .mt(u(8.))
                .flex()
                .gap(u(COST_COL_GAP))
                .children(c.days.iter().map(|d| {
                    div().flex_1().min_w_0().flex().justify_center().children(
                        (!d.axis.is_empty()).then(|| {
                            text(TYPE_COST_SUB, TEXT_FAINT)
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .child(sh(&d.axis))
                        }),
                    )
                })),
        );

    let seg = div()
        .flex_none()
        .flex()
        .items_center()
        .p(u(2.))
        .rounded(u(8.))
        .border_1()
        .border_color(color(STATUS_RULE))
        .debug_selector(|| "settings-cost-seg".into())
        .children(CostBy::ALL.iter().enumerate().map(|(i, &by)| {
            let on = by == c.by;
            // The label's colour is the segment's own, so hovering brightens it.
            text(TYPE_META, if on { TEXT } else { TEXT_SECONDARY })
                .line_height(relative(HUB_LINE_HEIGHT))
                .id(("settings-cost-by", i))
                .debug_selector(move || format!("settings-cost-by-{i}"))
                .h(u(COST_SEG_H))
                .px(u(10.))
                .rounded(u(6.))
                .flex()
                .items_center()
                .cursor_pointer()
                .when(on, |d| d.bg(color_a(PAGE_ROW_FOCUS_A)))
                .hover(|s| s.text_color(color(TEXT)))
                .on_click(tx.on(Click::CostBy(by)))
                .child(by.label())
        }));

    let table_head = div()
        .mt(u(22.))
        .mb(u(10.))
        .flex()
        .items_center()
        .justify_between()
        .gap(u(8.))
        .child(
            text(TYPE_LABEL, TEXT_SECONDARY)
                .line_height(relative(HUB_LINE_HEIGHT))
                .child("Where it went"),
        )
        .child(seg);

    let row_count = c.rows.len();
    let table = settings_card()
        .border_color(color(SHEET_CARD_BORDER))
        .debug_selector(|| "settings-cost-table".into())
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(16.))
                .pt(u(12.))
                .px(u(18.))
                .pb(u(8.))
                .border_b_1()
                .border_color(color(ROW_DIVIDER))
                .child(
                    text(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .flex_1()
                        .min_w_0()
                        .child(c.by.label()),
                )
                .child(
                    text(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_COST_W))
                        .flex_none()
                        .text_right()
                        .child("Cost"),
                )
                .child(
                    text(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_NUM_W))
                        .flex_none()
                        .text_right()
                        .child("Share"),
                )
                .child(
                    text(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_NUM_W))
                        .flex_none()
                        .text_right()
                        .child("Tokens"),
                ),
        )
        .children(c.rows.iter().enumerate().map(|(i, r)| {
            let name_color = if r.other { TEXT_HINT } else { TEXT };
            let row = div()
                .w_full()
                .h(u(COST_ROW_H))
                .px(u(18.))
                .flex()
                .items_center()
                .gap(u(16.))
                .debug_selector(move || format!("settings-cost-row-{i}"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .gap(u(3.))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(u(7.))
                                .min_w_0()
                                .children(r.show_icon.then(|| {
                                    icon(Icon::AgentClaude, u(COST_ICON), color(CLAUDE_BRAND))
                                }))
                                .child(
                                    text_w(TYPE_BODY, name_color, WEIGHT_MEDIUM)
                                        .line_height(relative(HUB_LINE_HEIGHT))
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(sh(&r.name)),
                                ),
                        )
                        .child(
                            text(TYPE_META, TEXT_HINT)
                                .line_height(relative(HUB_LINE_HEIGHT))
                                .w_full()
                                .truncate()
                                .child(sh(&r.detail)),
                        ),
                )
                .child(
                    mono(TYPE_LABEL, TEXT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_COST_W))
                        .flex_none()
                        .text_right()
                        .child(sh(&r.cost)),
                )
                .child(
                    mono(TYPE_MONO_CODE, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_NUM_W))
                        .flex_none()
                        .text_right()
                        .child(sh(&r.share)),
                )
                .child(
                    mono(TYPE_MONO_CODE, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_COL_NUM_W))
                        .flex_none()
                        .text_right()
                        .child(sh(&r.tokens)),
                );
            if i + 1 < row_count {
                row.border_b_1().border_color(color(ROW_DIVIDER))
            } else {
                row
            }
        }));

    div()
        .flex()
        .flex_col()
        .debug_selector(|| "settings-cost".into())
        .child(total)
        .children(c.priced.then_some(provider))
        .child(tokens)
        .children(c.priced.then_some(chart))
        .child(table_head)
        .child(table)
        .child(div().h(u(28.)).flex_none())
}

/// The `.cs-tip` card's height (design px) until it has been drawn once: one footer line.
const COST_TIP_H: f32 = 110.;

/// How far column `i` should dim with the pointer on day `hovered`: every other day does.
fn column_dim(hovered: Option<usize>, i: usize) -> f32 {
    if hovered.is_some_and(|h| h != i) {
        1.
    } else {
        0.
    }
}

/// The interactive daily plot area (`.cs-plot`): custom-painted gridlines/columns via
/// `clerse_theme::shapes::paint_cost_chart`, nearest-column pointer tracking, and floating hover
/// tooltip (`.cs-tip`).
#[derive(IntoElement)]
struct CostPlot {
    y_max: String,
    max_day_usd: f64,
    avg_cents: String,
    days: Vec<CostDayBar>,
    hovered: Option<usize>,
    tx: Tx,
}

impl RenderOnce for CostPlot {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let bounds_state = window.use_keyed_state("settings-cost-plot-bounds", cx, |_, _| {
            Rc::new(Cell::new(Bounds::<Pixels>::default()))
        });
        let cols_bounds = bounds_state.read(cx).clone();
        // The summary's height as last drawn (menu.js places it by its `offsetHeight`).
        let tip_h = window
            .use_keyed_state("settings-cost-tip-height", cx, |_, _| {
                Rc::new(Cell::new(COST_TIP_H))
            })
            .read(cx)
            .clone();
        let usd: Vec<f64> = self.days.iter().map(|d| d.usd).collect();
        let scale = (f32::from(window.rem_size()) / 16.0).max(0.1);
        let cur_bounds = cols_bounds.get();
        let plot_w_design = if f32::from(cur_bounds.size.width) > 0.0 {
            f32::from(cur_bounds.size.width) / scale
        } else {
            774.
        };

        let motion_state = window.use_keyed_state("settings-cost-motion", cx, |_, _| {
            (Vec::<Tween>::new(), None::<usize>)
        });
        let n = usd.len();
        let now = motion::now_ms();
        let hovered = self.hovered;
        let (dims, shown, running) = motion_state.update(cx, |(cols, last), _| {
            cols.resize(n, Tween::at_rest(0.));
            let dims: Vec<f32> = cols
                .iter_mut()
                .enumerate()
                .map(|(i, t)| {
                    let to = column_dim(hovered, i);
                    t.go(to, now, motion::COST_DIM);
                    t.value(now)
                })
                .collect();
            // The summary stays on its day while it fades out.
            *last = hovered.or(*last);
            let running = cols.iter().any(|t| t.running(now));
            (dims, *last, running)
        });
        if running {
            window.request_animation_frame();
        }
        let paint_usd = usd.clone();
        let paint_bounds = cols_bounds.clone();
        let max_usd = self.max_day_usd;
        let bars_canvas = canvas(
            move |bd, _, _| {
                paint_bounds.set(bd);
                bd
            },
            move |bd, _, window, _| {
                paint_cost_chart(bd, &paint_usd, max_usd, hovered, &dims, window);
            },
        )
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(u(COST_COLS_H));

        let move_usd = usd.clone();
        let move_bounds = cols_bounds.clone();
        let move_tx = self.tx.clone();
        let on_move = move |e: &MouseMoveEvent, window: &mut gpui::Window, cx: &mut gpui::App| {
            let b = move_bounds.get();
            let w = f32::from(b.size.width);
            let h = f32::from(b.size.height);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let sc = f32::from(window.rem_size()) / 16.0;
            let geom = CostBarGeom::layout(
                &move_usd,
                max_usd,
                w,
                h,
                COST_COL_GAP * sc,
                COST_BLOCK_MIN_H * sc,
            );
            let rel_x = f32::from(e.position.x - b.origin.x);
            let next = geom.nearest(rel_x);
            if next != hovered {
                move_tx.sheet(SheetAction::CostHover(next), cx);
            }
        };

        let leave_tx = self.tx.clone();
        let on_hover = move |&is_hovered: &bool, _: &mut gpui::Window, cx: &mut gpui::App| {
            if !is_hovered && hovered.is_some() {
                leave_tx.sheet(SheetAction::CostHover(None), cx);
            }
        };

        let tip = shown.filter(|&i| i < n).and_then(|hi| {
            let day = self.days.get(hi)?;
            let geom = CostBarGeom::layout(
                &usd,
                max_usd,
                plot_w_design,
                COST_COLS_H,
                COST_COL_GAP,
                COST_BLOCK_MIN_H,
            );
            let (tx_pos, ty_pos) = cost_tip_position(
                &geom,
                hi,
                plot_w_design,
                COST_PLOT_H,
                COST_TIP_W,
                tip_h.get(),
            );
            let mut glide =
                |id: &'static str, to: f32, m: motion::Motion| motion::glide(id, to, m, window, cx);
            let left = glide("settings-cost-tip-x", tx_pos, motion::COST_TIP);
            let top = glide("settings-cost-tip-y", ty_pos, motion::COST_TIP);
            let opacity = glide(
                "settings-cost-tip-fade",
                if hovered.is_some() { 1. } else { 0. },
                motion::COST_DIM,
            );
            let tip_h = tip_h.clone();
            let measure = canvas(
                move |b: Bounds<Pixels>, window, _| {
                    let h = f32::from(b.size.height) / scale;
                    if (h - tip_h.replace(h)).abs() > 0.5 {
                        window.on_next_frame(|window, _| window.refresh());
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full();
            (opacity > 0.).then(|| {
                cost_tooltip(day, self.days.len(), &self.avg_cents, left, top)
                    .child(measure)
                    .opacity(opacity)
            })
        });

        div()
            .id("settings-cost-plot")
            .debug_selector(|| "settings-cost-plot".into())
            .relative()
            .w_full()
            .h(u(COST_PLOT_H))
            .on_mouse_move(on_move)
            .on_hover(on_hover)
            .child(
                mono(TYPE_COST_YMAX, TEXT_FAINT)
                    .line_height(relative(HUB_LINE_HEIGHT))
                    .absolute()
                    .left_0()
                    .top(u(-2.))
                    .child(sh(&self.y_max)),
            )
            .child(bars_canvas)
            .children(tip)
    }
}

/// Day hover summary popup (`.cs-tip`, menu.js 639-646, menu.css 473-485).
fn cost_tooltip(day: &CostDayBar, n_days: usize, avg_cents: &str, left: f32, top: f32) -> Div {
    let pct = if day.usd > 0.0 { "100%" } else { "0%" };
    let tail = format!(" your {n_days}-day average \u{00b7} {avg_cents}");
    // One run of text, so it wraps inside the card; the difference stands out of it.
    let (line, delta) = if day.vs_avg_pct == 0 {
        (format!("Right on{tail}"), None)
    } else {
        let (colour, word) = if day.vs_avg_pct > 0 {
            (COST_ABOVE, "above")
        } else {
            (COST_BELOW, "below")
        };
        let lead = format!("{}% {word}", day.vs_avg_pct.abs());
        let style = HighlightStyle {
            color: Some(color(colour)),
            font_weight: Some(WEIGHT_MEDIUM),
            ..Default::default()
        };
        let delta = (0..lead.len(), style);
        (lead + &tail, Some(delta))
    };
    let footer = text(TYPE_COST_SMALL, TEXT_FAINT)
        .line_height(relative(HUB_LINE_HEIGHT))
        .whitespace_normal()
        .debug_selector(|| "settings-cost-tip-footer".into())
        .child(StyledText::new(line).with_highlights(delta));

    div()
        .debug_selector(|| "settings-cost-tip".into())
        .absolute()
        .left(u(left))
        .top(u(top))
        .w(u(COST_TIP_W))
        .pt(u(12.))
        .px(u(14.))
        .pb(u(11.))
        .rounded(u(12.))
        .bg(color(COST_TIP_BG))
        .border_1()
        .border_color(color(COST_TIP_BORDER))
        .shadow(cost_tip_shadow())
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .gap(u(10.))
                .mb(u(8.))
                .child(
                    text(TYPE_META, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&day.tip_date)),
                )
                .child(
                    mono(TYPE_COST_TIP_TOTAL, TEXT)
                        .font_weight(WEIGHT_MEDIUM)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&day.cents)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .h(u(24.))
                .child(icon(Icon::AgentClaude, u(COST_ICON), color(CLAUDE_BRAND)))
                .child(
                    text(TYPE_META, TEXT_SECONDARY)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .flex_1()
                        .min_w_0()
                        .child("Claude Code"),
                )
                .child(
                    mono(TYPE_META, TEXT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(sh(&day.cents)),
                )
                .child(
                    mono(TYPE_COST_SMALL, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .w(u(COST_TIP_PCT_W))
                        .text_right()
                        .child(pct),
                ),
        )
        .child(
            div()
                .mt(u(8.))
                .pt(u(9.))
                .border_t_1()
                .border_color(color(COST_TIP_BORDER))
                .child(footer),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_other_days_dim_and_only_while_one_is_hovered() {
        assert_eq!((column_dim(None, 0), column_dim(Some(1), 1)), (0., 0.));
        assert_eq!(column_dim(Some(1), 0), 1.);
    }
}
