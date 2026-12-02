//! The composer's buttons and popovers, attach rows and paste.

use super::*;

impl Workbench {
    /// A full-composer click (canvas or live Reader): send is Enter; the rest is UI-only.
    pub(super) fn composer_hit(
        &mut self,
        h: ComposerHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if h == ComposerHit::Stop {
            // The stop square is ctrl-c: the same key, the same `turn.cancel`.
            self.model_key("ctrl-c", false, window, cx);
            return;
        }
        if let ComposerHit::Chip(i) = h {
            self.with_live(window, cx, |l| l.model.remove_attachment(i));
            return;
        }
        if matches!(h, ComposerHit::QueueEdit | ComposerHit::QueueClear) {
            if let Some(win) = self.composer_win {
                self.queue_back(win, h == ComposerHit::QueueEdit, cx);
            }
            return;
        }
        let Some(h) = super::window::hit(h) else {
            self.input.update(cx, |i, cx| i.submit_now(cx));
            return;
        };
        if let Some((win, model)) = self.composer_now(cx) {
            let a = self.controls.hit(h, win, &model);
            self.ui_action(a, window, cx);
        }
    }

    /// ctrl-m / ctrl-u: open (or close) a popover on the composer that is showing.
    pub(super) fn open_menu(&mut self, m: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let Some((win, model)) = self.composer_now(cx) else {
            return;
        };
        let a = match m {
            Menu::Model => self.controls.toggle_model(win, &model),
            Menu::Attach | Menu::Context => UiAction::Toggle(m, win, 0),
        };
        if m == Menu::Context {
            self.fetch_context(win);
        }
        self.ui_action(a, window, cx);
    }

