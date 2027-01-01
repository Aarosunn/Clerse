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

pub struct Trail {
    pub el: AnyElement,
    pub w: f32,
    in_lists: bool,
}

impl Trail {
    pub fn new(el: impl IntoElement, w: f32) -> Self {
        Trail {
            el: el.into_any_element(),
            w,
            in_lists: false,
        }
    }

    pub fn in_lists(mut self, on: bool) -> Self {
        self.in_lists = on;
        self
    }

    pub(super) fn goes_into(&self, b: &Block) -> bool {
        self.in_lists && matches!(b, Block::List { .. }) && ends_in_words(b)
    }
}

fn ends_in_words(b: &Block) -> bool {
    match b {
        Block::Paragraph(_) => true,
        Block::List { items, .. } => {
            let last = items.last().and_then(|i| i.blocks.last());
            last.is_some_and(ends_in_words)
        }
        _ => false,
    }
}

pub fn placeholder(w: f32, size: f32) -> String {
    let n = (w / (size * MONO_ADVANCE)).round().max(2.) as usize;
    let mut s = String::with_capacity(n);
    s.push('(');
    s.extend(std::iter::repeat_n('0', n - 1));
    s
}

pub struct TrailAt {
    pub layout: TextLayout,
    pub at: usize,
    pub first: Pixels,
    pub child: AnyElement,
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

pub fn tool_wrench(k: f32, agent: AgentLook) -> Div {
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
        .hover(move |s| s.bg(color(agent.grey(TOOL_WRENCH_HOVER))))
        .child(
            icon(Icon::Wrench, u(13. * k), color(TEXT_PLACEHOLDER))
                .group_hover("twr", |s| s.text_color(color(ACCENT_TEXT))),
        )
}

pub fn tool_wrenches_w(n: usize, k: f32) -> f32 {
    n as f32 * (TOOL_WRENCH_W + TOOL_WRENCH_GAP) * k
}

pub fn tool_tail(
    (k, agent): (f32, AgentLook),
    time: &str,
    mark: ToolMark,
    unfold: AnyElement,
) -> Div {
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
                .child(super::content::tool_spinner(k, agent)),
            m => status_glyph(TOOL_TAIL_TYPE * k, k, m),
        })
}

pub fn tool_unfold(k: f32, agent: AgentLook) -> Div {
    div()
        .flex_none()
        .size(u(18. * k))
        .rounded(u(4.))
        .flex()
        .items_center()
        .justify_center()
        .opacity(0.)
        .group_hover("ttail", |s| s.opacity(1.))
        .group("tunfold")
        .hover(move |s| s.bg(color(agent.grey(TOOL_FOLD_HOVER))))
        .child(
            mono(TOOL_TAIL_TYPE * k, TEXT_PLACEHOLDER)
                .group_hover("tunfold", |s| s.text_color(color(TEXT)))
                .child("+"),
        )
}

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
