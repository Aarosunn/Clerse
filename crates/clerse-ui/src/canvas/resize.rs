//! Resizing a chat, branch or View by its handles (C6, C7; artifact `.rs-r` / `.rs-b` /
//! `.rs-c`, chat index.html 2292-2297, branch 3010-3017, View 3690-3694): the right edge
//! changes the width, the bottom edge the height, the corner both, by the pointer's move over
//! the zoom. While the button is held the new size is a session override (`UiState::win_size`);
//! the release saves it once as the window's placement (`canvas.set` w / h). The press, the held
//! move and the release reach it through `canvas::drag::Hold`, the pointer path a head drag
//! shares. A double-click on a handle puts the default size back where the window stands
//! ([`reset`]), saved the same way.
//! Not undoable: the artifact has no undo for a resize. Impls on the workbench, plus the pure
//! size arithmetic.

use std::collections::HashMap;

use clerse_theme::components::{HandleSpec, HitZone};
use gpui::{Context, Pixels, Point};

use crate::app::workbench::{Source, Workbench};
use crate::canvas::drag::Hold;
use crate::canvas::layout::{CHAT_MIN_H, CHAT_MIN_W};
use crate::canvas::placement;
use crate::canvas::scene::{Rect, Win, WinId, WinKind};
use crate::chat::live::Live;

/// A branch's smallest size (artifact `Math.max(320, …)` / `Math.max(240, …)`, index.html 3013).
/// A chat's is `place()`'s 390 x 250 (index.html 2268), the layout's `CHAT_MIN_W` / `CHAT_MIN_H`.
pub const BRANCH_MIN_W: f32 = 320.;
pub const BRANCH_MIN_H: f32 = 240.;
/// A View's smallest size (artifact `Math.max(300, …)` / `Math.max(220, …)`, index.html 3690).
pub const VIEW_MIN_W: f32 = 300.;
pub const VIEW_MIN_H: f32 = 220.;

/// What a resizable window is: each has its own minimum and default size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sizable {
    Chat,
    Branch,
    View,
}

impl Sizable {
    /// The smallest size a handle drag leaves it.
    pub const fn min(self) -> (f32, f32) {
        match self {
            Sizable::Chat => (CHAT_MIN_W, CHAT_MIN_H),
            Sizable::Branch => (BRANCH_MIN_W, BRANCH_MIN_H),
            Sizable::View => (VIEW_MIN_W, VIEW_MIN_H),
        }
    }

    /// The status line after a double-click put the default size back (artifact `say`; a
    /// branch says nothing, index.html 3016).
    pub const fn reset_note(self) -> Option<&'static str> {
        match self {
            Sizable::Chat => Some("back to a new chat's size (it stays where it is)"),
            Sizable::Branch => None,
            Sizable::View => Some("View back to a new View's size"),
        }
    }
}

/// The rect a double-click on a handle of window `kind` at `rect` puts back: the same top-left
/// (it stays where it is) at the default size. A chat or branch takes a new chat's size for the
/// canvas as it is now, `new_chat` (artifact `homeSize()`); a View takes size 0, which a
/// placement reads as "the derived size": a new View's (artifact `vwSize()`, `v.sized = false`).
pub fn reset(kind: Sizable, rect: Rect, new_chat: (f32, f32)) -> Rect {
    let (w, h) = match kind {
        Sizable::Chat | Sizable::Branch => new_chat,
        Sizable::View => (0., 0.),
    };
    Rect { w, h, ..rect }
}

/// A resize in progress: which window, by which handle, the pointer where it was pressed, and
/// the window's size then (canvas px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    pub id: WinId,
    pub zone: HitZone,
    pub from: Point<Pixels>,
    pub start: (f32, f32),
    /// The smallest size this window may take (a chat's or a branch's).
    pub min: (f32, f32),
    /// A chat in full screen: the drag resizes its full-screen rect, and a drag that changed it
    /// ends full screen there, the size becoming its own (artifact index.html 2292).
    pub expanded: bool,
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

/// Whether window `w` shows resize handles: an open chat or branch window that is a real
/// thread (not the empty project's "New chat", which has no node to save a size for), or an
/// open View. A folded (parked, minimised) window has no edges (artifact `.vmin .rs` hidden);
/// a pinned file is not saved, so it has none either. A chat in full screen keeps its handles:
/// a drag ends full screen (`Resize::expanded`).
pub fn resizable(w: &Win) -> bool {
    let thread = w.kind == WinKind::Thread && w.id != crate::derive::EMPTY_WIN;
    let view = crate::viewer::view_of_win(w.id).is_some();
    (thread || view) && !w.folded
}

/// Where window `w`'s handles sit: a View's hang off the whole View (`HandleSpec::VIEW`), a
/// chat's or branch's off its body below the head (`HandleSpec::CHAT`; `true`: below the head).
pub fn handle_spec(w: &Win) -> (&'static HandleSpec, bool) {
    if crate::viewer::view_of_win(w.id).is_some() {
        (&HandleSpec::VIEW, false)
    } else {
        (&HandleSpec::CHAT, true)
    }
}

/// Whether an unplaced window of `kind` drawn at `rect` is already at its default size (a View
/// without a placement is always at its derived size).
fn at_default(kind: Sizable, rect: Rect, new_chat: (f32, f32)) -> bool {
    match kind {
        Sizable::Chat | Sizable::Branch => (rect.w, rect.h) == new_chat,
        Sizable::View => true,
    }
}

