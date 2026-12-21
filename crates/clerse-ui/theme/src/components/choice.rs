//! A choice from a short list (menu.css `.pm .dd`, Settings > Permissions): a button with the
//! picked option and a chevron; open, a menu of two-line options (name, what it does) under the
//! button's right edge.
//!
//! Like [`popover`](super::popover) it only draws: which option is picked, where the cursor is
//! and whether it is open come in as arguments, and clicks go out through the callbacks. The keys
//! belong to the caller's state, so keys and mouse share one reducer.
//!
//! ```ignore
//! choice("settings-when", choice_button("Deny and keep going", open), options, selected, cursor)
//!     .on_pick(|i, window, cx| ...)
//!     .on_dismiss(|window, cx| ...)   // a press outside; it reaches nothing else
//! ```

use super::*;
use crate::icons::Icon;
use gpui::{
    AnyElement, App, Corner, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder,
};
use std::rc::Rc;

/// The button (`.pm .ddb`): 34 high, a hairline outline, the option's name and a chevron that
/// turns over while the menu is open.
pub fn choice_button(label: impl Into<SharedString>, open: bool) -> Div {
    let chevron = turning_icon(
        "choice-chevron",
        Icon::ChevronDown,
        12.,
        TEXT_HINT,
        if open { std::f32::consts::PI } else { 0. },
        crate::motion::CHEVRON_MS,
        crate::motion::ease_css,
    );
    div()
        .h(u(34.))
        .px(u(12.))
        .flex()
        .flex_none()
        .items_center()
        .gap(u(8.))
        .rounded(u(8.))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .cursor_pointer()
        .child(text(TYPE_LABEL, TEXT).child(label.into()))
        .child(chevron)
}

type PickFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DismissFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// A button with its menu. See the module doc.
#[derive(IntoElement)]
pub struct Choice {
    id: ElementId,
    button: AnyElement,
    options: Vec<(SharedString, SharedString)>,
    selected: usize,
    /// Open: the option under the cursor.
    cursor: Option<usize>,
    on_pick: Option<PickFn>,
    on_dismiss: Option<DismissFn>,
}

/// `options`: `(name, what it does)`; `cursor`: None while closed.
pub fn choice(
    id: impl Into<ElementId>,
    button: impl IntoElement,
    options: Vec<(SharedString, SharedString)>,
    selected: usize,
    cursor: Option<usize>,
) -> Choice {
    Choice {
        id: id.into(),
        button: button.into_any_element(),
        options,
        selected,
        cursor,
        on_pick: None,
        on_dismiss: None,
    }
}

impl Choice {
    pub fn on_pick(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

/// `.pm .ddm`'s shadow: `0 14px 36px rgba(0,0,0,.45)`.
fn choice_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(CHOICE_SHADOW_A),
        offset: gpui::point(gpui::px(0.), gpui::px(14.)),
        blur_radius: gpui::px(36.),
        spread_radius: gpui::px(0.),
    }]
}

impl RenderOnce for Choice {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let wrap = div().relative().flex_none().child(self.button);
        let Some(cursor) = self.cursor else {
            return wrap;
        };
        let selected = self.selected;
        let options = self
            .options
            .into_iter()
            .enumerate()
            .map(|(i, (name, what))| {
                let pick = self.on_pick.clone();
                div()
                    .id(i)
                    .debug_selector(move || format!("choice-option-{i}"))
                    .px(u(10.))
                    .py(u(9.))
                    .rounded(u(7.))
                    .cursor_pointer()
                    .hover(|s| s.bg(color_a(CHOICE_HOVER_A)))
                    .when(i == cursor, |d| d.bg(color_a(CHOICE_HOVER_A)))
                    .when_some(pick, |d, f| d.on_click(move |_, w, cx| f(i, w, cx)))
                    .child(
                        div()
                            .flex()
                            .child(text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM).child(name))
                            // menu.css `.on b::after { content: " ✓" }`.
                            .when(i == selected, |d| {
                                d.child(
                                    text_w(TYPE_LABEL, ACCENT_TEXT, WEIGHT_MEDIUM)
                                        .child("\u{a0}\u{2713}"),
                                )
                            }),
                    )
                    .child(
                        text(TYPE_META, TEXT_HINT)
                            .mt(u(3.))
                            .line_height(gpui::relative(1.4))
                            .whitespace_normal()
                            .child(what),
                    )
            });
        let menu = div()
            .id(self.id)
            .occlude()
            .w(u(CHOICE_MENU_W))
            .p(u(6.))
            .flex()
            .flex_col()
            .bg(color(CHOICE_MENU))
            .border_1()
            .border_color(color(STATUS_RULE))
            .rounded(u(10.))
            .shadow(choice_shadow())
            .children(options);
        // menu.css `pmPop`: it drops in from 4 px above while it fades in.
        let menu = crate::motion::animate_eased(
            menu,
            "choice-in",
            crate::motion::dur(crate::motion::CHOICE_MS),
            crate::motion::ease_hub_in,
            |d, t| d.opacity(t).mt(u(-crate::motion::RISE * (1. - t))),
        );
        // A press outside lands on a transparent backdrop under the menu: it closes the menu and
        // goes no further (a press on the button closes it too, instead of reopening it).
        let vp = window.viewport_size();
        let backdrop = self.on_dismiss.map(|f| {
            deferred(
                anchored()
                    .position(gpui::point(gpui::px(0.), gpui::px(0.)))
                    .child(
                        div()
                            .id("choice-backdrop")
                            .occlude()
                            .w(vp.width)
                            .h(vp.height)
                            .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                f(w, cx)
                            }),
                    ),
            )
            .with_priority(1)
        });
        // A zero-size marker at the button's right edge, `CHOICE_MENU_TOP` below its top: the
        // menu hangs from it, right edges aligned (`.ddm { right: 0; top: 40px }`).
        let marker = div().absolute().right_0().top(u(CHOICE_MENU_TOP));
        wrap.children(backdrop).child(
            marker.child(
                deferred(
                    anchored()
                        .anchor(Corner::TopRight)
                        .snap_to_window()
                        .child(menu),
                )
                .with_priority(2),
            ),
        )
    }
}
