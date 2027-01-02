use clerse_theme::motion::{CAM_GO, CAM_ROOM};
use clerse_theme::tokens::{LEFT_POPUP_OVERLAP, LEFT_POPUP_W};

use crate::app::workbench::Workbench;
use crate::canvas::camera::{Ease, gone_along};
use crate::canvas::paint::Camera;
use crate::canvas::scene::{Rect, WinId};

const PAN_SLACK: f32 = 24.;

const STILL: f32 = 2.;

type Cam = ((f32, f32), f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Slide {
    before: Cam,
    to: Cam,
}

impl Slide {
    fn made(last: Option<Slide>, from: Cam, to: Cam) -> Slide {
        let before = last.and_then(|s| s.back(from)).unwrap_or(from);
        Slide { before, to }
    }

    pub(crate) fn go_along(&mut self, by: (f32, f32)) {
        self.before = gone_along(self.before, by);
        self.to = gone_along(self.to, by);
    }

    pub(crate) fn back(self, now: Cam) -> Option<Cam> {
        let ((x, y), z) = now;
        let ((tx, ty), tz) = self.to;
        let still = z == tz && (x - tx).abs() < STILL && (y - ty).abs() < STILL;
        still.then_some(self.before)
    }
}

fn room(chat: f32, zoom: f32, canvas: f32) -> f32 {
    canvas - chat + (PAN_SLACK + LEFT_POPUP_W - LEFT_POPUP_OVERLAP) * zoom
}

fn fit_box(s: Rect, opened: Option<(Rect, Rect)>, list: Option<Rect>, canvas_w: f32) -> Rect {
    const WHOLE_MIN: f32 = 0.5;
    const PART_MIN: f32 = 0.4;
    let zoom = |r: Rect| (canvas_w - 64.) / (r.w + 32.);
    let with = |a: Rect, b: Rect| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Rect {
            x,
            y,
            w: (a.x + a.w).max(b.x + b.w) - x,
            h: (a.y + a.h).max(b.y + b.h) - y,
        }
    };
    match opened {
        Some((window, owner)) if zoom(s) < WHOLE_MIN => ([Some(owner), list].into_iter().flatten())
            .fold(window, |seen, r| {
                Some(with(seen, r))
                    .filter(|b| zoom(*b) >= PART_MIN)
                    .unwrap_or(seen)
            }),
        _ => list.map_or(s, |l| {
            let x = s.x.min(l.x);
            Rect {
                x,
                w: s.x + s.w - x,
                ..s
            }
        }),
    }
}

fn still_shows(cam: Cam, s: Rect, c: Rect) -> bool {
    let ((x, _), z) = cam;
    let (left, w) = ((c.x - x) / z, c.w / z);
    (s.x + s.w).min(left + w) - s.x.max(left) >= s.w.min(w) / 2.
}

pub(crate) fn cam_of(c: Camera) -> Cam {
    ((c.pan.x, c.pan.y), c.zoom)
}

impl Workbench {
    pub(crate) fn pan_for_left_popup(&mut self, win: WinId) {
        if self.scene.is_expanded() {
            return;
        }
        let Some(r) = (self.scene.windows.iter()).find(|w| w.id == win) else {
            return;
        };
        let from = self.target_camera();
        let shown = self.last_canvas.map_or(from, |c| from.snapped(c));
        let chat = shown.pan.x + self.at_home(r.section, r.rect).x * shown.zoom;
        let under = room(chat, shown.zoom, crate::canvas::fit::canvas_rect(0., 0.).x);
        if under <= 0. {
            return;
        }
        let mut to = from;
        to.pan_drawn(under, 0.);
        self.glide_eased((to.pan.x, to.pan.y), to.zoom, CAM_ROOM.ms, Ease::Cubic);
        if self.side_list.stands() {
            self.hold_side_view(cam_of(from));
        } else {
            self.left_slide = Some(Slide::made(self.left_slide, cam_of(from), cam_of(to)));
        }
    }

    pub(crate) fn keep_side_view(&mut self) {
        if self.expanded.is_some() {
            return;
        }
        let now = cam_of(self.target_camera());
        let last = self.side_view.or(self.left_slide.take());
        self.side_view = Some(Slide::made(last, now, now));
    }

    pub(crate) fn hold_side_view(&mut self, from: Cam) {
        let to = cam_of(self.target_camera());
        if let Some(v) = &mut self.side_view
            && v.back(from).is_some()
        {
            v.to = to;
        }
    }

    fn side_window_stands(&self) -> bool {
        self.scene.windows.iter().any(|w| w.side.head.is_some())
    }

    pub(crate) fn sync_side_view(&mut self) {
        if self.side_view.is_none() || self.side_list.stands() || self.side_window_stands() {
            return;
        }
        let Some(v) = self.side_view.take() else {
            return;
        };
        if self.left_popup_stands() {
            self.left_slide = self.left_slide.or(Some(v));
            return;
        }
        let back = v.back(cam_of(self.target_camera()));
        let (Some(to), Some(c)) = (back, self.last_canvas) else {
            return;
        };
        let shows = (self.selected_section()).is_none_or(|s| still_shows(to, s, c));
        if shows && !self.scene.is_expanded() {
            self.section_fit = None;
            self.glide_eased(to.0, to.1, CAM_GO.ms, Ease::Cubic);
        }
    }

