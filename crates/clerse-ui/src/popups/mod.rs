//! Popups over the canvas: the hover radials, the Views list and the tool panel.

mod fan;
pub(crate) mod radial;
mod side_list;
mod slide;
mod tools_panel;
mod views_list;

pub(crate) use side_list::SideList;
pub(crate) use slide::{Slide, cam_of};
#[cfg(test)]
pub(crate) use tools_panel::PanelRow;
pub(crate) use tools_panel::ToolsPopup;
pub(crate) use views_list::ViewsPopup;

use gpui::Context;

use crate::app::workbench::Workbench;

/// Run `done` once a left popup's close wipe is over: until then the popup is still drawn.
pub(crate) fn after_close(
    cx: &mut Context<Workbench>,
    done: impl FnOnce(&mut Workbench) + 'static,
) {
    let wait = clerse_theme::motion::LEFT_POPUP_OUT.dur();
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
