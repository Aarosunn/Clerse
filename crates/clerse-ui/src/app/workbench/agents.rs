//! A chat's subagent strip (artifact `agToggle`, `agShow`, `agQuiet`): its clicks, the camera
//! glide that keeps the opened panel in view, and closing the tabs when a chat goes full screen
//! or comes back. Read only: the model keeps what was done with the strip; nothing is sent (the
//! one `agent.list` read is asked for in `refresh`).

use super::*;
use crate::app::chrome;
use crate::canvas::camera::Ease;
use crate::canvas::paint::size_f;
use crate::chat::agents::{AgentHit, STRIP_H};

/// How far below the canvas top an opened panel's top may reach before the camera glides down
/// (artifact `agShow`: `play.top + 70`).
const PANEL_TOP: f32 = 70.;
/// The glide's length (artifact `agGlide`, 260 ms).
const GLIDE_MS: u64 = 260;

/// A camera as pan x, pan y, zoom.
type Cam = (f32, f32, f32);

fn cam_of(c: crate::canvas::paint::Camera) -> Cam {
    (c.pan.x, c.pan.y, c.zoom)
}

/// How far (screen px, down) opening each window's subagent panel moved the camera, with the
/// camera those moves left. A pan only holds while the camera is still there: anything else that
/// moved it (Tidy, a zoom reset, a pan or zoom by hand, following another chat, another
/// workspace) makes the way back meaningless, so the pan is forgotten, never taken back from the
/// new place. Pure.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct AgentsPans {
    /// Window, how far its panel moved the camera.
    pans: Vec<(WinId, f32)>,
    /// The camera the pans left; `None` while there are none.
    at: Option<Cam>,
}

impl AgentsPans {
    /// Forget every pan if the camera is no longer where they left it.
    fn check(&mut self, now: Cam) {
        if self.at != Some(now) {
            *self = AgentsPans::default();
        }
    }

    /// Window `win`'s panel moved the camera from `now` down by `d`, to `to`.
    pub(crate) fn opened(&mut self, win: WinId, d: f32, now: Cam, to: Cam) {
        self.check(now);
        match self.pans.iter_mut().find(|(w, _)| *w == win) {
            Some((_, p)) => *p += d,
            None => self.pans.push((win, d)),
        }
        self.at = Some(to);
    }

    /// Window `win`'s panel closed with the camera at `now`: how far to glide back up (0: its
    /// pan is forgotten, or it had none). Other windows' pans stay, at the camera after it.
    pub(crate) fn closed(&mut self, win: WinId, now: Cam) -> f32 {
        self.check(now);
        let Some(i) = self.pans.iter().position(|(w, _)| *w == win) else {
            return 0.;
        };
        let (_, d) = self.pans.remove(i);
        self.at = (!self.pans.is_empty()).then_some((now.0, now.1 - d, now.2));
        d
    }

    /// Every pan that still holds at camera `now`, summed and forgotten (full screen takes the
    /// camera back to before the panels opened).
    pub(crate) fn take_all(&mut self, now: Cam) -> f32 {
        self.check(now);
        std::mem::take(self).pans.iter().map(|(_, d)| d).sum()
    }

    /// A pan holds at camera `now` (the camera is not the one to save).
    pub(crate) fn holding(&mut self, now: Cam) -> bool {
        self.check(now);
        !self.pans.is_empty()
    }

    pub(crate) fn forget(&mut self) {
        *self = AgentsPans::default();
    }
}

impl Workbench {
    /// A click on window `win`'s strip. Opening the tabs grows a panel up past the window: if that
    /// leaves the view, the camera glides down by the overshoot, and back when the tabs close.
    /// Fixture scenes have no model, so nothing changes there.
    pub(crate) fn agents_hit(
        &mut self,
        win: WinId,
        hit: AgentHit,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let rect = (self.scene.windows.iter())
            .find(|w| w.id == win)
            .map(|w| w.rect);
        let down = self.expanded.is_some();
        let Some(l) = self.live_mut() else {
            return;
        };
        l.model.agents_hit(win as NodeId, hit);
        l.dirty = true;
        let hint = l
            .model
            .agents_strip(win as NodeId, unix_ms())
            .and_then(|a| a.panel)
            .map(|p| p.height_hint());
        if let (AgentHit::Bar, Some(rect), false) = (hit, rect, down) {
            let (w, vh) = size_f(window.viewport_size());
            match hint {
                Some(h) => self.agents_show(win, rect, h, chrome::canvas_rect(w, vh)),
                None => self.agents_hide(win),
            }
        }
        cx.notify();
    }

    /// Esc in normal mode (artifact `docOn("keydown")`): the open directory of the selected
    /// window's chat closes, and the camera goes back by what opening it moved it. `false`: nothing was open
    /// there (no agents, not open, folded, or not normal mode), so the key is not this one's. The
    /// caller has already ruled out a focused field.
    pub(crate) fn agents_escape(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(win) = (self.scene.windows.iter())
            .find(|w| Some(w.id) == self.scene.selected)
            .filter(|w| !w.folded)
            .map(|w| w.id)
        else {
            return false;
        };
        let down = self.expanded.is_some();
        let Some(l) = self.live_mut() else {
            return false;
        };
        if l.model.mode != Mode::Normal {
            return false;
        }
        // The directory is the chat's (its root window's), whichever of its windows is selected.
        let Some(root) = l.model.agents_close(win as NodeId) else {
            return false;
        };
        l.dirty = true;
        if !down {
            self.agents_hide(root as WinId);
        }
        cx.notify();
        true
    }

