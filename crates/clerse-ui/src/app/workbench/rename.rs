//! Renaming a window title in place.

use super::*;

impl Workbench {
    /// Double click on a branch or Viewer title: its text becomes a selected field. Enter saves,
    /// Esc cancels, a click away or focus loss saves (`Rename::finish` keeps the old name for
    /// blank or unchanged text).
    pub(crate) fn start_rename(&mut self, id: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_rename(None, window, cx);
        // The press that began this double click armed a drag; its release was stopped.
        self.win_drag = None;
        self.carry_home(cx);
        self.cancel_hold();
        // Only windows derive marked renamable (branches, Viewers, pinned files) have a key.
        let Some(key) = self.live_ref().and_then(|l| l.title_key.get(&id).cloned()) else {
            return;
        };
        let Some(r) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == id)
            .and_then(Rename::start)
        else {
            return;
        };
        let title = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.title.clone());
        self.open_rename(r, key, title.unwrap_or_default(), window, cx);
    }

    /// A double click on chat `root`'s section tab: the chat's one name, edited in that tab.
    pub(crate) fn start_section_rename(
        &mut self,
        root: clerse_protocol::NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_rename(root as WinId, window, cx);
        if let Some(f) = &mut self.renaming {
            f.section = Some(root);
            self.sync(cx);
        }
    }

    /// Open the rename field `r` for `key`, holding `title` selected; it takes the keyboard.
    pub(crate) fn open_rename(
        &mut self,
        r: Rename,
        key: crate::derive::TitleKey,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| TextInput::new("", window, cx));
        input.update(cx, |i, _| {
            i.set_text(title);
            i.select_all();
        });
        let focus = input.read(cx).focus.clone();
        let subs = [
            cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
                t.finish_rename(Some(e.0.clone()), w, cx)
            }),
            cx.on_blur(&focus, window, |t, w, cx| t.save_rename(w, cx)),
        ];
        window.focus(&focus);
        self.renaming = Some(RenameField {
            r,
            section: None,
            key,
            input,
            _subs: subs,
        });
        self.sync(cx);
    }

    /// `at` is on the rename field's box: its text line plus the field's side and vertical padding
    /// (about 8 design px, at the canvas zoom).
    pub(crate) fn in_rename_box(
        &self,
        input: &Entity<TextInput>,
        at: Point<Pixels>,
        cx: &App,
    ) -> bool {
        let pad = px(8. * self.drawn_camera().zoom);
        input.read(cx).bounds.dilate(pad).contains(&at)
    }

    /// Close the open field with what is typed in it (a click away, a lost focus).
    pub(crate) fn save_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self
            .renaming
            .as_ref()
            .map(|f| f.input.read(cx).content.to_string());
        self.finish_rename(typed, window, cx);
    }

    /// Close the open field: `typed` is the text to save, `None` cancels (Esc).
    pub(crate) fn finish_rename(
        &mut self,
        typed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = self.renaming.take() else {
            return;
        };
        // A window closed under the field no longer has the key: nothing to name.
        let key = f.key;
        if let Some(t) = f.r.finish(typed.as_deref())
            && let Some(l) = self.live_mut()
            && l.title_key.values().any(|k| *k == key)
        {
            match key {
                // A chat's title is the daemon's (`chat.update`); it comes back as `node_updated`.
                // A progress tab's field adds an item; it names nothing.
                crate::derive::TitleKey::Step(v) => {
                    let calls = crate::viewer::add_item(&l.model, v, &t);
                    l.send_all(calls);
                }
                crate::derive::TitleKey::ViewsWindow(root, window) => {
                    crate::views::window::rename(l, root, window, t);
                }
                crate::derive::TitleKey::Card(v) => {
                    let calls = crate::viewer::place::rename(&mut l.model, v, &t);
                    l.send_all(calls);
                }
                crate::derive::TitleKey::Chat(root) => {
                    l.send_all(vec![clerse_protocol::Call::ChatUpdate {
                        node_id: root,
                        title: Some(t),
                        description: None,
                        by: clerse_protocol::Author::Owner,
                        collection: None,
                        state: None,
                    }]);
                }
                _ => {
                    l.ui.titles.insert(key, t);
                }
            }
            l.dirty = true;
        }
        self.restore_focus(window, cx);
        self.sync(cx);
    }

    /// Focus goes where the mode says (the composer in Insert), not always the canvas: after a
    /// field (a rename, a description) closes.
    pub(crate) fn restore_focus(&self, window: &mut Window, cx: &App) {
        let insert = self
            .live_ref()
            .is_some_and(|l| l.model.mode == Mode::Insert);
        window.focus(&if insert {
            self.input.read(cx).focus.clone()
        } else {
            self.focus.clone()
        });
    }
}
