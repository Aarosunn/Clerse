//! What sits after the last word of a paragraph. gpui has no inline boxes: the paragraph keeps room
//! with a run of invisible characters at its end ([`placeholder`]), and once the text is laid out
//! [`TrailAt`] puts the trail there.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, AvailableSpace, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, SharedString, Size, Style,
    Styled, TextLayout, Window, div, point, prelude::FluentBuilder,
};

/// `w`: what `el` takes of the line in design px, its left margin included. `el` is laid out in a
/// box one line tall.
pub struct Trail {
    pub el: AnyElement,
    pub w: f32,
}

impl Trail {
    pub fn new(el: impl IntoElement, w: f32) -> Self {
        Trail {
            el: el.into_any_element(),
            w,
        }
    }
}

/// An opening bracket, which gpui's wrapper may break before, then digits, which it never breaks
/// between. At least two characters: the trail's place is read off the second one.
pub fn placeholder(w: f32, size: f32) -> String {
    let n = (w / (size * MONO_ADVANCE)).round().max(2.) as usize;
    let mut s = String::with_capacity(n);
    s.push('(');
    s.extend(std::iter::repeat_n('0', n - 1));
    s
}

/// Lays `child` out on its own and puts it where the placeholder at byte `at` of `layout`'s text
/// begins. Prepaint it after the text.
pub struct TrailAt {
    pub layout: TextLayout,
    pub at: usize,
    pub first: Pixels,
    pub child: AnyElement,
}

impl IntoElement for TrailAt {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for TrailAt {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: gpui::Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: gpui::Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // The second character: at a wrap gpui puts the first one's index at the end of the line
        // before.
        let Some(p) = self.layout.position_for_index(self.at + 1) else {
            return;
        };
        let origin = point(p.x - self.first, p.y);
        self.child.prepaint_as_root(
            origin,
            Size::new(AvailableSpace::MinContent, AvailableSpace::MinContent),
            window,
            cx,
        );
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: gpui::Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

pub fn tool_wrench(k: f32, on: bool) -> Div {
    div()
        .flex_none()
        .ml(u(TOOL_WRENCH_GAP * k))
        .w(u(TOOL_WRENCH_W * k))
        .h(u(TOOL_WRENCH_H * k))
        .rounded(u(5. * k))
        .flex()
        .items_center()
        .justify_center()
        .group("twr")
        .when(on, |d| d.bg(color(TOOL_WRENCH_HOVER)))
        .hover(|s| s.bg(color(TOOL_WRENCH_HOVER)))
        .child(
            icon(
                Icon::Wrench,
                u(13. * k),
                color(if on { ACCENT_TEXT } else { TEXT_PLACEHOLDER }),
            )
            .group_hover("twr", |s| s.text_color(color(ACCENT_TEXT))),
        )
}

/// Each with its margin.
pub fn tool_wrenches_w(n: usize, k: f32) -> f32 {
    n as f32 * (TOOL_WRENCH_W + TOOL_WRENCH_GAP) * k
}

/// `time` and `mark` at the right end of a sentence's last line. `unfold`: the caller's
/// [`tool_unfold`].
pub fn tool_tail(k: f32, time: &str, mark: ToolMark, unfold: AnyElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(TOOL_TAIL_GAP * k))
        .h(u(TOOL_TAIL_TYPE * 1.6 * k))
        .group("ttail")
        .child(unfold)
        .when(!time.is_empty(), |d| {
            d.child(mono(TOOL_TAIL_TYPE * k, TEXT_HINT).child(SharedString::from(time.to_string())))
        })
        .child(match mark {
            ToolMark::Running => (div().flex().justify_center())
                .w(u(TOOL_TAIL_MARK_W * k))
                .child(super::content::tool_spinner(k)),
            m => status_glyph(TOOL_TAIL_TYPE * k, k, m),
        })
}

pub fn tool_unfold(k: f32) -> Div {
    div()
        .flex_none()
        .size(u(18. * k))
        .rounded(u(4.))
        .flex()
        .items_center()
        .justify_center()
        // Clear, not hidden: a hidden element of gpui takes no pointer, so its tip would wait for
        // the pointer's next move after it shows.
        .opacity(0.)
        .group_hover("ttail", |s| s.opacity(1.))
        .group("tunfold")
        .hover(|s| s.bg(color(TOOL_FOLD_HOVER)))
        .child(
            mono(TOOL_TAIL_TYPE * k, TEXT_PLACEHOLDER)
                .group_hover("tunfold", |s| s.text_color(color(TEXT)))
                .child("+"),
        )
}

/// Design px.
pub fn tool_tail_w(time: &str, k: f32) -> f32 {
    let time_w = time.chars().count() as f32 * TOOL_TAIL_TYPE * MONO_ADVANCE;
    let gaps = if time.is_empty() { 1. } else { 2. };
    (18. + time_w + TOOL_TAIL_MARK_W + gaps * TOOL_TAIL_GAP) * k
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_placeholder_breaks_before_itself_and_never_inside() {
        let p = placeholder(48., 13.);
        assert_eq!(p, "(00000");
        assert_eq!(placeholder(3., 13.).chars().count(), 2);
        assert!(p[1..].chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn a_tail_is_as_wide_as_its_plus_time_and_mark() {
        assert!((tool_tail_w("3.1s", 1.) - 78.8).abs() < 0.01);
        assert!((tool_tail_w("", 1.) - 41.).abs() < 0.01);
        assert_eq!(tool_wrenches_w(2, 1.), 48.);
    }
}
