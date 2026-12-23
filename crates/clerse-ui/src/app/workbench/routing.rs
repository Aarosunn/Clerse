//! Key and wheel routing into the model and the views.

use super::*;
use crate::chat::queue::Message;
use crate::chat::window::shows_enough;

/// Said when a key came before anyone can have read the card it would have answered.
const JUST_CAME: &str = "nothing answered: the card had only just come, press again";

/// The window is under the width where the Hub's sidebar shows icons unless the user opens it
/// (the reducer's `MenuState::narrow`; the view decides the same from the same width).
fn menu_narrow(window: &Window) -> bool {
    crate::canvas::paint::size_f(window.viewport_size()).0 < crate::canvas::fit::SIDEBAR_BREAK
}

impl Workbench {
    /// One key for the model. While a request card has the keys, keys right after it appeared
    /// (the `ModalGuard` grace period) and held keys are dropped.
    /// Returns false when the key was dropped.
    pub(crate) fn model_key(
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
        // The guard protects the card on screen; the menu has none. A held decision key in
        // Waiting would answer one request after another, a held `d` archive row after row:
        // dropped.
        let blocked = if menu {
            held && matches!(key, "y" | "a" | "n" | "N" | "d")
        } else {
            // Stop answers no card: the guard against a stray decision key does not hold it back.
            // A held number would answer all the questions a reply left with the same one.
            let digit = key.len() == 1 && key.as_bytes()[0].is_ascii_digit();
            // `i`, and Enter on what is no question, go to the text box: dropped, the text typed
            // after it would land on the card.
            let to_text = !held
                && l.model
                    .front()
                    .is_some_and(|r| key == "i" || key == "enter" && !crate::state::is_question(r));
            // With the keys sheet open a key only closes that.
            held && digit
                || l.model.mode == Mode::Modal
                    && !l.model.help
                    && key != "ctrl-c"
                    && !to_text
                    && (held || l.guard.blocks(l.now_ms()))
        };
        // A key that would answer the card, had it the keys.
        let decision =
            matches!(key, "y" | "a" | "n" | "d" | "r" | "enter" | " ") || key.parse::<u8>().is_ok();
        if blocked {
            if !menu && decision {
                l.model.status = JUST_CAME.into();
                l.dirty = true;
                cx.notify();
            }
            return false;
        }
        // What a key would answer is hidden in a folded chat: the key opens the chat, and only the
        // next one answers what is then seen.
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
            l.restart_guard();
            cx.notify();
            return false;
        }
        if menu {
            l.model.menu.narrow = menu_narrow(window);
        }
        // Keys that do nothing to the card, wherever it is.
        let beside = matches!(key, "ctrl-c" | "tab" | "c" | "?" | "i")
            || key == "enter" && asked == Some(false)
            || key == "escape";
        if !menu && asked.is_some() && !beside && !self.card_ready(window, cx) {
            return false;
        }
        let Some(l) = self.live_mut() else {
            return true;
        };
        // Esc closes what is open beside the canvas, also while a card waits: it is no answer to that.
        let closes = key == "escape"
            && !menu
            && match l.model.mode {
                Mode::Normal => true,
                Mode::Modal => !in_box,
                Mode::Insert | Mode::AddProject => false,
            };
        // The Views panel is open.
        if closes && l.model.views_open() {
            self.close_views_list(cx);
            return true;
        }
        // The list of a chat's agents or shells is open.
        if closes && l.model.side_list().is_some() {
            self.close_side_list(cx);
            return true;
        }
        // The tool panel is open.
        if closes && l.model.tools_open() {
            self.close_tools_panel(cx);
            return true;
        }
        self.model_step(key, window, cx);
        if (self.live_mut()).is_some_and(|l| std::mem::take(&mut l.model.own_words)) {
            self.start_perm_reply(None, window, cx);
        }
        // The key only brought the card on screen, or closed the path field before it: the pause
        // starts when it is seen.
        if let Some(l) = self.live_mut()
            && l.model.mode == Mode::Modal
            && (l.model.selected != shown || in_path)
        {
            l.restart_guard();
        }
        true
    }

    /// The card the keys answer is on the screen and nothing there moves, so a key may answer it. If
    /// not, the card is brought there, and the status line says that nothing was answered.
    fn card_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.live_ref().filter(|l| l.model.mode == Mode::Modal) else {
            return true;
        };
        if l.model.help {
            return true; // the key only closes the sheet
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
            || self.sections_move
            || self.selected_in_hold(cx);
        let (w, h) = crate::canvas::paint::size_f(window.viewport_size());
        let canvas = chrome::canvas_rect(w, h);
        let shows = |(win, item): &(WinId, usize)| {
            let Some(view) = self.windows.get(win) else {
                return false;
            };
            if !self.on_screen(view.read(cx).rect(), canvas) {
                return false;
            }
            let Some(seen) = view.read(cx).card_shows(*item) else {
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
                self.scroll_to(win, item, cx);
                self.reveal_card(win, item, canvas, window, cx);
            }
            "nothing answered: the card was out of sight, here it is"
        } else if moves {
            JUST_CAME
        } else {
            // It may be another message of that chat that is selected.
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
            l.restart_guard();
            l.dirty = true;
        }
        cx.notify();
        false
    }

    /// Whether a window at `r` is drawn. Of one that is not, where its card was says nothing about now.
    fn on_screen(&self, r: crate::canvas::scene::Rect, canvas: crate::canvas::scene::Rect) -> bool {
        crate::canvas::paint::intersects(r, self.drawn_camera().visible(canvas))
    }

    /// The camera goes as far as window `win` takes to be on the screen whole; one too large for that, as
    /// far as its card at `item` takes.
    fn reveal_card(
        &mut self,
        win: WinId,
        item: usize,
        canvas: crate::canvas::scene::Rect,
        window: &Window,
        cx: &App,
    ) {
        let Some(mut r) = (self.scene.windows.iter().find(|w| w.id == win)).map(|w| w.rect) else {
            return;
        };
        if self.scene.is_expanded() {
            return;
        }
        let cam = self.target_camera();
        let (beside, above) = crate::canvas::camera::REVEAL_SPARE;
        let fits = r.w * cam.zoom + beside <= canvas.w && r.h * cam.zoom + above <= canvas.h;
        // Where the card is by now: a press that scrolled its window finds it there the next time.
        let card = self.windows.get(&win).and_then(|view| {
            if !self.on_screen(view.read(cx).rect(), canvas) {
                return None;
            }
            let at = view.read(cx).card_shows(item)?;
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
        let pan = (cam.pan.x, cam.pan.y);
        let by = crate::canvas::camera::reveal(r, pan, cam.zoom, canvas, self.scene.minimap);
        if by != (0., 0.) {
            let to = (pan.0 + by.0, pan.1 + by.1);
            self.glide_to(to, cam.zoom, clerse_theme::motion::BASE_MS);
        }
    }

    /// The model takes `key`, whoever asked: a key let through by [`Self::model_key`], or a click
    /// on a control that does what the key does (never a stray key, so the guard is not asked).
    pub(crate) fn model_step(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Any step can change the model (undo of a merge, a project change): pending note edits
        // are keyed by tab index, so they go to the daemon before it does.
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
        // A number may answer the question the selected reply left, and `b` makes a branch: both
        // go out with the model and effort picked in the window.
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
            // The menu opened: refresh projects and every project's nodes (ADR 0004 "Known limits").
            let refresh = l.model.menu_refresh();
            l.send_all(refresh);
        }
        l.sync_guard();
        let pick = std::mem::take(&mut l.model.pick_folder);
        if let Some(node) = stopped {
            self.turn_stopped(node, cx);
        }
        self.after_model(window, cx);
        // The New button asked for the folder picker (a view action).
        if pick {
            self.pick_project(window, cx);
        }
    }

    /// A click in the menu: what `model_key` does for a menu key, with a `Click` instead of a
    /// key name. A click is never a held key, so there is nothing to block here (Waiting's
    /// decision buttons are held for their undo window like their keys).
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
        let pick = std::mem::take(&mut l.model.pick_folder);
        self.after_model(window, cx);
        if pick {
            self.pick_project(window, cx);
        }
        cx.notify();
    }

    /// A click moved the focus into or out of the text box since the last model step: the model
    /// takes it over. Called before every step, so an event arriving right after the click does
    /// not send what is being typed to the canvas.
    pub(crate) fn adopt_focus(&mut self, window: &Window, cx: &App) {
        let typing = self.input.read(cx).focus.is_focused(window);
        let on_canvas = self.focus.is_focused(window)
            && self.controls.open.is_none()
            && self.renaming.is_none()
            && self.about_edit.is_none();
        // Keys that are promised to the box go there with the next frame: until then the focus says
        // where they were.
        if (typing || on_canvas)
            && let Some(l) = self.live_mut()
            && !l.model.keys_to_box
        {
            let was = l.model.mode;
            l.model.keys_moved(typing);
            l.dirty |= l.model.mode != was;
        }
    }

    /// The view follows the model: focus goes where the mode says, a refused prompt goes back
    /// into the input, and the scene is re-derived on the next frame.
    pub(crate) fn after_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        self.follow_model(window, cx);
    }

    /// [`Self::after_model`], when what is to be derived again is marked already.
    pub(crate) fn follow_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_gone_field(window, cx);
        self.take_returned(cx);
        // It is for the window that is selected now: the box is that one's before it goes in.
        if (self.live_ref()).is_some_and(|l| !l.model.prompt.text.is_empty()) {
            self.refresh(cx);
        }
        // A window held when the canvas went away (Tab to the Hub mid-drag) is let go unsaved.
        if !self.on_canvas() {
            self.cancel_hold();
        }
        let (input, path_input, canvas) = (
            self.input.clone(),
            self.path_input.clone(),
            self.focus.clone(),
        );
        // Whatever else has the focus (an editor, a rename, the btw box) keeps it: this runs with
        // each piece of a reply, and what is typed there must not go to the composer.
        let ours = [&input.read(cx).focus, &path_input.read(cx).focus, &canvas];
        let mut elsewhere = window.focused(cx).is_some_and(|f| !ours.contains(&&f));
        // Not an editor that stayed behind in another workspace.
        let mut away = self.left.values().filter_map(|l| l.edit.as_ref());
        if away.any(|e| e.focused(window, cx)) {
            window.focus(&canvas);
            elsewhere = false;
        }
        // An open popover's keys are the canvas's.
        let popover = self.controls.open.is_some();
        let Some(l) = self.live_mut() else { return };
        // The user asked for the box (a new chat, a branch).
        elsewhere &= !std::mem::take(&mut l.model.keys_to_box);
        // Waiting's `c` (a view action, like the folder picker).
        if let Some(text) = l.model.clipboard.take() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        // A description to edit does not go over a draft.
        if !l.model.prompt.text.is_empty()
            && (input.read(cx).text().is_empty() || l.model.desc_armed.is_none())
        {
            let text = l.model.prompt.take();
            let typed = input.read(cx).text().to_string();
            if !typed.is_empty() {
                // A refused edit in front of a newer draft: the two together are no edit.
                l.model.resend = None;
            }
            input.update(cx, |i, cx| {
                i.fill(Message::in_front(&text, &typed));
                cx.notify();
            });
        }
        let in_input = input.read(cx).focus.is_focused(window);
        let in_path = path_input.read(cx).focus.is_focused(window);
        match l.model.mode {
            _ if popover || elsewhere => {}
            Mode::Insert if !in_input => window.focus(&input.read(cx).focus.clone()),
            Mode::AddProject if !in_path => {
                let text = l.model.path_input.text.clone();
                path_input.update(cx, |i, cx| {
                    i.set_text(text);
                    cx.notify();
                });
                window.focus(&path_input.read(cx).focus.clone());
            }
            Mode::Normal if in_input || in_path => window.focus(&canvas),
            // The path field closed before a card that waits.
            Mode::Modal if in_path => window.focus(&canvas),
            _ => {}
        }
        let open_later = crate::hub::live::open_timer(&mut l.model.menu);
        if let Some(serial) = open_later {
            self.open_after_toast(serial, window, cx);
        }
        cx.notify();
    }

    /// The Hub's New found an existing canvas: its toast shows for
    /// `OPEN_DELAY_MS`, then the canvas opens and the Hub closes, if nothing dropped it.
    fn open_after_toast(&mut self, serial: u64, window: &mut Window, cx: &mut Context<Self>) {
        let wait = std::time::Duration::from_millis(crate::hub::live::OPEN_DELAY_MS);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    let calls = l.model.menu_open_due(serial);
                    l.send_all(calls);
                })
            })
            .ok();
        })
        .detach();
    }

    /// Enter / i on the canvas: live mode asks the model. Where a card has the keys they do not come
    /// here ([`crate::app::ASKED_CONTEXT`]); one that came since the last frame gets an `i`, which
    /// answers nothing.
    pub(crate) fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_ref().is_some() {
            self.model_key("i", false, window, cx);
            return;
        }
        let f = self.input.read(cx).focus.clone();
        window.focus(&f);
    }

    /// Esc: back to normal mode; the canvas takes the keys.
    pub(crate) fn focus_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Esc on the question about running shells: the branch stays.
        if self.live_ref().is_some_and(|l| l.model.shell_ask.is_some()) {
            return self.answer_shells(ShellAnswer::Cancel, cx);
        }
        // Esc with the `?` keys sheet open closes it first, before btw or anything behind it.
        if self.live_ref().is_some_and(|l| l.model.help) {
            if let Some(l) = self.live_mut() {
                l.model.help = false;
            }
            window.focus(&self.focus);
            cx.notify();
            return;
        }
        // Esc in the permission card's deny-reason box returns to the card options (M36).
        if self.perm_reply.is_some() {
            return self.cancel_perm_reply(window, cx);
        }
        // Esc in the rename field cancels it and nothing else.
        if self.renaming.is_some() {
            return self.finish_rename(None, window, cx);
        }
        // Esc in the btw panel's box (or on the canvas while it is open) hides the panel.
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
        // Esc in a note editor leaves it (which saves it) and nothing else.
        if self.note_focused(window, cx) {
            return window.focus(&self.focus);
        }
        // Esc in a window whose message waits for the folder's question: not now.
        if self.on_canvas()
            && let Some(win) = self.scene.selected
            && self.folder_not_now(win, window, cx)
        {
            return;
        }
        // A dropped Esc (the request card's grace period) leaves the focus in the composer too.
        if self.model_key("escape", false, window, cx) {
            window.focus(&self.focus);
        }
    }

    /// True while a text input, popover, drawer, switcher, or keys sheet owns keyboard input.
    pub(crate) fn typing_or_modal(&self, window: &Window, cx: &App) -> bool {
        self.add_open
            || self.views_menu.is_some()
            || self.switcher.is_some()
            || self.controls.open.is_some()
            || (self.live_ref()).is_some_and(|l| l.model.help || l.model.shell_ask.is_some())
            || self.input.read(cx).focus.is_focused(window)
            || self.path_input.read(cx).focus.is_focused(window)
            || self.renaming.is_some()
            || self.about_edit.is_some()
            || self.perm_reply.is_some()
            || self.msg_edit_focused(window, cx)
            || self.btw_focused(window, cx)
            || self.note_focused(window, cx)
    }

    /// Keys with no canvas binding (g, G, b, u, ctrl-r, a, ctrl-n, [ ], ctrl-c, ?, :, y a n d …) go to the
    /// model in live mode. Keys typed into an input belong to that input.
    pub(crate) fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The open Add drawer owns the keys: Esc closes it, nothing else gets through.
        if self.add_open {
            cx.stop_propagation();
            if e.keystroke.key == "escape" {
                self.close_add(cx);
            }
            return;
        }
        // So does the open + list of a Views window.
        if self.views_menu.is_some() {
            cx.stop_propagation();
            if e.keystroke.key == "escape" {
                self.views_menu = None;
                cx.notify();
            }
            return;
        }
        if self.switcher.is_some() {
            cx.stop_propagation();
            if let Some(key) = live::key_name(&e.keystroke) {
                self.switcher_key(&key, window, cx);
            }
            return;
        }
        if self.controls.open.is_some() {
            return self.popover_key(e, window, cx);
        }
        // The question about running shells is modal: Esc leaves all as it is.
        if self.live_ref().is_some_and(|l| l.model.shell_ask.is_some()) {
            cx.stop_propagation();
            if e.keystroke.key == "escape" {
                self.answer_shells(ShellAnswer::Cancel, cx);
            }
            return;
        }
        // The `?` keys sheet is modal: `?` and Esc close it, everything else is swallowed.
        if self.live_ref().is_some_and(|l| l.model.help) {
            cx.stop_propagation();
            if let Some(key) = live::key_name(&e.keystroke)
                && matches!(key.as_str(), "?" | "escape")
            {
                self.model_key(&key, e.is_held, window, cx);
            }
            return;
        }
        if self.input.read(cx).focus.is_focused(window)
            || self.path_input.read(cx).focus.is_focused(window)
            || self.renaming.is_some()
            || self.about_edit.is_some()
            || self.perm_reply.is_some()
            || self.msg_edit_focused(window, cx)
            || self.btw_focused(window, cx)
            || self.note_focused(window, cx)
        {
            return;
        }
        // C5: Shift+H/J/K/L pans a quarter screen (held 0.12), eased 0.22 per frame.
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
                self.glide = None;
                self.camera_auto = false;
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
        // While the selected window plays a /clear or a fold it still draws the old thread, but
        // the keys would act on the new one: they are dropped for that moment (at most ~0.4 s).
        if self.selected_in_hold(cx) {
            return cx.stop_propagation();
        }
        // M36: `r` on a front Bash permission card opens the inline deny-reason textarea.
        if key == "r"
            && self.on_canvas()
            && let Some(l) = self.live_mut()
            && l.model.mode == Mode::Modal
            && (l.model.front()).is_some_and(|p| p.kind == clerse_protocol::ToolKind::Command)
        {
            cx.stop_propagation();
            l.sync_guard();
            if e.is_held || l.guard.blocks(l.now_ms()) {
                l.model.status = JUST_CAME.into();
                l.restart_guard();
                l.dirty = true;
                return cx.notify();
            }
            if self.card_ready(window, cx) {
                self.start_perm_reply(None, window, cx);
            }
            return;
        }
        // Canvas `e`: rename the selected chat or branch (the same field a double click opens).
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
        // The Hub's fields are the model's text: no text box is there to paste into.
        if key == "ctrl-v"
            && self.view() == View::Menu
            && let Some(text) = cx.read_from_clipboard().and_then(|c| c.text())
            && self.live_mut().is_some_and(|l| l.model.menu_paste(&text))
        {
            cx.stop_propagation();
            return cx.notify();
        }
        // ctrl-o: add a project by picking its folder. ctrl-n still types a path.
        if key == "ctrl-o" && self.live_ref().is_some_and(|l| l.model.can_pick_folder()) {
            return self.pick_project(window, cx);
        }
        // Handled here, the keystroke is not also typed into the box it may have just focused.
        if self.g3_key(&key, window, cx) {
            return cx.stop_propagation();
        }
        // The binding of these did so (see [`Self::focus_composer`]).
        if self.on_canvas() && matches!(key.as_str(), "enter" | "i") {
            cx.stop_propagation();
        }
        if !self.model_key(&key, e.is_held, window, cx)
            && let Some(l) = self.live_mut()
        {
            l.restart_guard();
        }
    }

    /// The selected window is playing out a held change (`ThreadWindow::in_hold`).
    fn selected_in_hold(&self, cx: &App) -> bool {
        self.scene
            .selected
            .and_then(|id| self.windows.get(&id))
            .is_some_and(|t| t.read(cx).in_hold())
    }

    /// yazi in `$TERMINAL` first; when that cannot run, the system folder dialog (desktop portal);
    /// when that fails too, the error says to type the path. A picked folder is `project.add`ed.
    pub(crate) fn pick_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The new project replaces the Views these edits belong to.
        self.flush_note_saves(cx);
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
                    // Failed, cancelled, or no portal answered (the receiver is dropped): say
                    // why nothing happened, also over the Hub.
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
                                t.with_live(w, cx, |l| l.model.notice(msg))
                            })
                            .ok();
                            return;
                        }
                    }
                }
            };
            if let Some(path) = path {
                this.update_in(cx, |t, w, cx| {
                    t.with_live(w, cx, |l| {
                        let calls = l.model.add_folder(path);
                        l.send_all(calls)
                    })
                })
                .ok();
            }
        })
        .detach();
    }

    pub(crate) fn on_wheel(
        &mut self,
        e: &ScrollWheelEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.key_pan.cancel();
        // What is held stays over what it is over (on the page the wheel moves no canvas at all).
        if self.in_hand() {
            return;
        }
        // Ctrl / pinch zoom is taken before any window sees the event (`wheel_zoom`).
        let d = e.delta.pixel_delta(px(20.));
        self.pan_by(d.x.into(), d.y.into(), cx);
    }

    /// Ctrl or meta + wheel (a touchpad pinch has its own event, [`Self::pinch_zoom`]): zoom about the
    /// pointer (`docs/artifact/ux.html`: the playground's wheel listener, `zoom * exp(-deltaY * 0.003)`).
    /// Runs in the capture phase from the canvas layer, so it zooms over a chat or a View as
    /// over bare canvas, and their bodies do not scroll. False when it did nothing (not on the
    /// canvas, no modifier), so the event goes on.
    pub(crate) fn wheel_zoom(&mut self, e: &ScrollWheelEvent, cx: &mut Context<Self>) -> bool {
        if !(e.modifiers.control || e.modifiers.platform) || !self.on_canvas() {
            return false;
        }
        self.key_pan.cancel();
        let d = e.delta.pixel_delta(px(20.));
        let at = point(f32::from(e.position.x), f32::from(e.position.y));
        let next = crate::canvas::camera::wheel_zoom(self.camera.zoom, f32::from(d.y));
        self.set_zoom(next, at, cx);
        true
    }

    /// A touchpad pinch (`gpui::PinchEvent`, vendored gpui): the canvas scales with the fingers,
    /// about the pointer, as the page zooms on a pinch. Over windows too (capture phase, as
    /// [`Self::wheel_zoom`]). False when not on the canvas.
    pub(crate) fn pinch_zoom(&mut self, e: &gpui::PinchEvent, cx: &mut Context<Self>) -> bool {
        if !self.on_canvas() {
            return false;
        }
        if e.delta == 0. {
            return true;
        }
        self.key_pan.cancel();
        let at = point(f32::from(e.position.x), f32::from(e.position.y));
        let next = crate::canvas::camera::pinch_zoom(self.camera.zoom, e.delta);
        self.set_zoom(next, at, cx);
        true
    }
}
