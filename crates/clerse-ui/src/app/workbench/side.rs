use clerse_protocol::{Call, NodeId, SectionLayout};
use clerse_theme::components::TabRowHit;

use super::*;
use crate::canvas::fit::{FitZoom, SectionFit};
use crate::canvas::landing::Held;
use crate::canvas::section;
use crate::chat::side::{side_win, words};
use crate::chat::window::SideHit;
use crate::derive::{Lit, LitOn};
use crate::state::side_windows::{Opened, SideId, SideKey, SideKind, Step};
use crate::undo::Local;

impl Workbench {
    pub(crate) fn side_key(&self, id: WinId) -> Option<SideKey> {
        self.scene.windows.iter().find(|w| w.id == id)?.side.key()
    }

    pub fn show_sides(&mut self, full: bool) {
        if full {
            self.show_expanded();
        } else {
            self.sides_on_open = true;
        }
    }

    pub fn show_shells(&mut self, ask: bool, cx: &mut Context<Self>) {
        let key = SideKey {
            kind: SideKind::Shells,
            owner: 1,
        };
        self.open_all_sides(key, cx);
        self.toggle_side_list(key, cx);
        self.send_from_model(cx, |m| {
            if ask {
                let shells = vec![1, 2];
                m.shell_ask = Some(crate::state::shells::ShellAsk { shells, back: true });
            }
            crate::fixtures::shells::write_output(m)
        });
    }

