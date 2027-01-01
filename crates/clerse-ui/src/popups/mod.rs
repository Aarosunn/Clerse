mod fan;
mod link;
mod part_menu;
pub(crate) mod radial;
mod side_list;
mod slide;
mod tools_panel;
mod views_list;
mod words;

pub(crate) use side_list::SideList;
pub(crate) use slide::{Slide, cam_of};
#[cfg(test)]
pub(crate) use tools_panel::PanelRow;
pub(crate) use tools_panel::ToolsPopup;
pub(crate) use views_list::ViewsPopup;
pub(crate) use words::{Words, WordsPopup, moved};

use gpui::{Bounds, Context, Div, ParentElement, Point, Styled, div, point, size};

use crate::app::workbench::Workbench;
use crate::canvas::room::Beside;
use crate::canvas::scene::{Rect, WinId};
use clerse_theme::components::{self as ui, Hang, Outside, Reached};
use clerse_theme::tokens::{LEFT_POPUP_OVERLAP, LEFT_POPUP_W, TAB_SELECTED, TILE_TAB, u};

fn left_popup_placement(r: Rect, inside: bool) -> (Point<f32>, f32, Option<Hang>) {
    let chat = Bounds::new(point(r.x, r.y), size(r.w, r.h));
    let (top, max_h) = ui::left_popup_place(chat);
    if inside {
        (point(r.x + ui::LEFT_POPUP_INSIDE_INSET, top), max_h, None)
    } else {
        let origin = ui::left_popup_origin(ui::left_popup_rect(chat, top, 0.));
        (origin, max_h, Some(Hang::Down(top)))
    }
}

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

    fn place_left_popup(
        &self,
        win: WinId,
        r: Rect,
        look: ui::LeftPopupLook,
        body: Div,
        beside: &mut Vec<Beside>,
    ) -> Div {
        let r = self.under_tab(win, r);
        let (origin, max_h, hang) = left_popup_placement(r, self.expanded_win() == Some(win));
        let panel = if let Some(hang) = hang {
            let reach = Reached::default();
            beside.push(popup_beside(win, r, hang, &reach, look.closing));
            let chat = Bounds::new(point(r.x, r.y), size(r.w, r.h));
            let edge_h = ui::left_popup_edge(chat, origin.y + ui::LEFT_POPUP_ROOM.1);
            ui::left_popup(look, max_h, edge_h, &reach, body)
        } else {
            ui::left_popup_inside(look, max_h, body)
        };
        div()
            .absolute()
            .left(u(origin.x))
            .top(u(origin.y))
            .child(panel)
    }
}

pub(crate) fn popup_beside(
    win: WinId,
    r: Rect,
    hang: Hang,
    reach: &Reached,
    closing: bool,
) -> Beside {
    Beside {
        win,
        opens_to: LEFT_POPUP_W - LEFT_POPUP_OVERLAP,
        outside: Outside {
            edge: r.x,
            hang,
            reach: reach.clone(),
        },
        closing,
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
