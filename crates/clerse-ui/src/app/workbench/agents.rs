//! A chat's subagent strip (artifact `agToggle`, `agShow`, `agQuiet`): its clicks, the camera
//! glide that keeps the opened panel in view, and closing the tabs when a chat goes full screen
//! or comes back. Read only: the model keeps what was done with the strip; nothing is sent (the
//! one `subagent.list` read is asked for in `refresh`).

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
            match hint {
                Some(h) => self.agents_show(rect, h, window),
                None => self.agents_hide(),
            }
        }
        cx.notify();
    }

    /// The panel of height `h` just opened over the window at `rect`: glide the camera down by
    /// what leaves the view (and remember how far, to go back).
    fn agents_show(&mut self, rect: Rect, h: f32, window: &Window) {
        let cam = self.target_camera();
        let (w, vh) = size_f(window.viewport_size());
        let canvas = chrome::canvas_rect(w, vh);
        let top = cam.pan.y + (rect.y - STRIP_H - h) * cam.zoom;
        let d = canvas.y + PANEL_TOP - top;
        if d > 0. {
            self.agents_pan += d;
            self.agents_glide(d);
        }
    }

    /// The panel closed: the camera goes back by what opening moved it.
    fn agents_hide(&mut self) {
        let back = std::mem::take(&mut self.agents_pan);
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
    /// is full screen's to move then, so what the panel moved it by is forgotten.
    pub(crate) fn settle_agents(&mut self, cx: &mut Context<Self>) {
        let now = self.expanded_win();
        if std::mem::replace(&mut self.agents_expanded, now) == now {
            return;
        }
        self.agents_pan = 0.;
        if let Some(l) = self.live_mut() {
            l.model.agents_quiet();
            l.dirty = true;
            cx.notify();
        }
    }
}
