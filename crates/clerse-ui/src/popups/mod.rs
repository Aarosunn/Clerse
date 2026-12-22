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
use crate::canvas::scene::{Rect, WinId};
use clerse_theme::tokens::{TAB_SELECTED, TILE_TAB};

impl Workbench {
    /// The box of window `id` under its tab, `r` being both: what hangs at a window's left edge
    /// (the fan, every left popup) goes by it. On the page the tab stands above the window's own
    /// box (`ringGeo`, index.html 2951).
    pub(crate) fn under_tab(&self, id: WinId, r: Rect) -> Rect {
        let tiled = (self.scene.windows.iter()).any(|w| w.id == id && self.scene.tiled(w));
        let tab = if tiled { TILE_TAB } else { TAB_SELECTED };
        Rect {
            y: r.y + tab,
            h: (r.h - tab).max(0.),
            ..r
        }
    }
}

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
