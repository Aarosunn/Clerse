//! Resizing a free View by its handles (C6; artifact `.rs-r` / `.rs-b` / `.rs-c`, View index.html
//! 3690-3694): the right edge changes the width, the bottom edge the height, the corner both, by
//! the pointer's move over the zoom. While the button is held the new size is a session override
//! (`UiState::win_size`); the release saves it once as the View's placement (`canvas.set` w / h).
//! The press, the held move and the release reach it through `canvas::drag::Hold`. A double-click
//! on a handle puts a new View's size back where it stands, saved the same way.
//! Tiles have no handles of their own: a section's edges and gutters size them (`canvas::drag`).
//! Not undoable: the artifact has no undo for a View's resize.

use clerse_theme::components::HitZone;
use gpui::{Context, Pixels, Point};

use crate::app::workbench::{Source, Workbench};
use crate::canvas::drag::Hold;
use crate::canvas::placement;
use crate::canvas::scene::{Rect, Win, WinId};
use crate::chat::live::Live;

/// A View's smallest size (artifact `Math.max(300, …)` / `Math.max(220, …)`, index.html 3690).
pub const VIEW_MIN: (f32, f32) = (300., 220.);

/// The status line after a double-click put the default size back.
const SAY_RESET: &str = "View back to a new View's size";

/// A resize in progress: which View, by which handle, the pointer where it was pressed, and the
/// View's size then (canvas px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    pub id: WinId,
    pub zone: HitZone,
    pub from: Point<Pixels>,
    pub start: (f32, f32),
}

/// The size a window `start` (canvas px) takes when the pointer moved `delta` screen px from
/// the press on handle `zone` at camera `zoom`: the right edge changes only the width, the
/// bottom only the height, the corner both; never below `min`.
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

/// Whether window `w` shows resize handles: an open View that stands free. A minimised one has no
/// edges, and a pinned file is not saved, so it has none either.
pub fn resizable(w: &Win) -> bool {
    crate::viewer::view_of_win(w.id).is_some() && w.section.is_none() && !w.folded
}

/// Save View `id` free at `rect` (`canvas.set`, no undo step); nothing is sent when it is
/// already saved so.
fn save_rect(l: &mut Live, id: WinId, rect: Rect) {
    let Some(saved) = &l.model.layout else {
        return;
    };
    let layout = placement::place_free(saved, id, Some(rect));
    if placement::find(&layout, id) != placement::find(saved, id) {
        let calls = l.model.set_layout(layout, None);
        l.send_all(calls);
    }
}

impl Workbench {
    /// A press on handle `zone` (an edge or the corner) of View `id` (live mode, [`resizable`]):
    /// the resize starts from its drawn size.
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

    /// A double-click on a handle of View `id`: a new View's size where it stands, saved once
    /// (artifact index.html 3694).
    pub(crate) fn reset_size(&mut self, id: WinId, cx: &mut Context<Self>) {
        self.win_hold = None;
        let w = (self.scene.windows.iter()).find(|w| w.id == id && resizable(w));
        let Some(rect) = w.map(|w| w.rect) else {
            return;
        };
        let Source::Live(l) = &mut self.source else {
            return;
        };
        l.ui.win_size.remove(&id);
        // Size 0 reads as the derived size: a new View's.
        save_rect(
            l,
            id,
            Rect {
                w: 0.,
                h: 0.,
                ..rect
            },
        );
        l.model.status = SAY_RESET.into();
        l.dirty = true;
        cx.notify();
    }

    /// The held handle of resize `r` moved to `to`: the View takes its new size now (a session
    /// override).
    pub(crate) fn resize_window(&mut self, r: Resize, to: Point<Pixels>, cx: &mut Context<Self>) {
        let d = to - r.from;
        let size = resized(
            r.start,
            (f32::from(d.x), f32::from(d.y)),
            self.camera.zoom,
            r.zone,
            VIEW_MIN,
        );
        if let Some(l) = self.live_mut() {
            l.ui.win_size.insert(r.id, size);
            l.dirty = true;
            cx.notify();
        }
    }

