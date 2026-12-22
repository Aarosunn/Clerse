//! A chat's subagent strip (`.cagents`, `docs/artifact/index.html:5253-5299`): a bar fused to the top
//! edge of the window, and above it (below it in full screen) the panel with one tab per agent
//! and the picked agent's detail. Read only: the caller wires the clicks.

use gpui::{
    AnyElement, Bounds, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    PathBuilder, Pixels, SharedString, Stateful, StatefulInteractiveElement, Styled, canvas, div,
    point, prelude::FluentBuilder, px,
};

use super::{ClickHandler, ItemHandler, PlanMark, mono, progress_mark, text, text_tip, text_w};
use crate::icons::{Icon, icon};
use crate::motion::{self, Motion};
use crate::tokens::*;

/// How a tab's agent stands (its dot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentDot {
    Running,
    Done,
    Failed,
}

/// One tab: the dot, the task, and its count (`count` carries "done · 11" once it is over).
pub struct AgentTabView {
    pub label: SharedString,
    pub dot: AgentDot,
    pub count: SharedString,
    /// The tab's tooltip, its whole line (UX `.ag-tab` title).
    pub tip: SharedString,
}

const AGENT_EYE: f32 = 10.;
const EYE_RADIUS: f32 = 2.5;
const EYE_LOOK: Motion = Motion {
    ms: 2600,
    delay_ms: 0,
    ease: motion::ease_look,
};

/// The running eye at phase `t` of its loop: (degrees turned, scale). UX `agLook`: it rests for
/// an eighth of the loop, then turns a quarter over the next eighth; half way round it is 0.9.
fn eye_pose(t: f32) -> (f32, f32) {
    /// (loop fraction, degrees, scale) keyframes.
    const KEYS: [(f32, f32, f32); 10] = [
        (0., 0., 1.),
        (0.12, 0., 1.),
        (0.25, 90., 0.9),
        (0.37, 90., 0.9),
        (0.50, 180., 1.),
        (0.62, 180., 1.),
        (0.75, 270., 0.9),
        (0.87, 270., 0.9),
        (1., 360., 1.),
        (1., 360., 1.),
    ];
    let t = t.clamp(0., 1.);
    let i = KEYS
        .iter()
        .rposition(|k| k.0 <= t)
        .unwrap_or(0)
        .min(KEYS.len() - 3);
    let (a, b) = (KEYS[i], KEYS[i + 1]);
    let e = (EYE_LOOK.ease)((t - a.0) / (b.0 - a.0));
    (a.1 + (b.1 - a.1) * e, a.2 + (b.2 - a.2) * e)
}

/// The cream rounded square of the eye, turned and scaled about its middle.
fn turned_eye(t: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window, _| {
            let (deg, scale) = eye_pose(t);
            let (sin, cos) = deg.to_radians().sin_cos();
            let k = f32::from(window.rem_size()) / 16.;
            let (half, r) = (AGENT_EYE / 2. * scale * k, EYE_RADIUS * scale * k);
            let mid = b.center();
            let at = |x: f32, y: f32| mid + point(px(x * cos - y * sin), px(x * sin + y * cos));
            let mut path = PathBuilder::fill();
            path.move_to(at(-half + r, -half));
            path.line_to(at(half - r, -half));
            path.curve_to(at(half, -half + r), at(half, -half));
            path.line_to(at(half, half - r));
            path.curve_to(at(half - r, half), at(half, half));
            path.line_to(at(-half + r, half));
            path.curve_to(at(-half, half - r), at(-half, half));
            path.line_to(at(-half, -half + r));
            path.curve_to(at(-half + r, -half), at(-half, -half));
            if let Ok(path) = path.build() {
                window.paint_path(path, color(CREAM));
            }
        },
    )
    .size_full()
}

/// The bar's tooltip (UX `.ag-bar` title).
pub const AGENT_BAR_TIP: &str = "Subagents";

