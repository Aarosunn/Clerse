use super::*;
use crate::app::ui_state::UiAction;
use crate::btw::AskOn;
use crate::canvas::fit::{FitZoom, SectionFit};
use crate::canvas::motion::{Arrival, Places};
use crate::canvas::{placement, section};
use crate::chat::pane::WindowKind;
use crate::chat::window::{AgentTalk, RowId};
use crate::derive::{Scope, derive_changed};
use crate::state::side_windows::SideKind;
use crate::state::wipe::Renamed;
use crate::state::{ComesBy, IdMap};
use clerse_protocol::SectionLayout;
use clerse_theme::components::Tone;

fn follow_target(l: &Live, win: WinId, rect: Rect, section: Option<Rect>) -> Target {
    Target {
        project: l.model.project,
        node: l.model.selected,
        win,
        fresh: win == EMPTY_WIN,
        rect,
        requests: l.model.permissions.len(),
        section,
    }
}

impl Live {
    fn unfold_asked(&mut self) {
        if self.ui.folded_chats.is_empty() {
            return;
        }
        let m = &self.model;
        let chat = match (
            (m.side_list().map(|key| key.owner)).or_else(|| m.remote_popup()),
            m.left_popup.is_some() || m.mode == Mode::Insert,
        ) {
            (Some(owner), _) => Some(owner),
            (None, true) => (m.selected)
                .and_then(|n| self.win_of_node.get(&n))
                .map(|w| *w as NodeId),
            (None, false) => None,
        };
        if let Some(chat) = chat {
            self.ui.folded_chats.remove(&chat);
        }
    }

    fn hand_over_new_chat_box(&mut self) {
        let (Some(project), Some(saved)) = (self.model.project, self.model.saved_layout()) else {
            return;
        };
        if !self.ui.new_chat_boxes.contains_key(&project) {
            return;
        }
        let Some(root) = (self.model.nodes.iter())
            .find(|n| n.is_chat() && !n.content.off_canvas)
            .map(|n| n.id)
        else {
            return;
        };
        let placed = saved.sections.iter().any(|s| s.root == root);
        if let Some(mine) = self.ui.new_chat_boxes.remove(&project)
            && !placed
        {
            let mine = SectionLayout { root, ..mine };
            let calls = self.model.arrange(&[], &[mine], None);
            self.send_all(calls);
        }
    }

    fn place_new_chat(&mut self, new: &section::Drawn, all: &[section::Drawn]) -> Option<Rect> {
        let saved = &self.model.layout.as_ref()?.sections;
        if new.way.is_some() || saved.iter().any(|s| s.root == new.layout.root) {
            return None;
        }
        let others: Vec<_> = (saved.iter().cloned())
            .chain(all.iter().map(|s| s.layout.clone()))
            .collect();
        let at = section::below(&new.layout, &others)?;
        let frame = section::frame(&at);
        let calls = self.model.arrange(&[], &[at], None);
        self.send_all(calls);
        self.dirty = true;
        Some(frame)
    }
}

impl Workbench {
    pub(crate) fn on_canvas(&self) -> bool {
        self.view() == View::Canvas
    }

