//! Key and wheel routing into the model and the views.

use super::*;

impl Workbench {
    /// One key for the model. While a request card has the keys, keys right after it appeared
    /// (the `ModalGuard` grace period) and held keys are dropped.
    /// Returns false when the key was dropped.
    pub(super) fn model_key(
        &mut self,
        key: &str,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(l) = self.live_mut() else {
            return true;
        };
        l.sync_guard();
        let menu = l.model.view == View::Menu;
        // The guard protects the card on screen; the menu has none. A held decision key in the
        // inbox would answer one request after another, a held `d` trash row after row: dropped.
        let blocked = if menu {
            held && matches!(key, "y" | "a" | "n" | "N" | "d")
        } else {
            l.model.mode == Mode::Modal && (held || l.guard.blocks(l.now_ms()))
        };
        if blocked {
            return false;
        }
        // The Views panel is open: g tiles the chat's open Views, Esc closes the panel.
        let panel = !menu && l.model.mode == Mode::Normal && l.model.collection_open;
        if panel && key == "g" {
            self.tile(cx);
            return true;
        }
        if panel && key == "escape" {
            l.model.collection_open = false;
            l.dirty = true;
            cx.notify();
            return true;
        }
        let calls = l.model.key(key);
        l.send_all(calls);
        if !menu && l.model.view == View::Menu {
            // The menu opened: refresh projects and every project's nodes (ADR 0004 "Known limits").
            let refresh = l.model.menu_refresh();
            l.send_all(refresh);
        }
        l.sync_guard();
        let replay = std::mem::take(&mut l.model.replay);
        self.after_model(window, cx);
        // Palette commands that are view actions: run them as their keys would on the canvas.
        for k in replay {
            self.view_key(k, window, cx);
        }
        true
    }

    /// A click in the menu: what `model_key` does for a menu key, with a `Click` instead of a
    /// key name. Decision keys have no `Click`, so there is nothing to block here.
    pub(super) fn menu_click(
        &mut self,
        click: crate::menu_live::Click,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_mut() else {
            return;
        };
        if l.model.view != View::Menu {
            return;
        }
        let calls = l.model.menu_click(click);
        l.send_all(calls);
        l.sync_guard();
        let replay = std::mem::take(&mut l.model.replay);
        self.after_model(window, cx);
        for k in replay {
            self.view_key(k, window, cx);
        }
        cx.notify();
    }

