use clerse_theme::components::{self as ui, KeepsPress as _};
use clerse_theme::tokens::{
    SEND_QUIET, TEXT_PROSE, TYPE_BODY, TYPE_BTW_ACTION, WEIGHT_MEDIUM, color, u,
};
use gpui::{
    AnyElement, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};

use crate::chat::window::{ThreadWindow, WinEvent};

const PAD: f32 = 12.;
const HOVERED: &str = "figure-card";

impl ThreadWindow {
    fn btw_pill(&self) -> impl gpui::IntoElement + use<> {
        let (id, on) = (self.win.id, self.on_event.clone());
        ui::text_w(TYPE_BTW_ACTION, TEXT_PROSE, WEIGHT_MEDIUM)
            .id(("figure-btw", id as usize))
            .debug_selector(|| "figure-btw".into())
            .absolute()
            .top(u(PAD + 9.))
            .right(u(PAD + 9.))
            .px(u(10.))
            .py(u(3.))
            .rounded(u(7.))
            .bg(color(SEND_QUIET))
            .opacity(0.)
            .group_hover(HOVERED, |s| s.opacity(1.))
            .hover(|s| s.bg(color(ui::hover_fill(SEND_QUIET))))
            .cursor_pointer()
            .keeps_press()
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on(WinEvent::FigureBtw(id), w, cx);
            })
            .child("btw")
    }

    pub(crate) fn figure_body(&self, source: &str, takes_btw: bool) -> AnyElement {
        let code = ui::text(TYPE_BODY, TEXT_PROSE)
            .whitespace_normal()
            .debug_selector(|| "figure-text".into())
            .child(source.to_string())
            .into_any_element();
        let body = div()
            .id(("figure", self.win.id as usize))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(div().w_full().p(u(PAD)).child(match self.draws_figures {
                true => super::on_card(&self.figures, source, TYPE_BODY, code),
                false => code,
            }));
        div()
            .size_full()
            .relative()
            .group(HOVERED)
            .child(body)
            .children((takes_btw && self.draws_figures).then(|| self.btw_pill()))
            .into_any_element()
    }
}
