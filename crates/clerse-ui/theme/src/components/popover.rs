use super::*;
use crate::icons::{Icon, icon};
use crate::motion::{HINT_SWAP, MENU_IN, MENU_OUT};
use gpui::{
    Anchor, AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Point, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, anchored,
    deferred, div, prelude::FluentBuilder,
};
use std::{rc::Rc, time::Instant};

const ROW_H: f32 = 33.7;

const DROP_FROM: f32 = 4.;
const DROP_TO: f32 = 3.;

fn drop_in(ms: f32) -> (f32, f32, f32) {
    let shown = MENU_IN.at(ms);
    let opacity = (MENU_IN.ease)((ms / (0.4 * MENU_IN.ms as f32)).min(1.));
    (shown, opacity, DROP_FROM * (1. - shown))
}

fn panel_h(n: usize) -> f32 {
    n as f32 * ROW_H + 12.
}

const APART: f32 = 5.;

pub(super) fn close_fade(
    id: &ElementId,
    open: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<f32> {
    if crate::motion::disabled() {
        return None;
    }
    let state = window.use_keyed_state(ElementId::from((id.clone(), "closing")), cx, |_, _| {
        Closing::default()
    });
    let now = crate::motion::now();
    let ms = state.update(cx, |s, _| {
        if open {
            s.was_open = true;
            s.closed_at = None;
        } else if std::mem::take(&mut s.was_open) {
            s.closed_at = Some(now);
        }
        s.closed_at
            .map(|at| now.duration_since(at).as_secs_f32() * 1000.)
    });
    match ms {
        Some(ms) if ms < MENU_OUT.ms as f32 => {
            window.request_animation_frame();
            Some(MENU_OUT.at(ms))
        }
        _ => None,
    }
}

#[derive(Default)]
struct Closing {
    was_open: bool,
    closed_at: Option<Instant>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopoverRow {
    pub label: SharedString,
    pub right: Option<SharedString>,
    pub selected: bool,
    pub disabled: bool,
    pub apart: bool,
    pub switched: Option<bool>,
}

pub fn popover_row(label: impl Into<SharedString>) -> PopoverRow {
    PopoverRow {
        label: label.into(),
        ..Default::default()
    }
}

impl PopoverRow {
    pub fn right(mut self, s: impl Into<SharedString>) -> Self {
        self.right = Some(s.into());
        self
    }
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }
    pub fn disabled(mut self, on: bool) -> Self {
        self.disabled = on;
        self
    }
    pub fn apart(mut self, on: bool) -> Self {
        self.apart = on;
        self
    }
    pub fn switched(mut self, on: Option<bool>) -> Self {
        self.switched = on;
        self
    }
}

type PickFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DismissFn = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    anchor: AnyElement,
    rows: Vec<PopoverRow>,
    cursor: Option<usize>,
    below: bool,
    width: f32,
    nudge: (f32, f32),
    agent: AgentLook,
    on_pick: Option<PickFn>,
    on_dismiss: Option<DismissFn>,
    clear_of_answers_from: Option<Point<Pixels>>,
}

pub fn popover(
    id: impl Into<ElementId>,
    anchor: impl IntoElement,
    rows: Vec<PopoverRow>,
    cursor: impl Into<Option<usize>>,
) -> Popover {
    Popover {
        id: id.into(),
        anchor: anchor.into_any_element(),
        rows,
        cursor: cursor.into(),
        below: false,
        width: 200.,
        nudge: (0., 0.),
        agent: AgentLook::Claude,
        on_pick: None,
        on_dismiss: None,
        clear_of_answers_from: None,
    }
}

impl Popover {
    pub fn below(mut self) -> Self {
        self.below = true;
        self
    }
    pub fn width(mut self, design_px: f32) -> Self {
        self.width = design_px;
        self
    }
    pub fn nudge(mut self, dx: f32, dy: f32) -> Self {
        self.nudge = (dx, dy);
        self
    }
    pub fn clear_of_answers(mut self, pointer: Point<Pixels>) -> Self {
        self.clear_of_answers_from = Some(pointer);
        self
    }
    pub fn agent(mut self, agent: AgentLook) -> Self {
        self.agent = agent;
        self
    }
    pub fn on_pick(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

pub fn hover_fill(base: u32) -> u32 {
    match base {
        WINDOW | SEGMENT_TRACK => WINDOW_RAISED,
        WINDOW_RAISED | PILL => CONTROL_FILL,
        CONTROL_FILL | SEGMENT_SELECTED => TAG_FILL,
        FRAME | RAIL_GROUP | RAIL_BUTTON => FRAME_DIVIDER,
        FOCUS_PILL => RAIL_SELECTED,
        _ => SEGMENT_SELECTED,
    }
}

impl Popover {
    fn list_row(i: usize, r: PopoverRow, gutter: bool) -> gpui::Stateful<gpui::Div> {
        let (fg, right_fg) = match (r.disabled, r.switched) {
            (true, _) => (TEXT_FAINT, TEXT_FAINT),
            (false, Some(true)) => (TEXT, TEXT),
            (false, _) => (TEXT, TEXT_HINT),
        };
        let switched = r.switched.is_some();
        div()
            .id(i)
            .debug_selector(move || format!("popover-row-{i}"))
            .h(u(ROW_H))
            .flex_none()
            .px(u(10.))
            .flex()
            .items_center()
            .gap(u(if gutter { 8. } else { 18. }))
            .rounded(u(6.))
            .children(gutter.then(|| {
                div().w(u(12.)).flex_none().children(
                    r.selected.then(|| {
                        icon(Icon::Check, u(12.), color(TEXT_SECONDARY)).into_any_element()
                    }),
                )
            }))
            .child(
                text(TYPE_LABEL, fg)
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(r.label),
            )
            .children(r.right.map(|s| {
                let hint = mono(TYPE_SMALL_WINDOW, right_fg).flex_none();
                match switched {
                    true => swap(("popover-switch", i), s.clone(), HINT_SWAP, hint.child(s))
                        .into_any_element(),
                    false => hint.child(s).into_any_element(),
                }
            }))
    }
}

pub(super) fn unroll(panel: impl IntoElement, full: f32, fade: Option<f32>) -> gpui::Div {
    let roll = move |d: gpui::Div, (shown, opacity, rise): (f32, f32, f32)| {
        if shown == 1. {
            return d;
        }
        (d.relative().top(u(-rise)).h(u(full * shown)))
            .overflow_hidden()
            .opacity(opacity)
    };
    let clip = div().child(panel);
    div().h(u(full)).child(match fade {
        Some(t) => roll(clip, (1. - t, 1. - t, DROP_TO * t)).into_any_element(),
        None => crate::motion::timeline(clip, "popover-in", MENU_IN.total_ms(), move |d, ms| {
            roll(d, drop_in(ms))
        }),
    })
}

pub(super) fn backdrop(f: impl Fn(&mut Window, &mut App) + 'static, window: &Window) -> AnyElement {
    under_popup(
        cover(window).on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            f(w, cx);
        }),
    )
}