    /// The canvas keys bound to view actions (`views::bind_keys`), by key name.
    pub(super) fn view_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            "m" => self.toggle(Toggle::Minimap, cx),
            "z" => self.toggle(Toggle::Focus, cx),
            "p" => self.toggle(Toggle::Park(None), cx),
            "o" => self.toggle_attachment(cx),
            "+" => self.zoom_step(1., window, cx),
            "-" => self.zoom_step(-1., window, cx),
            "0" => self.zoom_step(0., window, cx),
            // The Hub's "New workspace" (button, palette): the folder picker.
            "ctrl-o" => self.pick_project(window, cx),
            _ => {}
        }
    }

    /// The view follows the model: focus goes where the mode says, a refused prompt goes back
    /// into the input, and the scene is re-derived on the next frame.
    pub(super) fn after_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (input, path_input, canvas) = (
            self.input.clone(),
            self.path_input.clone(),
            self.focus.clone(),
        );
        // An open popover keeps the keys (Enter there must not send the composer's text).
        let popover = self.controls.open.is_some() || self.renaming.is_some();
        let Some(l) = self.live_mut() else { return };
        l.dirty = true;
        if !l.model.prompt.text.is_empty() && input.read(cx).content.is_empty() {
            let text = l.model.prompt.take();
            input.update(cx, |i, cx| {
                i.set_text(text);
                cx.notify();
            });
        }
        let in_input = input.read(cx).focus.is_focused(window);
        let in_path = path_input.read(cx).focus.is_focused(window);
        match l.model.mode {
            _ if popover => {}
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
            _ => {}
        }
        cx.notify();
    }

    /// Enter / i on the canvas: live mode asks the model (it may answer a question card instead).
    pub(super) fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_ref().is_some() {
            self.model_key("enter", false, window, cx);
            return;
        }
        let f = self.input.read(cx).focus.clone();
        window.focus(&f);
    }

    /// Esc: back to normal mode; the canvas takes the keys.
    pub(super) fn focus_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Esc in the rename field cancels it and nothing else.
        if self.renaming.is_some() {
            return self.finish_rename(None, window, cx);
        }
        // Esc in the btw panel's box (or on the canvas while it is open) hides the panel.
        if self.btw_focused(window, cx)
            || (self.btw.panel.is_some()
                && self.on_canvas()
                && self
                    .live_ref()
                    .is_some_and(|l| l.model.mode == Mode::Normal))
        {
            return self.close_btw(window, cx);
        }
        // Read mode Esc: closes the collection panel, else back from a branch, else leaves.
        if self.view() == View::Reader
            && self
                .live_ref()
                .is_some_and(|l| l.model.mode == Mode::Normal)
        {
            self.reader_escape(cx);
            return self.after_model(window, cx);
        }
        // A dropped Esc (the request card's grace period) leaves the focus in the composer too.
        if self.model_key("escape", false, window, cx) {
            window.focus(&self.focus);
        }
    }

    /// Keys with no canvas binding (g, G, b, u, ctrl-r, a, ctrl-n, [ ], ctrl-c, ?, :, y a n d …) go to the
    /// model in live mode. Keys typed into an input belong to that input.
    pub(super) fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The open Add drawer owns the keys: Esc closes it, nothing else gets through.
        if self.add_open {
            cx.stop_propagation();
            if e.keystroke.key == "escape" {
                self.add_open = false;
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
        if self.live_ref().is_none()
            || self.input.read(cx).focus.is_focused(window)
            || self.path_input.read(cx).focus.is_focused(window)
            || self.renaming.is_some()
            || self.btw_focused(window, cx)
        {
            return;
        }
        let Some(key) = live::key_name(&e.keystroke) else {
            return;
        };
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
        // Reader `e`: widen / narrow the right column (view-only state).
        if key == "e"
            && self.view() == View::Reader
            && self
                .live_ref()
                .is_some_and(|l| l.model.mode == Mode::Normal)
            && let Some(r) = &self.reader
        {
            r.update(cx, |r, cx| {
                r.wide = !r.wide;
                cx.notify();
            });
            return self.after_model(window, cx);
        }
        // ctrl-o: add a project by picking its folder (V010-SPEC 1). ctrl-n still types a path.
        if key == "ctrl-o"
            && self
                .live_ref()
                .is_some_and(|l| l.model.mode == Mode::Normal)
        {
            return self.pick_project(window, cx);
        }
        // Handled here, the keystroke is not also typed into the box it may have just focused.
        if self.g3_key(&key, window, cx) {
            return cx.stop_propagation();
        }
        self.model_key(&key, e.is_held, window, cx);
    }

    /// yazi in `$TERMINAL` first; when that cannot run, the system folder dialog (desktop portal);
    /// when that fails too, the error says to type the path. A picked folder is `project.add`ed.
    pub(super) fn pick_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let yazi = cx
            .background_executor()
            .spawn(async { crate::picker::pick_with_yazi() });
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
                        Ok(Err(e)) => Err(crate::picker::no_folder(&why, Some(&e.to_string()))),
                        _ => Err(crate::picker::no_folder(&why, None)),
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
                        l.send_all(vec![clerse_protocol::Call::ProjectAdd { path }])
                    })
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn on_wheel(
        &mut self,
        e: &ScrollWheelEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let d = e.delta.pixel_delta(px(20.));
        if e.modifiers.control {
            let at = point(f32::from(e.position.x), f32::from(e.position.y));
            self.set_zoom(self.camera.zoom * (1. + f32::from(d.y) * 0.002), at, cx);
        } else {
            self.pan_by(d.x.into(), d.y.into(), cx);
        }
    }
}
