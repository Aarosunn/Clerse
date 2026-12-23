//! The list of a chat's or branch's agents (or background shells): the left popup its chip and
//! the left radial open (artifact `lib` with `lMode` agents or shells, `agFill`). The Views list's
//! place and look; unlike it, this one stays with the window it was opened from when the selection
//! moves, and opens inside a chat in full screen. A child module of the workbench.
//!
//! The model says which is open (`LeftPopup::Side`); `SideList` keeps the drawing: the wipe, and
//! what a list on its way out shows.

use clerse_theme::components::{self as ui, SideListHit, SideRow, SideWords};
use clerse_theme::tokens::{LEFT_POPUP_PAD, u};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div};

use crate::app::workbench::Workbench;
use crate::canvas::scene::{Rect, WinId};
use crate::chat::side::{Entry, can_open_all, note, words};
use crate::popups::after_close;
use crate::state::side_windows::{SideKey, SideKind};

#[derive(Clone, Copy)]
struct Shown {
    key: SideKey,
    /// Keys the shell's open / close animation: a new opening restarts it.
    serial: usize,
    closing: bool,
}

#[derive(Default)]
pub(crate) struct SideList {
    shown: Option<Shown>,
    serial: usize,
}

impl SideList {
    /// A list is open (not on its way out).
    pub(crate) fn stands(&self) -> bool {
        self.shown.is_some_and(|s| !s.closing)
    }

    /// Gone at once, without its wipe.
    pub(crate) fn drop_now(&mut self) {
        self.shown = None;
    }
}

impl Workbench {
    /// The open list, while the window it hangs from is drawn.
    pub(crate) fn side_list_owner(&self) -> Option<SideKey> {
        let key = self.live_ref()?.model.side_list()?;
        let win = key.owner as WinId;
        let inside = self.expanded_win().is_none_or(|e| e == win);
        let drawn = (self.scene.windows.iter()).any(|w| w.id == win && !w.folded);
        (self.on_canvas() && inside && drawn).then_some(key)
    }

    /// The chip, or the radial's button.
    pub(crate) fn toggle_side_list(&mut self, key: SideKey, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.model.toggle_side_list(key);
            l.dirty = true;
        }
        cx.notify();
    }

    pub(crate) fn close_side_list(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.model.side_list().is_some()
        {
            l.model.close_left_popup();
            l.dirty = true;
            cx.notify();
        }
    }

    /// Follow the model, every frame: a list opens (sliding the canvas right when it would be cut
    /// off) and, once closed, stays drawn for its wipe. One whose window went away closes.
    pub(crate) fn sync_side_list(&mut self, cx: &mut Context<Self>) {
        let owner = self.side_list_owner();
        if owner.is_none() && self.on_canvas() {
            self.close_side_list(cx);
        }
        match (owner, self.side_list.shown) {
            (Some(key), Some(s)) if !s.closing && s.key == key => {}
            (Some(key), _) => {
                self.side_list.serial += 1;
                self.side_list.shown = Some(Shown {
                    key,
                    serial: self.side_list.serial,
                    closing: false,
                });
                self.keep_side_view();
                self.pan_for_left_popup(key.owner as WinId);
            }
            (None, Some(s)) if !s.closing => {
                self.side_list.shown = Some(Shown { closing: true, ..s });
                after_close(cx, move |t| {
                    let same = |n: Shown| n.serial == s.serial && n.closing;
                    if t.side_list.shown.is_some_and(same) {
                        t.side_list.shown = None;
                    }
                });
            }
            _ => {}
        }
    }

    /// The list beside the window it hangs from (inside it in full screen), in world units.
    pub(crate) fn side_list_items(
        &self,
        rects: &[(WinId, Rect)],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (Some(s), Some(l)) = (self.side_list.shown, self.live_ref()) else {
            return vec![];
        };
        let win = s.key.owner as WinId;
        let Some((_, r)) = rects.iter().find(|(w, _)| *w == win) else {
            return vec![];
        };
        let r = self.under_tab(win, *r);
        let chat = gpui::Bounds::new(gpui::point(r.x, r.y), gpui::size(r.w, r.h));
        let of: &[Entry] = l.sides.get(&s.key).map_or(&[], Vec::as_slice);
        let open = l.ui.sides.get(s.key);
        let w = words(s.key.kind);
        let branch = (l.model.index_of(s.key.owner)).is_some_and(|i| !l.model.nodes[i].is_chat());
        let all = can_open_all(of, |id| l.ui.sides.has(s.key, id));
        let said = SideWords {
            title: w.title,
            note: note(s.key.kind, of).into(),
            empty: w.none[usize::from(branch)],
            all: all.then_some(w.all),
        };
        let now = crate::chat::live::unix_ms();
        let rows = (of.iter())
            .map(|e| SideRow {
                id: e.id,
                depth: e.depth,
                mark: e.mark,
                name: e.name.clone().into(),
                icon: e.whose.clone().map(|(i, tip)| (i, tip.into())),
                mono: s.key.kind == SideKind::Shells,
                now: match e.since {
                    None => e.now.clone().into(),
                    Some(at) => {
                        let ran = crate::derive::run_time((now - at) / 1000);
                        format!("{} \u{b7} {ran}", e.now).into()
                    }
                },
                stop: e.since.is_some(),
                nums: e.nums.clone().into(),
                on: open.is_some_and(|o| o.tabs.contains(&e.id)),
            })
            .collect();
        let ids: Vec<_> = of.iter().map(|e| e.id).collect();
        let (this, key) = (cx.entity().downgrade(), s.key);
        let body = ui::side_list(said, rows, move |hit, _, cx| {
            this.update(cx, |t, cx| match hit {
                SideListHit::Row(i) => {
                    if let Some(&id) = ids.get(i) {
                        t.open_side(key, id, cx);
                    }
                }
                SideListHit::Stop(i) => {
                    if let Some(&id) = ids.get(i) {
                        t.stop_shell(id, cx);
                    }
                }
                SideListHit::All => t.open_all_sides(key, cx),
                SideListHit::Close => t.close_side_list(cx),
            })
            .ok();
        });
        let (top, max_h) = ui::left_popup_place(chat);
        let reveal = ("side-list", s.serial);
        let at = div().absolute();
        let shell = if self.expanded_win() == Some(win) {
            (at.left(u(r.x + ui::LEFT_POPUP_INSIDE_INSET)).top(u(top))).child(
                ui::left_popup_inside(reveal, s.closing, false, Some(max_h), LEFT_POPUP_PAD, body),
            )
        } else {
            let o = ui::left_popup_origin(ui::left_popup_rect(chat, top, 0.));
            (at.left(u(o.x)).top(u(o.y))).child(ui::left_popup(
                reveal,
                s.closing,
                false,
                Some(max_h),
                LEFT_POPUP_PAD,
                body,
            ))
        };
        vec![
            shell
                .debug_selector(|| "side-panel".into())
                .into_any_element(),
        ]
    }
}