/// Save window `id` at `rect` as its placement (`canvas.set`, no undo step); nothing is sent
/// when it is already saved so.
fn save_rect(l: &mut Live, windows: &[Win], id: WinId, rect: Rect) {
    let rects = HashMap::from([(id, rect)]);
    let saved = l.model.layout.clone().unwrap_or_default();
    let nodes = &l.model.nodes;
    let is_root = |w: WinId| {
        nodes
            .iter()
            .any(|n| n.id as WinId == w && n.parent_id.is_none())
    };
    let layout = placement::place(&saved, windows, &rects, is_root);
    if layout.windows != saved.windows {
        let calls = l.model.set_layout(layout, None);
        l.send_all(calls);
    }
}

impl Workbench {
    /// Window `id` when it can resize now (live mode, [`resizable`]): what it is and its drawn rect.
    fn sizable(&self, id: WinId) -> Option<(Sizable, Rect)> {
        let w = self.scene.windows.iter().find(|w| w.id == id)?;
        if !resizable(w) {
            return None;
        }
        let l = self.live_ref()?;
        let kind = if crate::viewer::view_of_win(id).is_some() {
            Sizable::View
        } else if l
            .model
            .nodes
            .iter()
            .any(|n| n.id as WinId == id && n.parent_id.is_none())
        {
            Sizable::Chat
        } else {
            Sizable::Branch
        };
        Some((kind, w.rect))
    }

    /// A press on handle `zone` (an edge or the corner) of window `id`: the resize starts from
    /// its drawn size (its full-screen one while expanded).
    pub(crate) fn start_resize(&mut self, id: WinId, zone: HitZone, at: Point<Pixels>) {
        let Some((kind, rect)) = self.sizable(id) else {
            return;
        };
        let expanded = self.expanded.filter(|e| e.win == id);
        let rect = expanded.map_or(rect, |e| e.rect);
        self.win_hold = Some(Hold::Resize(Resize {
            id,
            zone,
            from: at,
            start: (rect.w, rect.h),
            min: kind.min(),
            expanded: expanded.is_some(),
        }));
    }

    /// A double-click on a handle of window `id`: the default size where it stands, saved once
    /// (artifact index.html 2297, 3016, 3694). It snaps: Rust has no window glide yet. Refused
    /// in full screen (artifact 2297).
    pub(crate) fn reset_size(&mut self, id: WinId, cx: &mut Context<Self>) {
        self.win_hold = None;
        if self.expanded_win() == Some(id) {
            return;
        }
        let Some((kind, rect)) = self.sizable(id) else {
            return;
        };
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let new_chat = l.ui.new_chat_size();
        let placed = l
            .model
            .layout
            .as_ref()
            .and_then(|lay| placement::find(lay, id))
            .is_some();
        l.ui.win_size.remove(&id);
        if placed || !at_default(kind, rect, new_chat) {
            let to = reset(kind, rect, new_chat);
            save_rect(l, &self.scene.windows, id, to);
        }
        if let Some(note) = kind.reset_note() {
            l.model.status = note.into();
        }
        l.dirty = true;
        cx.notify();
    }

    /// The held handle of resize `r` moved to `to`: the window takes its new size now (a
    /// session override).
    pub(crate) fn resize_window(&mut self, r: Resize, to: Point<Pixels>, cx: &mut Context<Self>) {
        let d = to - r.from;
        let size = resized(
            r.start,
            (f32::from(d.x), f32::from(d.y)),
            self.camera.zoom,
            r.zone,
            r.min,
        );
        if r.expanded {
            if let Some(e) = self.expanded.as_mut().filter(|e| e.win == r.id) {
                (e.rect.w, e.rect.h) = size;
                self.sync(cx);
            }
            return;
        }
        if let Some(l) = self.live_mut() {
            l.ui.win_size.insert(r.id, size);
            l.dirty = true;
            cx.notify();
        }
    }

    /// The button came up on resize `r`: if it changed the size, that is saved once as the
    /// window's placement (where it is drawn, at its new size); the override goes. A chat in
    /// full screen leaves it there instead, keeping its full-screen spot at the new size.
    pub(crate) fn end_resize(&mut self, r: Resize) {
        if r.expanded {
            return self.end_expanded_resize(r);
        }
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some((w, h)) = l.ui.win_size.remove(&r.id) else {
            return; // a press without a move
        };
        l.dirty = true;
        let Some(at) = self.scene.windows.iter().find(|w| w.id == r.id) else {
            return;
        };
        let rect = Rect { w, h, ..at.rect };
        save_rect(l, &self.scene.windows, r.id, rect);
    }

    /// The release of a drag on a handle of a chat in full screen: a drag that changed its
    /// size ends full screen with the camera where it is, and the full-screen rect at its new
    /// size becomes the chat's own (saved once, like any resize). A press without a move
    /// leaves it expanded. The camera's follow takes that rect as already shown, so it does not
    /// chase the chat's jump from its old rect to it.
    fn end_expanded_resize(&mut self, r: Resize) {
        let Some(e) = self.expanded.filter(|e| e.win == r.id) else {
            return;
        };
        if (e.rect.w, e.rect.h) == r.start {
            return;
        }
        self.end_expand();
        if let Source::Live(l) = &mut self.source {
            save_rect(l, &self.scene.windows, r.id, e.rect);
            let at = (self.scene.windows.iter().find(|w| w.id == r.id))
                .map_or(e.rect, |w| w.footprint_at(e.rect));
            let t = crate::app::workbench::follow_target(l, r.id, at);
            l.follow.track(t);
        }
    }

    /// An abandoned drag on a chat in full screen: its full-screen rect takes its size back (the
    /// next sync draws it so).
    pub(crate) fn cancel_expanded_resize(&mut self, r: Resize) {
        if let Some(e) = self
            .expanded
            .as_mut()
            .filter(|e| e.win == r.id && r.expanded)
        {
            (e.rect.w, e.rect.h) = r.start;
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
