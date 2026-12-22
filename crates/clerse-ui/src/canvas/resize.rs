//! Resizing a loose card by its handles (C6; artifact `.rs-r` / `.rs-b` / `.rs-c`, View index.html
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

/// View `id` stands at `rect` (`View::place`, one undo step); nothing is sent when it already
/// does.
fn save_rect(l: &mut Live, id: WinId, rect: Rect) {
    let Some(v) = crate::viewer::view_of_win(id) else {
        return;
    };
    let chat = (l.model.views.iter())
        .find(|x| x.id == v)
        .and_then(|x| x.node_id)
        .map_or(0, |n| crate::btw::root_of(&l.model.nodes, n));
    let calls = crate::viewer::place::put(&mut l.model, v, Some(rect), chat, "resize View");
    l.send_all(calls);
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
        // A new View's size beside its chat (`vwSize`).
        let chat_h = (crate::viewer::view_of_win(id))
            .zip(self.live_ref())
            .and_then(|(v, l)| {
                let n = l.model.views.iter().find(|x| x.id == v)?.node_id?;
                let root = crate::btw::root_of(&l.model.nodes, n) as WinId;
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

    /// The held handle of resize `r` moved to `to`: the View takes its new size now (a session
    /// override).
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
            clay: false,
            own: false,
            scroll_end: false,
            picked: false,
            linked: false,
            about: None,
            agents: None,
            side: Default::default(),
            scale: 1.,
            branch: None,
            pane: (kind == WinKind::Thread).then_some(crate::chat::pane::WindowKind::Branch),
            rect: Rect {
                x: 0.,
                y: 0.,
                w: 600.,
                h: 500.,
            },
            body: crate::canvas::scene::Body::Empty,
        }
    }

    /// A chat or branch is sized by its section (`canvas::drag`), a View in the Views tile by
    /// the tile: only a View that stands free has handles of its own.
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
        assert!(
            !resizable(&win(crate::derive::pinned_win(0), WinKind::File, false)),
            "pinned file"
        );
    }
}