    /// `--fixture canvas-agents`: the selected chat's panel is open from the start, so the camera
    /// glides on the first canvas frame as a click would have made it.
    pub fn show_agents(&mut self) {
        self.agents_on_open = true;
    }

    /// The first canvas frame of `--fixture canvas-agents`, on canvas `c`.
    pub(crate) fn agents_opened(&mut self, c: Rect) {
        // In full screen the panel drops over the chat: the camera stays.
        if !std::mem::take(&mut self.agents_on_open) || self.expanded.is_some() {
            return;
        }
        let open = (self.scene.windows.iter())
            .find(|w| Some(w.id) == self.scene.selected)
            .and_then(|w| {
                let h = w.agents.as_ref()?.panel.as_ref()?.height_hint();
                Some((w.id, w.rect, h))
            });
        if let Some((win, rect, h)) = open {
            self.agents_show(win, rect, h, c);
        }
    }

    /// Window `win`'s panel of height `h` just opened over its `rect` on canvas `canvas`: glide
    /// the camera down by what leaves the view (and remember how far, to go back).
    fn agents_show(&mut self, win: WinId, rect: Rect, h: f32, canvas: Rect) {
        let cam = self.target_camera();
        let top = cam.pan.y + (rect.y - STRIP_H - h) * cam.zoom;
        let d = canvas.y + PANEL_TOP - top;
        if d > 0. {
            self.agents_glide(d);
            let to = cam_of(self.target_camera());
            self.agents_pans.opened(win, d, cam_of(cam), to);
        }
    }

    /// How far the open panels moved the camera, if it is still where they left it; forgotten:
    /// the caller undoes it.
    pub(crate) fn take_agents_pan(&mut self) -> f32 {
        let now = cam_of(self.target_camera());
        self.agents_pans.take_all(now)
    }

    /// Window `win`'s panel closed: the camera goes back by what opening it moved it, if nothing
    /// else has moved the camera since.
    pub(crate) fn agents_hide(&mut self, win: WinId) {
        let now = cam_of(self.target_camera());
        let back = self.agents_pans.closed(win, now);
        if back != 0. {
            self.agents_glide(-back);
        }
    }

    fn agents_glide(&mut self, dy: f32) {
        let to = self.target_camera();
        self.camera_auto = false;
        self.glide_eased((to.pan.x, to.pan.y + dy), to.zoom, GLIDE_MS, Ease::Cubic);
    }

    /// Every sync: a chat went full screen, or came back (or another took its place): every
    /// strip's tabs close, as the artifact's `C.agQuiet` does, and the strips stay. The camera
    /// is full screen's to move then: `expand` has already undone what the panel moved it by,
    /// and nothing is left to remember.
    pub(crate) fn settle_agents(&mut self, cx: &mut Context<Self>) {
        let now = self.expanded_win();
        if std::mem::replace(&mut self.agents_expanded, now) == now {
            return;
        }
        self.agents_pans.forget();
        if let Some(l) = self.live_mut() {
            l.model.agents_quiet();
            l.dirty = true;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Cam = (0., 0., 1.);

    fn down(c: Cam, d: f32) -> Cam {
        (c.0, c.1 + d, c.2)
    }

    #[test]
    fn a_closed_panel_takes_back_its_own_pan_only() {
        let mut p = AgentsPans::default();
        p.opened(1, 30., A, down(A, 30.));
        p.opened(2, 20., down(A, 30.), down(A, 50.));
        assert_eq!(p.closed(1, down(A, 50.)), 30., "one panel, its own pan");
        assert_eq!(
            p.closed(2, down(A, 20.)),
            20.,
            "the other still holds after it"
        );
        assert!(!p.holding(A));
    }

    /// F1b (Fable review): Tidy, a zoom reset, a manual pan or zoom, following another chat or
    /// switching workspace move the camera: the pan is forgotten, nothing glides back from there.
    #[test]
    fn a_camera_moved_by_anything_else_forgets_the_pan() {
        let mut p = AgentsPans::default();
        p.opened(1, 30., A, down(A, 30.));
        assert!(
            p.holding(down(A, 30.)),
            "the camera to keep is not this one"
        );
        let elsewhere = (400., -80., 0.9);
        assert_eq!(p.closed(1, elsewhere), 0.);
        assert!(
            !p.holding(elsewhere),
            "nothing left: the camera may be saved"
        );
        p.opened(1, 30., A, down(A, 30.));
        assert_eq!(
            p.take_all(elsewhere),
            0.,
            "full screen takes back nothing either"
        );
        p.opened(1, 30., A, down(A, 30.));
        assert_eq!(p.take_all(down(A, 30.)), 30.);
    }
}