    pub(super) fn view_is(&mut self, window: &Window) {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        if let Source::Live(l) = &mut self.source
            && std::mem::replace(&mut l.ui.view, (c.w, c.h)) != (c.w, c.h)
            && l.model.has_places()
        {
            l.touch([]);
        }
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.show_what_he_wrote(cx);
        self.message_back_when_described(cx);
        let steps = match &mut self.source {
            Source::Live(l) => std::mem::take(&mut l.model.local_steps),
            _ => vec![],
        };
        for s in steps {
            self.apply_local(s, cx);
        }
        if (self.live_mut()).is_some_and(|l| std::mem::take(&mut l.model.layout_came)) {
            self.cancel_hold();
            self.drop_carry(cx);
        }
        self.settle_coming(cx);
        self.place_new_view(cx);
        self.place_arrived();
        self.read_open_copies(cx);
        self.return_refused_asks(cx);
        self.change_figures();
        self.say_clear_refused(cx);
        self.say_others_refused(cx);
        self.unsay_ended(cx);
        self.close_after_clear(cx);
        self.copy_session_lines(cx);
        self.slash_refresh();
        if self.live_ref().is_some_and(|l| !l.model.wipe_is_read()) {
            return;
        }
        self.follow_wipes(cx);
        let now_ms = self.now_ms();
        let in_sight = [self.seen_on_canvas(), self.soon_on_canvas()]
            .map(|seen| seen.filter(|_| !self.holds_canvas()));
        let chat_glides_home = std::mem::take(&mut self.chat_glides_home);
        let resized = |view| self.last_canvas.is_some_and(|c| (c.w, c.h) != view);
        let resized = self.live_ref().is_some_and(|l| resized(l.ui.view));
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let open = (self.controls.open).and_then(|(m, line)| (m == Menu::Context).then_some(line));
        if std::mem::replace(&mut l.ui.context_open, open) != open {
            l.dirty = true;
        }
        let Some(mut scope) = l.take_change() else {
            return;
        };
        let editing = (self.msg_edit.as_ref())
            .filter(|e| e.mode() == clerse_theme::components::EditMode::ReplyEdit)
            .map(super::attempts::MsgEdit::node);
        l.look(self.in_front);
        if std::mem::replace(&mut l.ui.reply_editing, editing) != editing
            || std::mem::take(&mut l.dirty)
        {
            scope = Scope::All;
        }
        self.came_by_click |= l.model.view == View::Menu;
        l.unfold_asked();
        l.hand_over_new_chat_box();
        let t = std::time::Instant::now();
        let now = unix_ms();
        l.model.read_formula_fixes();
        let mut d = derive_changed(&l.model, &l.ui, now, &scope);
        #[cfg(test)]
        if scope != Scope::All {
            crate::derive::assert_whole(&d, &l.model, &l.ui, now);
        }
        if let Some(sel) = l.model.selected
            && d.hidden.contains(&sel)
            && match l.was_selected.filter(|&w| l.model.index_of(w).is_some()) {
                Some(was) => was != sel,
                None => l.model.opened_at_chat,
            }
            && let Some(&line) = d.folded.get(&sel).or(d.win_of_node.get(&sel))
            && l.ui.reveal(&d.docks, line as NodeId)
        {
            d = derive(&l.model, &l.ui, unix_ms());
        }
        l.was_selected = l.model.selected;
        l.ui.keep_homes(&d);
        l.ui.view_owners
            .extend(d.view_owners.iter().map(|(v, o)| (*v, o.clone())));
        if l.model.layout.is_some() || !l.model.nodes.is_empty() {
            l.ui.retain_nodes(&l.model);
        }
        let selected = (d.scene.windows.iter())
            .find(|w| Some(w.id) == d.scene.selected)
            .and_then(|w| w.section);
        let now = (d.sections.iter()).find(|s| Some(s.id) == selected);
        let seen = |s: &&section::Drawn| {
            let was = l.sections.iter().find(|w| w.layout.root == s.layout.root);
            let was = was.map(section::Drawn::frame);
            let part = |view: &Option<Rect>| {
                (was.zip(*view)).map_or(0., |(w, v)| placement::seen(w, ((0., 0.), 1.), v))
            };
            in_sight.iter().map(part).fold(0., f32::max)
        };
        let most = (d.sections.iter().filter(|s| s.way.is_some()))
            .max_by(|a, b| seen(a).total_cmp(&seen(b)));
        let stood =
            |s: &section::Drawn| (l.sections.iter()).any(|w| w.layout.root == s.layout.root);
        let moved = |s: &section::Drawn| section::moved_by_itself(&l.sections, s);
        let held = (now.filter(|s| seen(s) > 0.))
            .or(most.filter(|s| seen(s) > 0.))
            .filter(|_| self.section_fit.is_none() && !chat_glides_home && now.is_none_or(stood));
        let along = held.and_then(moved);
        let unseen = held.is_some_and(|s| self.motion.is_unseen(s.layout.root, now_ms));
        let places = if resized {
            Places::Stay
        } else if chat_glides_home {
            Places::DraggedBack
        } else if (d.sections.iter()).any(|s| s.way.is_some() && moved(s).is_some()) {
            let view_on = held.filter(|_| !unseen);
            Places::Change {
                view_on: view_on.map(|s| (s.id, along.unwrap_or_default())),
            }
        } else {
            Places::Stay
        };
        if let Some(fit) = &mut self.section_fit
            && let Some(s) = d.sections.iter().find(|s| s.layout.root == fit.chat)
            && let Some(by) = moved(s)
        {
            fit.frame = fit.frame.moved(by);
        }
        let mut tile_fit = false;
        if l.canvas_shown
            && let Some(s) = now
        {
            let left = l.model.left;
            let shown = section::chats_changed(&l.sections, &d.sections, s, &l.closed_chats, left);
            if let Some(f) = shown {
                if l.model.left.take().is_some() {
                    self.keep_camera = false;
                }
                let root = s.layout.root;
                let new = root != crate::derive::NO_CHAT
                    && !l.closed_chats.contains(&root)
                    && !l.sections.iter().any(|w| w.layout.root == root);
                let placed = new.then(|| l.place_new_chat(s, &d.sections)).flatten();
                self.section_fit = Some(SectionFit {
                    chat: root,
                    frame: placed.unwrap_or(f),
                    zoom: match new || root == crate::derive::NO_CHAT {
                        true => FitZoom::StartsChat,
                        false => FitZoom::KeepsReadable,
                    },
                });
            } else if let Some(frame) = section::refitted(&l.sections, s) {
                self.section_fit = Some(SectionFit {
                    chat: s.layout.root,
                    frame,
                    zoom: FitZoom::ShowsAll,
                });
                tile_fit = true;
            }
        }
        if self.keep_camera {
            self.section_fit = None;
        }
        if l.canvas_shown {
            let cut = |s: &&section::Drawn| {
                let root = s.layout.root;
                Some(s.id) != selected
                    && !l.closed_chats.contains(&root)
                    && !l.sections.iter().any(|w| w.layout.root == root)
                    && (l.model.index_of(root))
                        .is_some_and(|i| l.model.nodes[i].content.detached_from.is_some())
            };
            let cut: Vec<_> = d.sections.iter().filter(cut).cloned().collect();
            for s in &cut {
                l.place_new_chat(s, &d.sections);
            }
        }
        let held = l.ui.section_hold.is_some() || !l.ui.peeked.is_empty();
        if l.model.layout.is_some() && !held {
            l.ui.keep_laid(&l.model, &d);
            let changed = l.ui.changed_since_laid(&d.sections);
            let calls = l.model.restore_sections(changed);
            l.send_all(calls);
        }
        if l.canvas_shown && !held {
            let changed: Vec<SectionLayout> = (d.sections.iter())
                .filter(|s| !l.ui.laid.contains_key(&s.layout.root))
                .filter(|s| {
                    let was = l.sections.iter().find(|w| w.layout.root == s.layout.root);
                    was.is_some_and(|w| w.open != s.open && w.layout != s.layout)
                })
                .map(|s| s.layout.clone())
                .collect();
            let calls = l.model.restore_sections(changed);
            if !calls.is_empty() {
                l.send_all(calls);
            }
            let calls = l.model.keep_orphans(&d.sections, &d.view_owners);
            if !calls.is_empty() {
                l.send_all(calls);
            }
        }
        let shown_before = std::mem::replace(&mut l.canvas_shown, l.model.layout.is_some());
        let tiles_changed = (d.sections.iter()).any(|s| {
            (l.sections.iter())
                .find(|w| w.layout.root == s.layout.root)
                .is_some_and(|w| !w.same_tiles(s) || w.views != s.views)
        });
        let arrival = Arrival {
            before: (shown_before && l.canvas_shown && l.model.has_places()).then_some(&self.scene),
            roots: (d.sections.iter()).map(|s| (s.id, s.layout.root)).collect(),
            stored: l.model.layout.as_ref().map(|c| c.sections.as_slice()),
            tiles_changed,
            places,
            loose: (d.sections.iter().filter(|s| s.way.is_some()))
                .flat_map(|s| s.views.iter().map(|v| (*v, s.id)))
                .collect(),
            at_once: self.win_hold.is_some()
                || l.ui.section_hold.is_some()
                || self.expanded.is_some(),
        };
        let at_once = along.filter(|_| places == Places::Stay);
        if let Some(by) = at_once {
            self.motion.go_along(by);
        }
        if let Some(by) = along {
            l.follow.go_along(by);
        }
        let way = (self.motion).arrived(&d.scene, arrival, now_ms, glide_ms);
        let way = at_once.map_or(way, |by| (way.0 + by.0, way.1 + by.1));
        l.sections = d.sections;
        if let Some(c) = &mut self.carrying {
            c.stale();
        }
        l.closed_chats = l.model.closed_roots();
        l.derives += 1;
        l.derive_ms = Some(t.elapsed().as_secs_f64() * 1e3);
        let mut scene = d.scene;
        scene.inbox = l.model.waiting_count() as u32;
        let at = |m: &IdMap<(WinId, usize), NodeId>, c: Option<(WinId, usize)>| {
            c.map(|c| (c.0, m.get(&c).copied()))
        };
        let was = at(&l.node_of_item, self.cursor);
        l.node_of_item = d.node_of_item;
        l.win_of_node = d.win_of_node;
        l.request_of_item = d.request_of_item;
        l.helper_cards = d.helper_cards;
        let drawn = l.request_of_item.values().map(String::as_str).collect();
        if l.model.cards_drawn(&drawn) {
            l.dirty = true;
            cx.notify();
        }
        l.note_cards();
        l.sync_guard();
        l.title_key = d.title_key;
        l.daemon_window = d.daemon_window;
        l.section_of_copy_card = d.section_of_copy_card;
        l.docks = d.docks;
        l.counters_of = d.counters_of;
        l.folded = d.folded;
        l.sides = d.sides;
        l.model.in_place = d.in_place;
        let hidden_sel = (l.model.selected)
            .filter(|s| d.hidden.contains(s))
            .and_then(|s| l.win_of_node.get(&s).copied());
        l.hidden = d.hidden;
        let mut asks: Vec<clerse_protocol::Call> = (scene.windows.iter())
            .filter(|w| w.mode.is_some())
            .filter_map(|w| l.daemon_window.get(&w.id))
            .filter_map(|dw| l.model.mode_request(dw.tip))
            .collect();
        let heads = (scene.windows.iter())
            .filter(|w| w.remote.is_some())
            .filter_map(|w| l.daemon_window.get(&w.id));
        asks.extend(heads.filter_map(|dw| l.model.remote_request(dw.head)));
        let of_chats = |w: &&Win| w.mode.is_some() && l.daemon_window.contains_key(&w.id);
        for w in scene.windows.iter().filter(of_chats) {
            let win = w.id as NodeId;
            asks.extend(l.model.agents_request(win));
            asks.extend(l.model.shells_request(win));
            asks.extend(l.model.sent_request(win));
        }
        let docked = l.docks.iter().map(|d| d.head);
        asks.extend(docked.filter_map(|head| l.model.sent_request(head)));
        asks.extend(l.model.folder_request(l.now_ms()));
        asks.extend(l.model.canvas_requests());
        asks.extend(l.model.wipes_request());
        asks.extend(l.model.senders_request());
        let tabs: Vec<_> = (l.ui.sides.iter())
            .filter(|(k, _)| k.kind == SideKind::Agents)
            .flat_map(|(_, w)| w.tabs.iter().copied())
            .collect();
        l.model.agent_chats_keep(&tabs);
        let chats = (scene.windows.iter())
            .filter_map(|w| w.side.head.as_ref())
            .filter(|h| h.key.kind == SideKind::Agents)
            .filter_map(|h| l.model.agent_chat_open(h.shown));
        asks.extend(chats);
        let open: Vec<_> = (l.ui.sides.iter())
            .filter(|(k, _)| k.kind == SideKind::Shells)
            .flat_map(|(_, w)| w.tabs.iter().copied())
            .collect();
        let shown: Vec<_> = (scene.windows.iter())
            .filter_map(|w| w.side.head.as_ref())
            .filter(|h| h.key.kind == SideKind::Shells)
            .map(|h| h.shown)
            .collect();
        asks.extend(l.model.shells_shown(&open, &shown));
        let cards: Vec<_> = (scene.windows.iter())
            .filter_map(|w| crate::viewer::view_of_win(w.id))
            .collect();
        asks.extend(l.model.outputs_shown(&cards));
        l.ask(asks);
        let now = at(&l.node_of_item, d.cursor);
        let moved = now != was;
        let followed =
            moved && l.model.followed.is_some() && now.and_then(|(_, n)| n) == l.model.followed;
        if followed {
            l.model.followed = None;
        }
        let named = l.model.named.take();
        let sent_to_middle = l.model.take_sent_to_middle();
        let opened_by_user = std::mem::take(&mut l.model.opened_by_user);
        let came = now.map(|(w, _)| w) != was.map(|(w, _)| w)
            && (named.is_none() || named.map(ComesBy::node) != now.and_then(|(_, n)| n));
        self.cursor = d.cursor;
        let clicked = std::mem::take(&mut self.clicked);
        if followed {
            self.cursor_shown = false;
        }
        let fresh = self
            .cursor
            .is_some_and(|(w, _)| !self.windows.contains_key(&w));
        self.cut_lines.retain(|_, until| *until > now_ms);
        let was = |id| {
            (self.scene.windows.iter())
                .find(|w| w.id == id)
                .and_then(|w| w.pane)
        };
        let cut = (scene.windows.iter())
            .filter(|w| {
                w.pane == Some(WindowKind::Detached) && was(w.id) == Some(WindowKind::Branch)
            })
            .filter_map(|w| {
                let i = l.model.index_of(w.id as NodeId)?;
                l.model.nodes[i].content.detached_from
            });
        let until = now_ms + clerse_theme::motion::CLEAR_LINE.ms as f64;
        self.cut_lines
            .extend(cut.map(|from| (from as WinId, until)));
        if matches!(named, Some(ComesBy::Card(_))) && scene.selected != self.scene.selected {
            self.brought_by_card = scene.selected;
        }
        self.scene = scene;
        if opened_by_user && let Some(s) = &mut self.see_all {
            s.chat_opened = true;
        }
        if way != (0., 0.) {
            self.go_along(way);
        }
        if let Some(by) = along.filter(|_| unseen) {
            self.glide_along(by);
        }
        if sent_to_middle && along.is_some() {
            self.store_view_after_send();
        }
        self.follow_tools_group(cx);
        if tile_fit && let Some(fit) = self.section_fit.take() {
            self.section_fit = Some(SectionFit {
                frame: self.box_with_sides(fit.frame),
                ..fit
            });
        }
        if let Some(win) = hidden_sel {
            self.click_window(win, None, cx);
        }
        self.sync(cx);
        if moved
            && !fresh
            && let Some((w, i)) = self.cursor
        {
            if followed {
                self.follow_tail(w, cx);
            } else if !clicked && !came {
                match named {
                    Some(ComesBy::Asked(_)) => self.scroll_to(w, i, cx),
                    Some(ComesBy::Card(_)) => self.show_card(w, i, cx),
                    None => self.show_node(w, i, cx),
                }
            }
        }
    }

