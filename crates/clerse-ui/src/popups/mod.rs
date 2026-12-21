//! Popups over the canvas: the hover radials, the Views list and the tool panel.

mod fan;
pub(crate) mod radial;
mod tools_panel;
mod views_list;

pub(crate) use tools_panel::ToolsPopup;
pub(crate) use views_list::ViewsPopup;

use clerse_theme::tokens::LEFT_POPUP_CLOSE_MS;
use gpui::Context;

use crate::app::workbench::Workbench;

/// Run `done` once a left popup's close wipe is over: until then the popup is still drawn.
pub(crate) fn after_close(
    cx: &mut Context<Workbench>,
    done: impl FnOnce(&mut Workbench) + 'static,
) {
    let wait = clerse_theme::motion::dur(LEFT_POPUP_CLOSE_MS);
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(wait).await;
        this.update(cx, |t, cx| {
            done(t);
            cx.notify();
        })
        .ok();
    })
    .detach();
}
