//! Model to scene: refresh, derive, follow the selection and sync the window entities.

use super::*;
use crate::app::ui_state::{ComposerView, UiAction};
use crate::canvas::section;
use crate::chat::pane::WindowKind;
use crate::derive::{Scope, derive_changed};
use crate::state::side_windows::SideKind;
use clerse_protocol::SectionLayout;

/// What the camera follows (`camera::Follow`): the selected window `win` of `l` at `rect`.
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
    /// A folded chat that is written in, or that a left popup opens from, unfolds first (UX page
    /// `unfoldFirst`): both belong to what the fold hides.
    fn unfold_asked(&mut self) {
        if self.ui.folded_chats.is_empty() {
            return;
        }
        let m = &self.model;
        let chat = match (
            m.side_list(),
            m.left_popup.is_some() || m.mode == Mode::Insert,
        ) {
            (Some(key), _) => Some(key.owner),
            (None, true) => (m.selected)
                .and_then(|n| self.win_of_node.get(&n))
                .map(|w| *w as NodeId),
            (None, false) => None,
        };
        if let Some(chat) = chat {
            self.ui.folded_chats.remove(&chat);
        }
    }

    /// The first chat of a workspace whose "New chat" the user had arranged takes its box over,
    /// as on the page where both are one window. A chat with a stored place keeps it.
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

    /// A chat was just made: its section goes under the others and is stored there, so it stays
    /// put (`section::below`). Its box there; `None` when it already has a stored place (a chat
    /// reopened) or is the only one.
    fn place_new_chat(&mut self, new: &section::Drawn, all: &[section::Drawn]) -> Option<Rect> {
        let saved = &self.model.layout.as_ref()?.sections;
        if saved.iter().any(|s| s.root == new.layout.root) {
            return None;
        }
        let others: Vec<_> = (saved.iter().cloned())
            .chain(all.iter().map(|s| s.layout.clone()))
            .collect();
        let at = section::below(&new.layout, &others)?;
        let frame = section::footprint(&at);
        // Nothing was there before it: no undo step, and no earlier place to keep.
        let calls = self.model.arrange(&[], &[at], None);
        self.send_all(calls);
        self.dirty = true;
        Some(frame)
    }
}

impl Workbench {
    /// Camera, wheel, drag and the canvas toggles act only while the canvas is shown, so its
    /// pan, zoom and folded chats are as they were after a round trip through the menu.
    pub(crate) fn on_canvas(&self) -> bool {
        self.view() == View::Canvas
    }