    fn follow_wipes(&mut self, cx: &mut Context<Self>) {
        let renamed = self.live_mut().map(|l| l.model.take_renamed());
        let renamed = renamed.unwrap_or_default();
        let gone = (self.live_mut()).map_or(vec![], |l| l.model.take_gone());
        if renamed.is_empty() && gone.is_empty() {
            return;
        }
        for chat in gone {
            self.box_and_popup_leave(chat as WinId, cx);
            self.forget_sides(chat);
        }
        for r in renamed {
            self.renumber_window(r, cx);
        }
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        self.take_returned(cx);
        self.keep_now(cx);
        cx.notify();
    }

    fn box_and_popup_leave(&mut self, win: WinId, cx: &mut Context<Self>) {
        if self.left_popup_owner() == Some(win) {
            if let Some(l) = self.live_mut() {
                l.model.close_left_popup();
            }
            self.sync_btw_panel(cx);
        }
        if self.describing.chat_in_box() == Some(win as NodeId) {
            self.message_takes_box(cx);
        }
    }

    fn renumber_window(&mut self, r: Renamed, cx: &mut Context<Self>) {
        let (from, to) = (r.from as WinId, r.to as WinId);
        self.box_and_popup_leave(from, cx);
        self.kept_talk.goes_to(from, to);
        self.describing.message_goes_to(to, from);
        let line = |line| BoxAt {
            line: Some(line),
            project: Some(r.project),
        };
        self.box_becomes(from, Some(r.project), line(to));
        if let Some(e) = self.expanded.as_mut().filter(|e| e.win == from) {
            e.win = to;
        }
        if let Some(w) = self.windows.remove(&from) {
            w.update(cx, |w, _| Rc::make_mut(&mut w.win).id = to);
            self.windows.insert(to, w);
        }
        self.controls.renumber(from, to);
        if self.composer_win == Some(from) {
            self.composer_win = Some(to);
        }
        let words = [from, to].map(|win| self.drafts.remove(&win));
        for words in words.into_iter().flatten() {
            self.return_to_box(to, words, cx);
        }
        if r.undone
            && let Some(question) = self.btw.unsent.remove(&AskOn::Chat(from))
        {
            self.btw.put_back(AskOn::Chat(to), &question);
        }
        self.motion.renumber(r.from, r.to);
        let Some(l) = self.live_mut() else { return };
        if r.undone {
            for (node, _) in l.model.returned.iter_mut().filter(|(n, _)| *n == r.from) {
                *node = r.to;
            }
        }
        for s in &mut l.sections {
            s.renumber(r.from, r.to);
        }
        l.follow.renumber(from, to, l.model.selected);
        l.ui.renumber(r.from, r.to);
        if !r.undone {
            self.forget_sides(r.to);
        }
    }

