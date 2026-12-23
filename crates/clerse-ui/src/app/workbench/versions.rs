//! Versions of a message (M52, M20, M21, M22, M23): putting a branch behind its message's counter,
//! pulling one out of it, and what a press on a message or its count picks up (the drag is
//! `canvas::carrying`). The model of what is where is `derive::docked`; the calls are
//! `Model::dock_branch` and `reply_to_note`.

use super::*;
use crate::canvas::carrying::{Pull, Pulled};
use crate::canvas::scene::{TabStatus, WinKind};
use crate::canvas::section;
use crate::chat::pane::WindowKind;
use crate::derive::{branch_name, can_dock, pull_out, title_of};

/// The least height a message's part on screen counts as (`home`: 24 px).
const MESSAGE_LEAST: f32 = 24.;

impl Workbench {
    /// Minimise branch window `win` (its `-`, or `p`): in a section it goes behind the counter of the
    /// message it was made at instead of parking (M52). Not while its turn runs, nor when that
    /// message is gone. False when `win` is not a tiled branch.
    pub(crate) fn fold_branch(&mut self, win: WinId, cx: &mut Context<Self>) -> bool {
        let running = self.running_reply(win).is_some();
        let Some(l) = self.live_mut() else {
            return false;
        };
        let head = win as clerse_protocol::NodeId;
        if !l.sections.iter().any(|s| s.open.branches.contains(&head)) {
            return false;
        }
        let n = l.model.nodes.iter().find(|n| n.id == head);
        let name = n.map(branch_name).unwrap_or_default();
        if n.is_some_and(|n| n.is_chat()) {
            l.model.status = format!(
                "the message {name} forks was cleared, so there is nowhere to minimise it to"
            );
        } else if running {
            l.model.status = "minimise the branch once this answer finishes".into();
        } else if !can_dock(&l.model.nodes, head) {
            l.model.status = format!(
                "the message {name} forks was replaced, so there is nowhere to minimise it to"
            );
        } else {
            // Behind the counter: the chat's own line stays where it is.
            l.ui.dock_pick.retain(|_, h| *h != head);
            let calls = l.model.dock_branch(head, true, &name);
            l.send_all(calls);
        }
        l.dirty = true;
        cx.notify();
        true
    }

    /// What dragging counter `k` of message `item` of `win` out does: the branch it shows, or the
    /// first one, gets its window back.
    fn version_pull(&self, win: WinId, item: usize, k: usize) -> Option<Pull> {
        let l = self.live_ref()?;
        let on = l.counters_of.get(&(win, item)).and_then(|c| c.get(k));
        let head = on.and_then(|&on| pull_out(&l.docks, &l.ui.dock_pick, on))?;
        // Shown in place while it answers, it stays.
        let shown = l.ui.dock_pick.values().any(|&h| h == head);
        if shown && self.running_reply(win).is_some() {
            return Some(Pull::Stays(crate::derive::FLIP_REFUSED));
        }
        Some(Pull::Undock { head })
    }

