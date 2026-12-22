//! What sits after the last word of a paragraph (UX page: inline boxes after a `.prose`'s text:
//! a minimised tool's wrenches `.twrs`, the Progress note `.tplan-in`, an edited reply's toggle
//! `.rmark`), and the minimised tools' time and mark at that paragraph's right end (`.ptail`).
//!
//! gpui lays a paragraph out as one `StyledText`; it has no inline boxes. So the paragraph keeps
//! room for the trail with a run of invisible mono characters at its end ([`placeholder`]), sized
//! to the trail's width and built so the line breaks before it, never inside it (the page's
//! `.twrs { white-space: nowrap }`: all on the sentence's line, or all on the next). Once the text
//! is laid out, [`TrailAt`] puts the trail where that run starts, the same way `Prose` paints its
//! caret at the end of its last line.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, AvailableSpace, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, SharedString, Size, Style,
    Styled, TextLayout, Window, div, point, prelude::FluentBuilder,
};

/// An element after a paragraph's last word: `el`, taking `w` design px of the line (its left
/// margin included). The caller lays `el` out in a box one line tall, its content centred.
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

/// The invisible run that keeps `w` design px for a trail at text size `size`, in the mono font
/// (every character [`MONO_ADVANCE`] of the size wide): an opening bracket, which gpui's wrapper
/// may break before, then digits, which it never breaks between. At least two characters, so the
/// trail's place can be read off the second one (see [`TrailAt`]).
pub fn placeholder(w: f32, size: f32) -> String {
    let n = (w / (size * MONO_ADVANCE)).round().max(2.) as usize;
    let mut s = String::with_capacity(n);
    s.push('(');
    s.extend(std::iter::repeat_n('0', n - 1));
    s
}

/// Lays `child` out on its own and puts it at the start of the placeholder that begins at byte
/// `at` of `layout`'s text (prepainted after the text, so the text's lines are known). A box of
/// no size in its parent's layout.
pub struct TrailAt {
    pub layout: TextLayout,
    pub at: usize,
    /// One mono character's width (px): the placeholder's first character.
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
        // The second character, not the first: at a wrap the first one's index is the end of
        // the line before (gpui gives a boundary index to the earlier line), the second one is
        // always on the trail's own line.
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

/// UX page `.twr`: one minimised tool line, a 13 px wrench in a 22 x 20 box (radius 5, 2 px left
/// margin) after the sentence before it; lit while its View or panel is the open one (`on`) and
/// under the pointer. `k` scales it with the row's type.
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

/// The line width `n` wrenches take after a sentence (each with its margin).
pub fn tool_wrenches_w(n: usize, k: f32) -> f32 {
    n as f32 * (TOOL_WRENCH_W + TOOL_WRENCH_GAP) * k
}

/// UX page `.ptail` / `.ttail`: the minimised tools' total time and mark (`✓` / `✗`) at the right
/// end of their sentence's last line, 12 px mono, after a `+` that shows while the pointer is on
/// the tail (`.tunfold`, an 18 px box) and brings every tool line back. `unfold` is that `+`
/// (the caller wires it); `k` scales the tail with the row's type.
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
            // One left running in the background.
            ToolMark::Running => (div().flex().justify_center())
                .w(u(TOOL_TAIL_MARK_W * k))
                .child(super::content::tool_spinner(k)),
            m => status_glyph(TOOL_TAIL_TYPE * k, k, m),
        })
}

/// The `+` of a [`tool_tail`] (`.tunfold`): hidden until the pointer is on the tail, filled under
/// the pointer.
pub fn tool_unfold(k: f32) -> Div {
    div()
        .flex_none()
        .size(u(18. * k))
        .rounded(u(4.))
        .flex()
        .items_center()
        .justify_center()
        // Clear, not hidden, until the tail is hovered: a hidden element takes no pointer, so
        // its tip would wait for the pointer's next move after it shows.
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

/// The width of a [`tool_tail`] showing `time` (design px): the `+`, the time, the mark and the
/// gaps between them. A sentence keeps this much and 14 px more clear at its right (UX page:
/// `paddingRight = tail width + 14`).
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
        // 13 px mono characters are 7.8 px: 48 px of wrenches is six of them.
        let p = placeholder(48., 13.);
        assert_eq!(p, "(00000");
        // A trail narrower than two characters still gets two (the second one places it).
        assert_eq!(placeholder(3., 13.).chars().count(), 2);
        // Only the first may start a line: an opening bracket, then digits, which gpui's
        // wrapper treats as one word.
        assert!(p[1..].chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn a_tail_is_as_wide_as_its_plus_time_and_mark() {
        // UX page `.ptail` with "3.1s": 18 + 9 + 28.8 + 9 + 14 = 78.8 px.
        assert!((tool_tail_w("3.1s", 1.) - 78.8).abs() < 0.01);
        assert!((tool_tail_w("", 1.) - 41.).abs() < 0.01);
        assert_eq!(tool_wrenches_w(2, 1.), 48.);
    }
}
