use std::rc::Rc;
use std::time::Duration;

use clerse_protocol::{NodeId, RemoteControl};
use clerse_theme::components::{self as ui, Qr, RemoteHit, RemoteLink, RemoteLook, RemotePanel};
use clerse_theme::motion;
use clerse_theme::tokens::{LEFT_POPUP_JOIN, REMOTE_PAD};
use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement, Styled,
    Window, div,
};

use crate::app::workbench::Workbench;
use crate::canvas::paint::shown_agent;
use crate::canvas::room::Beside;
use crate::canvas::scene::{Rect, Win, WinId};
use crate::chat::remote::{look, offered, says, turns_on};
use crate::derive::{DaemonWindow, EMPTY_WIN};
use crate::popups::{after_close, bounds};

#[derive(Clone, Copy)]
struct Shown {
    win: WinId,
    serial: usize,
    closing: bool,
}

#[derive(Default)]
pub(crate) struct RemotePopup {
    shown: Option<Shown>,
    serial: usize,
    code: Option<(String, Option<Rc<Qr>>)>,
    copied: usize,
    pub(crate) says_copied: bool,
}

impl RemotePopup {
    pub(crate) fn stands(&self) -> bool {
        self.shown.is_some_and(|s| !s.closing)
    }

    pub(crate) fn drop_now(&mut self) {
        self.shown = None;
        self.code = None;
    }
}

impl Workbench {
    fn remote_win(&self, win: WinId) -> Option<&Win> {
        let w = self.scene.windows.iter().find(|w| w.id == win)?;
        offered(w, self.modes(win)).map(|_| w)
    }

    fn remote_window(&self, win: WinId) -> Option<DaemonWindow> {
        self.live_ref()?.daemon_window.get(&win).copied()
    }

    fn remote_head(&self, win: WinId) -> Option<NodeId> {
        self.remote_window(win).map(|w| w.head)
    }

    pub(crate) fn remote_owner(&self) -> Option<WinId> {
        let win = self.live_ref()?.model.remote_popup()? as WinId;
        let inside = self.expanded_win().is_none_or(|e| e == win);
        let drawn = self.remote_win(win).is_some_and(|w| !w.folded);
        (self.on_canvas() && inside && drawn).then_some(win)
    }

