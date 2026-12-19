//! Versions of a message (M52, M20, M21, M22, M23): folding a branch onto its message's switcher,
//! pulling a version out of it, and the pointer drags that do it. The model of what is where is
//! `derive::docked`; the calls are `Model::dock_branch`, `promote_attempt` and `reply_to_note`.

use super::*;
use crate::derive::{Pull, pull_out};
use clerse_theme::components::version_ghost;

/// What is being pulled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pulled {
    /// A version by the `n/N` count.
    Version,
    /// Your message, with ctrl: the version it is.
    Message,
    /// A reply, with ctrl: a note View of it.
    Reply,
}

/// Screen px the pointer must move before the blob shows and a release counts.
const FAR: f32 = 6.;

/// A drag in progress.
#[derive(Debug, Clone)]
pub(crate) struct VersionDrag {
    win: WinId,
    item: usize,
    what: Pulled,
    start: Point<Pixels>,
    at: Point<Pixels>,
    far: bool,
    /// Over the window it came from: the blob is dimmed and a release cancels.
    home: bool,
    text: String,
}

/// What a release does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Release {
    /// The pointer never went far: it was a press, not a drag.
    Press,
    /// Released over the window it came from.
    Home,
    /// Released elsewhere: pull it out.
    Out,
}

pub(crate) fn release(far: bool, home: bool) -> Release {
    match (far, home) {
        (false, _) => Release::Press,
        (true, true) => Release::Home,
        (true, false) => Release::Out,
    }
}

pub(crate) fn travelled(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let d = to - from;
    f32::from(d.x).hypot(f32::from(d.y)) > FAR
}

impl Workbench {
    /// The window's turn runs (a version cannot be pulled out of an answer in progress).
    fn running_win(&self, win: WinId) -> bool {
        (self.scene.windows.iter())
            .find(|w| w.id == win)
            .is_some_and(|w| w.turn_time.is_some())
    }

    /// The node a pill or a message of item `item` stands for.
    fn version_node(&self, win: WinId, item: usize) -> Option<clerse_protocol::NodeId> {
        let l = self.live_ref()?;
        (l.attempt_node
            .get(&(win, item))
            .or(l.node_of_item.get(&(win, item))))
        .copied()
    }

    /// Fold branch window `win` (its `-`, or `p`): in a section it docks onto its message's
    /// switcher instead of parking (M52). False when `win` is not a tiled branch.
    pub(crate) fn fold_branch(&mut self, win: WinId, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.live_mut() else {
            return false;
        };
        let head = win as clerse_protocol::NodeId;
        if !l.sections.iter().any(|s| s.open.branches.contains(&head)) {
            return false;
        }
        let calls = l.model.dock_branch(head, true);
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
        true
    }

