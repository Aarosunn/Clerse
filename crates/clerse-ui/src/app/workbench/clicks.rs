//! Clicks: rail, drawer, crumb, windows, attachments and the buttons under items.

use crate::state::side_windows::{SideKey, SideKind};
use clerse_theme::motion::FLASH_TOOL_MS;
use clerse_theme::tokens::ACCENT_TEXT;

use super::*;
use crate::chat::queue::Message;
use crate::chat::window::{RowHit, RowId};
use crate::terminal_text::shown;

impl Workbench {
    /// Rail buttons. Add opens the drawer, `?` the keys sheet, the logo and Clerse the Hub;
    /// Waiting and Settings open their sheet alone over the canvas.
    pub(crate) fn rail(&mut self, a: ui::RailAction, window: &mut Window, cx: &mut Context<Self>) {
        use ui::RailAction as R;
        match a {
            // `+` opens the Add drawer (ctrl-n and the menu's "Add a workspace" still add one).
            R::New => {
                if self.on_canvas() {
                    if self.add_open {
                        self.close_add(cx);
                    } else {
                        self.add_open = true;
                        self.add_leaving = false;
                        self.leave_box(window, cx);
                    }
                    cx.notify();
                }
                return;
            }
            R::Keys => {
                // Out of the box first: the next key closes the sheet, it is not text.
                self.leave_box(window, cx);
                if let Some(l) = self.live_mut() {
                    l.model.help = !l.model.help;
                    cx.notify();
                }
                return;
            }
            // The logo and Clerse are the crumb's workspace name: one path to the menu home.
            R::Home | R::Clerse => return self.crumb_home(window, cx),
            R::Inbox | R::Settings => {}
        }
        // A click is explicit, unlike a key typed into the composer: leave the composer (the draft
        // stays) and act (F verify4 25b/25d).
        self.leave_box(window, cx);
        self.model_step("tab", window, cx);
        if let Some(l) = self.live_mut()
            && l.model.view == View::Menu
        {
            match a {
                R::Inbox => {
                    let live = l.model.menu_live(0);
                    crate::hub::live::open_waiting(&mut l.model.menu, &live);
                }
                R::Settings => crate::hub::live::open_settings(&mut l.model.menu, None),
                _ => {}
            }
            // Alone over the canvas: closing the sheet closes the Hub (menu.js `S.only`).
            l.model.menu.alone = true;
            cx.notify();
        }
    }