    fn holds_canvas(&self) -> bool {
        self.win_hold.is_some() || self.in_hand()
    }

    pub(crate) fn follow(&mut self, c: Rect) {
        let by_card = self.brought_by_card.take();
        let section = self.selected_section();
        let Some(sel) = self.scene.selected else {
            return;
        };
        let Some(r) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == sel)
            .map(|w| self.at_home(w.section, w.rect))
        else {
            return;
        };
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let t = follow_target(l, sel, r, section);
        let still = std::mem::take(&mut self.keep_camera);
        let held = self.holds_canvas() || still || self.sees_all();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        if held || self.scene.is_expanded() {
            l.follow.track(t);
            return;
        }
        let cam = self.glide.map_or(self.camera, |g| Camera {
            pan: point(g.to.0.0, g.to.0.1),
            zoom: g.to.1,
        });
        let minimap = self.scene.minimap;
        let stepped = l
            .follow
            .step(t, (cam.pan.x, cam.pan.y), cam.zoom, c, minimap);
        let fitted = stepped.is_some() && l.follow.fitted;
        let by_card = by_card.filter(|win| *win == sel && l.follow.restored());
        let ((pan, zoom), moved) = (
            stepped.unwrap_or(((cam.pan.x, cam.pan.y), cam.zoom)),
            stepped.is_some(),
        );
        if moved {
            self.camera_auto = fitted;
            let ms = if fitted {
                motion::CAMERA_FIT_MS
            } else {
                motion::CAMERA_FOLLOW_MS
            };
            let was = crate::popups::cam_of(self.target_camera());
            self.glide_to(pan, zoom, ms);
            self.hold_side_view(was);
            self.goes_to = by_card.or(self.goes_to);
        }
    }

    fn nodes_of_rows(&self, id: WinId, body: &Body) -> Vec<Option<NodeId>> {
        match (&self.source, body) {
            (Source::Live(l), Body::Thread { items, .. }) => (0..items.len())
                .map(|i| l.node_of_item.get(&(id, i)).copied())
                .collect(),
            _ => vec![],
        }
    }

    pub(super) fn rows_of(&self, id: WinId) -> Vec<RowId> {
        let win = self.scene.windows.iter().find(|w| w.id == id);
        match win.map(|w| &w.body) {
            Some(body @ Body::Thread { items, .. }) => {
                crate::chat::window::row_ids(items, &self.nodes_of_rows(id, body))
            }
            _ => vec![],
        }
    }

    pub(crate) fn sync(&mut self, cx: &mut Context<Self>) {
        self.change_workspace(cx);
        self.place_unsent(cx);
        self.settle_expanded(cx);
        let ids: HashSet<WinId> = (self.windows.keys().copied())
            .filter(|id| self.motion.keeps(*id))
            .chain(self.scene.windows.iter().map(|w| w.id))
            .chain(self.side_tabs())
            .collect();
        if self
            .about_edit
            .as_ref()
            .is_some_and(|e| !ids.contains(&e.win()))
        {
            self.put_about_away(cx);
        }
        let edit_at = (self.msg_edit.as_ref()).and_then(|e| self.item_to_edit(e.win(), e.node()));
        let drawn = |l: &Live| !l.dirty && l.model.nodes_of == l.model.project;
        if edit_at.is_none() && self.live_ref().is_none_or(drawn) {
            self.put_edit_away(cx);
        }
        self.keep_steps(&ids, cx);
        self.windows.retain(|id, _| ids.contains(id));
        self.hidden.retain(|id| ids.contains(id));
        if let Source::Live(l) = &self.source {
            (self.side_rows).retain(|k, _| l.ui.sides.get(*k).is_some());
        }
        let in_box = self.history_key(self.composer_win);
        if let Source::Live(l) = &self.source
            && (l.model.layout.is_some() || !l.model.nodes.is_empty())
        {
            let keep = |id| ids.contains(&id) || l.model.index_of(id as NodeId).is_some();
            self.history.retain(|&id, _| id == in_box || keep(id));
            self.queue_slide.retain(|&id, _| keep(id));
            self.controls.retain(keep);
        }
        let mut box_at = None;
        let mut placeholder = None;
        for w in &self.scene.windows {
            if Some(w.id) == self.scene.selected
                && w.pane.is_some_and(|p| p.look().typable())
                && let Body::Thread {
                    composer: Composer::Full { placeholder: p, .. },
                    ..
                } = &w.body
            {
                box_at = Some(w.id);
                placeholder = Some(p.clone());
                break;
            }
        }
        if let Some(p) = placeholder {
            self.input.update(cx, |i, _| i.placeholder = p);
        }
        if let Source::Live(l) = &mut self.source {
            let texts = l.model.first_texts.drain(..);
            self.drafts
                .extend(texts.map(|(n, t)| (n as WinId, t.as_str().into())));
        }
        let coming = self.live_ref().and_then(|l| l.model.coming.typing());
        if coming.is_some() {
            self.move_draft(coming, cx);
        } else {
            let line = |win| self.live_ref().map_or(win, |l| l.line_in(win));
            self.move_draft(box_at.map(line), cx);
            self.new_chat_back(cx);
        }
        let line = self.composer_win.map(|line| line as NodeId);
        if let Source::Live(l) = &mut self.source {
            let line = line.filter(|&n| l.model.connected && l.model.index_of(n).is_some());
            l.ask_elsewhere(|e, now| e.writes_to(line, now));
        }
        let open = self.controls.open;
        let unseen = open.is_some_and(|(m, line)| m == Menu::Copies && !self.shows_copies(line));
        if unseen
            && self.refocus_input
            && let Some(l) = self.live_mut()
        {
            l.model.keys_to_box = true;
        }
        if unseen || open.is_some_and(|(_, line)| self.composer_win != Some(line)) {
            self.controls.apply(UiAction::Close);
        }
        self.put_closed_later_away(cx);
        self.settle_later_words(cx);
        self.input_win = box_at.filter(|_| coming.is_none());
        let status = self.status_at(box_at);
        let goes_first = matches!(status, Some((_, Tone::Failed { .. } | Tone::Answer)));
        let refused = self.draw_refused_drop(box_at.filter(|_| !goes_first), cx);
        let status = refused.or(status);
        let for_coming = self.typed_for_coming(cx);
        let shown = self.cursor_shown;
        self.sync_chips(cx);
        self.sync_pictures(cx);
        if let Source::Live(l) = &self.source {
            self.controls.set_accounts(&l.model.accounts);
        }
        self.sync_receives();
        let this = cx.entity().downgrade();
        let on_event: EventHandler = Rc::new(move |ev, w, cx| {
            this.update(cx, |t, cx| t.win_event(ev, w, cx)).ok();
        });
        let open = |own: fn(&crate::canvas::scene::Win) -> bool| {
            let of = |w: &&_| own(w) && w.id != crate::derive::EMPTY_WIN;
            self.scene.windows.iter().filter(of).count()
        };
        let (chats, own_chats) = (
            open(crate::canvas::scene::Win::is_chat),
            open(crate::canvas::scene::Win::is_own_chat),
        );
        let mut turn_times = match &self.source {
            Source::Live(l) => l.turn_times(),
            Source::Fixture { turn_times, .. } => turn_times.clone(),
        };
        let draws_figures = self.draws_figures();
        let agent_talk = self.agent_talk();
        if agent_talk != AgentTalk::Views {
            self.kept_talk.forget_seen();
        }
        let behind_hub = !self.on_canvas();
        let figures_out =
            Rc::new((self.live_ref()).map_or_default(|l| crate::figures::out(&l.model)));
        for v in window_views(&self.scene) {
            let id = v.win.id;
            let selected = self.scene.selected == Some(id);
            let full = box_at == Some(id);
            let line = self.live_ref().map_or(id, |l| l.line_in(id));
            let cursor = self
                .cursor
                .filter(|(cw, _)| shown && *cw == id)
                .map(|(_, i)| i);
            let has_box = self.input_win == Some(id);
            let input = has_box.then(|| self.input.clone());
            let named = self.live_ref().is_some_and(|l| match l.title_key.get(&id) {
                Some(crate::derive::TitleKey::Chat(n) | crate::derive::TitleKey::Branch(n)) => {
                    (l.model.index_of(*n))
                        .is_some_and(|i| crate::derive::tab_name(&l.model.nodes[i]).is_some())
                }
                _ => false,
            });
            let rename = self
                .renaming
                .as_ref()
                .filter(|f| f.r.win == id && f.at == FieldAt::Window)
                .map(|f| f.input.clone());
            let msg_edit = (self.msg_edit.as_ref())
                .filter(|e| e.win() == id)
                .zip(edit_at)
                .map(|(e, at)| (at, e.editor.clone(), e.mode()));
            let about_edit = self
                .about_edit
                .as_ref()
                .filter(|e| e.win() == id)
                .map(|e| e.editor.clone());
            let in_box = has_box && self.in_box;
            let perm_reply = self
                .perm_reply
                .as_ref()
                .filter(|r| r.win == id)
                .map(|r| r.input.clone());
            let status = status.clone().filter(|_| full);
            if (full || self.controls.follows(line))
                && let Source::Live(l) = &self.source
            {
                let tip = l.daemon_window.get(&id).map_or(line as NodeId, |w| w.tip);
                (self.controls).follow(line, tip, || l.model.inherited_options(tip));
            }
            if let Body::Thread { items, .. } = &v.win.body
                && self.controls.has_unsent_pick(line)
            {
                if items.is_empty() {
                    self.controls.set_cache_reset(line, false);
                } else {
                    let last = self.live_ref().and_then(|l| {
                        let tip = l.daemon_window.get(&id).map_or(line as NodeId, |w| w.tip);
                        l.model.answered_last(line as NodeId, tip)
                    });
                    self.controls.weigh_cache(line, last.as_ref());
                }
            }
            let left = self.drafts.get(&line).filter(|_| !has_box);
            let chips = match full {
                true => self.controls.chips.clone(),
                false => left.map_or_default(|d| self.chips_of(&d.files)),
            };
            let mode = v.win.mode.map(|(mode, _)| mode);
            let modes = mode.and_then(|mode| self.pill_modes(id, mode));
            let next_mode = (mode.zip(modes))
                .filter(|_| !self.controls.says_bypass_off(line))
                .and_then(|(mode, of)| of.next_differs(mode));
            let chosen = self.controls.chosen(line);
            let shows = full
                || chosen
                || !chips.is_empty()
                || next_mode.is_some()
                || self.controls.has_cue(line);
            let composer_ui = match &v.win.body {
                Body::Thread {
                    composer:
                        Composer::Full {
                            model,
                            model_id,
                            effort,
                            ..
                        },
                    ..
                } if shows => {
                    let own = self.own(id, model, model_id.as_deref());
                    let mut view = self.controls.composer(line, own);
                    view.chips = chips;
                    if full {
                        view.suggest = self.slash.view();
                    } else if !chosen {
                        (view.model, view.effort) = (model.clone(), Some(effort.clone()));
                    }
                    let cues = [next_mode, view.cue.take()].into_iter().flatten();
                    let cues = cues.collect::<Vec<_>>().join(" \u{b7} ");
                    view.cue = (!cues.is_empty()).then_some(cues);
                    Some(view)
                }
                _ => None,
            };
            let can_close_chat = match v.win.is_chat() {
                true => chats >= 2,
                false => own_chats >= 2,
            };
            let panel = self.tools.panel.as_ref().filter(|p| p.win == id);
            let lit_line = panel.and_then(|p| {
                let (Source::Live(l), Body::Thread { items, .. }) = (&self.source, &v.win.body)
                else {
                    return None;
                };
                items.iter().enumerate().position(|(i, it)| {
                    let Item::ToolGroup(g) = it else {
                        return false;
                    };
                    l.node_of_item.get(&(id, i)) == Some(&p.node)
                        && g.rows.iter().any(|r| r.index == p.first)
                })
            });
            let turn_times = turn_times.remove(&id).unwrap_or_default();
            let draft = left.map(|d| d.text.as_str()).filter(|t| !t.is_empty());
            let draft = draft.map(|t| gpui::SharedString::from(t.to_string()));
            let draft = for_coming.clone().filter(|_| full).or(draft);
            let mut queue = self.live_ref().map_or_else(Vec::new, |l| {
                (l.model).folder_waits(|n| l.win_of_node.get(&n) == Some(&id))
            });
            let held = self.queue.paragraphs(line);
            let queue_stays = held.is_empty();
            queue.extend(held);
            let waits = self.waits_in(id);
            let later = self.later_in(id, cx);
            let senders = self.senders_in(&v.win.body);
            let in_the_middle = self.in_the_middle(id);
            let queue_slide = self.queue_slide.get(&line).copied().unwrap_or(0);
            let on = on_event.clone();
            let pictures = self.pictures.clone();
            let kept_talk = self.kept_talk.clone();
            let drawn_files = (self.live_ref()).map(|l| l.model.docked_files.drawn.clone());
            let stood =
                (v.win.side.key().filter(|_| !self.windows.contains_key(&id))).is_some_and(|k| {
                    (self.windows.values()).any(|e| e.read(cx).win.side.key() == Some(k))
                }) || (self.carrying.as_ref()).is_some_and(|c| c.lands_loose(id));
            let tab_row =
                (v.win.side.key()).map_or_default(|k| self.side_rows.entry(k).or_default().clone());
            let entity = self
                .windows
                .entry(id)
                .or_insert_with(|| {
                    cx.new(|_| {
                        let mut t = ThreadWindow::new(v.win.clone(), on);
                        t.pictures = Some(pictures);
                        t.drawn_files = drawn_files.unwrap_or_default();
                        t.tab_row = tab_row;
                        t.talk.kept = kept_talk;
                        if stood {
                            t.stand();
                        }
                        t
                    })
                })
                .clone();
            let nodes = self.nodes_of_rows(id, &v.win.body);
            let lasting: Vec<_> = (self.live_ref()).map_or_default(|l| {
                let lasting = |n: &Option<NodeId>| n.map(|n| l.model.lasting(n));
                nodes.iter().map(lasting).collect()
            });
            let reply_meta: Option<Vec<crate::chat::window::ReplyMeta>> =
                match (&self.source, &v.win.body) {
                    (Source::Live(l), Body::Thread { items, .. }) => Some(
                        (0..items.len())
                            .map(|i| {
                                let Some(nid) = nodes[i] else {
                                    return Default::default();
                                };
                                let Some(n) = l.model.message(nid) else {
                                    return Default::default();
                                };
                                let goes_on = (i + 1..items.len())
                                    .take_while(|&j| nodes[j] == nodes[i])
                                    .any(|j| matches!(items[j], Item::Assistant { .. }));
                                crate::chat::window::ReplyMeta {
                                    hidden: n.content.hidden,
                                    edited: !goes_on
                                        && n.content
                                            .display_text
                                            .as_deref()
                                            .is_some_and(|s| !s.is_empty()),
                                    showing_original: l.ui.reply_show_orig.contains(&nid),
                                    sent: (l.model.went_out_at(nid))
                                        .map(|at| l.model.moment().local_time(at)),
                                }
                            })
                            .collect(),
                    ),
                    _ => None,
                };
            let branch_from =
                crate::derive::branch_point(&self.scene.windows, &self.scene.links, id)
                    .map(|b| b.2);
            let until = self.cut_lines.get(&id).copied().unwrap_or(0.);
            let lines_left = (until - self.now_ms()).max(0.) / 1e3;
            entity.update(cx, |t, cx| {
                t.lines_left = std::time::Duration::from_secs_f64(lines_left);
                let mut changed = t.apply(v, selected, cursor);
                changed |= t.figures.borrow_mut().set_out(&figures_out);
                changed |= std::mem::replace(&mut t.draws_figures, draws_figures) != draws_figures;
                changed |= std::mem::replace(&mut t.talk.how, agent_talk) != agent_talk;
                changed |= std::mem::replace(&mut t.talk.line, line) != line;
                changed |=
                    std::mem::replace(&mut t.talk.in_the_middle, in_the_middle) != in_the_middle;
                changed |= std::mem::replace(&mut t.behind_hub, behind_hub) != behind_hub;
                let muted = selected && self.scene.views_lit;
                if t.muted != muted {
                    t.muted = muted;
                    changed = true;
                }
                t.arm_hold(cx);
                if t.nodes != nodes {
                    t.nodes = nodes;
                    changed = true;
                }
                if t.lasting != lasting {
                    t.lasting = lasting;
                    changed = true;
                }
                let had_box = t.input.is_some();
                if t.input.as_ref().map(Entity::entity_id) != input.as_ref().map(Entity::entity_id)
                {
                    t.input = input;
                    changed = true;
                }
                if t.rename.as_ref().map(Entity::entity_id)
                    != rename.as_ref().map(Entity::entity_id)
                {
                    t.rename = rename;
                    changed = true;
                }
                if t.named != named {
                    t.named = named;
                    changed = true;
                }
                changed |= t.set_about_edit(about_edit);
                changed |= t.set_msg_edit(msg_edit);
                if t.status != status {
                    t.status = status;
                    changed = true;
                }
                if t.composer_ui != composer_ui {
                    t.composer_ui = composer_ui;
                    changed = true;
                }
                if t.turn_times != turn_times {
                    t.turn_times = turn_times;
                    changed = true;
                }
                if t.draft != draft {
                    if !had_box {
                        t.box_scroll.scroll_to_bottom();
                    }
                    t.draft = draft;
                    changed = true;
                }
                if (&t.queue, t.queue_stays) != (&queue, queue_stays) {
                    (t.queue, t.queue_stays) = (queue, queue_stays);
                    changed = true;
                }
                changed |= t.set_waits(waits);
                changed |= t.set_later(later);
                if t.senders != senders {
                    t.senders = senders;
                    changed = true;
                }
                if t.queue_slide != queue_slide {
                    t.queue_slide = queue_slide;
                    changed = true;
                }
                if t.perm_reply.as_ref().map(Entity::entity_id)
                    != perm_reply.as_ref().map(Entity::entity_id)
                {
                    t.perm_reply = perm_reply;
                    changed = true;
                }
                if t.in_box != in_box {
                    t.in_box = in_box;
                    changed = true;
                }
                if let Some(rm) = reply_meta
                    && t.reply_meta != rm
                {
                    t.reply_meta = rm;
                    changed = true;
                }
                if t.branch_from != branch_from {
                    t.branch_from = branch_from;
                    changed = true;
                }
                if t.modes != modes {
                    t.modes = modes;
                    changed = true;
                }
                if t.lit_line != lit_line {
                    t.lit_line = lit_line;
                    changed = true;
                }
                if t.can_close_chat != can_close_chat {
                    t.can_close_chat = can_close_chat;
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            });
        }
        self.follow_notes(cx);
        cx.notify();
    }
}