    /// The button came up on resize `r`: if it changed the size, that is saved once as the
    /// View's placement (where it is drawn, at its new size); the override goes.
    pub(crate) fn end_resize(&mut self, r: Resize) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some((w, h)) = l.ui.win_size.remove(&r.id) else {
            return; // a press without a move
        };
        l.dirty = true;
        if let Some(at) = self.scene.windows.iter().find(|w| w.id == r.id) {
            save_rect(l, r.id, Rect { w, h, ..at.rect });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: (f32, f32) = (390., 250.);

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
    fn no_handle_shrinks_a_window_below_its_minimum() {
        assert_eq!(
            resized((600., 500.), (-900., -900.), 1., HitZone::Corner, MIN),
            MIN
        );
        let branch = (BRANCH_MIN_W, BRANCH_MIN_H);
        assert_eq!(
            resized((600., 500.), (-900., 0.), 1., HitZone::Right, branch),
            (320., 500.)
        );
        assert_eq!(
            resized((600., 500.), (0., -900.), 1., HitZone::Bottom, branch),
            (600., 240.)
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
        let view = Sizable::View.min();
        assert_eq!(view, (300., 220.));
        assert_eq!(
            resized((460., 460.), (-900., -900.), 1., HitZone::Corner, view),
            view
        );
        assert_eq!(
            resized((460., 460.), (-100., 0.), 1., HitZone::Right, view),
            (360., 460.)
        );
        assert_eq!(Sizable::Chat.min(), MIN);
        assert_eq!(Sizable::Branch.min(), (BRANCH_MIN_W, BRANCH_MIN_H));
    }

    #[test]
    fn a_reset_keeps_the_top_left_and_takes_a_new_chats_size_now() {
        let at = Rect {
            x: -120.,
            y: 340.,
            w: 1200.,
            h: 300.,
        };
        // A new chat's size for the canvas as it is now (C5's default), not the old size.
        let now = crate::canvas::layout::default_chat_size(1510., 964., 0.9);
        for kind in [Sizable::Chat, Sizable::Branch] {
            let r = reset(kind, at, now);
            assert_eq!((r.x, r.y), (at.x, at.y), "{kind:?} stays where it is");
            assert_eq!((r.w, r.h), now, "{kind:?}");
        }
    }

    #[test]
    fn a_view_reset_keeps_its_spot_and_drops_its_size_for_the_derived_one() {
        let at = Rect {
            x: 900.,
            y: 40.,
            w: 700.,
            h: 250.,
        };
        let r = reset(Sizable::View, at, (860., 871.));
        assert_eq!(r, Rect { w: 0., h: 0., ..at });
    }

    #[test]
    fn only_a_chat_and_a_view_say_their_reset() {
        assert!(Sizable::Chat.reset_note().is_some());
        assert!(Sizable::View.reset_note().is_some());
        assert_eq!(Sizable::Branch.reset_note(), None);
    }

    fn win(id: WinId, kind: WinKind, folded: bool) -> Win {
        Win {
            id,
            section: None,
            kind,
            title: "w".into(),
            meta: None,
            status: crate::canvas::scene::TabStatus::None,
            turn_time: None,
            mode: None,
            folded,
            stack: None,
            dimmed: false,
            scroll_end: false,
            picked: false,
            linked: false,
            tabs: vec![],
            about: None,
            agents: None,
            scale: 1.,
            branch: None,
            chat: false,
            rect: Rect {
                x: 0.,
                y: 0.,
                w: 600.,
                h: 500.,
            },
            body: crate::canvas::scene::Body::Empty,
        }
    }

    #[test]
    fn only_open_real_threads_and_views_are_resizable() {
        let view = crate::viewer::view_win(1);
        assert!(resizable(&win(1, WinKind::Thread, false)), "open chat");
        assert!(resizable(&win(5, WinKind::Thread, false)), "open branch");
        assert!(resizable(&win(view, WinKind::Diff, false)), "open View");
        assert!(!resizable(&win(1, WinKind::Thread, true)), "folded chat");
        assert!(!resizable(&win(view, WinKind::Diff, true)), "folded View");
        assert!(
            !resizable(&win(crate::derive::EMPTY_WIN, WinKind::Thread, false)),
            "EMPTY_WIN"
        );
        assert!(
            !resizable(&win(crate::derive::pinned_win(0), WinKind::File, false)),
            "pinned file"
        );
    }

    #[test]
    fn views_use_view_handles_without_head_offset_and_chats_use_chat_handles() {
        let view = win(crate::viewer::view_win(1), WinKind::Diff, false);
        let chat = win(1, WinKind::Thread, false);
        assert_eq!(handle_spec(&view), (&HandleSpec::VIEW, false));
        assert_eq!(handle_spec(&chat), (&HandleSpec::CHAT, true));
    }
}
