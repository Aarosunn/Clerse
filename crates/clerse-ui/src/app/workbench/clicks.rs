use clerse_theme::motion::FLASH_TOOL_MS;
use std::collections::BTreeSet;

use super::*;
use crate::chat::queue::Message;
use crate::chat::window::{RowHit, RowId};
use crate::terminal_text::shown;
use crate::viewer;

impl Workbench {
    pub(crate) fn rail(&mut self, a: ui::RailAction, window: &mut Window, cx: &mut Context<Self>) {
        use ui::RailAction as R;
        match a {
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
                self.leave_box(window, cx);
                if let Some(l) = self.live_mut() {
                    l.model.help = !l.model.help;
                    cx.notify();
                }
                return;
            }
            R::Home | R::Clerse => return self.crumb_home(window, cx),
            R::Inbox | R::Settings => {}
        }
        self.leave_box(window, cx);
        self.model_step("tab", window, cx);
        if let Some(l) = self.live_mut()
            && l.model.view == View::Menu
        {
            match a {
                R::Inbox => l.model.with_menu(crate::hub::live::open_waiting),
                R::Settings => crate::hub::live::open_settings(&mut l.model.menu, None),
                _ => {}
            }
            l.model.menu.alone = true;
            cx.notify();
        }
    }

    pub(crate) fn go_to_chat(&mut self, chat: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let stands = |l: &Live| l.model.numbered_chats().iter().any(|c| c.1 == chat);
        if !self.live_ref().is_some_and(stands) {
            return;
        }
        self.leave_box(window, cx);
        self.with_live(window, cx, |l| {
            let node = l.picked_or_newest(chat as WinId);
            l.model.go_into(node.unwrap_or(chat));
        });
        self.view_goes_to(chat as WinId);
        cx.notify();
    }

    pub(crate) fn leave_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(l) = self.live_mut() {
            l.model.leave_box();
        }
        self.after_model(window, cx);
    }

    pub(crate) fn close_add(&mut self, cx: &mut Context<Self>) {
        if !self.add_open {
            return;
        }
        self.add_open = false;
        self.add_leaving = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(
                    clerse_theme::motion::DRAWER_OUT.ms,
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
                        t.with_live(w, cx, |l| l.model.set_error(msg));
                    })
                    .ok();
                    return;
                }
                _ => return,
            }) else {
                return;
            };
            let is_far = |t: &mut Self, _: &mut Context<Self>| t.is_of_far_machine();
            let Ok(is_far) = this.update(cx, is_far) else {
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move { viewer::picked_item(&path, is_far) });
            let item = read.await;
            this.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    let filled = viewer::card_takes_file(&l.model, view)
                        .and(item)
                        .and_then(|item| viewer::fill_card_with(&mut l.model, view, item));
                    match filled {
                        Ok(calls) => l.send_all(calls),
                        Err(e) => l.model.set_error(e),
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    fn is_of_far_machine(&self) -> bool {
        (self.live_ref()).is_some_and(|l| !l.model.is_of_this_machine())
    }

    pub(crate) fn drop_files_on(
        &mut self,
        win: WinId,
        paths: &[std::path::PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = crate::viewer::view_of_win(win) else {
            return;
        };
        let Some(first) = paths.first().cloned() else {
            return;
        };
        let refused = self.live_mut().and_then(|l| {
            let e = viewer::card_takes_file(&l.model, view).err()?;
            l.model.set_error(e);
            Some(())
        });
        if refused.is_some() {
            return cx.notify();
        }
        let (paths, is_far) = (paths.to_vec(), self.is_of_far_machine());
        let read = cx
            .background_executor()
            .spawn(async move { viewer::picked_item(&first, is_far) });
        cx.spawn_in(window, async move |this, cx| {
            let item = read.await;
            this.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    match viewer::dropped_on_card(&mut l.model, view, &paths, item) {
                        Ok(calls) => l.send_all(calls),
                        Err(e) => l.model.set_error(e),
                    }
                });
            })
            .ok();
        })
        .detach();
    }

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

    pub(crate) fn change_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(now) = self.live_ref().map(|l| l.model.project) else {
            return;
        };
        let was = self.workspace;
        if now == was {
            return;
        }
        self.message_takes_box(cx);
        self.slash.blur();
        self.see_all = None;
        self.workspace = now;
        if was.is_none() {
            let line = Some(EMPTY_WIN);
            self.box_becomes(EMPTY_WIN, None, BoxAt { line, project: now });
        }
        let there = now.and_then(|p| self.left.get_mut(&p));
        let there = there.map(|l| (std::mem::take(&mut l.picks), l.edit.take()));
        let (picks, edit) = there.unwrap_or_default();
        let picks = self.controls.change_picks(picks);
        let edit = std::mem::replace(&mut self.msg_edit, edit);
        let Some(was) = was else { return };
        let left = self.left.entry(was).or_default();
        (left.picks, left.edit) = (picks, edit);
        if self.composer_win == Some(EMPTY_WIN) {
            let text = self.take_message_from_walk(cx);
            self.history.remove(&EMPTY_WIN);
            self.composer_win = None;
            self.input.update(cx, |i, cx| {
                i.fill(String::new());
                cx.notify();
            });
            let files =
                (self.live_mut()).map_or_default(|l| std::mem::take(&mut l.model.attachments));
            let left = self.left.entry(was).or_default();
            left.new_chat = Message { text, files };
            left.wipe_picked = self.wipe_picked.remove(&EMPTY_WIN);
        } else {
            self.move_draft(None, cx);
        }
    }

    pub(crate) fn move_draft(&mut self, to: Option<WinId>, cx: &mut Context<Self>) {
        if to == self.composer_win {
            return;
        }
        self.message_takes_box(cx);
        self.slash.blur();
        if let Some(l) = self.live_mut() {
            l.model.forget_files();
        }
        let text = self.take_message_from_walk(cx);
        if to.is_some_and(|win| win != EMPTY_WIN) {
            let (project, line) = (self.workspace, to);
            self.box_becomes(EMPTY_WIN, project, BoxAt { line, project });
        }
        let from = self.composer_win.filter(|&w| w != EMPTY_WIN);
        self.composer_win = to;
        let mut files =
            (self.live_mut()).map_or_default(|l| std::mem::take(&mut l.model.attachments));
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
                if self.input.read(cx).text() != text {
                    self.input.update(cx, |i, cx| {
                        i.fill(text);
                        cx.notify();
                    });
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

    pub(crate) fn new_chat_back(&mut self, cx: &mut Context<Self>) {
        if let Some(win) = self.composer_win
            && let Some(left) = self.workspace.and_then(|p| self.left.get_mut(&p))
            && left.new_chat != Message::default()
        {
            let message = std::mem::take(&mut left.new_chat);
            if std::mem::take(&mut left.wipe_picked) {
                self.wipe_picked.insert(win);
            }
            self.return_to_box(win, message, cx);
        }
    }

    pub(crate) fn click_window(&mut self, id: WinId, item: Option<usize>, cx: &mut Context<Self>) {
        let last = match self.scene.windows.iter().find(|w| w.id == id) {
            Some(Win {
                body: Body::Thread { items, .. },
                ..
            }) if !items.is_empty() => {
                let at = item.filter(|&i| i < items.len()).unwrap_or(items.len() - 1);
                let can_pick = |it: &Item| !matches!(it, Item::Note(_));
                let below = items[at..].iter().position(can_pick).map(|k| at + k);
                (below.or_else(|| items.iter().rposition(can_pick))).map(|row| (id, row))
            }
            _ => None,
        };
        if last.is_some() {
            self.cursor_shown = false;
        }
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

    pub(super) fn is_selected(&self, id: WinId) -> bool {
        let shown = self.scene.selected == Some(id);
        self.live_ref().map_or(shown, |l| {
            match l.model.live_selected().and_then(|n| l.win_of_node.get(&n)) {
                Some(win) => *win == id,
                None => shown,
            }
        })
    }

    pub(crate) fn scroll_to(&mut self, w: WinId, i: usize, cx: &mut Context<Self>) {
        if let Some(e) = self.windows.get(&w) {
            e.update(cx, |t, _| t.scroll_to_item(i));
        }
    }

    pub(super) fn show_card(&mut self, w: WinId, first: usize, cx: &mut Context<Self>) {
        let card = self.live_ref().and_then(|l| {
            let front = l.model.front_request()?;
            let mut cards = l.request_of_item.iter();
            let at = cards.find(|(at, id)| at.0 == w && *id == front);
            at.map(|(at, _)| at.1)
        });
        match (card, self.windows.get(&w)) {
            (Some(card), Some(e)) => e.update(cx, |t, _| t.show_card(card)),
            _ => self.show_node(w, first, cx),
        }
    }

    pub(super) fn show_node(&mut self, w: WinId, first: usize, cx: &mut Context<Self>) {
        let Some(l) = self.live_ref() else {
            return self.scroll_to(w, first, cx);
        };
        let node = l.node_of_item.get(&(w, first));
        let rows = l
            .node_of_item
            .iter()
            .filter(|(at, n)| at.0 == w && Some(*n) == node);
        let mut rows: Vec<usize> = rows.map(|(at, _)| at.1).collect();
        rows.sort_unstable();
        if let Some(e) = self.windows.get(&w) {
            e.update(cx, |t, _| t.show_one_of(rows));
        }
    }

    pub(crate) fn follow_tail(&mut self, w: WinId, cx: &mut Context<Self>) {
        if let Some(e) = self.windows.get(&w) {
            e.update(cx, |t, _| t.follow_turn());
        }
    }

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
        let project = n.project_id;
        let paths: Vec<String> = (n.content.tools.iter())
            .map(|t| crate::derive::str_of(&t.input, "file_path"))
            .filter(|p| !p.is_empty())
            .collect();
        let line = |n: &NodeId| l.folded.get(n).or(l.win_of_node.get(n));
        let here = |v: &clerse_protocol::View| (v.node_id).is_some_and(|n| line(&n) == line(&node));
        let reads = match viewer::plan_pin(&mut l.model, &paths, here) {
            viewer::Pin::Done(calls) => {
                l.send_all(calls);
                l.dirty = true;
                return cx.notify();
            }
            viewer::Pin::Read(reads) => reads,
        };
        let line = l.model.far_line();
        let read = cx
            .background_executor()
            .spawn(async move { viewer::read_pin(&line, reads).await });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |t, cx| {
                let Source::Live(l) = &mut t.source else {
                    return;
                };
                let (calls, back) = viewer::pinned_read(&mut l.model, project, node, read);
                l.send_all(calls);
                if let Some(view) = back {
                    crate::views::window::reveal(l, view);
                }
                l.dirty = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn toggle_attachment(&mut self, cx: &mut Context<Self>) {
        let Some((wid, i)) = self.cursor.filter(|_| self.on_canvas()) else {
            return;
        };
        if let Source::Live(l) = &mut self.source {
            let Some(node) = l.node_of_item.get(&(wid, i)).copied() else {
                return;
            };
            return self.toggle_message_views(node, cx);
        }
        self.toggle_demo_cards(wid, i, cx);
    }

    fn toggle_demo_cards(&mut self, wid: WinId, i: usize, cx: &mut Context<Self>) {
        let Some(w) = self.scene.windows.iter().find(|w| w.id == wid) else {
            return;
        };
        let Body::Thread { items, .. } = &w.body else {
            return;
        };
        let reply = (items.iter().take(i + 1).rev()).find(|it| !matches!(it, Item::Tool(_)));
        let Some(Item::Assistant { attachments, .. }) = reply else {
            return;
        };
        let targets: Vec<WinId> = attachments.iter().filter_map(|a| a.opens).collect();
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
        if matches!(what, Toggle::Focus) && self.live_ref().is_some_and(|l| l.ui.focus) {
            self.go_to_selected_if_hardly_seen();
        }
        cx.notify();
    }

    pub(crate) fn fold(&mut self, win: Option<WinId>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = win.or(self.scene.selected).filter(|_| self.on_canvas()) else {
            return;
        };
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
            return;
        };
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
        let btw = self.btw.panel.is_some();
        self.shut_left_popups();
        if self.perm_reply.as_ref().is_some_and(|r| r.win == id) {
            self.put_reply_away(cx);
        }
        if selected || btw {
            window.focus(&self.focus, cx);
            self.adopt_focus(window, cx);
        }
    }

    pub(crate) fn unfold_chat(&mut self, id: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.ui.folded_chats.remove(&(id as NodeId))
        {
            l.dirty = true;
            self.refresh(cx);
            cx.notify();
        }
    }

    fn row_event(
        &mut self,
        id: WinId,
        row: RowId,
        hit: RowHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.rows_of(id);
        let of_tool = matches!(hit, RowHit::Tool(_)) && row.node > 0;
        let i = (rows.iter().position(|r| *r == row))
            .or_else(|| rows.iter().position(|r| of_tool && r.node == row.node));
        let Some(i) = i else {
            if hit == RowHit::Press {
                self.click_window(id, None, cx);
            }
            return;
        };
        match hit {
            RowHit::Press => self.click_window(id, Some(i), cx),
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
            RowHit::Figure(grab) => self.grab_figure(id, i, grab, cx),
            RowHit::Formula(broken) => self.click_formula(id, i, &broken, cx),
            RowHit::Tool(c) => self.tool_click(id, i, c, cx),
        }
    }

    pub(crate) fn win_event(&mut self, ev: WinEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            WinEvent::Side(id, hit) => self.side_event(id, hit, cx),
            WinEvent::Remote(id) => self.toggle_remote(id, cx),
            WinEvent::RemoteEnd(id) => self.switch_remote(id, false, window, cx),
            WinEvent::Select(id) | WinEvent::Row(id, _, RowHit::Press)
                if self.side_key(id).is_some() =>
            {
                if let Some(key) = self.side_key(id) {
                    self.select_side(key, cx);
                }
            }
            WinEvent::Select(id) => {
                self.pick_view(id, cx);
                self.click_window(id, None, cx);
            }
            WinEvent::Press(button, at, held) => self.pressed(button, at, held, window, cx),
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
                self.refresh(cx);
                self.composer_hit(h, window, cx);
            }
            WinEvent::Repos(id, hit) => {
                self.leave_coming(cx);
                self.refresh(cx);
                self.repo_hit(id, hit, window, cx);
            }
            WinEvent::Later(id, hit) => self.later_hit(id, hit, window, cx),
            WinEvent::Copies(id, hit) => {
                self.leave_coming(cx);
                self.refresh(cx);
                self.copies_hit(id, hit, window, cx);
            }
            WinEvent::Waits(chat, hit) => self.waits_hit(chat, hit, window, cx),
            WinEvent::Mode(id, by) => {
                self.leave_coming(cx);
                self.step_mode(id, &by, window, cx);
            }
            WinEvent::Decide(id, request, key) => {
                self.click_decision(id, &request, key, window, cx);
            }
            WinEvent::AskMore(id, request) => self.show_all_of_ask(id, request, cx),
            WinEvent::Folder(id, about, choice) => {
                self.click_folder(id, about, choice, window, cx);
            }
            WinEvent::EditEnd(_, end) => self.finish_msg_edit(end, window, cx),
            WinEvent::BranchPoint(id) => self.jump_to_branch_point(id, window, cx),
            WinEvent::Grab(id, at, n) => {
                self.pick_view(id, cx);
                if let Some(v) = crate::viewer::view_of_win(id) {
                    self.grab_card(v, at, n == 2, cx);
                }
            }
            WinEvent::Hold(id, zone, at) => self.start_hold(id, zone, at, cx),
            WinEvent::TabHold(id, at) => {
                self.start_hold(id, clerse_theme::components::HitZone::Head, at, cx);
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
            WinEvent::NoteEdited(win) => self.note_edited(win, cx),
            WinEvent::NoteMade(win) => self.note_made(win, window, cx),
            WinEvent::NoteBlurred(win) => self.note_blurred(win, cx),
            WinEvent::TurnNote(win) => self.turn_note(win, window, cx),
            WinEvent::AddCopy(win) => self.send_from_model(cx, |m| {
                let view = crate::viewer::view_of_win(win);
                view.map_or_default(|view| m.add_copy(view))
            }),
            WinEvent::FigureBtw(win) => {
                self.open_btw_on(win, window, cx);
            }
            WinEvent::ReplaceImage(win) | WinEvent::Choose(win) => {
                self.pick_file_for(win, window, cx);
            }
            WinEvent::Close(id) if crate::viewer::view_of_win(id).is_some() => {
                self.close_view(id, cx);
            }
            WinEvent::Close(id) => self.close_window(id, window, cx),
            WinEvent::DropFiles(id, paths) if crate::viewer::view_of_win(id).is_some() => {
                self.drop_files_on(id, &paths, window, cx);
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
        if let ToolClick::Chat(chat) = c {
            return self.go_to_worker(chat, cx);
        }
        if let ToolClick::Part(part) = c {
            return self
                .words
                .press_is_on(crate::popups::Words::CommandPart(win, part));
        }
        if let ToolClick::TellShell(id) = c {
            return self.tell_shell(id, cx);
        }
        if let ToolClick::StopShell(id) = c {
            return self.stop_shell(id, cx);
        }
        if let ToolClick::StopHelper(id) = c {
            return self.stop_side(crate::state::side_windows::SideKind::Agents, id, cx);
        }
        if let ToolClick::StopAgents(reply) = c {
            let node_id = Some(reply);
            return self
                .send_from_model(cx, |_| vec![clerse_protocol::Call::TurnCancel { node_id }]);
        }
        let Source::Live(l) = &mut self.source else {
            if canvas && matches!(c, ToolClick::Open(_)) {
                self.toggle_demo_cards(win, item, cx);
            }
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
        if c == ToolClick::PinPlan
            || c == ToolClick::Plan && crate::viewer::plan_pinned(&l.model, node)
        {
            return self.open_plan_card(node, win, cx);
        }
        if c == ToolClick::DismissPlan {
            l.ui.plan_hidden.insert(node);
            l.dirty = true;
            return cx.notify();
        }
        if c == ToolClick::Plan {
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
        if let ToolClick::Command(t) = c {
            let open = &mut l.ui.commands_open;
            if open.remove(&(node, t)).is_none() {
                open.insert((node, t), BTreeSet::new());
            }
            return self.show_steps(win, cx);
        }
        if let ToolClick::Heredoc(t, line) = c {
            if let Some(shown) = l.ui.commands_open.get_mut(&(node, t))
                && !shown.remove(&line)
            {
                shown.insert(line);
            }
            return self.show_steps(win, cx);
        }
        if let ToolClick::Open(t) = c
            && canvas
        {
            if let Some((key, id)) = self.side_of_tool(node, t) {
                return self.open_side(key, id, cx);
            }
            self.open_tool(node, t, cx);
            return self.flash_window(FlashAt::Tool(node, t), FLASH_TOOL_MS, cx);
        }
        if c == ToolClick::Retry {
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
        if let ToolClick::Group(first) = c
            && canvas
        {
            self.click_group(win, node, first, cx);
        }
    }

    fn open_plan_card(&mut self, node: NodeId, win: WinId, cx: &mut Context<Self>) {
        self.leave_full_screen(cx);
        let Some(l) = self.live_mut() else {
            return;
        };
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
        cx.notify();
    }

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
                .map(|n| crate::chat::live::reply_text(n, &l.ui.reply_show_orig)),
        };
        let Some(text) = text else {
            return;
        };
        let text = shown(&text).into_owned();
        l.model.status = if text.is_empty() {
            "this message has no text to copy".into()
        } else {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            "message copied".into()
        };
        l.dirty = true;
        cx.notify();
    }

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
        self.clicked |= l.model.selected != was;
        if key == "r" {
            self.start_perm_reply(Some(win), window, cx);
            return;
        }
        if key != "n"
            && self.live_ref().is_some_and(|l| l.model.takes_several())
            && let Some(r) = self.perm_reply.take_if(|r| r.request_id == id)
        {
            let text = r.input.read(cx).content.to_string();
            if let (Some(at), Some(l)) = (r.question, self.live_mut()) {
                l.model.answer_in_words(&r.request_id, at, &text);
                l.dirty = true;
            }
            window.focus(&self.focus, cx);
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

    fn show_steps(&mut self, win: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        if let Some(w) = self.windows.get(&win) {
            w.update(cx, |w, _| w.keep_place());
        }
        cx.notify();
    }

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

    fn click_folder(
        &mut self,
        win: WinId,
        about: crate::state::AskedFolder,
        choice: Option<clerse_protocol::FolderChoice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(choice) = choice else {
            self.folder_not_now(win, window, cx);
            return;
        };
        self.with_live(window, cx, |l| {
            let calls = l.model.answer_folder(about, choice, l.now_ms());
            l.send_all(calls);
        });
    }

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

    pub(crate) fn start_perm_reply(
        &mut self,
        on: Option<WinId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lit = (self.scene.windows.iter())
            .find(|w| w.side.head.as_ref().is_some_and(|h| h.lit))
            .map(|w| w.id);
        let Some((win, request_id, requested_at, node, question, who)) =
            self.live_ref().and_then(|l| {
                let req = l.model.front()?;
                let question = crate::state::is_question(req).then(|| l.model.question_index());
                let has = |win: &WinId| {
                    (l.request_of_item.iter()).any(|(at, r)| at.0 == *win && *r == req.request_id)
                };
                let win = (on.or(lit.filter(has)))
                    .or_else(|| l.win_of_node.get(&req.node_id).copied())?;
                Some((
                    win,
                    req.request_id.clone(),
                    req.requested_at,
                    req.node_id,
                    question,
                    crate::derive::agent_name(req.driver),
                ))
            })
        else {
            return;
        };
        self.leave_coming(cx);
        self.put_reply_away(cx);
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
            i
        });
        let focus = input.read(cx).focus.clone();
        let _sub = gpui::Subscription::join(
            cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
                t.submit_perm_reply(e.0.clone(), w, cx);
            }),
            cx.observe(&input, |t, _, _| t.kept.changed = true),
        );
        self.perm_reply = Some(PermReply {
            win,
            request_id,
            requested_at,
            node,
            question,
            input,
            _sub,
        });
        window.focus(&focus, cx);
        self.sync(cx);
    }

    fn put_reply_away(&mut self, cx: &App) {
        if let Some(r) = self.perm_reply.take()
            && let Some(l) = self.live_mut()
        {
            let words = r.input.read(cx).content.to_string();
            l.model.keep_words(&r.request_id, words);
        }
    }

    pub fn show_perm_reply(
        &mut self,
        win: WinId,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut i = TextInput::new("Tell Claude why", window, cx);
            i.set_text(text.to_string());
            i
        });
        let _sub = cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.submit_perm_reply(e.0.clone(), w, cx);
        });
        self.perm_reply = Some(PermReply {
            win,
            request_id: String::new(),
            requested_at: None,
            node: 0,
            question: None,
            input,
            _sub,
        });
        self.sync(cx);
    }

    pub fn show_look_states(&mut self, cx: &mut Context<Self>) {
        let id = self.scene.selected.unwrap_or(1);
        if let Source::Fixture { turn_times, .. } = &mut self.source {
            let time = |item: usize, ms: i64| crate::chat::live::TurnTime {
                item,
                node: item as clerse_protocol::NodeId,
                ms,
                ended_ms: 0,
            };
            turn_times.insert(id, vec![time(2, 18_000), time(5, 41_000)]);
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
                        ..Default::default()
                    },
                    Default::default(),
                    crate::chat::window::ReplyMeta {
                        edited: true,
                        ..Default::default()
                    },
                ];
                cx.notify();
            });
        }
    }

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
            l.restart_guard();
        });
        window.focus(&self.focus, cx);
        self.sync(cx);
    }

    pub(crate) fn leave_gone_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(r), Some(l)) = (&self.perm_reply, self.live_ref()) else {
            return;
        };
        if r.request_id.is_empty() {
            return;
        }
        let m = &l.model;
        let its = |p: &clerse_protocol::PermissionRequest| {
            p.request_id == r.request_id && p.requested_at == r.requested_at
        };
        let waits = m.permissions.iter().any(its);
        let front = m.front_request() == Some(&r.request_id);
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
                window.focus(&self.focus, cx);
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

    pub(crate) fn cancel_perm_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.perm_reply.take().is_some() {
            window.focus(&self.focus, cx);
            self.sync(cx);
        }
    }
}
