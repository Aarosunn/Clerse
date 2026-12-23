use clerse_theme::components::{GRIP, HandleSpec, HitZone};
use clerse_theme::tokens::WINDOW_BORDER;
use gpui::{Context, Pixels, Point};

use crate::app::workbench::{Source, Workbench};
use crate::canvas::drag::Hold;
use crate::canvas::scene::{Rect, Win, WinId};
use crate::canvas::section::{GAP, PAD};
use crate::chat::live::Live;

pub const VIEW_MIN: (f32, f32) = (300., 220.);

const SAY_RESET: &str = "View back to a new View's size";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    pub id: WinId,
    pub zone: HitZone,
    pub from: Point<Pixels>,
    pub start: (f32, f32),
}

pub fn resized(
    start: (f32, f32),
    delta: (f32, f32),
    zoom: f32,
    zone: HitZone,
    min: (f32, f32),
) -> (f32, f32) {
    let (w, h) = (start.0 + delta.0 / zoom, start.1 + delta.1 / zoom);
    match zone {
        HitZone::Right => (w.max(min.0), start.1),
        HitZone::Bottom => (start.0, h.max(min.1)),
        HitZone::Corner => (w.max(min.0), h.max(min.1)),
        HitZone::Head => start,
    }
}

pub fn resizable(w: &Win) -> bool {
    crate::viewer::view_of_win(w.id).is_some() && w.section.is_none() && !w.folded
}

/// How far what resizes a window reaches into it, in px of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub right: f32,
    pub bottom: f32,
}

pub fn edge_reach(w: &Win, zoom: f32) -> Reach {
    let view = HandleSpec::VIEW;
    let (right, bottom) = if resizable(w) {
        (view.inside_px, view.corner_reach(zoom))
    } else if w.section.is_some() {
        let gap = match crate::viewer::view_of_win(w.id) {
            Some(_) => crate::viewer::panel::GAP,
            None => GAP as f32,
        };
        let over = GRIP - gap * zoom;
        let edge = HandleSpec::SECTION.inside_px - PAD as f32 * zoom;
        (edge.max(over / 2.), edge.max(over))
    } else {
        (0., 0.)
    };
    let border = WINDOW_BORDER * zoom;
    Reach {
        right: right.max(border),
        bottom: bottom.max(border),
    }
}

fn save_rect(l: &mut Live, id: WinId, rect: Rect) {
    let Some(v) = crate::viewer::view_of_win(id) else {
        return;
    };
    let chat = (l.model.views.iter())
        .find(|x| x.id == v)
        .and_then(|x| x.node_id)
        .map_or(0, |n| crate::btw::root_of(&l.model, n));
    let calls = crate::viewer::place::put(&mut l.model, v, Some(rect), chat, "resize View");
    l.send_all(calls);
}

impl Workbench {
    pub(crate) fn start_resize(&mut self, id: WinId, zone: HitZone, at: Point<Pixels>) {
        let w = (self.scene.windows.iter()).find(|w| w.id == id && resizable(w));
        if let Some(rect) = w.map(|w| w.rect)
            && self.live_ref().is_some()
        {
            self.win_hold = Some(Hold::Resize(Resize {
                id,
                zone,
                from: at,
                start: (rect.w, rect.h),
            }));
        }
    }

    pub(crate) fn reset_size(&mut self, id: WinId, cx: &mut Context<Self>) {
        self.win_hold = None;
        let w = (self.scene.windows.iter()).find(|w| w.id == id && resizable(w));
        let Some(rect) = w.map(|w| w.rect) else {
            return;
        };
        let chat_h = (crate::viewer::view_of_win(id))
            .zip(self.live_ref())
            .and_then(|(v, l)| {
                let n = l.model.views.iter().find(|x| x.id == v)?.node_id?;
                let root = crate::btw::root_of(&l.model, n) as WinId;
                self.scene
                    .windows
                    .iter()
                    .find(|w| w.id == root)
                    .map(|w| w.rect.h)
            })
            .unwrap_or(crate::viewer::place::LOOSE_W);
        let (w, h) = crate::viewer::place::loose_size(chat_h);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        l.ui.win_size.remove(&id);
        save_rect(l, id, Rect { w, h, ..rect });
        l.model.status = SAY_RESET.into();
        l.dirty = true;
        cx.notify();
    }

    pub(crate) fn resize_window(&mut self, r: Resize, to: Point<Pixels>, cx: &mut Context<Self>) {
        let d = to - r.from;
        let size = resized(
            r.start,
            (f32::from(d.x), f32::from(d.y)),
            self.drawn_camera().zoom,
            r.zone,
            VIEW_MIN,
        );
        if let Some(l) = self.live_mut() {
            l.ui.win_size.insert(r.id, size);
            l.dirty = true;
            cx.notify();
        }
    }

    pub(crate) fn end_resize(&mut self, r: Resize) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some((w, h)) = l.ui.win_size.remove(&r.id) else {
            return;
        };
        self.keep_camera = true;
        l.dirty = true;
        if let Some(at) = self.scene.windows.iter().find(|w| w.id == r.id) {
            save_rect(l, r.id, Rect { w, h, ..at.rect });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::WinKind;

    const MIN: (f32, f32) = VIEW_MIN;

    #[test]
    fn the_right_edge_changes_only_the_width_by_the_move_over_the_zoom() {
        assert_eq!(
            resized((600., 500.), (40., 90.), 0.8, HitZone::Right, MIN),
            (650., 500.)
        );
    }

    #[test]
    fn the_bottom_edge_changes_only_the_height() {
        assert_eq!(
            resized((600., 500.), (40., -60.), 2., HitZone::Bottom, MIN),
            (600., 470.)
        );
    }

    #[test]
    fn the_corner_changes_both() {
        assert_eq!(
            resized((600., 500.), (100., 50.), 0.5, HitZone::Corner, MIN),
            (800., 600.)
        );
    }

    #[test]
    fn the_head_is_no_resize() {
        assert_eq!(
            resized((600., 500.), (10., 10.), 1., HitZone::Head, MIN),
            (600., 500.)
        );
    }

    #[test]
    fn a_view_shrinks_to_300_by_220_and_no_further() {
        assert_eq!(MIN, (300., 220.));
        assert_eq!(
            resized((460., 460.), (-900., -900.), 1., HitZone::Corner, MIN),
            MIN
        );
        assert_eq!(
            resized((460., 460.), (-100., 0.), 1., HitZone::Right, MIN),
            (360., 460.)
        );
    }

    fn win(id: WinId, kind: WinKind, folded: bool) -> Win {
        Win {
            status: crate::canvas::scene::TabStatus::None,
            folded,
            pane: (kind == WinKind::Thread).then_some(crate::chat::pane::WindowKind::Branch),
            ..Win::new(
                id,
                kind,
                "w",
                Rect {
                    x: 0.,
                    y: 0.,
                    w: 600.,
                    h: 500.,
                },
                crate::canvas::scene::Body::Empty,
            )
        }
    }

    #[test]
    fn only_an_open_free_view_is_resizable() {
        let view = crate::viewer::view_win(1);
        assert!(resizable(&win(view, WinKind::Diff, false)), "open View");
        let mut tiled = win(view, WinKind::Diff, false);
        tiled.section = Some(crate::canvas::layout::MAIN);
        assert!(!resizable(&tiled), "a View in its chat's Views tile");
        assert!(
            !resizable(&win(view, WinKind::Diff, true)),
            "minimised View"
        );
        assert!(!resizable(&win(1, WinKind::Thread, false)), "chat");
        assert!(!resizable(&win(5, WinKind::Thread, false)), "branch");
    }
}