/// The bar (`.ag-bar`): the eye (lit while something runs), `summary`, one segment per step
/// and the chevron. The caller adds the click.
pub fn agent_bar(summary: &str, running: bool, open: bool, marks: &[PlanMark]) -> Stateful<Div> {
    let eye = div().flex_none().size(u(AGENT_EYE));
    let eye = if running {
        // Quarter turns for as long as something runs (UX `agLook`); a square turned a quarter
        // looks the same, so it is painted, turning, rather than laid out.
        motion::pulse(eye, "agent-eye", EYE_LOOK, |eye, t| {
            eye.child(turned_eye(t))
        })
    } else {
        eye.rounded(u(EYE_RADIUS))
            .bg(color(AGENT_MUTE_INK))
            .into_any_element()
    };
    let segs = marks.iter().map(|m| {
        div()
            .flex_1()
            .max_w(u(18.))
            .h_full()
            .rounded(u(1.5))
            .bg(color(match m {
                PlanMark::Done => AGENT_SEG_DONE,
                PlanMark::Doing => AGENT_SEG_DOING,
                PlanMark::Todo => AGENT_SEG,
            }))
    });
    // Shut it points up (the panel grows upward), open it points down (artifact `.ag-chev`).
    let chevron = icon(Icon::ChevronDown, u(10.), color(TEXT_PLACEHOLDER)).when(!open, |c| {
        c.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5)))
    });
    div()
        .id("agent-bar")
        .tooltip(text_tip(AGENT_BAR_TIP))
        .h(u(AGENT_BAR_H))
        .w_full()
        .flex()
        .items_center()
        .gap(u(10.))
        .px(u(12.))
        .cursor_pointer()
        .bg(color(AGENT_BG))
        .border_1()
        .border_b_0()
        .border_color(color(AGENT_LINE))
        .rounded_t(u(if open { 0. } else { 12. }))
        .hover(|s| s.bg(color(AGENT_HOVER)))
        .child(eye)
        .child(
            text_w(12., AGENT_INK, FontWeight::MEDIUM)
                .flex_none()
                .child(SharedString::from(summary.to_string())),
        )
        .child(
            div()
                .flex_1()
                .min_w(u(20.))
                .h(u(5.))
                .flex()
                .gap(u(2.))
                .children(segs),
        )
        .child(chevron)
}

/// The panel: the tabs with "clear finished" after them (`clear`, when something is over), and
/// `body` (the picked agent's [`agent_detail`]) scrolling under. `down`: full screen, where it
/// drops over the chat instead of growing up. `key` tells one chat's scroll and dots from
/// another's.
pub fn agent_panel(
    key: usize,
    tabs: Vec<AgentTabView>,
    sel: usize,
    on_tab: ItemHandler,
    clear: Option<ClickHandler>,
    body: AnyElement,
    down: bool,
) -> Div {
    let tabs = tabs.into_iter().enumerate().map(|(i, t)| {
        let on = on_tab.clone();
        let (ink, selected) = match (t.dot, i == sel) {
            (_, true) => (TEXT, true),
            (AgentDot::Running, false) => (AGENT_INK, false),
            _ => (AGENT_MUTE_INK, false),
        };
        let dot = div().flex_none().size(u(7.)).rounded_full();
        let dot = match t.dot {
            AgentDot::Running => motion::pulse(
                dot.bg(color(AGENT_DOT_LIVE)),
                ("agent-dot", key * 64 + i),
                motion::BREATH,
                |d, t| d.opacity(1. - 0.65 * motion::breath(t)),
            ),
            AgentDot::Done => dot.bg(color(TEXT_FAINT)).into_any_element(),
            AgentDot::Failed => dot.bg(color(DANGER)).into_any_element(),
        };
        div()
            .id(("agent-tab", key * 64 + i))
            .debug_selector(move || format!("agent-tab-{key}-{i}"))
            // The tabs keep their width and the row scrolls sideways (`.ag-tab { flex: none }`).
            .flex_none()
            .max_w(u(AGENT_TAB_MAX_W))
            .flex()
            .items_center()
            .gap(u(7.))
            .px(u(12.))
            .py(u(9.))
            .cursor_pointer()
            .border_b_2()
            .border_color(if selected {
                color(BRICK)
            } else {
                gpui::transparent_black()
            })
            .hover(|s| s.bg(color(AGENT_HOVER)))
            .tooltip(text_tip(t.tip))
            .on_click(move |_, w, cx| on(i, w, cx))
            .child(dot)
            .child(
                text_w(12., ink, FontWeight::MEDIUM)
                    .flex_shrink()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(t.label),
            )
            .child(
                mono(11., TEXT_PLACEHOLDER)
                    .debug_selector(move || format!("agent-tab-count-{key}-{i}"))
                    .flex_none()
                    .child(t.count),
            )
    });
    let clear = clear.map(|on| {
        let button = text_w(11., TEXT_PLACEHOLDER, FontWeight::MEDIUM)
            .id(("agent-clear", key))
            .debug_selector(move || format!("agent-clear-{key}"))
            .flex_none()
            .mx(u(10.))
            .px(u(8.))
            .py(u(3.))
            .rounded(u(6.))
            .cursor_pointer()
            .bg(color(AGENT_CLEAR))
            .hover(|s| s.bg(color(AGENT_CLEAR_HOVER)).text_color(color(TEXT)))
            .on_click(move |e, w, cx| on(e, w, cx))
            .child("clear finished");
        div().flex_none().flex().items_center().child(button)
    });
    div()
        .w_full()
        .max_h(u(AGENT_PANEL_MAX_H))
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(color(AGENT_BG))
        .border_1()
        .border_color(color(AGENT_LINE))
        .when(!down, |d| {
            d.rounded_t(u(14.))
                .shadow(vec![shadow(-8., 22., AGENT_SHADOW_UP_A)])
        })
        .when(down, |d| {
            d.rounded_b(u(14.))
                .shadow(vec![shadow(10., 26., AGENT_SHADOW_DOWN_A)])
        })
        .child(
            div()
                .flex_none()
                .w_full()
                .flex()
                .border_b_1()
                .border_color(color(AGENT_LINE))
                .child(
                    div()
                        .id(("agent-tabs", key))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .overflow_x_scroll()
                        .children(tabs),
                )
                .children(clear),
        )
        .child(super::scroll_list(
            ("agent-body-thumb", key),
            div().flex_1(),
            div()
                .id(("agent-body", key))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(u(12.))
                .pt(u(8.))
                .pb(u(6.))
                .child(body),
        ))
}

