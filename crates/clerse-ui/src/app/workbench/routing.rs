use super::*;
use crate::app::ui_state::UiAction;
use crate::chat::queue::Message;
use crate::chat::window::shows_enough;
use clerse_theme::components::{CopiesHit, FolderHit};

const JUST_CAME: &str = "nothing answered: the card had only just come, press again";

fn menu_narrow(window: &Window) -> bool {
    crate::canvas::paint::size_f(window.viewport_size()).0 < crate::canvas::fit::SIDEBAR_BREAK
}

impl Workbench {
    pub(crate) fn model_key(
        &mut self,
        key: &str,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let taken = self.key_taken(key, held, window, cx);
        if !taken && let Some(l) = self.live_mut() {
            l.swallow(key);
            cx.notify();
        }
        taken
    }

    fn key_taken(
        &mut self,
        key: &str,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.adopt_focus(window, cx);
        let in_box = self.input.read(cx).focus.is_focused(window);
        let Some(l) = self.live_mut() else {
            return true;
        };
        l.sync_guard();
        let shown = l.model.selected;
        let in_path = l.model.mode == Mode::AddProject;
        let menu = l.model.view == View::Menu;
        let blocked = if menu {
            held && matches!(key, "y" | "a" | "n" | "N" | "d")
        } else {
            let digit = key.len() == 1 && key.as_bytes()[0].is_ascii_digit();
            let to_text = !held
                && l.guard.lets_into_the_box()
                && l.model
                    .front()
                    .is_some_and(|r| key == "i" || key == "enter" && !crate::state::is_question(r));
            held && digit
                || l.model.mode == Mode::Modal
                    && !l.model.help
                    && key != "ctrl-c"
                    && !(in_box && key == "escape")
                    && !to_text
                    && (held || l.guard_blocks())
        };
        let decision =
            matches!(key, "y" | "a" | "n" | "d" | "r" | "enter" | " ") || key.parse::<u8>().is_ok();
        if blocked {
            if !menu && decision {
                l.model.status = JUST_CAME.into();
                l.dirty = true;
            }
            return false;
        }
        let asked = l.model.front().map(crate::state::is_question);
        let answers = l.model.mode == Mode::Modal
            && (asked.is_some() && matches!(key, "y" | "a" | "n" | "N" | "d")
                || asked == Some(true) && matches!(key, "enter" | " "))
            || key.parse::<u8>().is_ok()
                && match l.model.mode {
                    Mode::Insert => false,
                    Mode::Modal => asked.is_some(),
                    _ => true,
                };
        if answers
            && !menu
            && let Some(chat) = (l.model.selected).and_then(|n| l.win_of_node.get(&n))
            && l.ui.folded_chats.remove(&(*chat as NodeId))
        {
            l.dirty = true;
            return false;
        }
        if menu {
            l.model.menu.narrow = menu_narrow(window);
        }
        let beside = matches!(key, "ctrl-c" | "tab" | "c" | "?" | "i")
            || key == "enter" && asked == Some(false)
            || key == "escape";
        if !menu && asked.is_some() && !beside && !self.card_ready(window, cx) {
            return false;
        }
        let Some(l) = self.live_mut() else {
            return true;
        };
        let closes = key == "escape"
            && !menu
            && match l.model.mode {
                Mode::Normal => true,
                Mode::Modal => !in_box,
                Mode::Insert | Mode::AddProject => false,
            };
        if closes && l.model.views_open() {
            self.close_views_list(cx);
            return true;
        }
        if closes && l.model.side_list().is_some() {
            self.close_side_list(cx);
            return true;
        }
        if closes && l.model.remote_popup().is_some() {
            self.close_remote(cx);
            return true;
        }
        if closes && l.model.tools_open() {
            self.close_tools_panel(cx);
            return true;
        }
        self.model_step(key, window, cx);
        if (self.live_mut()).is_some_and(|l| std::mem::take(&mut l.model.own_words)) {
            self.start_perm_reply(None, window, cx);
        }
        if let Some(l) = self.live_mut()
            && l.model.mode == Mode::Modal
            && (l.model.selected != shown || in_path)
        {
            if menu || in_path || answers {
                l.restart_guard();
            } else {
                l.swallow(key);
            }
        }
        true
    }