    pub(crate) fn open_remote(&mut self, win: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.model.open_remote(win as NodeId);
            l.dirty = true;
        }
        cx.notify();
    }

    pub(crate) fn toggle_remote(&mut self, win: WinId, cx: &mut Context<Self>) {
        match self.remote_owner() == Some(win) {
            true => self.close_remote(cx),
            false => self.open_remote(win, cx),
        }
    }

    pub(crate) fn close_remote(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.model.remote_popup().is_some()
        {
            l.model.close_left_popup();
            l.dirty = true;
            cx.notify();
        }
    }

    pub(crate) fn switch_remote(
        &mut self,
        win: WinId,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(head) = self.remote_head(win) else {
            return;
        };
        self.with_live(window, cx, |l| {
            let calls = l.model.switch_remote(head, on);
            l.send_all(calls);
            l.dirty = true;
        });
    }

    fn copy_remote(&mut self, win: WinId, cx: &mut Context<Self>) {
        let head = self.remote_head(win);
        let of = head.and_then(|head| self.live_ref()?.model.remote_control(head));
        let Some(RemoteControl::Connected { url }) = of else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
        self.remote.copied += 1;
        self.remote.says_copied = true;
        let copied = self.remote.copied;
        cx.spawn(async move |this, cx| {
            let wait = Duration::from_millis(motion::LINK_COPIED_MS);
            cx.background_executor().timer(wait).await;
            this.update(cx, |t, cx| {
                if t.remote.copied == copied {
                    t.remote.says_copied = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn sync_remote(&mut self, cx: &mut Context<Self>) {
        let owner = self.remote_owner();
        if owner.is_none() && self.on_canvas() {
            self.close_remote(cx);
        }
        match (owner, self.remote.shown) {
            (Some(win), Some(s)) if !s.closing && (s.win == win || s.win == EMPTY_WIN) => {
                self.remote.shown = Some(Shown { win, ..s });
            }
            (Some(win), _) => {
                self.remote.serial += 1;
                self.remote.says_copied = false;
                self.remote.shown = Some(Shown {
                    win,
                    serial: self.remote.serial,
                    closing: false,
                });
                self.pan_for_left_popup(win);
            }
            (None, Some(s)) if !s.closing => {
                self.remote.shown = Some(Shown { closing: true, ..s });
                after_close(cx, move |t| {
                    let same = |n: Shown| n.serial == s.serial && n.closing;
                    if t.remote.shown.is_some_and(same) {
                        t.remote.drop_now();
                    }
                });
            }
            _ => {}
        }
        self.sync_remote_code();
        let open = owner.and_then(|win| self.remote_window(win));
        if let Some(l) = self.live_mut()
            && l.model.tell_remote_refused(open)
        {
            l.dirty = true;
            cx.notify();
        }
    }

    fn sync_remote_code(&mut self) {
        let head = self.remote.shown.and_then(|s| self.remote_head(s.win));
        let of = head.and_then(|head| self.live_ref()?.model.remote_control(head));
        let url = match of {
            Some(RemoteControl::Connected { url }) => Some(url.clone()),
            _ => None,
        };
        if self.remote.code.as_ref().map(|(of, _)| of) != url.as_ref() {
            self.remote.code = url.map(|url| {
                let qr = Qr::of(&url).map(Rc::new);
                (url, qr)
            });
        }
    }

    pub(crate) fn remote_items(
        &self,
        rects: &[(WinId, Rect)],
        beside: &mut Vec<Beside>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (Some(s), Some(l)) = (self.remote.shown, self.live_ref()) else {
            return vec![];
        };
        let Some((_, r)) = rects.iter().find(|(w, _)| *w == s.win) else {
            return vec![];
        };
        let head = self.remote_head(s.win);
        let of = match head {
            Some(head) => l.model.remote_control(head),
            None => Some(&RemoteControl::Off),
        };
        let unsent = (self.scene.windows.iter()).any(|w| w.id == s.win && w.unsent);
        let refused = head.and_then(|head| l.model.remote_refused(head));
        let waits = head.is_none_or(|head| l.model.remote_switching(head));
        let look = of.map_or(RemoteLook::Unknown, look);
        let on = turns_on(look);
        let link = (self.remote.code.as_ref()).map(|(url, qr)| RemoteLink {
            qr: qr.clone(),
            shown: url.trim_start_matches("https://").to_string().into(),
            copied: self.remote.says_copied,
        });
        let (this, win) = (cx.entity().downgrade(), s.win);
        let agent = shown_agent(&self.windows, win, cx);
        let panel = RemotePanel {
            id: ("remote-panel", s.serial).into(),
            look,
            says: says(of, unsent, refused),
            link,
            switches: !waits && !(on && unsent),
            agent,
            on: Rc::new(move |hit, window, cx| {
                this.update(cx, |t, cx| match hit {
                    RemoteHit::Copy => t.copy_remote(win, cx),
                    RemoteHit::Switch => t.switch_remote(win, on, window, cx),
                    RemoteHit::Close => t.close_remote(cx),
                })
                .ok();
            }),
        };
        let look = ui::LeftPopupLook {
            reveal: ("remote", s.serial).into(),
            closing: s.closing,
            lit: false,
            pad: REMOTE_PAD,
            agent,
        };
        let under = self.under_tab(win, *r);
        let (_, max_h) = ui::left_popup_place(bounds(under));
        let top = (r.y + (r.h * 0.1).round()).max(under.y + LEFT_POPUP_JOIN);
        let body = div().flex().flex_col().min_h_0().child(panel);
        let shell = self.place_left_popup_at(win, *r, (top, max_h), look, body, beside);
        vec![
            shell
                .debug_selector(|| "remote-popup".into())
                .into_any_element(),
        ]
    }
}