    /// A click elsewhere takes the keys from the field that has them, and does no more. It is no Esc
    /// ([`Self::focus_canvas`]), which answers what waits: it declines a question, says "not now" for
    /// the folder, drops a new name.
    pub(crate) fn leave_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        if let Some(l) = self.live_mut() {
            l.model.leave_box();
        }
        self.after_model(window, cx);
    }

    /// Close the Add drawer: it slides back into the rail, then is gone.
    pub(crate) fn close_add(&mut self, cx: &mut Context<Self>) {
        if !self.add_open {
            return;
        }
        self.add_open = false;
        self.add_leaving = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(
                    clerse_theme::motion::DRAWER_OUT_MS,
                ))
                .await;
            this.update(cx, |t, cx| {
                if !t.add_open && t.add_leaving {
                    t.add_leaving = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// A row of the Add drawer: Chat starts a new root chat; Note, Image and File make a View
    /// (Image and File start empty: drop a file on it, or Choose) that is not linked and sits at
    /// the screen centre.
    pub(crate) fn add_pick(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ADD_ROWS.get(row).is_none_or(|r| r.disabled) {
            return;
        }
        self.close_add(cx);
        if ADD_ROWS[row].label == "View" {
            return self.add_views_window(cx);
        }
        self.with_live(window, cx, |l| {
            let calls = l.model.new_root_chat();
            l.send_all(calls);
        });
        cx.notify();
    }

    /// An image card's Replace button, or an empty card's Choose: pick a file and put it in the
    /// card (`viewer::fill_card`).
    pub(crate) fn pick_file_for(
        &mut self,
        win: WinId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = crate::viewer::view_of_win(win) else {
            return;
        };
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = (match rx.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                Ok(Err(e)) => {
                    let msg = format!("no file picker: {e}");
                    this.update_in(cx, |t, w, cx| {
                        t.with_live(w, cx, |l| l.model.set_error(msg))
                    })
                    .ok();
                    return;
                }
                _ => return,
            }) else {
                return;
            };
            this.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    match crate::viewer::fill_card(&mut l.model, view, &path) {
                        Ok(calls) => l.send_all(calls),
                        Err(e) => l.model.set_error(e),
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    /// Files were dropped on card `win`: the first one goes in it (`viewer::fill_card`).
    pub(crate) fn drop_files_on(
        &mut self,
        win: WinId,
        paths: &[std::path::PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(view), Some(path)) = (crate::viewer::view_of_win(win), paths.first()) else {
            return;
        };
        self.with_live(window, cx, |l| {
            match crate::viewer::fill_card(&mut l.model, view, path) {
                Ok(calls) => l.send_all(calls),
                Err(e) => l.model.set_error(e),
            }
        });
    }

    /// Crumb workspace name: the menu's home (`tab`).
    pub(crate) fn crumb_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_box(window, cx);
        self.model_step("tab", window, cx);
        if let Some(l) = self.live_mut()
            && l.model.view == View::Menu
        {
            l.model.menu.layer = crate::hub::live::Layer::None;
            l.model.menu.row = 0;
            cx.notify();
        }
    }

    /// Another workspace may be open than at the last call: what was typed and picked in the one that
    /// is left waits there. Before anything of the new one is sent or shown.
    pub(crate) fn change_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(now) = self.live_ref().map(|l| l.model.project) else {
            return;
        };
        let was = self.workspace;
        if now == was {
            return;
        }
        self.workspace = now;
        let there = now.and_then(|p| self.left.get_mut(&p));
        let there = there.map(|l| (std::mem::take(&mut l.picks), l.edit.take()));
        let (picks, edit) = there.unwrap_or_default();
        let picks = self.controls.change_picks(picks);
        let edit = std::mem::replace(&mut self.msg_edit, edit);
        // With no workspace before, what is typed is for the first.
        let Some(was) = was else { return };
        let left = self.left.entry(was).or_default();
        (left.picks, left.edit) = (picks, edit);
        // Every workspace's "New chat" is the same window: `drafts` can't tell whose it was.
        if self.composer_win.take_if(|w| *w == EMPTY_WIN).is_some() {
            let text = self.input.update(cx, |i, cx| {
                let text = i.text().to_string();
                i.fill(String::new());
                cx.notify();
                text
            });
            let files = (self.live_mut())
                .map(|l| std::mem::take(&mut l.model.attachments))
                .unwrap_or_default();
            self.left.entry(was).or_default().new_chat = Message { text, files };
        } else {
            self.move_draft(None, cx);
        }
    }

    /// The composer moved to `to` (or left): stash the input's text under the window it was
    /// typed in and bring back `to`'s own draft (or nothing). A window that is gone (a branch taken
    /// back with undo) keeps its text for when it returns. The scene is re-derived lazily (at
    /// render), so keys can land in the input before the move is seen: text typed while there was
    /// no composer window, or in the "New chat" stand-in that became the real thread, stays in the
    /// input, after `to`'s draft.
    pub(crate) fn move_draft(&mut self, to: Option<WinId>, cx: &mut Context<Self>) {
        if to == self.composer_win {
            return;
        }
        // What is in the input (a recalled prompt too) is this window's draft from here on.
        if let Some(h) = self.history.get_mut(&self.history_key()) {
            h.reset();
        }
        let text = self.input.read(cx).text().to_string();
        let from = self.composer_win.filter(|&w| w != EMPTY_WIN);
        self.composer_win = to;
        let mut files = (self.live_mut())
            .map(|l| std::mem::take(&mut l.model.attachments))
            .unwrap_or_default();
        let restored = if let Some(from) = from {
            if text.is_empty() && files.is_empty() {
                self.drafts.remove(&from);
            } else {
                let files = std::mem::take(&mut files);
                self.drafts.insert(from, Message { text, files });
            }
            to.and_then(|w| self.drafts.remove(&w)).unwrap_or_default()
        } else {
            let Some(mut draft) = to.and_then(|w| self.drafts.remove(&w)) else {
                if let Some(l) = self.live_mut() {
                    l.model.attachments = files;
                }
                return;
            };
            draft.text = Message::in_front(&draft.text, &text);
            draft.files.append(&mut files);
            draft
        };
        if let Some(l) = self.live_mut() {
            l.model.attachments = restored.files;
        }
        self.input.update(cx, |i, cx| {
            i.fill(restored.text);
            cx.notify();
        });
    }

    /// What was typed in the open workspace's "New chat" before another one was opened is back in the
    /// box, also when it has a chat by now.
    pub(crate) fn new_chat_back(&mut self, cx: &mut Context<Self>) {
        if let Some(win) = self.composer_win
            && let Some(left) = self.workspace.and_then(|p| self.left.get_mut(&p))
            && left.new_chat != Message::default()
        {
            let message = std::mem::take(&mut left.new_chat);
            self.return_to_box(win, message, cx);
        }
    }

    /// A click on window `id` (`item`: on that message, else anywhere): select it and put the
    /// message cursor on `item` or its last message, as j / k would.
    pub(crate) fn click_window(&mut self, id: WinId, item: Option<usize>, cx: &mut Context<Self>) {
        let last = match self.scene.windows.iter().find(|w| w.id == id) {
            Some(Win {
                body: Body::Thread { items, .. },
                ..
            }) if !items.is_empty() => Some((
                id,
                item.filter(|&i| i < items.len()).unwrap_or(items.len() - 1),
            )),
            _ => None,
        };
        // A click moves the cursor without a mark: the page marks only what j / k picked.
        if last.is_some() {
            self.cursor_shown = false;
        }
        // A chat's or branch's window takes the colour back from a Views window.
        if crate::viewer::view_of_win(id).is_none() {
            self.unselect_views(cx);
        }
        match &mut self.source {
            Source::Fixture { saved, .. } => {
                if let Some(c) = last {
                    self.cursor = Some(c);
                }
                select_window(&mut self.scene, id, saved);
                self.sync(cx);
            }
            Source::Live(l) => {
                // The model's selection moves to the window's last message; derive follows. A window
                // that shows none (a new branch, a cleared chat) has its line all the same.
                let node = last.and_then(|c| l.node_of_item.get(&c).copied());
                let end = || l.model.line_of(id as NodeId).map(|line| line.tip);
                if let Some(n) = node.or_else(end) {
                    l.model.select(Some(n));
                    l.dirty = true;
                    self.clicked = true;
                    cx.notify();
                }
            }
        }
    }

    /// Window `id` is the selected one, or will be once the scene has followed the selection.
    pub(super) fn is_selected(&self, id: WinId) -> bool {
        let shown = self.scene.selected == Some(id);
        self.live_ref().map_or(shown, |l| {
            match l.model.live_selected().and_then(|n| l.win_of_node.get(&n)) {
                Some(win) => *win == id,
                None => shown,
            }
        })
    }

    /// Scroll window `w` so item `i` is visible.
    pub(crate) fn scroll_to(&mut self, w: WinId, i: usize, cx: &mut Context<Self>) {
        if let Some(e) = self.windows.get(&w) {
            e.update(cx, |t, _| t.scroll_to_item(i));
        }
    }

    /// Window `w` follows its tail again: the selection followed a turn that just started onto
    /// its reply. Stopped, as for any turn, by the user scrolling the window or by a `scroll_to`
    /// (j/k, a jump) that leaves its end.
    pub(crate) fn follow_tail(&mut self, w: WinId, cx: &mut Context<Self>) {
        if let Some(e) = self.windows.get(&w) {
            e.update(cx, |t, _| t.follow_tail = true);
        }
    }

    /// j / k: next / previous message across windows; its window becomes the selected one.
    pub fn move_cursor(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor_shown = true;
        if self.live_ref().is_some() {
            self.model_key(if delta > 0 { "j" } else { "k" }, false, window, cx);
            return;
        }
        let order = message_order(&self.scene, &self.hidden);
        if order.is_empty() {
            return;
        }
        let next = match self.cursor.and_then(|c| order.iter().position(|o| *o == c)) {
            Some(i) => (i as i32 + delta).clamp(0, order.len() as i32 - 1) as usize,
            None => 0,
        };
        let (w, i) = order[next];
        self.cursor = Some((w, i));
        if let Source::Fixture { saved, .. } = &mut self.source {
            select_window(&mut self.scene, w, saved);
        }
        self.sync(cx);
        self.scroll_to(w, i, cx);
    }

    /// o: show / hide the attachment windows of the cursor's message.
    pub fn toggle_attachment(&mut self, cx: &mut Context<Self>) {
        if let Some((wid, i)) = self.cursor {
            self.toggle_attachment_at(wid, i, None, cx);
        }
    }

    /// `shift-p` on a reply: pin the first file its tool uses touch that is not pinned yet; when
    /// all are pinned, unpin them. Reads the file from disk once (read-only viewer window).
    pub(crate) fn pin_file(&mut self, cx: &mut Context<Self>) {
        let Some((wid, i)) = self.cursor else { return };
        if !self.on_canvas() {
            return;
        }
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(node) = l.node_of_item.get(&(wid, i)).copied() else {
            return;
        };
        let Some(n) = l.model.nodes.iter().find(|n| n.id == node) else {
            return;
        };
        let mut paths: Vec<String> = n
            .content
            .tools
            .iter()
            .map(|t| crate::derive::str_of(&t.input, "file_path"))
            .filter(|p| !p.is_empty())
            .collect();
        paths.dedup();
        let pinned = &mut l.ui.pinned_files;
        match paths.iter().find(|p| !pinned.iter().any(|f| &f.path == *p)) {
            Some(p) => pinned.push(crate::derive::PinnedFile::read(p)),
            None => pinned.retain(|f| !paths.contains(&f.path)),
        }
        // An unpinned file's name goes with it.
        let ui = &mut l.ui;
        ui.titles.retain(|k, _| match k {
            crate::derive::TitleKey::File(p) => ui.pinned_files.iter().any(|f| &f.path == p),
            _ => true,
        });
        l.dirty = true;
        cx.notify();
    }

    /// `o` on message `i` of window `wid` (all its attachments), or a click on its margin icon
    /// `icon` (that one alone).
    pub(crate) fn toggle_attachment_at(
        &mut self,
        wid: WinId,
        i: usize,
        icon: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if !self.on_canvas() {
            return;
        }
        if let Source::Live(l) = &mut self.source {
            let Some(node) = l.node_of_item.get(&(wid, i)).copied() else {
                return;
            };
            return self.toggle_message_views(node, icon, cx);
        }
        let Some(w) = self.scene.windows.iter().find(|w| w.id == wid) else {
            return;
        };
        let Body::Thread { items, .. } = &w.body else {
            return;
        };
        let Some(Item::Assistant { attachments, .. }) = items.get(i) else {
            return;
        };
        let targets: Vec<WinId> = attachments
            .iter()
            .enumerate()
            .filter(|&(k, _)| icon.is_none_or(|icon| icon == k))
            .filter_map(|(_, a)| a.opens)
            .collect();
        if targets.is_empty() {
            return;
        }
        let any_shown = targets.iter().any(|t| !self.hidden.contains(t));
        for t in targets {
            if any_shown {
                self.hidden.insert(t);
            } else {
                self.hidden.remove(&t);
            }
        }
        self.sync(cx);
    }

    /// m / z: UI-only toggles (live: `UiState`; fixture: the scene's own flags).
    pub(crate) fn toggle(&mut self, what: Toggle, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        let selected = self.scene.selected;
        match &mut self.source {
            Source::Live(l) => {
                match what {
                    Toggle::Minimap => l.ui.minimap = !l.ui.minimap,
                    Toggle::Focus => {
                        l.ui.focus = !l.ui.focus;
                        // What is put in the middle is seen whole.
                        if let Some(w) = selected {
                            l.ui.folded_chats.remove(&(w as NodeId));
                        }
                    }
                }
                l.dirty = true;
            }
            Source::Fixture { .. } => match what {
                Toggle::Minimap => self.scene.minimap = !self.scene.minimap,
                Toggle::Focus => self.scene.focus = !self.scene.focus,
            },
        }
        cx.notify();
    }

    /// The dash or square of window `win` (`None`: the selected one, `p`). A chat folds in place
    /// to its head and a strip, or opens again; what stands beside it stays (UX page `bMin`). A
    /// branch folds onto its message's version switcher (M52). No undo step, as on the page.
    pub(crate) fn fold(&mut self, win: Option<WinId>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = win.or(self.scene.selected).filter(|_| self.on_canvas()) else {
            return;
        };
        // The selection can outlive its window, and the empty workspace's "New chat" is no thread.
        if id == crate::derive::EMPTY_WIN || !self.scene.windows.iter().any(|w| w.id == id) {
            return;
        }
        if self.fold_refused(Some(id)) {
            return cx.notify();
        }
        if self.fold_branch(id, cx) {
            return;
        }
        let selected = self.scene.selected == Some(id);
        let Some(l) = self.live_mut() else {
            return; // a fixture's folded windows are data
        };
        // On the focus stage nothing folds: leave it first.
        if l.ui.focus {
            return;
        }
        l.dirty = true;
        cx.notify();
        let chat = id as NodeId;
        if l.ui.folded_chats.remove(&chat) {
            return;
        }
        l.ui.folded_chats.insert(chat);
        // Nothing hangs from a folded chat, and nothing in it has the keys.
        let btw = self.btw.panel.is_some();
        self.shut_left_popups();
        if let Some(r) = self.perm_reply.take_if(|r| r.win == id) {
            let words = r.input.read(cx).content.to_string();
            if let Some(l) = self.live_mut() {
                l.model.keep_words(&r.request_id, words);
            }
        }
        if selected || btw {
            window.focus(&self.focus);
            self.adopt_focus(window, cx);
        }
    }

    /// Chat `id` is open again if it was folded, and the scene knows at once.
    pub(crate) fn unfold_chat(&mut self, id: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.ui.folded_chats.remove(&(id as NodeId))
        {
            l.dirty = true;
            self.refresh(cx);
            cx.notify();
        }
    }

    /// What was done on row `row` of window `id` counts for that row, wherever it stands now: tool lines
    /// fold while the window still shows them, and a turn may have ended since it was drawn.
    fn row_event(
        &mut self,
        id: WinId,
        row: RowId,
        hit: RowHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.rows_of(id);
        // A tool line that folded away is a wrench in its reply, which says all the click needs.
        let of_tool = matches!(hit, RowHit::Tool(_)) && row.0 > 0;
        let i = (rows.iter().position(|r| *r == row))
            .or_else(|| rows.iter().position(|r| of_tool && r.0 == row.0));
        let Some(i) = i else {
            if hit == RowHit::Press {
                self.click_window(id, None, cx);
            }
            return;
        };
        match hit {
            RowHit::Press => self.click_window(id, Some(i), cx),
            RowHit::Attachment(k) => self.toggle_attachment_at(id, i, Some(k), cx),
            RowHit::Answer(k) => self.click_answer(id, i, k, window, cx),
            RowHit::Copy | RowHit::ReplyCopy => self.copy_message(id, i, cx),
            RowHit::Edit => self.start_msg_edit(id, i, window, cx),
            RowHit::Retry => self.retry_message(id, i, cx),
            RowHit::Branch => self.branch_from(id, i, window, cx),
            RowHit::ReplyHide => self.hide_reply(id, i, cx),
            RowHit::ReplyUnhide => self.unhide_reply(id, i, cx),
            RowHit::ReplyEdit => self.edit_reply(id, i, window, cx),
            RowHit::ReplyToggleOriginal => self.toggle_reply_original(id, i, cx),
            RowHit::Attempt(k, hit) => self.step_version(id, i, k, hit, cx),
            RowHit::VersionGrab(k, at) => self.grab_count(id, i, k, at, cx),
            RowHit::Grab(at) => self.grab_message(id, i, at, cx),
            RowHit::Tool(c) => self.tool_click(id, i, c, cx),
        }
    }

    /// A click in a canvas window: the same action its key would take, on that window.
    pub(crate) fn win_event(&mut self, ev: WinEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            WinEvent::Side(id, hit) => self.side_event(id, hit, cx),
            WinEvent::Select(id) | WinEvent::Row(id, _, RowHit::Press)
                if self.side_key(id).is_some() =>
            {
                if let Some(key) = self.side_key(id) {
                    self.select_side(key, cx);
                }
            }
            WinEvent::Select(id) => {
                self.pick_view(id, cx);
                self.click_window(id, None, cx)
            }
            WinEvent::Type(id) => self.type_in(id, window, cx),
            WinEvent::Row(id, row, hit) => self.row_event(id, row, hit, window, cx),
            WinEvent::Park(id) => self.fold(Some(id), window, cx),
            WinEvent::Focus(_) => {
                if !std::mem::take(&mut self.suppress_head_click) {
                    self.toggle(Toggle::Focus, cx);
                }
            }
            WinEvent::Expand(id) => self.toggle_expand(id, window, cx),
            WinEvent::Composer(h) => {
                self.leave_coming(cx);
                self.composer_hit(h, window, cx)
            }
            WinEvent::Mode(id, by) => {
                self.leave_coming(cx);
                self.step_mode(id, &by, window, cx)
            }
            WinEvent::Decide(id, request, key) => {
                self.click_decision(id, &request, key, window, cx)
            }
            WinEvent::AskMore(id, request) => self.show_all_of_ask(id, request, cx),
            WinEvent::Folder(id, driver, choice) => {
                self.click_folder(id, driver, choice, window, cx)
            }
            WinEvent::EditEnd(_, end) => self.finish_msg_edit(end, window, cx),
            WinEvent::BranchPoint(id) => self.jump_to_branch_point(id, window, cx),
            WinEvent::Grab(id, at, n) => {
                self.pick_view(id, cx);
                match crate::viewer::view_of_win(id) {
                    Some(v) => self.grab_card(v, at, n == 2, cx),
                    None => self.win_drag = Some((id, at)),
                }
            }
            WinEvent::Hold(id, zone, at) => self.start_hold(id, zone, at, cx),
            WinEvent::TabHold(id, at) => {
                self.start_hold(id, clerse_theme::components::HitZone::Head, at, cx)
            }
            WinEvent::ResetSize(id) => self.reset_size(id, cx),
            WinEvent::Minimise(id) => self.minimise(id, cx),
            WinEvent::Rename(id) => {
                if !std::mem::take(&mut self.suppress_head_click) {
                    self.start_rename(id, window, cx);
                }
            }
            WinEvent::AboutEdit(id) => self.start_about_edit(id, window, cx),
            WinEvent::AboutHand(_) => self.finish_about_edit(AboutEnd::Hand, window, cx),
            WinEvent::ProgressItem(id, i) => self.toggle_item(id, i, cx),
            WinEvent::ProgressAdd(id) => {
                let text = self
                    .windows
                    .get(&id)
                    .and_then(|w| w.update(cx, |w, _| w.take_progress_step()));
                if let Some(text) = text
                    && let Some(l) = self.live_mut()
                    && let Some(v) = crate::viewer::view_of_win(id)
                {
                    let calls = crate::viewer::add_item(&mut l.model, v, &text);
                    l.send_all(calls);
                    cx.notify();
                }
            }
            WinEvent::NoteEdited(win) => self.note_edited(win, window, cx),
            WinEvent::NoteMade(win) => self.note_made(win, window, cx),
            WinEvent::NoteBlurred(win) => self.note_blurred(win, cx),
            WinEvent::ReplaceImage(win) | WinEvent::Choose(win) => {
                self.pick_file_for(win, window, cx)
            }
            WinEvent::Close(id) if crate::viewer::view_of_win(id).is_some() => {
                self.close_view(id, cx)
            }
            WinEvent::Close(id) => self.close_window(id, window, cx),
            WinEvent::DropFiles(id, paths) if crate::viewer::view_of_win(id).is_some() => {
                self.drop_files_on(id, &paths, window, cx)
            }
            WinEvent::DropFiles(id, paths) => {
                if self.scene.selected != Some(id) {
                    self.click_window(id, None, cx);
                }
                self.leave_coming(cx);
                self.refresh(cx);
                self.attach_paths(&paths, false, window, cx);
            }
            WinEvent::PermReplyBack(_) => self.cancel_perm_reply(window, cx),
            WinEvent::PermReplySend(_) => {
                if let Some(r) = &self.perm_reply {
                    let text = r.input.read(cx).content.to_string();
                    self.submit_perm_reply(text, window, cx);
                }
            }
        }
    }

    /// A click on a tool line of message `item` of thread `win` (live threads). A single line
    /// does what `o` does for that one tool: its attachment window opens or closes.
    pub(crate) fn tool_click(
        &mut self,
        win: WinId,
        item: usize,
        c: crate::chat::items::ToolClick,
        cx: &mut Context<Self>,
    ) {
        use crate::chat::items::ToolClick;
        let canvas = self.on_canvas();
        if let ToolClick::Window(w) = c {
            return self.go_to_window(w, cx);
        }
        if let ToolClick::TellShell(id) = c {
            return self.tell_shell(id, cx);
        }
        if let ToolClick::StopShell(id) = c {
            return self.stop_shell(id, cx);
        }
        if let ToolClick::StopAgents(reply) = c {
            let node_id = Some(reply);
            return self.with_shells(cx, |_| vec![clerse_protocol::Call::TurnCancel { node_id }]);
        }
        let Source::Live(l) = &mut self.source else {
            return;
        };
        if matches!(c, ToolClick::Minimise | ToolClick::Restore) {
            l.ui.tools_min = c == ToolClick::Minimise;
            l.dirty = true;
            return cx.notify();
        }
        let Some(node) = l.node_of_item.get(&(win, item)).copied() else {
            return;
        };
        if c == ToolClick::PinPlan {
            let (calls, view) = crate::viewer::open_progress(&l.model, node);
            l.ui.view_sel = view.or(l.ui.view_sel);
            l.send_all(calls);
            if let Some(v) = view {
                crate::views::window::reveal(l, v);
            }
            l.dirty = true;
            if let Some(v) = view {
                self.show_abroad(v, win, cx);
            }
            return cx.notify();
        }
        if c == ToolClick::DismissPlan {
            l.ui.plan_hidden.insert(node);
            l.dirty = true;
            return cx.notify();
        }
        if c == ToolClick::Plan {
            if crate::viewer::plan_pinned(&l.model, node) {
                let (calls, view) = crate::viewer::open_progress(&l.model, node);
                l.ui.view_sel = view.or(l.ui.view_sel);
                l.send_all(calls);
                if let Some(v) = view {
                    crate::views::window::reveal(l, v);
                }
                l.dirty = true;
                if let Some(v) = view {
                    self.show_abroad(v, win, cx);
                }
                return cx.notify();
            }
            l.ui.plan_hidden.remove(&node);
            l.dirty = true;
            if let Some(w) = self.windows.get(&win) {
                w.update(cx, |w, cx| {
                    w.plan_open = true;
                    cx.notify();
                });
            }
            return cx.notify();
        }
        if let ToolClick::Open(t) = c
            && canvas
        {
            let call = (l.model.message(node)).and_then(|n| n.content.tools.get(t));
            let shell = call.and_then(|c| l.model.shell_of_call(node, &c.id));
            if let Some(id) = shell.map(|s| s.id) {
                let (kind, owner) = (SideKind::Shells, win as NodeId);
                return self.open_side(SideKey { kind, owner }, id, cx);
            }
            if let Some((key, agent)) = self.agent_of_tool(node, t) {
                return self.open_side(key, agent, cx);
            }
            self.open_tool(node, t, cx);
            return self.flash_window(FlashAt::Tool(node, t), FLASH_TOOL_MS, cx);
        }
        if c == ToolClick::Retry {
            // The failed reply's prompt, asked again as a new sibling turn.
            let prompt = l
                .model
                .nodes
                .iter()
                .find(|n| n.id == node)
                .and_then(|n| n.parent_id);
            if let Some(prompt) = prompt {
                self.retry_node(win, prompt, cx);
            }
            return;
        }
        // A finished group opens its panel (reads, searches) or its diffs (edits), M32; a group
        // still running shows its rows in place and has nothing to open.
        if let ToolClick::Group(first) = c
            && canvas
        {
            self.click_group(win, item, first, node, cx);
        }
    }

    /// The copy button under message `item` of thread `win`: the message's
    /// own text, as it was sent, goes to the clipboard. Live threads only: a fixture's sample
    /// messages are parsed blocks without their source text.
    pub(crate) fn copy_message(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let head = (self.scene.windows.iter()).find(|w| w.id == win);
        let text = match head.and_then(|w| w.side.head.as_ref()) {
            Some(h) if !l.node_of_item.contains_key(&(win, item)) => {
                crate::derive::agent_text(&l.model, h.shown, item)
            }
            _ => (l.node_of_item.get(&(win, item)))
                .and_then(|id| l.model.message(*id))
                .map(|n| n.content.text.clone()),
        };
        let Some(text) = text else {
            return;
        };
        let text = shown(&text).into_owned();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        l.model.status = "message copied".into();
        l.dirty = true;
        cx.notify();
    }

    /// A click on a decision of request `id`'s card in window `win` answers that request, whichever
    /// one the keys answer and whoever has them (in the composer a key is text; a click on the
    /// button is not). Not while a popover or the keys sheet is over it, nor just after the cards of
    /// that window changed: another one stands under the pointer then. Question card options
    /// (`1`..`9`, `n`) answer on click too (M38).
    pub(crate) fn click_decision(
        &mut self,
        win: WinId,
        id: &str,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.controls.open.is_some() {
            return;
        }
        self.adopt_focus(window, cx);
        let Some(l) = self.live_mut() else {
            return;
        };
        if l.model.view != View::Canvas || l.model.help || l.model.shell_ask.is_some() {
            return;
        }
        let was = l.model.selected;
        let why = if l.cards_just_came(win) {
            Some("nothing answered: this card had only just come, click again")
        } else if !l.model.pick_card(id) {
            Some("nothing answered: that request does not wait any more")
        } else {
            None
        };
        l.dirty = true;
        if let Some(why) = why {
            l.model.status = why.into();
            return cx.notify();
        }
        // The card stays under the pointer.
        self.clicked |= l.model.selected != was;
        if key == "r" {
            self.start_perm_reply(Some(win), window, cx);
            return;
        }
        // Where several answers go, the words in the open field are one of them.
        if key != "n"
            && self.live_ref().is_some_and(|l| l.model.takes_several())
            && let Some(r) = self.perm_reply.take_if(|r| r.request_id == id)
        {
            let text = r.input.read(cx).content.to_string();
            if let (Some(at), Some(l)) = (r.question, self.live_mut()) {
                l.model.answer_in_words(&r.request_id, at, &text);
                l.dirty = true;
            }
            window.focus(&self.focus);
        }
        if !self.note_saves.is_empty() {
            self.flush_note_saves(cx);
        }
        let Some(l) = self.live_mut() else {
            return;
        };
        let calls = l.model.click_card(id, key);
        let own_words = std::mem::take(&mut l.model.own_words);
        l.send_all(calls);
        l.sync_guard();
        self.after_model(window, cx);
        if own_words {
            self.start_perm_reply(Some(win), window, cx);
        }
        cx.notify();
    }

    /// The card of request `id` in `win` shows all of its change, until it is answered. The window
    /// stays where it is: at its end, the click would take the user past what they opened.
    fn show_all_of_ask(&mut self, win: WinId, id: String, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let waits = |id: &String| l.model.permissions.iter().any(|p| p.request_id == *id);
        l.ui.asks_open.retain(waits);
        l.ui.asks_open.insert(id);
        l.dirty = true;
        if let Some(w) = self.windows.get(&win) {
            w.update(cx, |t, _| t.follow_tail = false);
        }
        cx.notify();
    }

    /// A click on the card about the folder's own settings. The text box keeps the keyboard.
    fn click_folder(
        &mut self,
        win: WinId,
        driver: clerse_protocol::Driver,
        choice: Option<clerse_protocol::FolderChoice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(choice) = choice else {
            self.folder_not_now(win, window, cx);
            return;
        };
        self.with_live(window, cx, |l| {
            let calls = l.model.answer_folder(driver, choice, l.now_ms());
            l.send_all(calls);
        });
    }

    /// "Not now" on the card in window `win`: what waits there goes back to its text box. False
    /// when nothing does.
    pub(crate) fn folder_not_now(
        &mut self,
        win: WinId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut any = false;
        self.with_live(window, cx, |l| {
            let wins = &l.win_of_node;
            any = (l.model).folder_not_now(|n| wins.get(&n) == Some(&win));
        });
        any
    }

    /// A click on answer `k` of the question the reply at (`win`, `item`) left. The message goes
    /// out with the model and effort that window has picked, as one typed there would.
    fn click_answer(
        &mut self,
        win: WinId,
        item: usize,
        k: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self
            .live_ref()
            .and_then(|l| l.node_of_item.get(&(win, item)));
        let Some(node) = at.copied() else {
            return;
        };
        let line = self.live_ref().map_or(win, |l| l.line_in(win));
        let options = self.controls.options(line);
        self.with_live(window, cx, |l| {
            l.model.turn_options = options;
            let calls = l.model.answer_question(node, k);
            l.send_all(calls);
            l.dirty = true;
        });
    }

    /// Open the text field inside the front card, a Bash permission's (M36: why it is denied) or a
    /// question's (the answer in the user's own words): the one in
    /// window `on`, which was clicked. By key: in the agents window with the colour when it has
    /// the card, else in the chat's or branch's.
    pub(crate) fn start_perm_reply(
        &mut self,
        on: Option<WinId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lit = (self.scene.windows.iter())
            .find(|w| w.side.head.as_ref().is_some_and(|h| h.lit))
            .map(|w| w.id);
        let Some((win, request_id, node, question, who)) = self.live_ref().and_then(|l| {
            let req = l.model.front()?;
            let question = crate::state::is_question(req).then(|| l.model.question_index());
            if question.is_none() && req.kind != clerse_protocol::ToolKind::Command {
                return None;
            }
            let has = |win: &WinId| {
                (l.request_of_item.iter()).any(|(at, r)| at.0 == *win && *r == req.request_id)
            };
            let win =
                (on.or(lit.filter(has))).or_else(|| l.win_of_node.get(&req.node_id).copied())?;
            Some((
                win,
                req.request_id.clone(),
                req.node_id,
                question,
                crate::derive::agent_name(req.driver),
            ))
        }) else {
            return;
        };
        self.leave_coming(cx);
        // One that did not reach the daemon is there again.
        let again = (self.live_mut()).and_then(|l| l.model.take_lost_reason(&request_id));
        let several = self.live_ref().is_some_and(|l| l.model.takes_several());
        let input = cx.new(|cx| {
            let hint = match question {
                Some(_) if several => "Your answer (Enter adds it, Esc goes back)".into(),
                Some(_) => "Your answer (Enter sends it, Esc goes back)".into(),
                None => format!("Tell {who} why"),
            };
            let mut i = TextInput::new(&hint, window, cx);
            i.set_text(again.unwrap_or_default());
            i.caret = ACCENT_TEXT;
            i
        });
        let focus = input.read(cx).focus.clone();
        let _sub = cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.submit_perm_reply(e.0.clone(), w, cx);
        });
        self.perm_reply = Some(PermReply {
            win,
            request_id,
            node,
            question,
            input,
            _sub,
        });
        window.focus(&focus);
        self.sync(cx);
    }

    /// Fixture helper: open the inline deny-reason box on `win` with sample text.
    pub fn show_perm_reply(
        &mut self,
        win: WinId,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut i = TextInput::new("Tell Claude why", window, cx);
            i.caret = ACCENT_TEXT;
            i.set_text(text.to_string());
            i
        });
        let _sub = cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.submit_perm_reply(e.0.clone(), w, cx);
        });
        self.perm_reply = Some(PermReply {
            win,
            request_id: String::new(),
            node: 0,
            question: None,
            input,
            _sub,
        });
        self.sync(cx);
    }

    /// Fixture helper (`--fixture canvas-look-full`): the selected chat's two finished turns
    /// show their times (items 2 and 5), and item 5 is a reply you edited.
    pub fn show_look_states(&mut self, cx: &mut Context<Self>) {
        let id = self.scene.selected.unwrap_or(1);
        if let Source::Fixture { turn_times, .. } = &mut self.source {
            let time = |item: usize, text: &str| crate::chat::live::TurnTime {
                item,
                node: item as clerse_protocol::NodeId,
                text: text.into(),
                ended_ms: 0,
            };
            turn_times.insert(id, vec![time(2, "18s"), time(5, "41s")]);
        }
        if let Some(win) = self.windows.get(&id) {
            win.update(cx, |t, cx| {
                t.reply_meta = vec![Default::default(); 6];
                t.reply_meta[5].edited = true;
                cx.notify();
            });
        }
        self.sync(cx);
    }

    /// Fixture helper (`--fixture canvas-l3b`): mark item 1 hidden, item 3 edited, and open the
    /// permission card's inline deny-reason box on window 1.
    pub fn show_l3b_states(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.scene.selected.unwrap_or(1);
        self.show_perm_reply(
            id,
            "Keep the previous screenshots for comparison",
            window,
            cx,
        );
        if let Some(win) = self.windows.get(&id) {
            win.update(cx, |t, cx| {
                t.reply_meta = vec![
                    Default::default(),
                    crate::chat::window::ReplyMeta {
                        hidden: true,
                        edited: false,
                        showing_original: false,
                    },
                    Default::default(),
                    crate::chat::window::ReplyMeta {
                        hidden: false,
                        edited: true,
                        showing_original: false,
                    },
                ];
                cx.notify();
            });
        }
    }

    /// Send what was written in the card's field, the reason or the answer, and close it (M36).
    pub(crate) fn submit_perm_reply(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.trim().is_empty() {
            return;
        }
        let Some(reply) = self.perm_reply.take() else {
            return;
        };
        self.with_live(window, cx, |l| {
            let calls = match reply.question {
                Some(at) => l.model.answer_in_words(&reply.request_id, at, &text),
                None => l.model.deny_with_reply(&reply.request_id, &text),
            };
            l.send_all(calls);
            // The next question of the card, if there is one, is not answered by what is typed on.
            l.restart_guard();
        });
        window.focus(&self.focus);
        self.sync(cx);
    }

    /// The card under the open field is gone (timed out, taken back, answered elsewhere, no daemon):
    /// what was typed goes to its chat's text box, and the caret with it, so what is typed on is not
    /// lost and answers nothing. If the card only stands behind another, its words are there again.
    pub(crate) fn leave_gone_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(r), Some(l)) = (&self.perm_reply, self.live_ref()) else {
            return;
        };
        if r.request_id.is_empty() {
            return;
        }
        let m = &l.model;
        let waits = m.permissions.iter().any(|p| p.request_id == r.request_id);
        let front = m.front_request() == Some(&r.request_id);
        // Not the one with the keys any more, or the question's option was clicked instead.
        let there = front && (r.question).is_none_or(|at| m.question_index() == at);
        if waits && there {
            return;
        }
        let line = m.index_of(r.node).and_then(|_| m.own_line(r.node));
        let win = line.map_or(r.node, |l| l.head) as WinId;
        let on_screen = self.on_canvas() && self.windows.contains_key(&win);
        let Some(r) = self.perm_reply.take() else {
            return;
        };
        let field = r.input.read(cx);
        let (words, caret) = (field.content.to_string(), field.caret());
        let typing = field.focus.is_focused(window);
        if waits {
            if !front && let Some(l) = self.live_mut() {
                l.model.keep_words(&r.request_id, words);
            }
            if typing {
                window.focus(&self.focus);
            }
        } else if typing && on_screen {
            self.type_in(win, window, cx);
            self.give_words(win, words.into(), Some(caret), cx);
        } else if !words.trim().is_empty()
            && let Some(l) = self.live_mut()
        {
            l.model.returned.push((r.node, words.into()));
        }
    }

    /// Close the inline deny-reason box and return to the permission card options (M36).
    pub(crate) fn cancel_perm_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.perm_reply.take().is_some() {
            window.focus(&self.focus);
            self.sync(cx);
        }
    }
}