    pub(crate) fn sides_opened(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.sides_on_open) {
            return;
        }
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let key = SideKey {
                kind: SideKind::Agents,
                owner: 1,
            };
            this.update(cx, |t, cx| {
                t.open_all_sides(key, cx);
                t.toggle_side_list(key, cx);
            })
            .ok();
        });
    }

    pub(crate) fn side_tabs(&self) -> Vec<WinId> {
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        (l.ui.sides.iter())
            .flat_map(|(k, w)| w.tabs.iter().map(move |t| side_win(k.kind, *t)))
            .collect()
    }

    fn side_name(&self, key: SideKey, id: SideId) -> String {
        (self.live_ref())
            .and_then(|l| l.sides.get(&key)?.iter().find(|e| e.id == id))
            .map_or_default(|e| e.name.clone())
    }

    pub(crate) fn side_event(&mut self, id: WinId, hit: SideHit, cx: &mut Context<Self>) {
        if let SideHit::List(kind) = hit {
            let owner = id as NodeId;
            return self.toggle_side_list(SideKey { kind, owner }, cx);
        }
        let Some(key) = self.side_key(id) else {
            return;
        };
        match hit {
            SideHit::List(_) => {}
            SideHit::Tab(TabRowHit::Show(_)) if std::mem::take(&mut self.suppress_head_click) => {}
            SideHit::Tab(TabRowHit::Show(tab)) => {
                if let Some(l) = self.live_mut() {
                    l.ui.sides.open(key, tab);
                }
                self.select_side(key, cx);
            }
            SideHit::Tab(TabRowHit::Close(tab)) => {
                self.side_step(key, |s| s.close_tab(key, tab), cx);
            }
            SideHit::Tab(TabRowHit::Rename(_)) => {}
            SideHit::Tab(TabRowHit::Hold(at)) => {
                self.select_side(key, cx);
                self.carry_side(key, at, cx);
            }
            SideHit::Stop(of) => self.stop_side(key.kind, of, cx),
            SideHit::Dash => self.side_step(key, |s| s.minimise(key), cx),
            SideHit::Close => self.side_step(key, |s| s.close(key), cx),
            SideHit::Owner => {
                let owner = key.owner as WinId;
                self.click_window(owner, None, cx);
                self.reveal_side(owner);
                let ms = clerse_theme::motion::FLASH_MS;
                self.flash_window(FlashAt::Window(owner), ms, cx);
            }
            SideHit::Fit => {
                self.select_side(key, cx);
                self.fit_window(id);
                cx.notify();
            }
        }
    }

    pub(crate) fn carry_side(&mut self, key: SideKey, at: Point<Pixels>, cx: &mut Context<Self>) {
        let root = self.live_ref().map(|l| l.section_of(key.owner));
        if let Some(root) = root {
            self.start_carry(Held::Tile(key.tile()), root, at, None, cx);
        }
    }

    fn fit_window(&mut self, win: WinId) {
        let shown = self.scene.windows.iter().find(|w| w.id == win);
        let fit = shown.zip(self.live_ref()).and_then(|(w, l)| {
            let s = l.sections.iter().find(|s| Some(s.id) == w.section)?;
            Some(SectionFit {
                chat: s.layout.root,
                frame: self.at_home(w.section, w.rect),
                zoom: FitZoom::ShowsAll,
            })
        });
        self.section_fit = fit.or(self.section_fit);
    }

    pub(crate) fn select_side(&mut self, key: SideKey, cx: &mut Context<Self>) {
        let owner = key.owner as WinId;
        let selected = (self.live_ref())
            .and_then(|l| l.win_of_node.get(&l.model.selected?))
            .copied();
        if selected != Some(owner) {
            self.click_window(owner, None, cx);
        }
        let Some(l) = self.live_mut() else {
            return;
        };
        l.ui.lit = Some(Lit {
            on: LitOn::Side(key),
            over: Some(owner),
        });
        l.dirty = true;
        cx.notify();
    }

    pub(crate) fn side_of_tool(&self, node: NodeId, t: usize) -> Option<(SideKey, SideId)> {
        let l = self.live_ref()?;
        let call = l.model.message(node)?.content.tools.get(t)?;
        let (kind, id) = match l.model.shell_of_call(node, &call.id) {
            Some(shell) => (SideKind::Shells, shell.id),
            None => (SideKind::Agents, l.model.agent_of_call(node, &call.id)?.id),
        };
        let mut lists = l.sides.iter().filter(|(k, _)| k.kind == kind);
        let (key, _) = lists.find(|(_, list)| list.iter().any(|e| e.id == id))?;
        Some((*key, id))
    }

    pub(crate) fn open_side(&mut self, key: SideKey, tab: SideId, cx: &mut Context<Self>) {
        self.leave_full_screen(cx);
        self.opens_side(key);
        let name = self.side_name(key, tab);
        let Some(l) = self.live_mut() else {
            return;
        };
        let opened = l.ui.sides.open(key, tab);
        let what = (l.sides.get(&key).into_iter().flatten())
            .find(|e| e.id == tab)
            .map_or_default(|e| e.now.clone());
        l.model.status = match opened {
            Opened::Already => format!("{name} is shown already"),
            _ if key.kind == SideKind::Shells => {
                format!("{name}: its output, as it comes. Closing it does not stop it")
            }
            _ => format!("{name}: {what}"),
        };
        self.select_side(key, cx);
        if opened == Opened::Already {
            let win = side_win(key.kind, tab);
            self.flash_window(FlashAt::Window(win), clerse_theme::motion::FLASH_MS, cx);
            self.reveal_side(win);
        }
    }

    pub(crate) fn open_all_sides(&mut self, key: SideKey, cx: &mut Context<Self>) {
        self.leave_full_screen(cx);
        self.opens_side(key);
        let Some(l) = self.live_mut() else {
            return;
        };
        let all: Vec<SideId> = (l.sides.get(&key).into_iter().flatten())
            .map(|e| e.id)
            .collect();
        l.ui.sides.open_all(key, &all);
        l.model.status = format!(
            "{} {} in one window, a tab each",
            all.len(),
            words(key.kind).many
        );
        self.select_side(key, cx);
    }

    fn prune_sides(&mut self, key: SideKey) {
        if let Some(l) = self.live_mut() {
            let list = l.sides.get(&key).map_or(&[][..], Vec::as_slice);
            (l.ui.sides).prune(key, |t| list.iter().any(|e| e.id == t));
        }
    }

    fn opens_side(&mut self, key: SideKey) {
        self.prune_sides(key);
        if self
            .live_ref()
            .is_some_and(|l| l.ui.sides.get(key).is_none())
        {
            self.keep_side_view();
            self.side_opened = Some(key);
        }
    }

    pub(crate) fn leave_full_screen(&mut self, cx: &mut Context<Self>) {
        if self.expanded_win().is_none() {
            return;
        }
        let list = self.live_ref().and_then(|l| l.model.left_popup);
        self.put_back(cx);
        if let Some(l) = self.live_mut() {
            l.model.left_popup = list;
        }
    }

    fn reveal_side(&mut self, win: WinId) {
        let (Some(c), Some(shown)) = (
            self.last_canvas,
            self.scene.windows.iter().find(|w| w.id == win),
        ) else {
            return;
        };
        let r = shown.rect;
        let cam = self.target_camera();
        let (x, y) = (cam.pan.x + r.x * cam.zoom, cam.pan.y + r.y * cam.zoom);
        let (w, h) = (r.w * cam.zoom, r.h * cam.zoom);
        let seen = x >= c.x && y >= c.y && x + w <= c.x + c.w && y + h <= c.y + c.h;
        if !seen {
            self.fit_window(win);
        }
    }

    fn side_step(
        &mut self,
        key: SideKey,
        take: impl FnOnce(&mut crate::state::side_windows::SideWindows) -> Option<Step>,
        cx: &mut Context<Self>,
    ) {
        self.prune_sides(key);
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(step) = take(&mut l.ui.sides) else {
            return;
        };
        if step.tab().is_none() {
            self.keep_side_view();
        }
        let name = step.tab().map(|t| self.side_name(key, t));
        let label = step.label(name.as_deref().unwrap_or_default());
        let (many, minimised) = (words(key.kind).many, step.minimises());
        let said = match (&name, minimised) {
            (Some(n), true) => format!("{n} minimised: the list opens it again (u undoes)"),
            (Some(n), false) => format!("{n} closed: the list opens it again (u undoes)"),
            (None, true) if key.kind == SideKind::Shells => {
                format!("{many} window minimised: its list opens it again where it was (u undoes)")
            }
            (None, true) => format!(
                "{many} window minimised into the {many} chip: its list opens it again where it was (u undoes)"
            ),
            (None, false) => {
                format!("{many} window closed: the list opens it again (u undoes)")
            }
        };
        let Some(l) = self.live_mut() else {
            return;
        };
        let forget = !step.folds();
        let local = Local::Side { step, back: false };
        if l.ui.sides.get(key).is_none() {
            l.ui.lit.take_if(|s| s.on == LitOn::Side(key));
            let (drawn, new) = without(&l.sections, key, forget);
            let calls = l.model.arrange_local(&drawn, &new, &label, local);
            l.send_all(calls);
        } else {
            l.model.act_local(&label, local);
        }
        l.model.status = said;
        l.dirty = true;
        cx.notify();
    }

    pub(crate) fn stop_side(&mut self, kind: SideKind, id: SideId, cx: &mut Context<Self>) {
        match kind {
            SideKind::Agents => self.send_from_model(cx, |m| m.stop_agent(id)),
            SideKind::Shells => self.stop_shell(id, cx),
        }
    }

    pub(crate) fn stop_shell(&mut self, id: SideId, cx: &mut Context<Self>) {
        self.send_from_model(cx, |m| m.stop_shell(id));
    }

    pub(crate) fn tell_shell(&mut self, id: SideId, cx: &mut Context<Self>) {
        self.send_from_model(cx, |m| m.tell_shell(id));
    }

    pub(crate) fn send_from_model(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut crate::state::Model) -> Vec<Call>,
    ) {
        if let Some(l) = self.live_mut() {
            let calls = f(&mut l.model);
            l.send_all(calls);
            l.dirty = true;
            cx.notify();
        }
    }

    pub(crate) fn tick_shells(&mut self, cx: &mut Context<Self>) {
        let shown: Vec<SideId> = (self.scene.windows.iter())
            .filter_map(|w| w.side.head.as_ref())
            .filter(|h| h.key.kind == SideKind::Shells)
            .map(|h| h.shown)
            .collect();
        let listed = (self.side_list_owner()).is_some_and(|k| k.kind == SideKind::Shells);
        let Some(l) = self.live_mut() else {
            return;
        };
        let calls = l.model.shells_read(&shown);
        let running = !calls.is_empty();
        if running {
            l.send_all(calls);
        }
        if l.model.wants_running_shells() {
            l.send_all(vec![Call::ShellRunning {}]);
        }
        if running || listed {
            cx.notify();
        }
    }

    pub(crate) fn forget_sides(&mut self, owner: NodeId) {
        let Some(l) = self.live_mut() else {
            return;
        };
        l.ui.sides.retain_owners(|o| o != owner);
        (l.ui.lit).take_if(|s| matches!(s.on, LitOn::Side(key) if key.owner == owner));
        for kind in [SideKind::Agents, SideKind::Shells] {
            let (_, new) = without(&l.sections, SideKey { kind, owner }, true);
            let calls = l.model.arrange(&[], &new, None);
            if !calls.is_empty() {
                l.send_all(calls);
            }
        }
    }

    pub(crate) fn apply_side(&mut self, step: &Step, back: bool) {
        if step.tab().is_none() {
            self.keep_side_view();
            self.side_opened = back.then_some(step.key);
        }
        let Some(l) = self.live_mut() else {
            return;
        };
        let known = |id: SideId| match step.key.kind {
            SideKind::Agents => l.model.agent(id).is_some(),
            SideKind::Shells => l.model.shell(id).is_some(),
        };
        if back {
            l.ui.sides.undo(step, known);
        } else {
            let was = Local::Side {
                step: step.clone(),
                back: false,
            };
            if let Some(step) = l.ui.sides.redo(step) {
                l.model.undo.redone(&was, Local::Side { step, back: false });
            }
        }
        l.dirty = true;
    }
}

fn without(
    sections: &[section::Drawn],
    key: SideKey,
    forget: bool,
) -> (Vec<SectionLayout>, Vec<SectionLayout>) {
    let drawn: Vec<SectionLayout> = sections.iter().map(|s| s.layout.clone()).collect();
    let tile = key.tile();
    let new = (sections.iter())
        .filter(|s| s.open.agents.contains(&tile) || s.layout.away.iter().any(|a| a.tile == tile))
        .map(|s| {
            let mut open = s.open.clone();
            open.agents.retain(|t| *t != tile);
            let mut new = section::settle(&s.layout, &s.home, &open);
            if forget {
                section::forget(&mut new, tile);
            }
            new
        })
        .collect();
    (drawn, new)
}
