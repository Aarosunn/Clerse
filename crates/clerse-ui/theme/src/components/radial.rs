//! Side popout pieces: the small glyph and text buttons inside the btw panel,
//! and the hover radials' arc fan the tour locked (owner 2026-12-07; artifact `.radial`): a bump
//! out of the window edge and round buttons fanned on an arc, no labels.

use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use crate::shapes;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    Point, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, point, px, size,
};
use std::rc::Rc;

pub type RingHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// A small square glyph button (the btw panel's clock and x, `.cside-x`): grey, raised on hover
/// and while `lit` (the clock with the history list open).
pub fn popout_glyph(
    id: impl Into<SharedString>,
    i: Icon,
    tip: &'static str,
    lit: bool,
    on_click: RingHandler,
) -> impl IntoElement {
    let id: SharedString = id.into();
    let sel = id.clone();
    div()
        .id(ElementId::Name(id))
        .debug_selector(move || sel.to_string())
        .size(u(22.))
        .rounded(u(5.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(lit, |d| d.bg(color(LEFT_POPUP_X_HOVER)))
        .hover(|st| st.bg(color(LEFT_POPUP_X_HOVER)))
        .on_click(move |_: &ClickEvent, w, cx| {
            cx.stop_propagation();
            on_click(w, cx)
        })
        .group("popout-glyph")
        .tooltip(text_tip(tip))
        .child(match i {
            Icon::X => close_x(BTW_NOTE, "popout-glyph").into_any_element(),
            _ => icon(i, u(15.), color(if lit { TEXT } else { BTW_NOTE }))
                .group_hover("popout-glyph", |s| s.text_color(color(TEXT)))
                .into_any_element(),
        })
}

/// A text button in a popout: `primary` = brick ("Pin to View"), else the plain grey one;
/// `danger` text for Delete.
pub fn popout_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    danger: bool,
    on_click: RingHandler,
) -> impl IntoElement {
    let id: SharedString = id.into();
    let sel = id.clone();
    let (bg, fg) = match (primary, danger) {
        (true, _) => (BTW_PIN, BTW_PIN_TEXT),
        (false, true) => (BTW_BUTTON, HISTORY_DELETE),
        _ => (BTW_BUTTON, TEXT),
    };
    let over = match primary {
        true => SEND_HOVER,
        false => BTW_BUTTON_HOVER,
    };
    text(TYPE_LABEL, fg)
        .id(ElementId::Name(id))
        .debug_selector(move || sel.to_string())
        .px(u(11.))
        .py(u(5.))
        .rounded(u(6.))
        .bg(color(bg))
        .cursor_pointer()
        .hover(move |st| st.bg(color(over)))
        .on_click(move |_: &ClickEvent, w, cx| {
            cx.stop_propagation();
            on_click(w, cx)
        })
        .child(label.into())
}

/// The btw answer's loader (`.cside-eye`): the mark's eye alone, a cream square turning.
pub fn btw_loader() -> Div {
    let turning = |t: f32| {
        canvas(
            |_, _, _| (),
            move |b: Bounds<gpui::Pixels>, (), window: &mut Window, _| {
                let k = f32::from(window.rem_size()) / 16.;
                shapes::paint_square(
                    window,
                    b.center(),
                    BTW_EYE * k,
                    BTW_EYE_RADIUS * k,
                    t,
                    color(CREAM),
                );
            },
        )
        .size_full()
    };
    div()
        .mt(u(6.))
        .mb(u(4.))
        .size(u(BTW_EYE))
        .flex_none()
        .child(motion::pulse(
            div().size_full(),
            "btw-eye",
            motion::EYE_TURN,
            move |slot, t| slot.child(turning((motion::EYE_TURN.ease)(t))),
        ))
}

// ---------------------------------------------------------------------------------------------
// The arc fan (artifact `.radial`, index.html 163-185, `mkRing` 3199-3240).
// ---------------------------------------------------------------------------------------------

/// The small count on a round button.
#[derive(Clone, Debug, PartialEq)]
pub struct Badge {
    pub text: SharedString,
    /// One of what it counts wants to be looked at: brick.
    pub hot: bool,
}

impl Badge {
    /// A quiet count; none for zero.
    pub fn count(n: usize) -> Option<Badge> {
        (n > 0).then(|| Badge {
            text: n.to_string().into(),
            hot: false,
        })
    }
}

/// One round button on a fan (`.rbtn`): no label (its title is the hover tooltip), a lit state
/// while what it toggles is open, an optional count badge.
#[derive(Clone)]
pub struct RoundButton {
    /// Element id (unique on screen).
    pub id: SharedString,
    /// The title, shown as the tooltip (artifact `ringDefs` `t`).
    pub tip: SharedString,
    pub icon: Icon,
    pub lit: bool,
    pub badge: Option<Badge>,
    pub on_click: RingHandler,
}

/// Angle of item `i` of `n` on the fan, degrees from the horizontal, y down: spread evenly over
/// the arc, which is longer the more there are (the artifact's `fan`); one item sits level.
fn fan_angle(i: usize, n: usize) -> f32 {
    let spread = match n {
        0 | 1 => return 0.,
        2 => FAN_ANGLE_DEG,
        3 => FAN_ANGLE_3_DEG,
        _ => FAN_ANGLE_4_DEG,
    };
    -spread + 2. * spread * i as f32 / (n - 1) as f32
}

/// Centres of `n` fan buttons around `anchor` (the middle of the window's left
/// edge), on an arc of `FAN_RADIUS`, design px.
pub fn fan_item_centres(anchor: Point<f32>, n: usize) -> Vec<Point<f32>> {
    (0..n)
        .map(|i| {
            let a = fan_angle(i, n).to_radians();
            point(
                anchor.x - a.cos() * FAN_RADIUS,
                anchor.y + a.sin() * FAN_RADIUS,
            )
        })
        .collect()
}

/// Whether `p` is on the fan's hover area (`.rhit`): the half disc of `FAN_HIT_R` outside the
/// window edge at `anchor`. The fan stays open while the pointer is on it.
pub fn fan_hit(anchor: Point<f32>, p: Point<f32>) -> bool {
    let dx = anchor.x - p.x;
    let dy = p.y - anchor.y;
    dx >= 0. && dx * dx + dy * dy <= FAN_HIT_R * FAN_HIT_R
}

/// How long the fan's open (or closing) motion runs for `n` items, ms.
pub fn fan_duration_ms(n: usize, closing: bool) -> u64 {
    let last = n.saturating_sub(1) as u64;
    if closing {
        motion::FAN_HUB_OUT
            .total_ms()
            .max(last * motion::FAN_BUTTON_STAGGER_MS + motion::FAN_BUTTON_OUT.ms)
    } else {
        motion::FAN_HUB_IN.ms.max(
            motion::FAN_BUTTON_DELAY_MS
                + last * motion::FAN_BUTTON_STAGGER_MS
                + motion::FAN_BUTTON_IN.ms,
        )
    }
}

/// How far out the bump and each of `n` buttons are (0 shut .. 1 open, eased) `ms` into the
/// open motion, or into the closing one (`closing`). Opening: the bump grows over
/// `FAN_HUB_IN`; button `i` flies out over `FAN_BUTTON_IN` after 50 + 40 i ms. Closing: the
/// buttons go first (their delay 50 ms shorter), the bump sinks after them (`FAN_HUB_OUT`).
pub fn fan_progress(ms: f32, n: usize, closing: bool) -> (f32, Vec<f32>) {
    let stagger = |i: usize| (i as u64 * motion::FAN_BUTTON_STAGGER_MS) as f32;
    if closing {
        let hub = 1. - motion::FAN_HUB_OUT.at(ms);
        let items = (0..n)
            .map(|i| 1. - motion::FAN_BUTTON_OUT.at(ms - stagger(i)))
            .collect();
        (hub, items)
    } else {
        let hub = motion::FAN_HUB_IN.at(ms);
        let first = motion::FAN_BUTTON_DELAY_MS as f32;
        let items = (0..n)
            .map(|i| motion::FAN_BUTTON_IN.at(ms - first - stagger(i)))
            .collect();
        (hub, items)
    }
}

/// Whether a fan button at progress `p` is drawn, and if so whether it takes clicks: a button
/// faded all the way out is dropped (an invisible one would still catch the pointer), and a
/// closing fan's buttons are past acting on.
pub fn fan_button_live(p: f32, closing: bool) -> Option<bool> {
    (p > 0.).then_some(!closing)
}

/// A round fan button, `scale` of its full size (the fly-out starts at .3), centred in a box of
/// its full size. `live`: it takes clicks (a closing fan's buttons don't).
pub fn round_button(b: RoundButton, scale: f32, live: bool, k: f32) -> gpui::Stateful<Div> {
    let s = FAN_BUTTON * scale;
    let badge = b.badge.map(|b| {
        let (fill, ink) = match b.hot {
            true => (BRICK, CREAM),
            false => (RADIAL_BADGE, RADIAL_BADGE_TEXT),
        };
        let says = b.text.clone();
        // Its ring is a disc of its own under it: with a border the fill shows round the outside.
        div()
            .debug_selector(move || format!("badge-{says}"))
            .absolute()
            // 4 px out of the box inside the button's line, as on the page.
            .top(u(FAN_BUTTON_LINE_W - 4.))
            .right(u(FAN_BUTTON_LINE_W - 4.))
            .min_w(u(16.))
            .h(u(16.))
            .p(u(2.))
            .rounded(u(8.))
            .bg(color(FAN_BADGE_LINE))
            .flex()
            .child(
                mono(9.5, ink)
                    .font_weight(gpui::FontWeight::BOLD)
                    .flex_1()
                    .px(u(3.))
                    .rounded(u(6.))
                    .bg(color(fill))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(b.text),
            )
    });
    // gpui paints a border over what is in its box, so the button's line would cross the badge:
    // the line is a child too, under the badge.
    let edge = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded_full()
        .border(u(FAN_BUTTON_LINE_W));
    let (fill, line) = if b.lit {
        (FAN_BUTTON_ON, FAN_BUTTON_ON_LINE)
    } else {
        (FAN_BUTTON_FILL, FAN_BUTTON_LINE)
    };
    let on_click = b.on_click.clone();
    let sel = b.id.clone();
    div()
        .id(ElementId::Name(b.id.clone()))
        .debug_selector(move || sel.to_string())
        .size(u(s))
        .rounded_full()
        .bg(color(fill))
        .shadow(vec![gpui::BoxShadow {
            color: color_a(FAN_BUTTON_SHADOW_A),
            offset: point(px(0.), px(8. * k)),
            blur_radius: px(16. * k),
            spread_radius: px(0.),
        }])
        .flex()
        .items_center()
        .justify_center()
        .when(live, |d| {
            d.cursor_pointer()
                .tooltip(text_tip(b.tip.clone()))
                .when(!b.lit, |d| d.hover(|st| st.bg(color(FAN_BUTTON_HOVER))))
                // Keeps its press: the window or canvas under it would select or pan on it.
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_: &ClickEvent, w, cx| {
                    cx.stop_propagation();
                    on_click(w, cx)
                })
        })
        .child(icon(b.icon, u(FAN_GLYPH * scale), color(TEXT)))
        .child(edge.border_color(color(line)))
        .children(badge)
}