pub(super) fn cover(window: &Window) -> gpui::Stateful<gpui::Div> {
    let vp = window.viewport_size();
    div()
        .id("popover-backdrop")
        .occlude()
        .flex_none()
        .w(vp.width)
        .h(vp.height)
}

pub(super) fn under_popup(cover: gpui::Stateful<gpui::Div>) -> AnyElement {
    let whole = anchored().position(gpui::point(gpui::px(0.), gpui::px(0.)));
    deferred(whole.child(cover))
        .with_priority(1)
        .into_any_element()
}

pub(super) fn panel_box(id: ElementId, open: bool, agent: AgentLook) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .when(open, gpui::InteractiveElement::occlude)
        .flex()
        .rounded(u(10.))
        .bg(color(agent.grey(RAISED_CARD)))
        .border_1()
        .border_color(color(agent.grey(MENU_LINE)))
        .shadow(window_shadow())
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let wrap = div().relative().flex_none().child(self.anchor);
        let cursor = self.cursor;
        let lit = color(self.agent.grey(CHAT_CONTROL));
        let gutter = self.rows.iter().any(|r| r.selected);
        let apart = self.rows.iter().filter(|r| r.apart).count() as f32;
        let full = panel_h(self.rows.len()) + apart * (2. * APART + 1.);
        let line = color(self.agent.grey(CHAT_LINE));
        let on_pick = self.on_pick;
        let rows = self.rows.into_iter().enumerate().flat_map(|(i, r)| {
            let (disabled, apart) = (r.disabled, r.apart);
            let mut row = Self::list_row(i, r, gutter);
            if Some(i) == cursor {
                row = row.bg(lit);
            }
            if !disabled {
                row = row.cursor_pointer().hover(move |s| s.bg(lit));
                if let Some(f) = on_pick.clone() {
                    row = row.on_click(move |_, w, cx| f(i, w, cx));
                }
            }
            let rule = apart.then(|| div().flex_none().h(u(1.)).m(u(APART)).bg(line));
            [
                rule.map(IntoElement::into_any_element),
                Some(row.into_any_element()),
            ]
        });
        let column = (div().w(u(self.width)).p(u(5.)).flex().flex_col()).children(rows.flatten());
        let panel = unroll(
            panel_box(self.id, true, self.agent).child(column),
            full,
            None,
        );
        let panel = clear_of_answers(self.clear_of_answers_from, panel);
        let below = self.below;
        let backdrop = self
            .on_dismiss
            .map(|f| backdrop(move |w, cx| f(w, cx), window));
        let corner = if below {
            Anchor::TopLeft
        } else {
            Anchor::BottomLeft
        };
        let marker = div().absolute().left_0().map(|d| {
            if below {
                d.top_full()
            } else {
                d.left(u(self.nudge.0)).top(u(-self.nudge.1))
            }
        });
        wrap.children(backdrop).child(marker.child(
            deferred(anchored().anchor(corner).snap_to_window().child(panel)).with_priority(2),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_is_as_tall_as_its_rows_padding_and_border() {
        assert_eq!(panel_h(1), ROW_H + 12.);
        assert_eq!(panel_h(3), 3. * ROW_H + 12.);
        assert_eq!(panel_h(0), 12.);
    }

    #[test]
    fn a_panel_drops_open_from_4_px_above_and_is_opaque_at_40_percent() {
        assert_eq!(drop_in(0.), (0., 0., 4.));
        let (shown, opacity, rise) = drop_in(120.);
        assert!(shown > 0.9 && shown < 1. && rise < 0.4, "{shown} {rise}");
        assert_eq!(opacity, 1.);
        assert_eq!(drop_in(300.), (1., 1., 0.));
    }
}
