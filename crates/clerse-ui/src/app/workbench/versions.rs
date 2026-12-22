//! Versions of a message (M52, M20, M21, M22, M23): folding a branch onto its message's switcher,
//! pulling a version out of it, and what a press on a message or its count picks up (the drag is
//! `canvas::carrying`). The model of what is where is `derive::docked`; the calls are
//! `Model::dock_branch`, `promote_attempt` and `reply_to_note`.

use super::*;
use crate::canvas::carrying::{Pull, Pulled};
use crate::canvas::scene::{TabStatus, WinKind};
use crate::canvas::section;
use crate::chat::pane::WindowKind;
use crate::derive::pull_out;

/// Why something cannot be pulled out now.
const BUSY: &str = "pull a version out once this answer finishes";
const ONLY: &str =
    "this is the message's only version: it stays in the chat; retry or edit it first";
/// The least height a message's part on screen counts as (`home`: 24 px).
const MESSAGE_LEAST: f32 = 24.;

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

    /// What pulling the version shown on item `item` of `win` out of its switcher does: a docked
    /// branch opens as a tile, an attempt becomes a branch of its own (`branch.promote`).
    fn version_pull(&self, win: WinId, item: usize) -> Option<Pull> {
        let user = self.version_node(win, item)?;
        let l = self.live_ref()?;
        let pull = pull_out(
            &l.model.nodes,
            &l.ui.fork_heads,
            &l.docks,
            &l.ui.dock_pick,
            user,
        );
        Some(match pull {
            crate::derive::Pull::Undock { head, on } => Pull::Undock { head, on },
            crate::derive::Pull::Promote(_) if self.running_win(win) => Pull::Stays(BUSY),
            crate::derive::Pull::Promote(node) => Pull::Promote(node),
            crate::derive::Pull::OnlyVersion => Pull::Stays(ONLY),
        })
    }

    /// The pull-out button of item `item` of `win`: the version gets the next free place.
    pub(crate) fn pull_version(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let Some(pull) = self.version_pull(win, item) else {
            return;
        };
        let Some(l) = self.live_mut() else {
            return;
        };
        match pull {
            Pull::Undock { head, on } => return self.undock_version(head, on, cx),
            Pull::Promote(node) => {
                let calls = l.model.promote_attempt(node);
                l.send_all(calls);
            }
            Pull::Stays(why) => l.model.status = why.into(),
            Pull::Reply { .. } => {}
        }
        l.dirty = true;
        cx.notify();
    }

    /// Ctrl-press on message or reply `item` at `at`: a move pulls it out.
    pub(crate) fn grab_message(
        &mut self,
        win: WinId,
        item: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let body = (self.scene.windows.iter())
            .find(|w| w.id == win)
            .map(|w| &w.body);
        let Some(Body::Thread { items, .. }) = body else {
            return;
        };
        if !matches!(items.get(item), Some(Item::Assistant { .. })) {
            return self.grab_count(win, item, at, cx);
        }
        let (Some(node), Some(l)) = (self.version_node(win, item), self.live_ref()) else {
            return;
        };
        let Some(n) = l.model.nodes.iter().find(|n| n.id == node) else {
            return;
        };
        // A reply becomes a note View of its text, and is hidden (M23).
        let text = reply_text(n, &l.ui.reply_show_orig);
        self.pull(win, item, Pull::Reply { node, text }, at, cx);
    }

    /// A press on the `n/N` count of message `item` at `at`: a move pulls that version out.
    pub(crate) fn grab_count(
        &mut self,
        win: WinId,
        item: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some(what) = self.version_pull(win, item) {
            self.pull(win, item, what, at, cx);
        }
    }

    fn pull(
        &mut self,
        win: WinId,
        item: usize,
        what: Pull,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let from = self.message_rect(win, item, cx);
        let (Some(from), Some(node), Some(l)) =
            (from, self.version_node(win, item), self.live_ref())
        else {
            return;
        };
        let head = win as clerse_protocol::NodeId;
        let own =
            (l.sections.iter()).find(|d| d.layout.root == head || d.open.branches.contains(&head));
        let chat = own.map_or_else(|| l.model.root_of(node), |d| Some(d.layout.root));
        let Some(chat) = chat else {
            return;
        };
        let size = match (&what, own) {
            (Pull::Reply { .. }, _) => crate::viewer::place::LOOSE_MIN,
            // As wide as the chat and as high as its section (`chatMini`).
            (_, Some(d)) => {
                let s = section::solve(&d.layout, &d.open);
                let bottom = s.all().map(|(_, r)| r.y + r.h).fold(0., f32::max);
                (s.chat.w, bottom - s.chat.y)
            }
            (_, None) => match self.scene.windows.iter().find(|w| w.id == win) {
                Some(w) => (w.rect.w, w.rect.h),
                None => return,
            },
        };
        let pulled = Pulled { win, item, what };
        self.carry_pulled(pulled, chat, at, size, from, cx);
    }

    /// The part of message `item` of `win` that is on screen (canvas px).
    fn message_rect(&self, win: WinId, item: usize, cx: &Context<Self>) -> Option<Rect> {
        let b = self.windows.get(&win)?.read(cx).message_bounds(item)?;
        let cam = self.drawn_camera();
        let (x, y) = cam.world(b.origin);
        Some(Rect {
            x,
            y,
            w: f32::from(b.size.width) / cam.zoom,
            h: (f32::from(b.size.height) / cam.zoom).max(MESSAGE_LEAST),
        })
    }

    /// The window `p` becomes, `size` big, as its miniature shows it.
    pub(crate) fn pulled_window(&self, p: &Pulled, size: (f32, f32)) -> Option<ThreadWindow> {
        let own = self.scene.windows.iter().find(|w| w.id == p.win)?;
        let Body::Thread { items, composer } = &own.body else {
            return None;
        };
        let rect = Rect {
            x: 0.,
            y: 0.,
            w: size.0,
            h: size.1,
        };
        let plain = Win {
            rect,
            section: None,
            scroll_end: false,
            picked: false,
            about: None,
            agents: None,
            ..own.clone()
        };
        let win = match &p.what {
            Pull::Reply { text, .. } => Win {
                kind: WinKind::Note,
                title: crate::viewer::note_title(text),
                pane: None,
                mode: None,
                branch: None,
                status: TabStatus::None,
                turn_time: None,
                body: Body::Note { text: text.clone() },
                ..plain
            },
            _ => Win {
                pane: Some(WindowKind::Branch),
                body: Body::Thread {
                    items: items[p.item.min(items.len())..].to_vec(),
                    composer: composer.clone(),
                },
                ..plain
            },
        };
        // Its own anchors and a deaf handler: nothing points at it, nothing in it is clicked.
        Some(ThreadWindow::new(
            win,
            Default::default(),
            Rc::new(|_, _, _| {}),
        ))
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
