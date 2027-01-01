use clerse_protocol::{AsideId, NodeId, ViewId};
use clerse_theme::motion::FLASH_MS as WINDOW_FLASH_MS;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlashAt {
    Window(WinId),
    Tool(NodeId, usize),
    Aside(AsideId),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingFlash {
    at: FlashAt,
    hold_ms: u64,
    until_ms: f64,
    pan: bool,
}

const PENDING_FLASH_MS: f64 = 5000.;

const FLASH_MS: u64 = 1400;

impl Workbench {
    pub(crate) fn jump_to_branch_point(
        &mut self,
        win: WinId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((from, item, _)) =
            crate::derive::branch_point(&self.scene.windows, &self.scene.links, win)
        else {
            return;
        };
        if let Some(l) = self.live_mut() {
            if let Some(node) = l.node_of_item.get(&(from, item)).copied() {
                l.model.select(Some(node));
            }
            l.dirty = true;
        }
        self.scroll_to(from, item, cx);
        self.flash(from, item, window, cx);
        cx.notify();
    }

    fn flash(&mut self, win: WinId, item: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.windows.get(&win).cloned() else {
            return;
        };
        e.update(cx, |t, cx| {
            t.flash = Some(item);
            cx.notify();
        });
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(FLASH_MS))
                .await;
            e.update(cx, |t, cx| {
                if t.flash == Some(item) {
                    t.flash = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn go_to_window(&mut self, win: WinId, cx: &mut Context<Self>) {
        let side = self.scene.windows.iter().find(|w| w.id == win);
        if let Some((key, tab)) =
            side.and_then(|w| Some((w.side.key()?, w.side.head.as_ref()?.shown)))
        {
            return self.open_side(key, tab, cx);
        }
        self.unselect_views(cx);
        if let Some(l) = self.live_mut() {
            l.model.select(Some(win as clerse_protocol::NodeId));
            l.dirty = true;
        }
        self.view_goes_to(win);
        self.flash_window(FlashAt::Window(win), WINDOW_FLASH_MS, cx);
        cx.notify();
    }

    pub(crate) fn flash_window(&mut self, at: FlashAt, hold_ms: u64, cx: &mut Context<Self>) {
        self.flash_with(at, hold_ms, false, cx);
    }

    fn flash_with(&mut self, at: FlashAt, hold_ms: u64, pan: bool, cx: &mut Context<Self>) {
        self.pending_flash = Some(PendingFlash {
            at,
            hold_ms,
            until_ms: clerse_theme::components::now_ms() + PENDING_FLASH_MS,
            pan,
        });
        self.sync_window_flash(cx);
        cx.notify();
    }

    pub(crate) fn show_abroad(&mut self, v: ViewId, from: WinId, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.live_mut() else {
            return false;
        };
        let Some(chat) = crate::viewer::abroad(&l.model, &l.sections, v, from) else {
            return false;
        };
        if !l.sections.iter().any(|s| s.layout.root == chat) {
            let view = l.model.views.iter().find(|o| o.id == v);
            let name = view.map_or(String::new(), |v| v.item.title.clone());
            let chat = crate::viewer::chat_name(&l.model, chat);
            l.model.status = format!("View {name} is in the section of {chat}, which is closed");
            l.dirty = true;
            return true;
        }
        self.go_to_card(v, cx);
        true
    }

    pub(crate) fn go_to_card(&mut self, v: ViewId, cx: &mut Context<Self>) {
        let at = FlashAt::Window(crate::viewer::view_win(v));
        self.flash_with(at, FLASH_MS, true, cx);
    }

    fn pan_to_window(&mut self, win: WinId, cx: &mut Context<Self>) {
        let (Some(c), Some(w)) = (
            self.last_canvas,
            self.scene.windows.iter().find(|w| w.id == win),
        ) else {
            return;
        };
        let zoom = self.target_camera().zoom;
        let middle = |at: f32, len: f32, c: f32, room: f32| c + room / 2. - (at + len / 2.) * zoom;
        let r = self.at_rest(w.section, w.rect);
        let pan = (middle(r.x, r.w, c.x, c.w), middle(r.y, r.h, c.y, c.h));
        self.glide_camera(pan, zoom, cx);
    }

    pub(crate) fn sync_window_flash(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.pending_flash else {
            return;
        };
        let win = match (p.at, self.live_ref()) {
            (FlashAt::Window(w), _) => Some(w),
            (FlashAt::Tool(node, t), Some(l)) => {
                crate::viewer::find_tool(&l.model, node, t).map(crate::viewer::view_win)
            }
            (FlashAt::Aside(id), Some(l)) => (l.model.asides.iter())
                .find(|a| a.id == id)
                .and_then(|a| a.branch_node_id)
                .and_then(|n| l.win_of_node.get(&n).copied()),
            (_, None) => None,
        };
        let drawn = win
            .filter(|&w| self.scene.windows.iter().any(|x| x.id == w))
            .and_then(|w| self.windows.get(&w).cloned());
        if let Some(e) = drawn {
            self.pending_flash = None;
            if let Some(win) = win.filter(|_| p.pan) {
                self.pan_to_window(win, cx);
            }
            e.update(cx, |t, cx| {
                t.light(p.hold_ms);
                cx.notify();
            });
        } else if clerse_theme::components::now_ms() > p.until_ms {
            self.pending_flash = None;
        }
    }
}
