//! The view makes room for a left popup and goes back (artifact `panSide`, `slidAt`): a popup
//! that would open under the rail slides the canvas right, and once every left popup is shut the
//! canvas glides back to where it was, unless the camera moved meanwhile. The rules are pure
//! ([`Slide`]); the rest is the workbench's.

use clerse_theme::motion::{CAM_GO, CAM_ROOM};
use clerse_theme::tokens::{LEFT_POPUP_OVERLAP, LEFT_POPUP_W};

use crate::app::workbench::Workbench;
use crate::canvas::camera::Ease;
use crate::canvas::paint::Camera;
use crate::canvas::scene::WinId;

/// Canvas px the canvas's left edge keeps clear of a left popup it slides into view
/// (`panSide`: `view.x + 24`).
const PAN_SLACK: f32 = 24.;

/// A camera this close (screen px) to where the slide left it was not moved by anyone.
const STILL: f32 = 2.;

/// A camera as (pan, zoom).
type Cam = ((f32, f32), f32);

/// A slide that made room for a left popup: the view before it, and where it ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Slide {
    before: Cam,
    to: Cam,
}

impl Slide {
    /// The view slides from `from` to `to`. With `last` still in force (a popup took another's
    /// place) the view to go back to stays the one before the first.
    fn made(last: Option<Slide>, from: Cam, to: Cam) -> Slide {
        let before = last.and_then(|s| s.back(from)).unwrap_or(from);
        Slide { before, to }
    }

    /// Where to go back to from `now`; `None` once the camera has moved since.
    pub(crate) fn back(self, now: Cam) -> Option<Cam> {
        let ((x, y), z) = now;
        let ((tx, ty), tz) = self.to;
        let still = z == tz && (x - tx).abs() < STILL && (y - ty).abs() < STILL;
        still.then_some(self.before)
    }
}

/// How far (screen px) the view slides right so that the left popup of a chat whose left edge is
/// at `chat` on the screen, drawn at `zoom`, clears the canvas's left edge `canvas`; not above 0:
/// it stands clear. The popup zooms with the chat.
fn room(chat: f32, zoom: f32, canvas: f32) -> f32 {
    canvas - chat + (PAN_SLACK + LEFT_POPUP_W - LEFT_POPUP_OVERLAP) * zoom
}

pub(crate) fn cam_of(c: Camera) -> Cam {
    ((c.pan.x, c.pan.y), c.zoom)
}

impl Workbench {
    /// A left popup opens on window `win`: if its left edge would be under the rail, the canvas
    /// slides right to show it.
    pub(crate) fn pan_for_left_popup(&mut self, win: WinId) {
        // In full screen the popup stands inside the chat: nothing is cut off.
        if self.scene.is_expanded() {
            return;
        }
        let Some(r) = (self.scene.windows.iter()).find(|w| w.id == win) else {
            return;
        };
        // Where the view is going, so a second popup during the slide does not slide it twice.
        let from = self.target_camera();
        let shown = self.last_canvas.map_or(from, |c| from.snapped(c));
        let chat = shown.pan.x + r.rect.x * shown.zoom;
        let under = room(chat, shown.zoom, crate::canvas::fit::canvas_rect(0., 0.).x);
        if under <= 0. {
            return;
        }
        let mut to = from;
        to.pan_drawn(under, 0.);
        self.left_slide = Some(Slide::made(self.left_slide, cam_of(from), cam_of(to)));
        self.glide_eased((to.pan.x, to.pan.y), to.zoom, CAM_ROOM.ms, Ease::Cubic);
    }

    /// Every frame, after the popups: the last left popup shut, so the view goes back. Full
    /// screen shuts them too, and the camera is its own then.
    pub(crate) fn sync_left_slide(&mut self) {
        if self.left_slide.is_none() || self.left_popup_stands() {
            return;
        }
        let back = (self.left_slide.take()).and_then(|s| s.back(cam_of(self.target_camera())));
        if let Some((pan, zoom)) = back.filter(|_| !self.scene.is_expanded()) {
            self.glide_eased(pan, zoom, CAM_GO.ms, Ease::Cubic);
        }
    }

    /// A left popup is open (one on its way out is not).
    fn left_popup_stands(&self) -> bool {
        self.views.stands()
            || self.side_list.stands()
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
        // The page's recording P8-left-popup-open: chat at 591.1, 76% zoom, pan -392.5 to -205.1.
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

    #[test]
    fn a_popup_in_anothers_place_keeps_the_first_view() {
        let further: Cam = ((150., 20.), 0.8);
        let first = Slide::made(None, HOME, SLID);
        let next = Slide::made(Some(first), SLID, further);
        assert_eq!(next.back(further), Some(HOME));
        // The user panned between the two: that view is the one to keep.
        let panned: Cam = ((60., 0.), 0.8);
        let after = Slide::made(Some(first), panned, further);
        assert_eq!(after.back(further), Some(panned));
    }
}