    /// Re-derive what the current view shows from the model if anything changed (at most once
    /// per frame).
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        // UI-only steps an undo / redo handed back (hide / show children).
        let steps = match &mut self.source {
            Source::Live(l) => std::mem::take(&mut l.model.local_steps),
            _ => vec![],
        };
        for s in steps {
            self.apply_local(s, cx);
        }
        // What is held was taken from another canvas than the stored one that is here now: let
        // go of it there, it would go over the stored one.
        if (self.live_mut()).is_some_and(|l| std::mem::take(&mut l.model.layout_came)) {
            self.cancel_hold();
            self.drop_carry(cx);
        }
        self.settle_coming(cx);
        self.place_new_view(cx);
        self.place_arrived();
        self.return_refused_asks(cx);
        self.say_clear_refused(cx);
        self.close_after_clear(cx);
        // The chat's commands may have arrived (`chat.commands`, `chat_commands_updated`).
        self.slash_refresh();
        let now_ms = self.now_ms();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let open = (self.controls.open).and_then(|(m, line)| (m == Menu::Context).then_some(line));
        if std::mem::replace(&mut l.ui.context_open, open) != open {
            l.dirty = true; // it says how old its numbers are
        }
        let Some(mut scope) = l.take_change() else {
            return;
        };
        let editing = (self.msg_edit.as_ref())
            .filter(|e| e.mode() == clerse_theme::components::EditMode::ReplyEdit)
            .map(|e| e.node());
        l.look(self.in_front);
        if std::mem::replace(&mut l.ui.reply_editing, editing) != editing
            || std::mem::take(&mut l.dirty)
        {
            scope = Scope::All;
        }
        self.from_hub |= l.model.view == View::Menu;
        l.unfold_asked();
        l.hand_over_new_chat_box();
        let t = std::time::Instant::now();
        let now = unix_ms();
        let mut d = derive_changed(&l.model, &l.ui, now, &scope);
        #[cfg(test)]
        if scope != Scope::All {
            crate::derive::assert_whole(&d, &l.model, &l.ui, now);
        }
        // The user went to a message that is behind a counter (undo, a jump, a request): it is
        // flipped to. One that got there while it was selected is left instead (below).
        if let Some(sel) = l.model.selected
            && d.hidden.contains(&sel)
            && l.was_selected
                .is_some_and(|w| w != sel && l.model.index_of(w).is_some())
            && let Some(&line) = d.folded.get(&sel).or(d.win_of_node.get(&sel))
            && l.ui.reveal(&d.docks, line as NodeId)
        {
            d = derive(&l.model, &l.ui, unix_ms());
        }
        l.was_selected = l.model.selected;
        l.ui.keep_homes(&d);
        // (An owner whose message went is kept: the View may still stand.)
        l.ui.view_owners
            .extend(d.view_owners.iter().map(|(v, o)| (*v, o.clone())));
        if l.model.layout.is_some() || !l.model.nodes.is_empty() {
            l.ui.retain_nodes(&l.model.nodes);
        }
        // A tile came or went in the selected chat's section since the last derive (not the
        // saved canvas arriving): the camera fits the section on the next frame.
        let selected = (d.scene.windows.iter())
            .find(|w| Some(w.id) == d.scene.selected)
            .and_then(|w| w.section);
        let now = (d.sections.iter()).find(|s| Some(s.id) == selected);
        let mut tile_fit = false;
        if l.canvas_shown
            && let Some(s) = now
        {
            // A chat came or went: keep the zoom. A tile did: fit anew.
            let left = l.model.left;
            let shown = section::chats_changed(&l.sections, &d.sections, s, &l.closed_chats, left);
            if let Some(f) = shown {
                // The answer may be here before the next frame: the wait for it is over too.
                if l.model.left.take().is_some() {
                    self.keep_camera = false;
                }
                // Only a chat that just appeared is placed: closing one moves no other, a
                // reopened one goes back to its row, and the "New chat" window (shown once the
                // last chat closed) is no chat, so no place of its own is stored.
                let root = s.layout.root;
                let new = root != crate::derive::NO_CHAT
                    && !l.closed_chats.contains(&root)
                    && !l.sections.iter().any(|w| w.layout.root == root);
                let placed = new.then(|| l.place_new_chat(s, &d.sections)).flatten();
                self.section_fit = Some((placed.unwrap_or(f), true));
            } else if let Some(f) = section::refitted(&l.sections, s) {
                self.section_fit = Some((f, false));
                tile_fit = true;
            }
        }
        if self.keep_camera {
            self.section_fit = None;
        }
        // The chat a branch was cut from by `/clear` closed: the branch has a section now, which
        // goes under the others as a new chat's does, selected or not.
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
        // What is open now is what the section is from here on: a stored one is stored again (no
        // undo step), so the next launch finds it as it was left.
        let held = l.ui.section_hold.is_some() || !l.ui.peeked.is_empty();
        if l.canvas_shown && !held {
            let changed: Vec<SectionLayout> = (d.sections.iter())
                .filter(|s| {
                    let was = l.sections.iter().find(|w| w.layout.root == s.layout.root);
                    was.is_some_and(|w| w.open != s.open && w.layout != s.layout)
                })
                .map(|s| s.layout.clone())
                .collect();
            // (`send_all` with nothing to send would re-derive forever.)
            let calls = l.model.restore_sections(changed);
            if !calls.is_empty() {
                l.send_all(calls);
            }
            let calls = l.model.keep_orphans(&d.sections, &d.view_owners);
            if !calls.is_empty() {
                l.send_all(calls);
            }
            l.ui.keep_laid(&l.model, &d);
        }
        l.canvas_shown = l.model.layout.is_some();
        // A section that changed by itself glides there (`canvas::motion`).
        let tiles_changed = (d.sections.iter()).any(|s| {
            (l.sections.iter())
                .find(|w| w.layout.root == s.layout.root)
                .is_some_and(|w| !w.same_tiles(s) || w.views != s.views)
        });
        let arrival = crate::canvas::motion::Arrival {
            roots: (d.sections.iter()).map(|s| (s.id, s.layout.root)).collect(),
            stored: l.model.layout.as_ref().map(|c| c.sections.as_slice()),
            tiles_changed,
            held: self.win_hold.is_some() || l.ui.section_hold.is_some(),
        };
        self.motion.arrived(&d.scene, arrival, now_ms, glide_ms);
        l.sections = d.sections;
        if let Some(c) = &mut self.carrying {
            c.stale();
        }
        l.closed_chats = l.model.closed_roots();
        l.derives += 1;
        l.derive_ms = Some(t.elapsed().as_secs_f64() * 1e3);
        let mut scene = d.scene;
        scene.inbox = l.model.permissions.len() as u32;
        // "Moved" is a different message, not a different item index: folding tool lines
        // shifts the indices under a cursor that has not moved.
        let at = |m: &HashMap<(WinId, usize), NodeId>, c: Option<(WinId, usize)>| {
            c.map(|c| (c.0, m.get(&c).copied()))
        };
        let was = at(&l.node_of_item, self.cursor);
        l.node_of_item = d.node_of_item;
        l.win_of_node = d.win_of_node;
        l.request_of_item = d.request_of_item;
        l.note_cards();
        // The selection may have gone to another chat: its card has just become the one with keys.
        l.sync_guard();
        l.title_key = d.title_key;
        l.daemon_window = d.daemon_window;
        l.docks = d.docks;
        l.counters_of = d.counters_of;
        l.folded = d.folded;
        l.sides = d.sides;
        l.model.in_place = d.in_place;
        // A selection inside an attempt that is not shown (a retry made elsewhere, a reload), or in
        // what a flip put behind a counter, moves to the window's shown line (below, once the scene
        // is in place).
        let hidden_sel = (l.model.selected)
            .filter(|s| d.hidden.contains(s))
            .and_then(|s| l.win_of_node.get(&s).copied());
        l.hidden = d.hidden;
        // A window's stored mode (its pill) and its head are the daemon's: read them when a
        // window's chain first shows with that tip (a new message, or a retry shown, may be
        // another daemon window).
        let mut asks: Vec<clerse_protocol::Call> = (scene.windows.iter())
            .filter(|w| w.mode.is_some())
            .filter_map(|w| l.daemon_window.get(&w.id))
            .filter_map(|dw| l.model.mode_request(dw.tip))
            .collect();
        // So are a chat's subagents and background shells (its windows share the one read).
        let of_chats = |w: &&Win| w.mode.is_some() && l.daemon_window.contains_key(&w.id);
        for w in scene.windows.iter().filter(of_chats) {
            let win = w.id as NodeId;
            asks.extend(l.model.agents_request(win));
            asks.extend(l.model.shells_request(win));
        }
        asks.extend(l.model.folder_request(l.now_ms()));
        // An agent whose tab shows has its own chat read; one with an open tab keeps it.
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
        // A shell whose tab shows was looked at, and its output is read.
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
        l.ask(asks);
        let now = at(&l.node_of_item, d.cursor);
        let moved = now != was;
        // The selection followed a turn that just started onto its reply (not the user's move):
        // the window follows the stream instead of scrolling to where the reply begins. Taken
        // once, so a later move onto the same reply (its chat closed and reopened) is a plain
        // move again.
        let followed =
            moved && l.model.followed.is_some() && now.and_then(|(_, n)| n) == l.model.followed;
        if followed {
            l.model.followed = None;
        }
        // Another window than before: it stands where it was left, unless a message in it was asked for.
        let named = l.model.named.take();
        let came = now.map(|(w, _)| w) != was.map(|(w, _)| w)
            && (named.is_none() || named != now.and_then(|(_, n)| n));
        self.cursor = d.cursor;
        let clicked = std::mem::take(&mut self.clicked);
        // The selection following a turn onto its reply marks nothing (only j / k does).
        if followed {
            self.cursor_shown = false;
        }
        // A window shown for the first time (opened, reopened, a workspace loaded) starts at its
        // tail (`Win::scroll_end`), wherever the selection sits in it: a cursor arriving with it
        // is not a move to scroll to.
        let fresh = self
            .cursor
            .is_some_and(|(w, _)| !self.windows.contains_key(&w));
        // `/clear` cut these loose: what plays in the cleared window waits for their lines.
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
        self.scene = scene;
        // A tile came or went: the camera leaves room for what stands beside it.
        if tile_fit && let Some((f, keep)) = self.section_fit.take() {
            self.section_fit = Some((self.box_with_sides(f), keep));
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
                self.scroll_to(w, i, cx);
            }
        }
    }

    /// Live: keep the selected window in view and centre a fresh project (`camera::Follow`).
    pub(crate) fn follow(&mut self, c: Rect) {
        let section = self.selected_section();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(sel) = self.scene.selected else {
            return;
        };
        let Some(r) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == sel)
            .map(|w| w.rect)
        else {
            return;
        };
        let t = follow_target(l, sel, r, section);
        // A window held by the pointer: the camera does not chase it (`Follow::track`). Nor in
        // full screen: the camera stays where the expand put it (artifact `refill`, a no-op).
        let still = std::mem::take(&mut self.keep_camera);
        let held = self.win_hold.is_some() || self.in_hand() || still;
        let Source::Live(l) = &mut self.source else {
            return;
        };
        if held || self.scene.is_expanded() {
            l.follow.track(t);
            return;
        }
        // Follow acts on where the camera is going, not where a glide has got to.
        let cam = self.glide.map_or(self.camera, |g| Camera {
            pan: point(g.to.0.0, g.to.0.1),
            zoom: g.to.1,
        });
        let minimap = self.scene.minimap;
        let stepped = l
            .follow
            .step(t, (cam.pan.x, cam.pan.y), cam.zoom, c, minimap);
        // Fitted on opening: resizes keep fitting until the camera moves for another reason.
        let fitted = stepped.is_some() && l.follow.fitted;
        let ((pan, zoom), moved) = (
            stepped.unwrap_or(((cam.pan.x, cam.pan.y), cam.zoom)),
            stepped.is_some(),
        );
        if moved {
            self.camera_auto = fitted;
            let ms = if fitted {
                motion::SLOW_MS
            } else {
                motion::BASE_MS
            };
            let was = crate::popups::cam_of(self.target_camera());
            self.glide_to(pan, zoom, ms);
            self.hold_side_view(was);
        }
    }

    /// Push scene state into the window entities (creating missing ones, dropping stale ones);
    /// only windows whose view changed are notified. The drafts move with the composer.
    pub(crate) fn sync(&mut self, cx: &mut Context<Self>) {
        self.change_workspace(cx);
        self.place_unsent(cx);
        self.settle_expanded(cx);
        // A card flying into its window's symbol is drawn until it is there.
        let ids: HashSet<WinId> = (self.windows.keys().copied())
            .filter(|id| self.motion.keeps(*id))
            .chain(self.scene.windows.iter().map(|w| w.id))
            // The hidden tabs of an agents window: each keeps its scroll.
            .chain(self.side_tabs())
            .collect();
        // A field whose chat went away (closed, another project) has nowhere to be drawn.
        if self
            .about_edit
            .as_ref()
            .is_some_and(|e| !ids.contains(&e.win()))
        {
            self.about_edit = None;
        }
        // The edited message's item in its window; the editor closes when the message is no longer
        // drawn there (its chat went away, or the pill flipped to another attempt). Its bubble,
        // not a `/clear` divider above it that belongs to the same node.
        let edit_at = match (&self.msg_edit, &self.source) {
            (Some(e), Source::Live(l)) => {
                let items = (self.scene.windows.iter())
                    .find(|w| w.id == e.win())
                    .and_then(|w| match &w.body {
                        Body::Thread { items, .. } => Some(items),
                        _ => None,
                    });
                items.and_then(|items| {
                    // A reply in pieces: its last, where its whole text goes while edited.
                    (0..items.len()).rev().find(|&i| {
                        matches!(items[i], Item::User { .. } | Item::Assistant { .. })
                            && l.node_of_item.get(&(e.win(), i)) == Some(&e.node())
                    })
                })
            }
            _ => None,
        };
        // While its workspace loads nothing is drawn yet.
        let drawn = |l: &Live| !l.dirty && l.model.nodes_of == l.model.project;
        if edit_at.is_none() && self.live_ref().is_none_or(drawn) {
            self.msg_edit = None;
        }
        self.keep_steps(&ids, cx);
        self.windows.retain(|id, _| ids.contains(id));
        self.hidden.retain(|id| ids.contains(id));
        if let Source::Live(l) = &self.source {
            (self.side_rows).retain(|k, _| l.ui.sides.get(*k).is_some());
        }
        if let Source::Live(l) = &self.source
            && (l.model.layout.is_some() || !l.model.nodes.is_empty())
        {
            let live_nodes: HashSet<WinId> = l.model.nodes.iter().map(|n| n.id as WinId).collect();
            let keep = |id: WinId| ids.contains(&id) || live_nodes.contains(&id);
            self.history.retain(|&id, _| keep(id));
            self.queue_slide.retain(|&id, _| keep(id));
            self.controls.retain(keep);
        }
        self.last.borrow_mut().retain(|a, _| match a {
            Anchor::Msg(w, _) | Anchor::Icon(w, _, _) | Anchor::Body(w) => ids.contains(w),
        });
        // The window with the text box, and the line it is of (a docked branch shown in place has
        // its own).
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
        // Before the chips are drawn: they move with the text.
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
        // A popover stands on its line's box: with that gone nothing shows it, and it would still take
        // the keys and the clicks.
        let open = self.controls.open.map(|(_, line)| line);
        if open.is_some_and(|line| self.composer_win != Some(line)) {
            self.controls.apply(UiAction::Close);
        }
        self.input_win = box_at.filter(|_| coming.is_none());
        // A status pinned to a node (its turn) shows only in that node's window.
        let (status, status_win) = match &self.source {
            Source::Live(l) => (
                (!l.model.status.is_empty())
                    .then(|| (l.model.status.clone(), l.model.status_is_error())),
                l.model
                    .status_scope()
                    .map(|n| l.win_of_node.get(&n).copied()),
            ),
            Source::Fixture { .. } => (None, None),
        };
        let for_coming = self.typed_for_coming(cx);
        let shown = self.cursor_shown;
        self.sync_chips(cx);
        self.sync_pictures(cx);
        if let Source::Live(l) = &self.source {
            self.controls.set_accounts(&l.model.accounts);
        }
        let this = cx.entity().downgrade();
        let on_event: EventHandler = Rc::new(move |ev, w, cx| {
            this.update(cx, |t, cx| t.win_event(ev, w, cx)).ok();
        });
        // The last chat has no x (UX page: `chats.length > 1`). A branch cut loose is no chat of
        // its own there, but its x is the only way to put it away.
        let open = |own: fn(&crate::canvas::scene::Win) -> bool| {
            let of = |w: &&_| own(w) && w.id != crate::derive::EMPTY_WIN;
            self.scene.windows.iter().filter(of).count()
        };
        let (chats, own_chats) = (open(|w| w.is_chat()), open(|w| w.is_own_chat()));
        // Looked up per item below: built once per sync, not searched per item per window.
        let (mut turn_times, node_at) = match &self.source {
            Source::Live(l) => (
                l.turn_times(),
                (l.model.nodes.iter().enumerate())
                    .map(|(i, n)| (n.id, i))
                    .collect::<HashMap<_, _>>(),
            ),
            Source::Fixture { turn_times, .. } => (turn_times.clone(), Default::default()),
        };
        for v in window_views(&self.scene, &self.hidden) {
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
            // Its tile shows its name, not its kind's word: the user named it there.
            let named = self.live_ref().is_some_and(|l| match l.title_key.get(&id) {
                Some(crate::derive::TitleKey::Chat(n) | crate::derive::TitleKey::Branch(n)) => {
                    (node_at.get(n))
                        .is_some_and(|&i| crate::derive::tab_name(&l.model.nodes[i]).is_some())
                }
                Some(k) => l.ui.titles.contains_key(k),
                None => false,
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
            let status = if full && status_win.is_none_or(|w| w == Some(id)) {
                status.clone()
            } else {
                None
            };
            let composer_ui = match &v.win.body {
                Body::Thread {
                    composer: Composer::Full { model, .. },
                    ..
                } if full => {
                    if let Source::Live(l) = &self.source
                        && !self.controls.chosen(line)
                    {
                        // From its last message: a chat may have changed its model on the way.
                        let tip = l.daemon_window.get(&id).map_or(line as NodeId, |w| w.tip);
                        self.controls.seed(line, l.model.inherited_options(tip));
                    }
                    Some(ComposerView {
                        suggest: self.slash.view(),
                        ..self.controls.composer(line, self.own(id, model))
                    })
                }
                _ => None,
            };
            // A box that is left keeps naming what was picked in it.
            let picked = match &v.win.body {
                Body::Thread {
                    composer: Composer::Full { model, .. },
                    ..
                } if !full && self.controls.chosen(line) => {
                    Some(self.controls.names(line, self.own(id, model)))
                }
                _ => None,
            };
            let can_close_chat = match v.win.is_chat() {
                true => chats >= 2,
                false => own_chats >= 2,
            };
            // The line whose panel is open stays lit (UX page `.tsel`).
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
            // A box that is left keeps showing its words, as each window's own field does on the page.
            let draft = (self.drafts.get(&line).filter(|_| !has_box))
                .map(|d| d.text.as_str())
                .filter(|t| !t.is_empty());
            let draft = draft.map(|t| gpui::SharedString::from(t.to_string()));
            let draft = for_coming.clone().filter(|_| full).or(draft);
            let queue = self.queue.paragraphs(line);
            let queue_slide = self.queue_slide.get(&line).copied().unwrap_or(0);
            let anchors = self.anchors.clone();
            let on = on_event.clone();
            let pictures = self.pictures.clone();
            // Another tab of its agents window was there: this one does not come in.
            let stood =
                (v.win.side.key().filter(|_| !self.windows.contains_key(&id))).is_some_and(|k| {
                    (self.windows.values()).any(|e| e.read(cx).win.side.key() == Some(k))
                });
            let tab_row = (v.win.side.key())
                .map(|k| self.side_rows.entry(k).or_default().clone())
                .unwrap_or_default();
            let entity = self
                .windows
                .entry(id)
                .or_insert_with(|| {
                    cx.new(|_| {
                        let mut t = ThreadWindow::new(v.win.clone(), anchors, on);
                        t.pictures = Some(pictures);
                        t.tab_row = tab_row;
                        if stood {
                            t.stand();
                        }
                        t
                    })
                })
                .clone();
            let nodes: Vec<_> = match (&self.source, &v.win.body) {
                (Source::Live(l), Body::Thread { items, .. }) => (0..items.len())
                    .map(|i| l.node_of_item.get(&(id, i)).copied())
                    .collect(),
                _ => vec![],
            };
            let reply_meta: Option<Vec<crate::chat::window::ReplyMeta>> =
                match (&self.source, &v.win.body) {
                    (Source::Live(l), Body::Thread { items, .. }) => Some(
                        (0..items.len())
                            .map(|i| {
                                let Some(nid) = l.node_of_item.get(&(id, i)).copied() else {
                                    return Default::default();
                                };
                                let n = node_at.get(&nid).map(|&k| &l.model.nodes[k]);
                                let Some(n) = n.or_else(|| l.model.message(nid)) else {
                                    return Default::default();
                                };
                                // One "edited" mark per reply, after its last words.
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
                                }
                            })
                            .collect(),
                    ),
                    _ => None,
                };
            let mut modes = v.win.mode.and_then(|_| self.modes(id));
            if let (Some((mode, _)), Some(of)) = (v.win.mode, &mut modes)
                && let Some(l) = self.live_ref()
                && let Some(dw) = l.daemon_window.get(&id)
            {
                of.not_its_bypass = l.model.mode_on(dw.head, of.driver) != mode;
            }
            let branch_from =
                crate::derive::branch_point(&self.scene.windows, &self.scene.links, id)
                    .map(|b| b.2);
            let until = self.cut_lines.get(&id).copied().unwrap_or(0.);
            let lines_left = (until - self.now_ms()).max(0.) / 1e3;
            entity.update(cx, |t, cx| {
                t.lines_left = std::time::Duration::from_secs_f64(lines_left);
                let mut changed = t.apply(v, selected, cursor);
                let muted = selected && self.scene.views_lit;
                if t.muted != muted {
                    t.muted = muted;
                    changed = true;
                }
                // A /clear or a fold starts a hold: time its end now, from the state change.
                t.arm_hold(cx);
                if t.nodes != nodes {
                    t.nodes = nodes;
                    changed = true;
                }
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
                if t.picked != picked {
                    t.picked = picked;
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
                    t.draft = draft;
                    changed = true;
                }
                if t.queue != queue {
                    t.queue = queue;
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
        cx.notify();
    }
}

/// What stands round a window while `/clear` plays in it.
impl Workbench {
    /// The crumb's chat title and how strongly it shows ([`ThreadWindow::clear_title`]).
    /// Asks for frames itself: the window may be off screen, where it draws none.
    pub(crate) fn crumb_title(
        &self,
        window: &mut Window,
        cx: &App,
    ) -> (Option<gpui::SharedString>, f32) {
        // A branch's crumb names its chat, which its own clear does not touch.
        let win = (self.scene.windows.iter())
            .find(|w| Some(w.id) == self.scene.selected && w.pane != Some(WindowKind::Branch));
        let title = win.and_then(|w| self.windows.get(&w.id)?.read(cx).clear_title());
        if title.is_some() {
            window.request_animation_frame();
        }
        title.unwrap_or((None, 1.))
    }

    /// The sections whose title waits for the old thread to be gone.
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