    fn card_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.live_ref().filter(|l| l.model.mode == Mode::Modal) else {
            return true;
        };
        if l.model.help {
            return true;
        }
        let Some((id, node)) = (l.model.front()).map(|r| (r.request_id.clone(), r.node_id)) else {
            return true;
        };
        let at: Vec<(WinId, usize)> = (l.request_of_item.iter())
            .filter(|(_, r)| **r == id)
            .map(|(at, _)| *at)
            .collect();
        let moves = self.glide.is_some()
            || self.key_pan.active()
            || self.zooming.is_some()
            || self.sections_move;
        let (w, h) = crate::canvas::paint::size_f(window.viewport_size());
        let canvas = chrome::canvas_rect(w, h);
        let shows = |(win, item): &(WinId, usize)| {
            let Some(view) = self.windows.get(win) else {
                return false;
            };
            if !self.on_screen(view.read(cx).rect(), canvas) || self.text_faded(*win) {
                return false;
            }
            let rows = self.rows_of(*win);
            let Some(seen) = (rows.get(*item)).and_then(|row| view.read(cx).card_shows(*row))
            else {
                return false;
            };
            let seen = window.cached_view_place(view.entity_id()).bounds(seen);
            let (x, y) = (f32::from(seen.origin.x), f32::from(seen.origin.y));
            let (w, h) = crate::canvas::paint::size_f(seen.size);
            let within = |a: f32, len: f32, lo: f32, room: f32, spare: f32| {
                shows_enough((a + len).min(lo + room) - a.max(lo), len, room, spare)
            };
            let (beside, above) = crate::canvas::camera::REVEAL_SPARE;
            within(x, w, canvas.x, canvas.w, beside) && within(y, h, canvas.y, canvas.h, above)
        };
        let seen = at.iter().any(shows);
        let status = if !seen {
            let line = self.scene.selected;
            let there = at
                .iter()
                .find(|a| Some(a.0) == line)
                .or(at.first())
                .copied();
            if let (Some(l), Some(chat)) = (self.live_mut(), line) {
                l.ui.folded_chats.remove(&(chat as NodeId));
            }
            if let Some((win, item)) = there {
                self.show_card(win, item, cx);
                if self.text_faded(win) {
                    self.leave_see_all();
                    self.goes_to = line;
                } else {
                    self.reveal_card(win, item, canvas, window, cx);
                }
            }
            "nothing answered: the card was out of sight, here it is"
        } else if moves {
            JUST_CAME
        } else {
            if let Some(l) = self.live_mut()
                && l.model.selected != Some(node)
            {
                l.model.select(Some(node));
                self.clicked = true;
            }
            return true;
        };
        if let Some(l) = self.live_mut() {
            l.model.status = status.into();
            l.dirty = true;
        }
        false
    }

    fn on_screen(&self, r: crate::canvas::scene::Rect, canvas: crate::canvas::scene::Rect) -> bool {
        crate::canvas::paint::intersects(r, self.drawn_camera().visible(canvas))
    }

    fn text_faded(&self, win: WinId) -> bool {
        let section = (self.scene.windows.iter()).find(|w| w.id == win);
        let section = section.and_then(|w| w.section);
        self.scene.text_shown(section, self.drawn_camera().zoom) < 1.
    }

    fn reveal_card(
        &mut self,
        win: WinId,
        item: usize,
        canvas: crate::canvas::scene::Rect,
        window: &Window,
        cx: &App,
    ) {
        let Some(w) = self.scene.windows.iter().find(|w| w.id == win) else {
            return;
        };
        let (section, mut r) = (w.section, w.rect);
        let cam = self.target_camera();
        let (beside, above) = crate::canvas::camera::REVEAL_SPARE;
        let fits = r.w * cam.zoom + beside <= canvas.w && r.h * cam.zoom + above <= canvas.h;
        let card = self.windows.get(&win).and_then(|view| {
            if !self.on_screen(view.read(cx).rect(), canvas) {
                return None;
            }
            let at = view.read(cx).card_shows(*self.rows_of(win).get(item)?)?;
            Some(window.cached_view_place(view.entity_id()).bounds(at))
        });
        if let Some(at) = card.filter(|_| !fits) {
            let drawn = self.drawn_camera();
            r = crate::canvas::scene::Rect {
                x: (f32::from(at.left()) - drawn.pan.x) / drawn.zoom,
                y: (f32::from(at.top()) - drawn.pan.y) / drawn.zoom,
                w: f32::from(at.size.width) / drawn.zoom,
                h: f32::from(at.size.height) / drawn.zoom,
            };
        }
        self.bring_into_view(self.at_rest(section, r), canvas);
    }

    pub(crate) fn bring_into_view(
        &mut self,
        r: crate::canvas::scene::Rect,
        canvas: crate::canvas::scene::Rect,
    ) {
        if self.scene.is_expanded() {
            return;
        }
        let cam = self.target_camera();
        let pan = (cam.pan.x, cam.pan.y);
        let by = crate::canvas::camera::reveal(r, pan, cam.zoom, canvas, self.scene.minimap);
        if by != (0., 0.) {
            let to = (pan.0 + by.0, pan.1 + by.1);
            self.glide_to(to, cam.zoom, clerse_theme::motion::CAMERA_REVEAL_MS);
        }
    }

    pub(crate) fn model_step(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.note_saves.is_empty() {
            self.flush_note_saves(cx);
        }
        let options = (self.live_ref())
            .filter(|_| key == "b" || key.parse::<u8>().is_ok())
            .and_then(|l| Some(l.line_in(*l.win_of_node.get(&l.model.selected?)?)))
            .map(|w| self.controls.options(w));
        let Some(l) = self.live_mut() else {
            return;
        };
        let menu = l.model.view == View::Menu;
        if let Some(o) = options {
            l.model.turn_options = o;
        }
        let calls = l.model.key(key);
        let stopped = calls.iter().find_map(|c| match c {
            clerse_protocol::Call::TurnCancel { node_id } => *node_id,
            _ => None,
        });
        l.send_all(calls);
        if !menu && l.model.view == View::Menu {
            let refresh = l.model.menu_refresh();
            l.send_all(refresh);
        }
        l.sync_guard();
        let cancelled = key == "escape" && l.model.desc_armed.is_none();
        if cancelled {
            self.cancel_description(cx);
        }
        if let Some(node) = stopped {
            self.turn_stopped(node, cx);
        }
        self.after_model(window, cx);
    }

    pub(crate) fn menu_click(
        &mut self,
        click: crate::hub::live::Click,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_mut() else {
            return;
        };
        if l.model.view != View::Menu {
            return;
        }
        l.model.menu.narrow = menu_narrow(window);
        if !self.note_saves.is_empty() {
            self.flush_note_saves(cx);
        }
        let Some(l) = self.live_mut() else {
            return;
        };
        let calls = l.model.menu_click(click);
        l.send_all(calls);
        l.sync_guard();
        self.after_model(window, cx);
        cx.notify();
    }

    pub(crate) fn adopt_focus(&mut self, window: &Window, cx: &App) {
        let typing = self.input.read(cx).focus.is_focused(window);
        let on_canvas = self.focus.is_focused(window)
            && self.controls.open.is_none()
            && self.renaming.is_none()
            && self.about_edit.is_none();
        if (typing || on_canvas)
            && let Some(l) = self.live_mut()
            && !l.model.keys_to_box
        {
            let was = l.model.mode;
            l.model.keys_moved(typing);
            l.dirty |= l.model.mode != was;
        }
    }

    pub(crate) fn after_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        self.follow_model(window, cx);
    }

    pub(crate) fn follow_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_gone_field(window, cx);
        self.hear_later(window, cx);
        self.message_back_when_described(cx);
        self.take_returned(cx);
        let in_box = self.describing.chat_in_box();
        if (self.live_ref())
            .is_some_and(|l| !l.model.prompt.text.is_empty() || l.model.desc_armed != in_box)
        {
            self.refresh(cx);
        }
        self.description_takes_box(cx);
        if !self.on_canvas() {
            self.cancel_hold();
        }
        let (input, path_input, canvas) = (
            self.input.clone(),
            self.path_input.clone(),
            self.focus.clone(),
        );
        let ours = [&input.read(cx).focus, &path_input.read(cx).focus, &canvas];
        let mut elsewhere = window.focused(cx).is_some_and(|f| !ours.contains(&&f));
        let mut away = self.left.values().filter_map(|l| l.edit.as_ref());
        if away.any(|e| e.focused(window, cx)) {
            window.focus(&canvas, cx);
            elsewhere = false;
        }
        let popover = self.controls.open.is_some();
        let to_box = |l: &mut Live| std::mem::take(&mut l.model.keys_to_box);
        if self.live_mut().is_some_and(to_box) {
            elsewhere = false;
            self.unselect_views(cx);
        }
        let Some(l) = self.live_mut() else { return };
        if let Some(text) = l.model.clipboard.take() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        if !l.model.prompt.text.is_empty() {
            let typed = self.take_message_from_walk(cx);
            let Some(l) = self.live_mut() else { return };
            let text = l.model.prompt.take();
            if !typed.is_empty() {
                l.model.resend = None;
            }
            input.update(cx, |i, cx| {
                i.fill(Message::in_front(&text, &typed));
                cx.notify();
            });
        }
        self.session_words_back(cx);
        let Some(l) = self.live_mut() else { return };
        let in_input = input.read(cx).focus.is_focused(window);
        let in_path = path_input.read(cx).focus.is_focused(window);
        if l.model.mode != Mode::AddProject {
            self.far_folders = None;
        }
        let Some(l) = self.live_mut() else { return };
        match l.model.mode {
            _ if popover || elsewhere => {}
            Mode::Insert if !in_input => window.focus(&input.read(cx).focus.clone(), cx),
            Mode::AddProject if !in_path => {
                let text = l.model.path_input.text.clone();
                path_input.update(cx, |i, cx| {
                    i.set_text(text);
                    cx.notify();
                });
                window.focus(&path_input.read(cx).focus.clone(), cx);
            }
            Mode::Normal if in_input || in_path => window.focus(&canvas, cx),
            Mode::Modal if in_path => window.focus(&canvas, cx),
            _ => {}
        }
        let open_later = crate::hub::live::open_timer(&mut l.model.menu);
        if let Some(serial) = open_later {
            self.open_after_toast(serial, window, cx);
        }
        cx.notify();
    }

    fn open_after_toast(&mut self, serial: u64, window: &mut Window, cx: &mut Context<Self>) {
        let wait = std::time::Duration::from_millis(crate::hub::live::OPEN_DELAY_MS);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    let calls = l.model.menu_open_due(serial);
                    l.send_all(calls);
                });
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_ref().is_some() {
            self.model_key("i", false, window, cx);
            return;
        }
        let f = self.input.read(cx).focus.clone();
        window.focus(&f, cx);
    }

    pub(crate) fn focus_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_ref().is_some_and(|l| l.model.shell_ask.is_some()) {
            return self.answer_shells(ShellAnswer::Cancel, cx);
        }
        if self.live_ref().is_some_and(|l| l.model.help) {
            if let Some(l) = self.live_mut() {
                l.model.help = false;
            }
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        let focused = |w: &&Entity<ThreadWindow>| w.read(cx).note_focused(window, cx);
        if let Some(note) = self.windows.values().find(focused).cloned() {
            note.update(cx, ThreadWindow::read_note);
            return window.focus(&self.focus, cx);
        }
        if self.perm_reply.is_some() {
            return self.cancel_perm_reply(window, cx);
        }
        if self.renaming.is_some() {
            return self.finish_rename(None, window, cx);
        }
        let in_box = self.input.read(cx).focus.is_focused(window);
        if self.btw_focused(window, cx)
            || (self.btw.panel.is_some()
                && self.on_canvas()
                && self.live_ref().is_some_and(|l| match l.model.mode {
                    Mode::Normal => true,
                    Mode::Modal => !in_box,
                    Mode::Insert | Mode::AddProject => false,
                }))
        {
            return self.close_btw(window, cx);
        }
        if self.on_canvas()
            && let Some(win) = self.scene.selected
            && self.folder_not_now(win, window, cx)
        {
            return;
        }
        if self.model_key("escape", false, window, cx) {
            window.focus(&self.focus, cx);
        }
    }

    pub(crate) fn modal(&self) -> Option<Modal> {
        let live = self.live_ref();
        if self.add_open {
            Some(Modal::Add)
        } else if self.views_menu.is_some() {
            Some(Modal::ViewsMenu)
        } else if self.switcher.is_some() {
            Some(Modal::Switcher)
        } else if self.controls.open.is_some() {
            Some(Modal::Popover)
        } else if live.is_some_and(|l| l.model.shell_ask.is_some()) {
            Some(Modal::ShellAsk)
        } else if live.is_some_and(|l| l.model.help) {
            Some(Modal::Help)
        } else {
            None
        }
    }

    fn typing(&self, window: &Window, cx: &App) -> bool {
        let field_on_canvas =
            self.renaming.is_some() || self.about_edit.is_some() || self.perm_reply.is_some();
        self.input.read(cx).focus.is_focused(window)
            || self.path_input.read(cx).focus.is_focused(window)
            || self.on_canvas() && field_on_canvas
            || self.msg_edit_focused(window, cx)
            || self.btw_focused(window, cx)
            || self.note_focused(window, cx)
    }

    pub(crate) fn typing_or_modal(&self, window: &Window, cx: &App) -> bool {
        self.modal().is_some() || self.typing(window, cx)
    }

    pub(crate) fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.later_edit_focused(window, cx) {
            return;
        }
        if let Some(modal) = self.modal() {
            return self.modal_key(modal, e, window, cx);
        }
        if self.typing(window, cx) {
            return;
        }
        if self.on_canvas()
            && e.keystroke.modifiers.shift
            && !e.keystroke.modifiers.control
            && !e.keystroke.modifiers.alt
            && !e.keystroke.modifiers.platform
        {
            let dir = match e.keystroke.key.as_str() {
                "h" | "H" => Some((1., 0.)),
                "l" | "L" => Some((-1., 0.)),
                "k" | "K" => Some((0., 1.)),
                "j" | "J" => Some((0., -1.)),
                _ => None,
            };
            if let Some(dir) = dir {
                cx.stop_propagation();
                if !self.pans() {
                    return;
                }
                self.hand_takes_camera();
                let (w, h) = crate::canvas::paint::size_f(window.viewport_size());
                let c = chrome::canvas_rect(w, h);
                self.key_pan.nudge(
                    (self.camera.pan.x, self.camera.pan.y),
                    dir,
                    (c.w, c.h),
                    e.is_held,
                );
                cx.notify();
                return;
            }
        }
        if self.live_ref().is_none() {
            return;
        }
        let Some(key) = live::key_name(&e.keystroke) else {
            return;
        };
        self.land_change(cx);
        if key == "r"
            && self.on_canvas()
            && let Some(l) = self.live_mut()
            && l.model.mode == Mode::Modal
            && (l.model.front()).is_some_and(|r| !crate::state::is_question(r))
        {
            cx.stop_propagation();
            l.sync_guard();
            let blocked = e.is_held || l.guard_blocks();
            if blocked {
                l.model.status = JUST_CAME.into();
                l.dirty = true;
            }
            if !blocked && self.card_ready(window, cx) {
                self.start_perm_reply(None, window, cx);
            } else if let Some(l) = self.live_mut() {
                l.swallow(&key);
                cx.notify();
            }
            return;
        }
        if key == "e"
            && self.on_canvas()
            && self
                .live_ref()
                .is_some_and(|l| l.model.mode == Mode::Normal)
            && let Some(win) = self.live_ref().and_then(|l| {
                l.model
                    .selected
                    .and_then(|n| l.win_of_node.get(&n).copied())
            })
        {
            self.start_rename(win, window, cx);
            return self.after_model(window, cx);
        }
        if key == "ctrl-v"
            && self.view() == View::Menu
            && let Some(text) = cx.read_from_clipboard().and_then(|c| c.text())
            && self.live_mut().is_some_and(|l| l.model.menu_paste(&text))
        {
            cx.stop_propagation();
            return cx.notify();
        }
        if key == "ctrl-o" && self.live_ref().is_some_and(|l| l.model.can_pick_folder()) {
            return self.pick_project(window, cx);
        }
        // gpui types a keystroke that nobody stopped into the field that has the focus by then.
        if self.g3_key(&key, window, cx) {
            return cx.stop_propagation();
        }
        if self.on_canvas() && matches!(key.as_str(), "enter" | "i") {
            cx.stop_propagation();
        }
        self.model_key(&key, e.is_held, window, cx);
    }

    fn modal_key(
        &mut self,
        modal: Modal,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if modal == Modal::Popover {
            return self.popover_key(e, window, cx);
        }
        cx.stop_propagation();
        let escape = e.keystroke.key == "escape";
        match modal {
            Modal::Add if escape => self.close_add(cx),
            Modal::ViewsMenu if escape => {
                self.views_menu = None;
                cx.notify();
            }
            Modal::Switcher => {
                if let Some(key) = live::key_name(&e.keystroke) {
                    self.switcher_key(&key, window, cx);
                }
            }
            Modal::ShellAsk if escape => self.answer_shells(ShellAnswer::Cancel, cx),
            Modal::Help => {
                if let Some(key) = live::key_name(&e.keystroke)
                    && matches!(key.as_str(), "?" | "escape")
                {
                    self.model_key(&key, e.is_held, window, cx);
                }
            }
            _ => {}
        }
    }

    fn land_change(&mut self, cx: &mut Context<Self>) {
        if let Some(w) = self.scene.selected.and_then(|id| self.windows.get(&id)) {
            w.update(cx, crate::chat::window::ThreadWindow::land_change);
        }
    }

    pub(crate) fn pick_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_folder(window, cx, |l, path| {
            let calls = l.model.add_folder(path);
            l.send_all(calls);
        });
    }

    pub(crate) fn copies_hit(
        &mut self,
        win: WinId,
        hit: CopiesHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.live_ref().map_or(win, |l| l.line_in(win));
        match hit {
            CopiesHit::Pill => {
                self.ui_action(UiAction::Toggle(Menu::Copies, line), window, cx);
                if self.controls.open == Some((Menu::Copies, line)) {
                    self.send_from_model(cx, |m| m.copies_request().into_iter().collect());
                }
            }
            CopiesHit::Dismiss => self.ui_action(UiAction::Close, window, cx),
            CopiesHit::Changes(path) => {
                self.ui_action(UiAction::Close, window, cx);
                self.open_copy(win, &path, cx);
            }
        }
    }

    pub(super) fn shows_copies(&self, line: WinId) -> bool {
        let win = self.live_ref().map_or(line, |l| l.win_of_line(line));
        let window = self.scene.windows.iter().find(|w| w.id == win);
        window.filter(|w| !w.folded).is_some_and(|w| match &w.body {
            Body::Thread {
                composer: Composer::Full { copies, .. },
                ..
            } => copies.is_some(),
            _ => false,
        })
    }

    pub(crate) fn go_to_worker(&mut self, chat: NodeId, cx: &mut Context<Self>) {
        let win = chat as WinId;
        let turned = (self.live_mut()).is_some_and(|l| l.ui.reveal(&l.docks, chat));
        if turned && let Some(l) = self.live_mut() {
            l.model.status.clear();
        }
        match self.scene.windows.iter().any(|w| w.id == win) {
            true => self.go_to_window(win, cx),
            false => {
                self.send_from_model(cx, |m| m.go_to_worker(chat));
                self.view_goes_to(win);
            }
        }
        if turned {
            self.refresh(cx);
        }
    }

    pub(crate) fn repo_hit(
        &mut self,
        win: WinId,
        hit: FolderHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.live_ref().map_or(win, |l| l.line_in(win));
        match hit {
            FolderHit::Pill => {
                self.ui_action(UiAction::Toggle(Menu::Folders, line), window, cx);
                if self.controls.open == Some((Menu::Folders, line))
                    && let Some(l) = self.live_mut()
                    && let Some(ask) = l.model.repos_request(line as NodeId)
                {
                    l.send_all(vec![ask]);
                }
            }
            FolderHit::Dismiss => self.ui_action(UiAction::Close, window, cx),
            FolderHit::Remove(path) => self.with_live(window, cx, |l| {
                if line == EMPTY_WIN {
                    l.model.unpick_repo(&path);
                } else {
                    let calls = l.model.remove_repo(line as NodeId, path.to_string());
                    l.send_all(calls);
                }
            }),
            FolderHit::Add => {
                self.ui_action(UiAction::Close, window, cx);
                self.add_repo(line, window, cx);
            }
        }
    }

    fn add_repo(&mut self, line: WinId, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.live_ref().and_then(|l| l.model.project);
        self.pick_folder(window, cx, move |l, path| {
            if line != EMPTY_WIN {
                let calls = l.model.add_repo(line as NodeId, path);
                l.send_all(calls);
            } else if l.model.project == workspace && l.model.chat_roots().is_empty() {
                l.model.pick_repo(path);
            } else {
                l.model
                    .notice("the new chat box is gone: folder not added".into());
            }
        });
    }

    fn pick_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Live, String) + 'static,
    ) {
        self.flush_note_saves(cx);
        if (self.live_ref()).is_some_and(|l| l.model.far_machine().is_some()) {
            return self.pick_far_folder(window, cx, then);
        }
        if let Some(why) = self
            .live_ref()
            .and_then(|l| l.model.folders_are_elsewhere())
        {
            return self.with_live(window, cx, |l| l.model.notice(why));
        }
        let picker = self.folder_picker;
        let yazi = cx.background_executor().spawn(async move { picker() });
        cx.spawn_in(window, async move |this, cx| {
            let path = match yazi.await {
                Ok(p) => p,
                Err(why) => {
                    let Ok(rx) = this.update(cx, |_, cx| {
                        cx.prompt_for_paths(gpui::PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: None,
                        })
                    }) else {
                        return;
                    };
                    let picked = match rx.await {
                        Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                            Ok(paths.swap_remove(0).to_string_lossy().into_owned())
                        }
                        Ok(Err(e)) => {
                            Err(crate::hub::picker::no_folder(&why, Some(&e.to_string())))
                        }
                        _ => Err(crate::hub::picker::no_folder(&why, None)),
                    };
                    match picked {
                        Ok(p) => Some(p),
                        Err(msg) => {
                            this.update_in(cx, |t, w, cx| {
                                t.with_live(w, cx, |l| l.model.notice(msg));
                            })
                            .ok();
                            return;
                        }
                    }
                }
            };
            if let Some(path) = path {
                this.update_in(cx, |t, w, cx| t.with_live(w, cx, |l| then(l, path)))
                    .ok();
            }
        })
        .detach();
    }

    pub(crate) fn on_wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.key_pan.cancel();
        if self.in_hand() {
            return;
        }
        let d = e.delta.pixel_delta(px(20.));
        self.pan_by(d.x.into(), d.y.into(), cx);
    }

    pub(crate) fn wheel_zoom(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        if !(e.modifiers.control || e.modifiers.platform) || !self.on_canvas() {
            return false;
        }
        self.key_pan.cancel();
        self.close_words(cx);
        let d = e.delta.pixel_delta(px(20.));
        let at = point(f32::from(e.position.x), f32::from(e.position.y));
        let next = crate::canvas::camera::wheel_zoom(self.camera.zoom, f32::from(d.y));
        self.set_zoom(next, at, cx);
        true
    }

    pub(crate) fn pinch_zoom(&mut self, e: &gpui::PinchEvent, cx: &mut Context<Self>) -> bool {
        if !self.on_canvas() {
            return false;
        }
        if e.delta == 0. {
            return true;
        }
        self.key_pan.cancel();
        self.close_words(cx);
        let at = point(f32::from(e.position.x), f32::from(e.position.y));
        let next = crate::canvas::camera::pinch_zoom(self.camera.zoom, e.delta);
        self.set_zoom(next, at, cx);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Modal {
    Add,
    ViewsMenu,
    Switcher,
    Popover,
    ShellAsk,
    Help,
}
