use super::popover::{cover, panel_box, under_popup};
use super::*;
use crate::motion::{self, MENU_IN};
use gpui::{
    Anchor, App, Global, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    Point, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, anchored,
    deferred, div, point,
};
use std::rc::Rc;

const CARD_W: f32 = 400.;
const ADDRESS_MAX_H: f32 = 160.;
const CARD_GAP: f32 = 12.;

type PressedLink = Rc<dyn Fn(SharedString, &mut App)>;

#[derive(Clone)]
pub struct OnLinkPress(pub PressedLink);

impl Global for OnLinkPress {}

pub struct LinkPanel {
    pub address: SharedString,
    pub host: Option<SharedString>,
    pub not_opened: Option<SharedString>,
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
    let not_opened = p.not_opened.map(|why| {
        text(TYPE_META, TEXT_HINT)
            .debug_selector(|| "link-not-opened".into())
            .whitespace_normal()
            .child(why)
    });
    let open = (p.on_open).map(|on| popout_button("link-open", "Open", true, on));
    let copy = popout_button("link-copy", "Copy", false, p.on_copy);
    panel_box("link-panel".into(), true, AgentLook::Claude)
        .debug_selector(|| "link-panel".into())
        .w(u(CARD_W))
        .flex_col()
        .gap(u(10.))
        .p(u(12.))
        .child(scroll_list("link-address-thumb", div(), address))
        .children(host)
        .children(not_opened)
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
            .on_scroll(move |_, w, cx| wheel(w, cx));
        let gap = u(CARD_GAP).to_pixels(window.rem_size());
        let (corner, y) = if self.at.y > window.viewport_size().height / 2. {
            (Anchor::BottomLeft, self.at.y - gap)
        } else {
            (Anchor::TopLeft, self.at.y + gap)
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
