use super::*;
use crate::canvas::carrying::{Pull, Pulled};
use crate::canvas::scene::{TabStatus, WinKind};
use crate::canvas::section;
use crate::chat::pane::WindowKind;
use crate::derive::{branch_name, can_dock, pull_out, title_of};

const SHOWN_LEAST: f32 = 24.;

fn cut_to(r: Rect, view: Rect) -> Rect {
    let least = SHOWN_LEAST.min(view.h);
    let end = view.y + view.h;
    let y = r.y.min(end - least).max(view.y);
    let h = ((r.y + r.h).min(end) - y).max(least);
    Rect { y, h, ..r }
}

impl Workbench {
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
        let name = n.map_or_default(branch_name);
        if n.is_some_and(clerse_protocol::Node::is_chat) {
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
            l.ui.dock_pick.retain(|_, h| *h != head);
            let calls = l.model.dock_branch(head, true, &name);
            l.send_all(calls);
        }
        l.dirty = true;
        cx.notify();
        true
    }

    fn version_pull(&self, win: WinId, item: usize, k: usize) -> Option<Pull> {
        let l = self.live_ref()?;
        let on = l.counters_of.get(&(win, item)).and_then(|c| c.get(k));
        let head = on.and_then(|&on| pull_out(&l.docks, &l.ui.dock_pick, on))?;
        let shown = l.ui.dock_pick.values().any(|&h| h == head);
        if shown && self.running_reply(win).is_some() {
            return Some(Pull::Stays(crate::derive::FLIP_REFUSED));
        }
        Some(Pull::Undock { head })
    }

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
        let text = reply_text(n, &l.ui.reply_show_orig);
        self.pull(win, item, Pull::Reply { node, text }, at, cx);
    }

    pub(crate) fn grab_figure(
        &mut self,
        win: WinId,
        item: usize,
        grab: crate::figures::FigureGrab,
        cx: &mut Context<Self>,
    ) {
        let node = self
            .live_ref()
            .and_then(|l| l.node_of_item.get(&(win, item)).copied());
        let Some(node) = node else {
            return;
        };
        if !grab.ended {
            if let Some(l) = self.live_mut() {
                l.model.status = "once this drawing is finished".into();
            }
            cx.notify();
            return;
        }
        if self.figure_is_asked_for(node, &grab.block) {
            return;
        }
        let Some(from) = self.shown_part(win, item, grab.bounds, cx) else {
            return;
        };
        let whole = self.drawn_camera().world_rect(grab.bounds);
        let source = self.live_ref().map_or(String::new(), |l| {
            (l.model.figure_text(node, &grab.block, &grab.source)).to_string()
        });
        let size = crate::figures::card_size((whole.w, whole.h));
        let what = Pull::Figure {
            node,
            block: grab.block,
            source,
        };
        self.pull_from(win, item, what, grab.at, (from, Some(size)), cx);
    }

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
        if let Some(from) = self.message_rect(win, item, cx) {
            self.pull_from(win, item, what, at, (from, None), cx);
        }
    }

    fn pull_from(
        &mut self,
        win: WinId,
        item: usize,
        what: Pull,
        at: Point<Pixels>,
        (from, size): (Rect, Option<(f32, f32)>),
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_ref() else {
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
            _ if size.is_some() => size.unwrap_or_default(),
            (Pull::Reply { .. }, _) => crate::viewer::place::LOOSE_MIN,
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

    pub(super) fn message_rect(&self, win: WinId, item: usize, cx: &Context<Self>) -> Option<Rect> {
        let row = *self.rows_of(win).get(item)?;
        let b = self.windows.get(&win)?.read(cx).message_bounds(row)?;
        self.shown_part(win, item, b, cx)
    }

    fn shown_part(
        &self,
        win: WinId,
        item: usize,
        b: gpui::Bounds<Pixels>,
        cx: &Context<Self>,
    ) -> Option<Rect> {
        let cam = self.drawn_camera();
        let row = *self.rows_of(win).get(item)?;
        let list = self.windows.get(&win)?.read(cx).in_sight(row);
        Some(cut_to(cam.world_rect(b), cam.world_rect(list)))
    }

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
        let card = |kind, title, body| Win {
            kind,
            title,
            pane: None,
            mode: None,
            branch: None,
            status: TabStatus::None,
            turn_time: None,
            own: true,
            body,
            ..plain.clone()
        };
        let win = match &p.what {
            Pull::Reply { text, .. } => card(
                WinKind::Note,
                crate::viewer::note_title(text),
                Body::Note { text: text.clone() },
            ),
            Pull::Figure { source, .. } => card(
                WinKind::Figure,
                crate::figures::title(source),
                Body::Figure {
                    source: source.clone(),
                    takes_btw: false,
                },
            ),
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
        let mut mini = ThreadWindow::new(win, Rc::new(|_, _, _| {}));
        mini.tile = mini.win.pane.is_some();
        mini.selected = mini.tile;
        match &p.what {
            Pull::Branch { text, .. } => {
                mini.draft = Some(text.trim().to_string().into());
                mini.branch_from = Some(crate::derive::BRANCH_POINT_TIP.into());
            }
            Pull::Undock { head } => {
                let nodes = self.live_ref().map_or(&[][..], |l| &l.model.nodes);
                let node = nodes.iter().find(|n| n.id == *head);
                mini.named = node.and_then(crate::derive::tab_name).is_some();
            }
            Pull::Reply { .. } | Pull::Figure { .. } | Pull::Stays(_) => {}
        }
        mini.pictures = Some(self.pictures.clone());
        mini.draws_figures = self.draws_figures();
        mini.talk.how = self.agent_talk();
        mini.talk.line = self.live_ref().map_or(p.win, |l| l.line_in(p.win));
        mini.talk.in_the_middle = self.in_the_middle(p.win);
        mini.talk.kept = self.kept_talk.clone();
        Some(mini)
    }

    pub(crate) fn draws_figures(&self) -> bool {
        (self.live_ref()).is_none_or(|l| l.model.figures.unwrap_or(true))
    }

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

pub(super) fn reply_text(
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
    fn what_is_shown_of_a_message_stays_in_the_view_and_is_never_a_line() {
        let cut = |(y, h): (f32, f32), (view_y, view_h): (f32, f32)| {
            let rect = |y, h| Rect {
                x: 7.,
                y,
                w: 50.,
                h,
            };
            let r = cut_to(rect(y, h), rect(view_y, view_h));
            assert_eq!((r.x, r.w), (7., 50.));
            (r.y, r.h)
        };
        let view = (100., 400.);
        for (message, shown) in [
            ((150., 60.), (150., 60.)),
            ((150., 10.), (150., 24.)),
            ((40., 200.), (100., 140.)),
            ((450., 200.), (450., 50.)),
            ((0., 900.), (100., 400.)),
            ((40., 65.), (100., 24.)),
            ((495., 65.), (476., 24.)),
            ((20., 60.), (100., 24.)),
            ((600., 60.), (476., 24.)),
        ] {
            assert_eq!(cut(message, view), shown, "{message:?}");
        }
        assert_eq!(cut((0., 900.), (100., 9.)), (100., 9.));
    }
}
