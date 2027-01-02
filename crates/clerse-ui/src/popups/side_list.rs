use clerse_theme::components::{self as ui, SideListHit, SideRow, SideWords};
use clerse_theme::tokens::LEFT_POPUP_PAD;
use gpui::{AnyElement, Context, InteractiveElement, IntoElement};

use crate::app::workbench::Workbench;
use crate::canvas::paint::shown_agent;
use crate::canvas::room::Beside;
use crate::canvas::scene::{Rect, WinId};
use crate::chat::side::{Entry, can_open_all, note, unfinished, words};
use crate::popups::open_close::OpenClose;
use crate::state::side_windows::{SideKey, SideKind};

#[derive(Default)]
pub(crate) struct SideList {
    open: OpenClose<SideKey>,
}

impl SideList {
    pub(crate) fn stands(&self) -> bool {
        self.open.stands()
    }

    pub(crate) fn drop_now(&mut self) {
        self.open.drop_now();
    }
}

impl Workbench {
    pub(crate) fn side_list_owner(&self) -> Option<SideKey> {
        let key = self.live_ref()?.model.side_list()?;
        let win = key.owner as WinId;
        let inside = self.expanded_win().is_none_or(|e| e == win);
        let drawn = (self.scene.windows.iter()).any(|w| w.id == win && !w.folded);
        (self.on_canvas() && inside && drawn).then_some(key)
    }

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

    pub(crate) fn sync_side_list(&mut self, cx: &mut Context<Self>) {
        let owner = self.side_list_owner();
        if owner.is_none() && self.on_canvas() {
            self.close_side_list(cx);
        }
        let opened =
            self.sync_left_popup(|t| &mut t.side_list.open, owner, |a, b| a == b, |_| {}, cx);
        if let (true, Some(key)) = (opened, owner) {
            self.keep_side_view();
            self.pan_for_left_popup(key.owner as WinId);
        }
    }

    pub(crate) fn side_list_items(
        &self,
        rects: &[(WinId, Rect)],
        beside: &mut Vec<Beside>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (Some(s), Some(l)) = (self.side_list.open.shown(), self.live_ref()) else {
            return vec![];
        };
        let win = s.of.owner as WinId;
        let Some((_, r)) = rects.iter().find(|(w, _)| *w == win) else {
            return vec![];
        };
        let of: &[Entry] = l.sides.get(&s.of).map_or(&[], Vec::as_slice);
        let open = l.ui.sides.get(s.of);
        let w = words(s.of.kind);
        let branch = (l.model.index_of(s.of.owner)).is_some_and(|i| !l.model.nodes[i].is_chat());
        let all = can_open_all(of, |id| l.ui.sides.has(s.of, id));
        let said = SideWords {
            title: w.title,
            note: note(s.of.kind, of).into(),
            empty: w.none[usize::from(branch)],
            all: all.then_some(w.all),
        };
        let now = l.model.unix_ms();
        let on = |id| open.is_some_and(|o| o.tabs.contains(&id));
        let rows = (of.iter())
            .map(|e| row(e, s.of.kind, on(e.id), now))
            .collect();
        let ids: Vec<_> = of.iter().map(|e| e.id).collect();
        let (this, key) = (cx.entity().downgrade(), s.of);
        let agent = shown_agent(&self.windows, win, cx);
        let body = ui::side_list(said, rows, agent, move |hit, _, cx| {
            this.update(cx, |t, cx| match hit {
                SideListHit::Row(i) => {
                    if let Some(&id) = ids.get(i) {
                        t.open_side(key, id, cx);
                    }
                }
                SideListHit::Stop(i) => {
                    if let Some(&id) = ids.get(i) {
                        t.stop_side(key.kind, id, cx);
                    }
                }
                SideListHit::All => t.open_all_sides(key, cx),
                SideListHit::Close => t.close_side_list(cx),
            })
            .ok();
        });
        let look = ui::LeftPopupLook {
            reveal: ("side-list", s.serial).into(),
            closing: s.closing,
            lit: false,
            pad: LEFT_POPUP_PAD,
            agent,
        };
        let shell = self.place_left_popup(win, *r, look, body, beside);
        vec![
            shell
                .debug_selector(|| "side-panel".into())
                .into_any_element(),
        ]
    }
}

fn row(e: &Entry, kind: SideKind, on: bool, now: i64) -> SideRow {
    SideRow {
        id: e.id,
        depth: e.depth,
        mark: e.mark,
        name: e.name.clone().into(),
        icon: e.whose.clone().map(|(look, tip)| (look.icon(), tip.into())),
        mono: kind == SideKind::Shells,
        now: match e.since {
            None => e.now.clone().into(),
            Some(at) => {
                let ran = crate::derive::run_time((now - at) / 1000);
                format!("{} \u{b7} {ran}", e.now).into()
            }
        },
        stop: e.since.is_some() || e.helper && unfinished(e.mark),
        silent: e.silent,
        nums: e.nums.clone().into(),
        on,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derive::{UiState, derive};
    use clerse_theme::icons::Icon;

    #[test]
    fn a_row_shows_the_icon_of_its_helpers_cli() {
        let kind = SideKind::Agents;
        let d = derive(&crate::fixtures::sides::any_model(), &UiState::default(), 0);
        let of = &d.sides[&SideKey { kind, owner: 1 }];
        let icon = |id| {
            let e = of.iter().find(|e| e.id == id).unwrap();
            row(e, kind, false, 0).icon.unwrap().0
        };
        let icons = [1, 3, 4, 6].map(icon);
        let (claude, codex) = (Icon::AgentClaude, Icon::AgentCodex);
        assert_eq!(icons, [claude, claude, codex, codex]);
    }
}