/// The arc fan: a zero-size element the caller puts at the anchor (the middle of the window's
/// left edge). Draws the bump over the window's border in `POPOUT_BG` with its edge
/// in `edge_line` (the window's border colour: selected, waiting), and the buttons fanned out.
/// `motion` keys the open (or, with `closing`, the closing) motion; the caller drops a closing
/// fan after [`fan_duration_ms`]. Hover is the caller's: [`fan_hit`].
pub fn arc_fan(
    buttons: Vec<RoundButton>,
    edge_line: u32,
    closing: bool,
    key: impl Into<ElementId>,
    k: f32,
) -> AnyElement {
    let n = buttons.len();
    let total = fan_duration_ms(n, closing);
    let base = div().absolute().left_0().top_0().size_0();
    motion::timeline(base, key, total, move |d, ms| {
        let (hub, items) = fan_progress(ms, n, closing);
        let d = d.child(fan_hub(edge_line, hub));
        let centres = fan_item_centres(point(0., 0.), n);
        d.children(
            buttons
                .iter()
                .zip(centres)
                .zip(items)
                .filter_map(|((b, c), p)| {
                    let live = fan_button_live(p, closing)?;
                    let scale = 0.3 + 0.7 * p;
                    let half = FAN_BUTTON * scale / 2.;
                    Some(
                        round_button(b.clone(), scale, live, k)
                            .absolute()
                            .left(u(c.x * p - half))
                            .top(u(c.y * p - half))
                            .opacity(p.min(1.)),
                    )
                }),
        )
    })
}