    /// ctrl-l: the permission pill, ask <-> plan, on the composer that is showing.
    pub(super) fn toggle_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((win, _)) = self.composer_now(cx) {
            self.ui_action(UiAction::ToggleMode(win), window, cx);
        }
    }

    /// Opening the context panel: if the daemon's snapshot for this thread's last finished reply
    /// is not here yet (older than this session), ask for it.
    pub(super) fn fetch_context(&mut self, win: WinId) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let last = (l.model.nodes.iter())
            .filter(|n| n.status == clerse_protocol::NodeStatus::Done)
            .filter(|n| n.role == clerse_protocol::Role::Assistant)
            .filter(|n| l.win_of_node.get(&n.id) == Some(&win))
            .map(|n| n.id)
            .max();
        if let Some(node_id) = last
            && !l.model.context.contains_key(&node_id)
        {
            l.send_all(vec![clerse_protocol::Call::ContextUsage { node_id }]);
        }
    }

    /// The full composer on screen: its window and the scene's model label.
    pub(super) fn composer_now(&self, cx: &App) -> Option<(WinId, String)> {
        let win = self.composer_win?;
        let composer = match (&self.reader, self.view()) {
            (Some(r), View::Reader) => r.read(cx).scene.thread.composer.clone(),
            _ => match &self.scene.windows.iter().find(|w| w.id == win)?.body {
                Body::Thread { composer, .. } => composer.clone(),
                _ => return None,
            },
        };
        match composer {
            Composer::Full { model, .. } => Some((win, model)),
            Composer::Compact { .. } => None,
        }
    }

    /// Popovers open on the canvas or Reader in normal or insert mode only: never over the menu,
    /// a modal field, the key sheet, or while a request card has the keys.
    pub(super) fn can_open_popover(&self) -> bool {
        match self.live_ref() {
            Some(l) => {
                l.model.view != View::Menu
                    && matches!(l.model.mode, Mode::Normal | Mode::Insert)
                    && !l.model.help
            }
            None => true,
        }
    }

    /// Change the UI-only state; the open popover takes the keys, and on close they go back to
    /// the input if it had them. Sends nothing.
    pub fn ui_action(&mut self, a: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        // An attach row closes the menu, then does its thing.
        let pick = self.controls.attach_pick(a);
        let a = if pick.is_some() { UiAction::Close } else { a };
        let was_open = self.controls.open.is_some();
        if !was_open {
            if matches!(a, UiAction::Toggle(..)) && !self.can_open_popover() {
                return;
            }
            self.refocus_input = self.input.read(cx).focus.is_focused(window);
        }
        self.controls.apply(a);
        let open = self.controls.open.is_some();
        if open && !was_open {
            window.focus(&self.focus);
        } else if !open && was_open && self.refocus_input {
            window.focus(&self.input.read(cx).focus.clone());
        }
        self.sync(cx);
        if let Some(r) = &self.reader {
            let c = self.controls.clone();
            r.update(cx, |r, cx| {
                r.controls = c;
                cx.notify();
            });
        }
        if let Some(row) = pick {
            self.attach_row(row, window, cx);
        }
    }

    /// An attach menu row (composer `+`, ctrl-u).
    pub(super) fn attach_row(
        &mut self,
        row: AttachRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            AttachRow::File => {
                let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: None,
                });
                cx.spawn_in(window, async move |this, cx| {
                    let picked = rx.await;
                    this.update_in(cx, |t, w, cx| match picked {
                        Ok(Ok(Some(paths))) => t.attach_paths(&paths, w, cx),
                        Ok(Err(e)) => t.attach_note(format!("file picker: {e}"), w, cx),
                        _ => {} // cancelled
                    })
                    .ok();
                })
                .detach();
            }
            AttachRow::Viewers => {
                let win = self.composer_win;
                let found = match self.live_ref() {
                    Some(l) => {
                        let mut v = vec![];
                        let open = l
                            .model
                            .views
                            .iter()
                            .filter(|x| x.state == clerse_protocol::ViewState::Open);
                        for tab in open.flat_map(|x| &x.tabs) {
                            let Some((n, t)) = crate::viewer::tool_of(&l.model, tab) else {
                                continue;
                            };
                            if l.win_of_node.get(&n.id).copied() == win
                                && let Some(a) = crate::attach::viewer_input(&n.content.tools[t])
                            {
                                v.push(a);
                            }
                        }
                        v
                    }
                    None => vec![],
                };
                let msg = if found.is_empty() {
                    Some("no open View to link: open one with o".to_string())
                } else {
                    None
                };
                self.with_live(window, cx, |l| {
                    for a in found {
                        l.model.attach(a);
                    }
                    if let Some(m) = msg {
                        l.model.status = m;
                    }
                });
            }
            // V010-SPEC 5: the btw panel out of the chat's left edge.
            AttachRow::SideQuestion => self.open_btw(window, cx),
        }
    }

    pub(super) fn attach_note(&mut self, msg: String, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| l.model.set_error(msg));
    }

    /// Files picked or dropped: each becomes a chip (or an error on the status line).
    pub fn attach_paths(
        &mut self,
        paths: &[std::path::PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_live(window, cx, |l| {
            for p in paths {
                l.model.attach_path(p);
            }
        });
    }

    /// ctrl-v: an image on the clipboard becomes a chip. (Text paste is not built.)
    pub(super) fn paste_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let img = cx.read_from_clipboard().and_then(|c| {
            c.entries().iter().find_map(|e| match e {
                gpui::ClipboardEntry::Image(i) => Some(i.clone()),
                _ => None,
            })
        });
        let Some(img) = img else {
            return self.attach_note("no image on the clipboard".into(), window, cx);
        };
        let (ext, mt) = match img.format {
            gpui::ImageFormat::Png => ("png", "image/png"),
            gpui::ImageFormat::Jpeg => ("jpg", "image/jpeg"),
            gpui::ImageFormat::Webp => ("webp", "image/webp"),
            gpui::ImageFormat::Gif => ("gif", "image/gif"),
            _ => {
                return self.attach_note("clipboard image format not supported".into(), window, cx);
            }
        };
        let name = format!("pasted.{ext}");
        match crate::attach::image_input(&name, mt, &img.bytes) {
            Ok(a) => self.with_live(window, cx, |l| l.model.attach(a)),
            Err(e) => self.attach_note(e, window, cx),
        }
    }

    /// A key while a popover is open: only its keys act (j / k, arrows, Enter, Esc, and its own
    /// chord to close it); every other key is swallowed.
    pub(super) fn popover_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        match live::key_name(&e.keystroke).as_deref() {
            Some("ctrl-m") => self.open_menu(Menu::Model, window, cx),
            Some("ctrl-u") => self.open_menu(Menu::Attach, window, cx),
            Some("ctrl-g") => self.open_menu(Menu::Context, window, cx),
            Some(k) => {
                if let Some(a) = popover_key(k) {
                    self.ui_action(a, window, cx);
                }
            }
            None => {}
        }
    }
}
