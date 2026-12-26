use super::popover::{cover, panel_box, under_popup};
use super::*;
use crate::motion::{self, MENU_IN};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Corner, Element, ElementId, Global, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, MouseButton, ParentElement,
    Pixels, Point, RenderOnce, SharedString, StatefulInteractiveElement, Style, Styled, TextAlign,
    TextLayout, Window, anchored, deferred, div, point, px, size,
};
use std::ops::Range;
use std::rc::Rc;

const CARD_W: f32 = 400.;
const ADDRESS_MAX_H: f32 = 160.;
const CARD_GAP: f32 = 12.;

type PressedLink = Rc<dyn Fn(SharedString, &mut App)>;

#[derive(Clone)]
pub struct OnLinkPress(pub PressedLink);

impl Global for OnLinkPress {}

pub(super) struct LinksAt {
    pub layout: TextLayout,
    pub links: Vec<(Range<usize>, SharedString)>,
    pub on_press: OnLinkPress,
    pub drawn: Vec<AnyElement>,
}

pub(super) fn end_and_shift(
    layout: &TextLayout,
    align: TextAlign,
    y: Pixels,
) -> Option<(Pixels, Pixels)> {
    let (Ok(end) | Err(end)) = layout.index_for_position(point(Pixels::MAX, y));
    let end = layout.position_for_index(end)?.x;
    let free = layout.bounds().right() - end;
    let shift = match align {
        TextAlign::Left => px(0.),
        TextAlign::Center => free / 2.,
        TextAlign::Right => free,
    };
    Some((end, shift))
}

fn boxes(layout: &TextLayout, align: TextAlign, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
    let ends = (
        layout.position_for_index(range.start),
        layout.position_for_index(range.end),
    );
    let (Some(from), Some(to)) = ends else {
        return vec![];
    };
    let (line, whole) = (layout.line_height(), layout.bounds());
    let last = ((to.y - from.y) / line).round() as usize;
    let row = |i: usize| {
        let top = from.y + line * i as f32;
        let left = if i == 0 { from.x } else { whole.left() };
        let (end, shift) = end_and_shift(layout, align, top + line / 2.)?;
        let right = if i == last { to.x } else { end };
        let at = point(left + shift, top);
        (right > left).then(|| Bounds::new(at, size(right - left, line)))
    };
    (0..=last).filter_map(row).collect()
}

impl IntoElement for LinksAt {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for LinksAt {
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
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let align = window.text_style().text_align;
        for (i, (range, address)) in self.links.iter().enumerate() {
            for (row, at) in boxes(&self.layout, align, range).into_iter().enumerate() {
                let (on, address) = (self.on_press.clone(), address.clone());
                let mut el = div()
                    .debug_selector(move || format!("md-link-{i}-{row}"))
                    .w(at.size.width)
                    .h(at.size.height)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| on.0(address.clone(), cx))
                    .into_any_element();
                let room = at.size.map(AvailableSpace::Definite);
                el.prepaint_as_root(at.origin, room, window, cx);
                self.drawn.push(el);
            }
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for el in &mut self.drawn {
            el.paint(window, cx);
        }
    }
}

pub struct LinkPanel {
    pub address: SharedString,
    pub host: Option<SharedString>,
    pub on_open: Option<RingHandler>,
    pub on_copy: RingHandler,
}

pub fn link_panel(p: LinkPanel) -> gpui::Stateful<Div> {
    let address = div()
        .id("link-address")
        .debug_selector(|| "link-address".into())
        .max_h(u(ADDRESS_MAX_H))
        .overflow_y_scroll()
        .child(
            mono(TYPE_MONO_CODE, TEXT)
                .debug_selector(|| "link-address-text".into())
                .w_full()
                .whitespace_normal()
                .line_height(gpui::relative(PROSE_LINE))
                .child(p.address),
        );
    let host = p.host.map(|h| {
        text(TYPE_META, TEXT_HINT)
            .debug_selector(|| "link-host".into())
            .whitespace_normal()
            .child(SharedString::from(format!("Host: {h}")))
    });
    let open = (p.on_open).map(|on| popout_button("link-open", "Open", true, on));
    let copy = popout_button("link-copy", "Copy", false, p.on_copy);
    panel_box("link-panel".into(), true)
        .debug_selector(|| "link-panel".into())
        .w(u(CARD_W))
        .flex_col()
        .gap(u(10.))
        .p(u(12.))
        .child(scroll_list("link-address-thumb", div(), address))
        .children(host)
        .child(div().flex().gap(u(8.)).children(open).child(copy))
}

#[derive(IntoElement)]
pub struct LinkCard {
    pub at: Point<Pixels>,
    pub panel: LinkPanel,
    pub on_dismiss: RingHandler,
}

impl RenderOnce for LinkCard {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let (press, wheel) = (self.on_dismiss.clone(), self.on_dismiss);
        let around = cover(window)
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                cx.stop_propagation();
                if e.click_count == 1 {
                    press(w, cx);
                }
            })
            .on_scroll_wheel(move |_, w, cx| wheel(w, cx));
        let gap = u(CARD_GAP).to_pixels(window.rem_size());
        let (corner, y) = if self.at.y > window.viewport_size().height / 2. {
            (Corner::BottomLeft, self.at.y - gap)
        } else {
            (Corner::TopLeft, self.at.y + gap)
        };
        let panel = motion::play(link_panel(self.panel), "link-in", MENU_IN, |d, t| {
            d.opacity(t)
        });
        let placed = anchored()
            .position(point(self.at.x, y))
            .anchor(corner)
            .snap_to_window()
            .child(panel);
        div()
            .child(under_popup(around))
            .child(deferred(placed).with_priority(2))
    }
}