    /// Ctrl-press on message or reply `item` at `at`: a move pulls it out, a message as a new branch
    /// and a reply as a note.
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
        let mine = !matches!(items.get(item), Some(Item::Assistant { .. }));
        let Some(l) = self.live_ref() else {
            return;
        };
        let Some(&node) = l.node_of_item.get(&(win, item)) else {
            return;
        };
        let Some(n) = l.model.nodes.iter().find(|n| n.id == node) else {
            return;
        };
        if mine {
            // Also while its window answers: a branch has a turn of its own.
            if l.model.is_sent_message(node) {
                let what = Pull::Branch {
                    message: node,
                    text: n.content.text.clone(),
                    options: self.controls.options(l.line_in(win)),
                };
                self.pull(win, item, what, at, cx);
            }
            return;
        }
        // A reply becomes a note View of its text, and is hidden (M23).
        let text = reply_text(n, &l.ui.reply_show_orig);
        self.pull(win, item, Pull::Reply { node, text }, at, cx);
    }

    /// A press on the `n/N` of counter `k` of message `item` at `at`: a move pulls a branch out.
    pub(crate) fn grab_count(
        &mut self,
        win: WinId,
        item: usize,
        k: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some(what) = self.version_pull(win, item, k) {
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
        let (Some(from), Some(l)) = (from, self.live_ref()) else {
            return;
        };
        let Some(&node) = l.node_of_item.get(&(win, item)) else {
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
                let s = section::solve(&d.layout);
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

    /// The part of message `item` of `win` that is on screen (canvas px), from where its window was
    /// last rendered: right after a press in it, which renders a window that was only moved.
    pub(super) fn message_rect(&self, win: WinId, item: usize, cx: &Context<Self>) -> Option<Rect> {
        let row = *self.rows_of(win).get(item)?;
        let b = self.windows.get(&win)?.read(cx).message_bounds(row)?;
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
            side: Default::default(),
            ..own.clone()
        };
        let branch = |title, items: Vec<_>, composer| Win {
            pane: Some(WindowKind::Branch),
            title,
            body: Body::Thread {
                items: items.into(),
                composer,
            },
            ..plain.clone()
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
            // Empty, with the message in its box.
            Pull::Branch { text, .. } => Win {
                status: TabStatus::None,
                turn_time: None,
                ..branch(title_of(text), vec![], composer.clone())
            },
            Pull::Undock { head } => {
                let n = self
                    .live_ref()?
                    .model
                    .nodes
                    .iter()
                    .find(|n| n.id == *head)?;
                let items = self.shown_there(p, *head, items);
                branch(branch_name(n), items, composer.clone())
            }
            Pull::Stays(_) => {
                let items = items[p.item.min(items.len())..].to_vec();
                branch(own.title.clone(), items, composer.clone())
            }
        };
        // Its own anchors and a deaf handler: nothing points at it, nothing in it is clicked.
        let mut mini = ThreadWindow::new(win, Default::default(), Rc::new(|_, _, _| {}));
        // As it will stand in its section: the low tab "Branch", in colour.
        mini.tile = mini.win.pane.is_some();
        mini.selected = mini.tile;
        match &p.what {
            Pull::Branch { text, .. } => {
                mini.draft = Some(text.trim().to_string().into());
                mini.branch_from = Some(crate::derive::BRANCH_POINT_TIP.into());
            }
            // Or the name the user gave it.
            Pull::Undock { head } => {
                let nodes = self.live_ref().map_or(&[][..], |l| &l.model.nodes);
                let node = nodes.iter().find(|n| n.id == *head);
                mini.named = node.and_then(crate::derive::tab_name).is_some();
            }
            Pull::Reply { .. } | Pull::Stays(_) => {}
        }
        mini.pictures = Some(self.pictures.clone());
        Some(mini)
    }

    /// The messages branch `head` shows from the message `p` is pulled out of on: those on screen
    /// (`items`), or on the chat's own line what a flip to the branch would show.
    fn shown_there(&self, p: &Pulled, head: clerse_protocol::NodeId, items: &[Item]) -> Vec<Item> {
        let from = |items: &[Item]| items[p.item.min(items.len())..].to_vec();
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        let Some(d) = l.docks.iter().find(|d| d.head == head) else {
            return vec![];
        };
        if l.ui.dock_pick.get(&d.on) == Some(&head) {
            return from(items);
        }
        // One derive for a press on the counter, none while it is dragged.
        let mut ui = l.ui.clone();
        ui.dock_pick.insert(d.on, head);
        let flipped = derive(&l.model, &ui, unix_ms()).scene;
        match flipped
            .windows
            .iter()
            .find(|w| w.id == p.win)
            .map(|w| &w.body)
        {
            Some(Body::Thread { items, .. }) => from(items),
            _ => vec![],
        }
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