/// A shadow (`BoxShadow` takes `Pixels` only, so not `u()`, like `window_shadow`).
fn shadow(y: f32, blur: f32, rgba: u32) -> gpui::BoxShadow {
    gpui::BoxShadow {
        color: color_a(rgba),
        offset: gpui::point(gpui::px(0.), gpui::px(y)),
        blur_radius: gpui::px(blur),
        spread_radius: gpui::px(0.),
    }
}

/// The picked agent in full (`agDraw`'s `.ag-body`): its task and model, how it stands, its
/// steps, and the last tool calls (or "none yet").
pub fn agent_detail(
    key: usize,
    label: &str,
    model: Option<&str>,
    status: &str,
    steps: Vec<(String, PlanMark)>,
    calls: Vec<String>,
) -> Div {
    let head = div()
        .flex()
        .items_baseline()
        .gap(u(8.))
        .child(
            text_w(13., TEXT, FontWeight::MEDIUM)
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(SharedString::from(label.to_string())),
        )
        .children(model.map(|m| {
            mono(11., TEXT_SECONDARY)
                .flex_none()
                .px(u(6.))
                .py(u(1.))
                .rounded(u(6.))
                .border_1()
                .border_color(color_a(AGENT_MODEL_LINE_A))
                .child(SharedString::from(m.to_string()))
        }))
        .child(
            mono(11., TEXT_PLACEHOLDER)
                .flex_none()
                .ml_auto()
                .child(SharedString::from(status.to_string())),
        );
    let steps = div()
        .flex()
        .flex_col()
        .py(u(4.))
        .children(steps.into_iter().enumerate().map(|(i, (t, m))| {
            let ink = match m {
                PlanMark::Done => TEXT_PLACEHOLDER,
                PlanMark::Doing => TEXT,
                PlanMark::Todo => TEXT_PROSE,
            };
            let row = text(12.5, ink)
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .child(SharedString::from(t));
            div()
                .flex()
                .items_start()
                .gap(u(9.))
                .py(u(2.))
                .child(progress_mark(m, key * 64 + i))
                .child(if m == PlanMark::Done {
                    row.line_through()
                } else {
                    row
                })
        }));
    let none = calls.is_empty();
    let rows = if none {
        vec!["none yet".to_string()]
    } else {
        calls
    };
    div()
        .flex()
        .flex_col()
        .child(head)
        .child(steps)
        .child(
            mono(11., TEXT_PLACEHOLDER)
                .font_weight(FontWeight::MEDIUM)
                .mt(u(4.))
                .mb(u(3.))
                .child("last tool calls"),
        )
        .children(rows.into_iter().map(|r| {
            mono(12., TEXT_SECONDARY)
                .line_height(gpui::relative(1.4))
                .py(u(2.))
                .overflow_hidden()
                .text_ellipsis()
                .child(SharedString::from(r))
        }))
}

const PANEL_IN: Motion = Motion {
    ms: 200,
    delay_ms: 0,
    ease: motion::ease_lift,
};
const PANEL_SLIDE: f32 = 10.;

/// The whole strip: `bar` fused to the window, and the open `panel` above it, or in full
/// screen (`down`) hanging below it over the chat without moving anything. Placed by the caller
/// (absolute, its bottom on the window's top).
pub fn agent_strip(bar: impl IntoElement, panel: Option<Div>, down: bool) -> Div {
    let strip = div().w_full().flex().flex_col();
    // It opens out of the bar (UX `agUp`, in full screen `agDown`).
    let from = if down { -PANEL_SLIDE } else { PANEL_SLIDE };
    let panel = panel.map(|p| {
        motion::play(p.relative(), "agent-panel", PANEL_IN, move |d, t| {
            d.top(u(from * (1. - t))).opacity(t)
        })
    });
    match (panel, down) {
        (Some(p), false) => strip.child(p).child(bar),
        (Some(p), true) => strip
            .child(bar)
            .child(div().absolute().top_full().left_0().right_0().child(p)),
        (None, _) => strip.child(bar),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eye_rests_then_turns_a_quarter_and_shrinks_on_the_odd_ones() {
        assert_eq!(eye_pose(0.), (0., 1.));
        assert_eq!(eye_pose(0.12), (0., 1.));
        let (deg, scale) = eye_pose(0.3);
        assert!((deg - 90.).abs() < 1e-3 && (scale - 0.9).abs() < 1e-3);
        assert!((eye_pose(0.56).0 - 180.).abs() < 1e-3);
        let (deg, scale) = eye_pose(1.);
        assert!((deg - 360.).abs() < 1e-3 && (scale - 1.).abs() < 1e-3);
    }
}
