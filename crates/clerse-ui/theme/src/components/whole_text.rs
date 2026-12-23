//! A word that shows whole or not at all.

use super::tab::META_SHRINK;
use super::*;
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, IntoElement,
    LayoutId, Pixels, SharedString, Style, TextAlign, TextRun, Window, WrappedLine, px, size,
};

/// One line of mono text that gives way before what stands beside it, and is not drawn once it has
/// less room than it needs. (A clip would cut a letter, an ellipsis leave one of them.) One node of
/// the layout, where a clipped `div` with its text takes two.
pub(super) struct WholeText {
    pub text: SharedString,
    /// Design px.
    pub size: f32,
    pub ink: Hsla,
}

impl IntoElement for WholeText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for WholeText {
    type RequestLayoutState = Option<WrappedLine>;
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
    ) -> (LayoutId, Option<WrappedLine>) {
        let run = TextRun {
            len: self.text.len(),
            font: gpui::Font {
                family: mono_font(),
                ..window.text_style().font()
            },
            color: self.ink,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let em = u(self.size).to_pixels(window.rem_size());
        // Not `shape_line`: a kept head ([`gpui::kept`]) keeps only what `shape_text` shaped, and
        // would shape its age again each time it is drawn.
        let line = (window.text_system())
            .shape_text(self.text.clone(), em, &[run], None, None)
            .ok()
            .and_then(|lines| lines.into_iter().next());
        let width = line.as_ref().map_or(px(0.), |l| l.width());
        let mut style = Style {
            size: size(width.into(), (em * LINE).into()),
            flex_shrink: META_SHRINK,
            ..Style::default()
        };
        style.min_size.width = px(0.).into();
        (window.request_layout(style, [], cx), line)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Option<WrappedLine>,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        line: &mut Option<WrappedLine>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(line) = line
            && fits(line.width(), bounds.size.width)
        {
            // A frame without it is drawn again with the next minute.
            let _ = line.paint(
                bounds.origin,
                bounds.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

/// Whether a line `needs` px wide shows in `room` px. The layout rounds to whole device pixels, so
/// a line that has all its room may miss a part of one.
fn fits(needs: Pixels, room: Pixels) -> bool {
    room + px(1.) > needs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_shows_only_where_all_of_it_fits() {
        assert!(fits(px(31.4), px(40.)));
        assert!(fits(px(31.4), px(31.)), "rounded by the layout");
        assert!(!fits(px(31.4), px(30.)), "a part of a letter would be cut");
        assert!(!fits(px(31.4), px(0.)));
    }
}