/// The bump, revealed from the window edge outward to `reveal` (0..1).
fn fan_hub(edge_line: u32, reveal: f32) -> Div {
    // The artifact's hub box: 3 px inside the edge to 32 px out, the bump's height.
    let (inside, out) = (3., 32.);
    let half_h = shapes::arc_bump_half_h(1.);
    let shape = canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let k = f32::from(window.rem_size()) / 16.;
            let a = point(f32::from(b.origin.x), f32::from(b.origin.y));
            let o = shapes::arc_bump(a, k);
            // Fill over the window's border between the joins, so the bump reads as one shape.
            let cover_h = shapes::arc_bump_half_h(k) - 6.5 * k;
            window.paint_quad(gpui::fill(
                Bounds::new(
                    point(px(a.x), px(a.y - cover_h)),
                    size(px(3. * k), px(2. * cover_h)),
                ),
                color(POPOUT_BG),
            ));
            shapes::paint_popout(
                window,
                o,
                color(POPOUT_BG),
                color(edge_line),
                px(POPOUT_LINE_W * k),
            );
        },
    )
    .absolute()
    .top(u(half_h + 2.))
    .right(u(inside))
    .size_0();
    // A little past the cap so the stroke is never clipped (`inset(-2px -4px -2px 0)`).
    let w = (inside + out + 4.) * reveal;
    div()
        .absolute()
        .top(u(-half_h - 2.))
        .right(u(-inside))
        .h(u(2. * half_h + 4.))
        .w(u(w))
        .overflow_hidden()
        .child(shape)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(p: Point<f32>, x: f32, y: f32) -> bool {
        (p.x - x).abs() < 0.05 && (p.y - y).abs() < 0.05
    }

    #[test]
    fn a_faded_out_button_is_dropped_and_a_closing_one_takes_no_clicks() {
        assert_eq!(fan_button_live(0., false), None, "not flown out yet");
        assert_eq!(fan_button_live(0., true), None, "faded out on close");
        assert_eq!(fan_button_live(0.4, false), Some(true));
        assert_eq!(fan_button_live(1., true), Some(false));
        // At the end of a close every button is gone.
        let (_, items) = fan_progress(fan_duration_ms(2, true) as f32, 2, true);
        assert!(items.iter().all(|&p| fan_button_live(p, true).is_none()));
    }

    #[test]
    fn two_buttons_fan_on_a_74_px_arc_at_plus_minus_42_degrees() {
        // The artifact's --x / --y: cos(42) * 74 = 55.0, sin(42) * 74 = 49.5.
        let c = fan_item_centres(point(100., 200.), 2);
        assert!(near(c[0], 45.0, 150.5), "{:?}", c[0]);
        assert!(near(c[1], 45.0, 249.5), "{:?}", c[1]);
        let one = fan_item_centres(point(0., 0.), 1);
        assert!(near(one[0], -74., 0.), "one button sits level");
    }

    #[test]
    fn fan_spread_by_count() {
        let ends = |n| (fan_angle(0, n), fan_angle(n - 1, n));
        assert_eq!(ends(2), (-42., 42.));
        assert_eq!(ends(3), (-50., 50.));
        assert_eq!(ends(4), (-66., 66.));
        assert_eq!(fan_angle(1, 3), 0.);
    }

    #[test]
    fn the_hover_area_is_the_108_half_disc_outside_the_edge() {
        let a = point(100., 200.);
        assert!(fan_hit(a, point(100., 200.)));
        assert!(fan_hit(a, point(-7.9, 200.)));
        assert!(!fan_hit(a, point(-8.1, 200.)));
        // The half disc, not its box: a corner of the 108 x 216 box is out.
        assert!(!fan_hit(a, point(0., 110.)));
        assert!(!fan_hit(a, point(101., 200.)), "inside the window");
    }

    #[test]
    fn opening_grows_the_bump_then_staggers_the_buttons() {
        assert_eq!(fan_duration_ms(2, false), 310);
        let (hub, items) = fan_progress(0., 2, false);
        assert_eq!((hub, items), (0., vec![0., 0.]));
        // At 60 ms the bump is growing, the first button just left, the second not yet.
        let (hub, items) = fan_progress(60., 2, false);
        assert!(hub > 0. && hub < 1.);
        assert!(items[0] > 0. && items[1] == 0.);
        let (hub, items) = fan_progress(310., 2, false);
        assert_eq!((hub, items), (1., vec![1., 1.]));
    }

    #[test]
    fn closing_takes_the_buttons_in_before_the_bump_sinks() {
        assert_eq!(fan_duration_ms(2, true), 210);
        let (hub, items) = fan_progress(0., 2, true);
        assert_eq!((hub, items), (1., vec![1., 1.]));
        // At 60 ms the buttons are going (the first ahead), the bump still full.
        let (hub, items) = fan_progress(60., 2, true);
        assert_eq!(hub, 1.);
        assert!(items[0] < items[1] && items[1] < 1.);
        let (hub, items) = fan_progress(210., 2, true);
        assert_eq!((hub, items), (0., vec![0., 0.]));
    }
}