    /// The branch icon of a docked version (or its counter pulled out): open it as a tile.
    pub(crate) fn undock_version(
        &mut self,
        head: clerse_protocol::NodeId,
        on: clerse_protocol::NodeId,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_mut() else {
            return;
        };
        l.ui.dock_pick.remove(&on);
        let calls = l.model.dock_branch(head, false);
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// Pull the version shown on item `item` of `win` out of its switcher: a docked branch opens
    /// as a tile, an attempt becomes a branch of its own (`branch.promote`).
    pub(crate) fn pull_version(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let running = self.running_win(win);
        let Some(user) = self.version_node(win, item) else {
            return;
        };
        let Some(l) = self.live_mut() else {
            return;
        };
        let pull = pull_out(
            &l.model.nodes,
            &l.ui.fork_heads,
            &l.docks,
            &l.ui.dock_pick,
            user,
        );
        match pull {
            Pull::Undock { head, on } => return self.undock_version(head, on, cx),
            Pull::Promote(node) if !running => {
                let calls = l.model.promote_attempt(node);
                l.send_all(calls);
            }
            Pull::Promote(_) => {
                l.model.status = "pull a version out once this answer finishes".into();
            }
            Pull::OnlyVersion => {
                l.model.status = "this is the message's only version: it stays in the chat; retry or edit it first".into();
            }
        }
        l.dirty = true;
        cx.notify();
    }

    /// Ctrl-drag of reply `item`: a note View with its text, and the reply hidden (M23).
    pub(crate) fn reply_to_note(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let Some(node) = self.version_node(win, item) else {
            return;
        };
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(text) = l
            .model
            .nodes
            .iter()
            .find(|n| n.id == node)
            .map(|n| reply_text(n, &l.ui.reply_show_orig))
        else {
            return;
        };
        let calls = l.model.reply_to_note(node, &text);
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// A press that may become a drag: the count of a pill, or a ctrl-press on a message or reply.
    pub(crate) fn grab_version(
        &mut self,
        win: WinId,
        item: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let what = match self
            .scene
            .windows
            .iter()
            .find(|w| w.id == win)
            .map(|w| &w.body)
        {
            Some(Body::Thread { items, .. }) => match items.get(item) {
                Some(Item::Assistant { .. }) => Pulled::Reply,
                _ => Pulled::Message,
            },
            _ => return,
        };
        self.start_drag(win, item, at, what, cx);
    }

    pub(crate) fn grab_count(
        &mut self,
        win: WinId,
        item: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.start_drag(win, item, at, Pulled::Version, cx);
    }

    fn start_drag(
        &mut self,
        win: WinId,
        item: usize,
        at: Point<Pixels>,
        what: Pulled,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self.version_node(win, item) else {
            return;
        };
        let Some(l) = self.live_ref() else {
            return;
        };
        let text = l
            .model
            .nodes
            .iter()
            .find(|n| n.id == node)
            .map(|n| {
                if n.role == clerse_protocol::Role::Assistant {
                    reply_text(n, &l.ui.reply_show_orig)
                } else {
                    n.content.text.clone()
                }
            })
            .unwrap_or_default();
        self.ver_drag = Some(VersionDrag {
            win,
            item,
            what,
            start: at,
            at,
            far: false,
            home: true,
            text,
        });
        cx.notify();
    }

    /// The pointer moved with a drag in progress. `pressed`: a button is still down.
    pub(crate) fn version_moved(
        &mut self,
        at: Point<Pixels>,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        if !pressed {
            self.ver_drag = None;
            return cx.notify();
        }
        let home = self.over_window(self.ver_drag.as_ref().map(|d| d.win), at);
        if let Some(d) = &mut self.ver_drag {
            d.at = at;
            d.far = d.far || travelled(d.start, at);
            d.home = home;
        }
        cx.notify();
    }

    /// `at` is over window `win` (its canvas rect under the camera).
    fn over_window(&self, win: Option<WinId>, at: Point<Pixels>) -> bool {
        let cam = self.camera;
        let (x, y) = (
            (f32::from(at.x) - cam.pan.x) / cam.zoom,
            (f32::from(at.y) - cam.pan.y) / cam.zoom,
        );
        (self.scene.windows.iter())
            .find(|w| Some(w.id) == win)
            .is_some_and(|w| {
                let r = w.rect;
                r.x <= x && x < r.x + r.w && r.y <= y && y < r.y + r.h
            })
    }

    /// Esc: drop the drag. True when there was one.
    pub(crate) fn cancel_version_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.ver_drag.take().is_some();
        if was {
            cx.notify();
        }
        was
    }

    /// The left button came up.
    pub(crate) fn version_released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(d) = self.ver_drag.take() else {
            return;
        };
        let home = self.over_window(Some(d.win), at);
        let far = d.far || travelled(d.start, at);
        match release(far, home) {
            Release::Press => {}
            Release::Home => {
                if let Some(l) = self.live_mut() {
                    l.model.status = "dropped in the window it came from: nothing changed".into();
                    l.dirty = true;
                }
            }
            Release::Out => match d.what {
                Pulled::Version | Pulled::Message => self.pull_version(d.win, d.item, cx),
                Pulled::Reply => self.reply_to_note(d.win, d.item, cx),
            },
        }
        cx.notify();
    }

    /// The blob at the pointer while a drag shows.
    pub(crate) fn version_ghost(&self) -> Option<AnyElement> {
        let d = self.ver_drag.as_ref().filter(|d| d.far)?;
        Some(
            div()
                .absolute()
                .left(d.at.x + px(12.))
                .top(d.at.y + px(12.))
                .child(version_ghost(&d.text, d.what == Pulled::Reply, d.home))
                .into_any_element(),
        )
    }
}

/// What a reply shows: your display edit unless the original was asked for, else its text.
fn reply_text(
    n: &clerse_protocol::Node,
    show_orig: &std::collections::BTreeSet<clerse_protocol::NodeId>,
) -> String {
    match n.content.display_text.as_deref() {
        Some(e) if !e.is_empty() && !show_orig.contains(&n.id) => e.to_string(),
        _ => n.content.text.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_a_press_until_the_pointer_went_far_and_cancels_over_the_window() {
        assert_eq!(release(false, false), Release::Press);
        assert_eq!(release(false, true), Release::Press);
        assert_eq!(release(true, true), Release::Home);
        assert_eq!(release(true, false), Release::Out);
    }

    #[test]
    fn the_pointer_is_far_after_more_than_six_pixels() {
        assert!(!travelled(point(px(0.), px(0.)), point(px(4.), px(4.))));
        assert!(travelled(point(px(0.), px(0.)), point(px(5.), px(5.))));
    }
}
