mod fan;
mod link;
mod open_close;
mod part_menu;
pub(crate) mod radial;
mod remote;
mod side_list;
mod slide;
mod tools_panel;
mod views_list;
mod words;

pub(crate) use remote::RemotePopup;
pub(crate) use side_list::SideList;
pub(crate) use slide::{Slide, cam_of};
#[cfg(test)]
pub(crate) use tools_panel::PanelRow;
pub(crate) use tools_panel::ToolsPopup;
pub(crate) use views_list::ViewsPopup;
pub(crate) use words::{Words, WordsPopup, moved};

use gpui::{Bounds, Context, Div, ParentElement, Point, Styled, div, point, size};
use open_close::{Follow, OpenClose};

use crate::app::workbench::Workbench;
use crate::canvas::room::Beside;
use crate::canvas::scene::{Rect, WinId};
use clerse_theme::components::{self as ui, Hang, Outside, Reached};
use clerse_theme::tokens::{LEFT_POPUP_OVERLAP, LEFT_POPUP_W, TAB_SELECTED, TILE_TAB, u};

fn bounds(r: Rect) -> Bounds<f32> {
    Bounds::new(point(r.x, r.y), size(r.w, r.h))
}

fn left_popup_placement(r: Rect, top: f32, inside: bool) -> (Point<f32>, Option<Hang>) {
    if inside {
        (point(r.x + ui::LEFT_POPUP_INSIDE_INSET, top), None)
    } else {
        let origin = ui::left_popup_origin(ui::left_popup_rect(bounds(r), top, 0.));
        (origin, Some(Hang::Down(top)))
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
        let at = ui::left_popup_place(bounds(self.under_tab(win, r)));
        self.place_left_popup_at(win, r, at, look, body, beside)
    }

    fn place_left_popup_at(
        &self,
        win: WinId,
        r: Rect,
        (top, max_h): (f32, f32),
        look: ui::LeftPopupLook,
        body: Div,
        beside: &mut Vec<Beside>,
    ) -> Div {
        let r = self.under_tab(win, r);
        let (origin, hang) = left_popup_placement(r, top, self.expanded_win() == Some(win));
        let panel = if let Some(hang) = hang {
            let reach = Reached::default();
            beside.push(popup_beside(win, r, hang, &reach, look.closing));
            let edge_h = ui::left_popup_edge(bounds(r), origin.y + ui::LEFT_POPUP_ROOM.1);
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

impl Workbench {
    pub(crate) fn sync_left_popup<K: Copy + 'static>(
        &mut self,
        at: fn(&mut Self) -> &mut OpenClose<K>,
        owner: Option<K>,
        stays: impl FnOnce(K, K) -> bool,
        when_gone: fn(&mut Self),
        cx: &mut Context<Self>,
    ) -> bool {
        match at(self).follow(owner, stays) {
            Follow::Opened => true,
            Follow::Closing(serial) => {
                after_close(cx, move |t| {
                    if at(t).gone(serial) {
                        when_gone(t);
                    }
                });
                false
            }
            Follow::None => false,
        }
    }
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
            left_popup_placement(chat, 160., false),
            (gpui::point(144., 138.), Some(Hang::Down(160.)))
        );
        assert_eq!(
            left_popup_placement(chat, 160., true),
            (gpui::point(514., 160.), None)
        );
    }
}