    pub(crate) fn view_before_sides(&mut self) -> Cam {
        let now = cam_of(self.target_camera());
        if self.side_window_stands() {
            return now;
        }
        let kept = self.side_view.take().and_then(|v| v.back(now));
        kept.unwrap_or(now)
    }

    pub(crate) fn box_with_sides(&mut self, s: Rect) -> Rect {
        let opened = self.side_opened.take();
        let rect = |id: WinId| {
            let w = self.scene.windows.iter().find(|w| w.id == id)?;
            Some(self.at_home(w.section, w.rect))
        };
        let opened = opened.and_then(|k| {
            let w = (self.scene.windows.iter()).find(|w| w.side.key() == Some(k))?;
            Some((rect(w.id)?, rect(k.owner as WinId)?))
        });
        let list = self.left_popup_owner().and_then(|win| {
            let r = self.under_tab(win, rect(win)?);
            let chat = gpui::Bounds::new(gpui::point(r.x, r.y), gpui::size(r.w, r.h));
            let (top, h) = clerse_theme::components::left_popup_place(chat);
            Some(Rect {
                x: r.x + LEFT_POPUP_OVERLAP - LEFT_POPUP_W,
                y: top,
                w: LEFT_POPUP_W,
                h,
            })
        });
        let width = self.last_canvas.map_or(f32::INFINITY, |c| c.w);
        fit_box(s, opened, list, width)
    }

    pub(crate) fn sync_left_slide(&mut self) {
        if self.left_slide.is_none() || self.left_popup_stands() {
            return;
        }
        let back = (self.left_slide.take()).and_then(|s| s.back(cam_of(self.target_camera())));
        if let Some((pan, zoom)) = back.filter(|_| !self.scene.is_expanded()) {
            self.glide_eased(pan, zoom, CAM_GO.ms, Ease::Cubic);
        }
    }

    fn left_popup_stands(&self) -> bool {
        self.views.stands()
            || self.side_list.stands()
            || self.remote.stands()
            || self.btw.panel.is_some()
            || self.tools.panel.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Cam = ((10., 20.), 0.8);
    const SLID: Cam = ((110., 20.), 0.8);

    #[test]
    fn the_view_slides_by_what_the_zoomed_popup_lacks() {
        let z = 0.7565;
        let slid = room(64. - 392.5 + 591.1 * z, z, 64.);
        assert!((slid - (392.5 - 205.1)).abs() < 0.2, "{slid}");
        assert!(room(64. + 330., 1., 64.) < 0., "clear of the edge");
    }

    #[test]
    fn the_view_goes_back_only_from_where_the_slide_left_it() {
        let s = Slide::made(None, HOME, SLID);
        assert_eq!(s.back(SLID), Some(HOME));
        assert_eq!(s.back(((111., 20.), 0.8)), Some(HOME), "a rounding step");
        assert_eq!(s.back(((140., 20.), 0.8)), None, "panned");
        assert_eq!(s.back(((110., 20.), 0.9)), None, "zoomed");
    }

    fn wide(x: f32, w: f32) -> Rect {
        Rect {
            x,
            y: 0.,
            w,
            h: 900.,
        }
    }

    #[test]
    fn a_section_too_wide_to_read_shows_the_window_that_opened() {
        let (chat, agents, list) = (wide(0., 860.), wide(870., 860.), wide(-296., 300.));
        let small = wide(0., 1730.);
        let whole = fit_box(small, Some((agents, chat)), Some(list), 1600.);
        assert_eq!((whole.x, whole.w), (-296., 2026.));
        assert_eq!(fit_box(small, Some((agents, chat)), None, 1600.), small);
        let long = wide(0., 6000.);
        let part = fit_box(long, Some((agents, chat)), Some(list), 1600.);
        assert_eq!((part.x, part.w), (-296., 2026.));
        let part = fit_box(long, Some((agents, chat)), Some(list), 800.);
        assert_eq!((part.x, part.w), (0., 1730.));
        let part = fit_box(long, Some((agents, chat)), Some(list), 700.);
        assert_eq!((part.x, part.w), (870., 860.));
        assert_eq!(fit_box(long, None, None, 1600.), long);
    }

    #[test]
    fn a_view_beside_the_section_is_not_gone_back_to() {
        let c = wide(64., 1000.);
        let s = wide(0., 800.);
        assert!(still_shows(((64., 0.), 1.), s, c));
        assert!(still_shows(((-300., 0.), 1.), s, c), "436 of 800 px");
        assert!(!still_shows(((-400., 0.), 1.), s, c), "336 of 800 px");
    }

    #[test]
    fn a_popup_in_anothers_place_keeps_the_first_view() {
        let further: Cam = ((150., 20.), 0.8);
        let first = Slide::made(None, HOME, SLID);
        let next = Slide::made(Some(first), SLID, further);
        assert_eq!(next.back(further), Some(HOME));
        let panned: Cam = ((60., 0.), 0.8);
        let after = Slide::made(Some(first), panned, further);
        assert_eq!(after.back(further), Some(panned));
    }
}