impl Workbench {
    fn status_at(&self, win: Option<WinId>) -> Option<(String, Tone)> {
        let l = self.live_ref()?;
        let scope = l.model.status_scope();
        let here = scope.is_none_or(|n| l.win_of_node.get(&n).copied() == win);
        let tone = match l.model.status_is_error() {
            true => Tone::Failed {
                folder: l.model.folder_in_status().map(str::to_owned),
            },
            false
                if l.model.says_who_left()
                    || l.model.says_no_room()
                    || l.model.says_wiped()
                    || l.model.says_now_a_chat() =>
            {
                Tone::News
            }
            false if self.clock_says(&l.model.status) => Tone::Answer,
            false => Tone::Said,
        };
        let sign = l.model.box_sign();
        let said = (here && !l.model.status.is_empty())
            .then(|| (l.model.status_lines(), tone))
            .or_else(|| sign.map(|words| (words.to_owned(), Tone::Said)));
        let also_open = l.model.says_also_open();
        let goes_first = match &said {
            Some((_, Tone::Failed { .. })) => true,
            Some((_, Tone::Answer)) => !also_open,
            _ => false,
        };
        if goes_first || !l.model.connected {
            return said;
        }
        let line = win.map(|win| l.line_in(win));
        let chat = line
            .filter(|line| *line != EMPTY_WIN)
            .map(|line| line as NodeId);
        let repos = line.and_then(|_| l.model.repos_shown(chat));
        let gone = repos
            .filter(|_| sign.is_none())
            .and_then(|repos| crate::derive::gone_words(&repos));
        if let Some(words) = gone {
            return Some((words, Tone::Blocked));
        }
        match also_open {
            true => Some(("Also open in a terminal".into(), Tone::AlsoOpen)),
            false => said,
        }
    }

    pub(crate) fn crumb_title(
        &self,
        window: &mut Window,
        cx: &App,
    ) -> (Option<gpui::SharedString>, f32) {
        let win = (self.scene.windows.iter())
            .find(|w| Some(w.id) == self.scene.selected && w.pane != Some(WindowKind::Branch));
        let title = win.and_then(|w| self.windows.get(&w.id)?.read(cx).clear_title());
        if title.is_some() {
            window.request_animation_frame();
        }
        title.unwrap_or((None, 1.))
    }

    pub(crate) fn held_titles(&self, cx: &App) -> HashMap<NodeId, gpui::SharedString> {
        (self.scene.sections.iter())
            .filter_map(|s| {
                let chat = s.tiled.as_ref()?.chat;
                let (old, _) = self.windows.get(&(chat as WinId))?.read(cx).clear_title()?;
                Some((chat, old?))
            })
            .collect()
    }
}
