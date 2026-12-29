mod fan;
mod link;
pub(crate) mod radial;
mod side_list;
mod slide;
mod tools_panel;
mod views_list;

pub(crate) use link::LinkPopup;
pub(crate) use side_list::SideList;
pub(crate) use slide::{Slide, cam_of};
#[cfg(test)]
pub(crate) use tools_panel::PanelRow;
pub(crate) use tools_panel::ToolsPopup;
pub(crate) use views_list::ViewsPopup;

use gpui::Context;

use crate::app::workbench::Workbench;
use crate::canvas::room::Beside;
use crate::canvas::scene::{Rect, WinId};
use clerse_theme::components::{Hang, Outside, Reached};
use clerse_theme::tokens::{LEFT_POPUP_OVERLAP, LEFT_POPUP_W, TAB_SELECTED, TILE_TAB};

impl Workbench {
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

pub(crate) fn popup_beside(win: WinId, r: Rect, hang: Hang, reach: &Reached) -> Beside {
    Beside {
        win,
        opens_to: LEFT_POPUP_W - LEFT_POPUP_OVERLAP,
        outside: Outside {
            edge: r.x,
            hang,
            reach: reach.clone(),
        },
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_popup_placement_beside_and_inside_the_chat() {
        let chat = Rect {
            x: 500.,
            y: 100.,
            w: 800.,
            h: 600.,
        };
        assert_eq!(
            left_popup_placement(chat, false),
            (gpui::point(144., 138.), 480., Some(Hang::Down(160.)))
        );
        assert_eq!(
            left_popup_placement(chat, true),
            (gpui::point(514., 160.), 480., None)
        );
    }
}
