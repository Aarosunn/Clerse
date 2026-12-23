use super::*;
use crate::derive::TitleKey;
use crate::state::unsent::{Made, Named};
use crate::undo::Local;

const NAME_MAX: usize = 80;

impl RenameField {
    pub(crate) fn field(&self, tag: &'static str, cx: &App) -> ui::NameField {
        let input = div()
            .debug_selector(move || tag.to_string())
            .child(self.input.clone());
        ui::name_field(self.input.read(cx).content.clone(), input)
    }
}

impl Workbench {
    pub(crate) fn start_rename(&mut self, id: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_rename(None, window, cx);
        self.win_drag = None;
        self.carry_home(cx);
        self.cancel_hold();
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

    pub(crate) fn start_chat_rename(
        &mut self,
        root: NodeId,
        at: FieldAt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(None, window, cx);
        self.win_drag = None;
        self.cancel_hold();
        let key = TitleKey::Chat(root);
        let known = (self.live_ref()).is_some_and(|l| l.title_key.values().any(|k| *k == key));
        let name = (self.scene.sections.iter())
            .find(|s| s.tiled.as_ref().is_some_and(|t| t.chat == root))
            .map(|s| s.label.clone());
        let Some(name) = name.filter(|_| known) else {
            return;
        };
        let r = Rename::named(root as WinId, &name);
        self.open_rename(r, key, name, window, cx);
        if let Some(f) = &mut self.renaming {
            f.at = at;
        }
        self.sync(cx);
    }

    pub(crate) fn open_rename(
        &mut self,
        r: Rename,
        key: TitleKey,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| TextInput::new("", window, cx));
        input.update(cx, |i, _| {
            i.limit = (!matches!(key, TitleKey::Step(_))).then_some(NAME_MAX);
            i.set_text(title);
            i.select_all();
        });
        let focus = input.read(cx).focus.clone();
        let subs = [
            cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
                t.finish_rename(Some(e.0.clone()), w, cx)
            }),
            cx.on_blur(&focus, window, |t, w, cx| t.save_rename(w, cx)),
            cx.observe(&input, |t, _, _| t.kept.changed = true),
        ];
        window.focus(&focus);
        self.renaming = Some(RenameField {
            r,
            at: FieldAt::Window,
            key,
            input,
            _subs: subs,
        });
        self.sync(cx);
    }

    pub(crate) fn in_rename_box(
        &self,
        input: &Entity<TextInput>,
        at: Point<Pixels>,
        window: &Window,
        cx: &App,
    ) -> bool {
        let crumb = (self.renaming.as_ref()).is_some_and(|f| f.at == FieldAt::Crumb);
        let zoom = if crumb { 1. } else { self.drawn_camera().zoom };
        let pad = px(8. * zoom);
        input.read(cx).on_screen(window).dilate(pad).contains(&at)
    }

    pub(crate) fn save_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self
            .renaming
            .as_ref()
            .map(|f| f.input.read(cx).content.to_string());
        self.finish_rename(typed, window, cx);
    }

    pub(crate) fn renamed_in(&self) -> Option<WinId> {
        let f = self.renaming.as_ref()?;
        Some(match f.key {
            TitleKey::ViewsWindow(chat, _) => chat as WinId,
            _ => f.r.win,
        })
    }

    pub(crate) fn names_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = self.live_ref() else { return };
        let Some((node, tab, name)) = l.model.names_back.first().cloned() else {
            return;
        };
        if self.renaming.is_some() || l.model.mode != Mode::Normal || !self.on_canvas() {
            return;
        }
        match tab {
            true => self.start_rename(node as WinId, window, cx),
            false => self.start_chat_rename(node, FieldAt::Crumb, window, cx),
        }
        let Some(f) = &self.renaming else { return };
        f.input.update(cx, |i, cx| {
            i.set_text(name);
            cx.notify();
        });
        if let Some(l) = self.live_mut() {
            l.model.names_back.remove(0);
        }
    }

    pub(crate) fn finish_rename(
        &mut self,
        typed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = &self.renaming else {
            return;
        };
        let waits = matches!(
            f.key,
            TitleKey::File(_) | TitleKey::Chat(_) | TitleKey::Branch(_)
        );
        let new = f.r.clone().finish(typed.as_deref()).is_some();
        if new
            && !waits
            && let Some(l) = self.live_ref()
            && !l.model.connected
            && l.title_key.values().any(|k| *k == f.key)
        {
            let (input, text) = (f.input.clone(), typed.unwrap_or_default());
            input.update(cx, |i, cx| {
                i.set_text(text);
                cx.notify();
            });
            if let Some(l) = self.live_mut() {
                l.model.status = "not connected".into();
                l.dirty = true;
            }
            return self.sync(cx);
        }
        let Some(f) = self.renaming.take() else {
            return;
        };
        self.kept.changed = true;
        let key = f.key;
        if let Some(t) = f.r.finish(typed.as_deref())
            && let Some(l) = self.live_mut()
            && l.title_key.values().any(|k| *k == key)
        {
            match key {
                TitleKey::Step(v) => {
                    let calls = crate::viewer::add_item(&mut l.model, v, &t);
                    l.send_all(calls);
                }
                TitleKey::ViewsWindow(root, window) => {
                    crate::views::window::rename(l, root, window, t)
                }
                TitleKey::Card(v) => {
                    let calls = crate::viewer::place::rename(&mut l.model, v, &t);
                    l.send_all(calls);
                }
                TitleKey::Chat(root) => name_chat(l, root, f.at, clean(&t)),
                TitleKey::Branch(head) => name_branch(l, head, clean(&t)),
                TitleKey::File(_) => name_file(l, key, clean(&t)),
            }
            l.dirty = true;
        }
        self.restore_focus(window, cx);
        self.sync(cx);
    }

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

impl RenameField {
    pub(crate) fn typed(&self, m: &Model, cx: &App) -> Option<(Option<NodeId>, Named, String)> {
        let text = self.input.read(cx).content.to_string();
        self.r.clone().finish(Some(&text))?;
        let card = |id| (m.views.iter()).find(|v| v.id == id).map(Made::from);
        let (node, of) = match &self.key {
            TitleKey::Chat(root) => {
                let tab = self.at == FieldAt::Window;
                (Some(*root), Named::Chat { tab })
            }
            TitleKey::Branch(head) => (Some(*head), Named::Branch),
            TitleKey::ViewsWindow(root, window) => (Some(*root), Named::Views { window: *window }),
            TitleKey::Card(v) => (None, Named::Card { view: card(*v)? }),
            TitleKey::Step(v) => (None, Named::Step { view: card(*v)? }),
            TitleKey::File(_) => return None,
        };
        Some((node, of, text))
    }
}

pub(super) fn save_typed(l: &mut Live, node: Option<NodeId>, of: Named, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let calls = match (of, node) {
        (Named::Card { view }, _) if l.model.card(view).is_some() => {
            crate::viewer::place::rename(&mut l.model, view.id, text)
        }
        (Named::Step { view }, _) if l.model.card(view).is_some() => {
            crate::viewer::add_item(&mut l.model, view.id, text)
        }
        (Named::Chat { tab: true }, Some(root)) => {
            return name_chat(l, root, FieldAt::Window, clean(text));
        }
        (Named::Chat { tab: false }, Some(root)) => {
            return name_chat(l, root, FieldAt::Crumb, clean(text));
        }
        (Named::Branch, Some(head)) => return name_branch(l, head, clean(text)),
        (Named::Views { window }, Some(root)) => {
            return crate::views::window::rename(l, root, window, text.into());
        }
        _ => return,
    };
    l.send_all(calls);
}

fn clean(name: &str) -> String {
    (name.chars().filter(|c| !c.is_control()))
        .take(NAME_MAX)
        .collect()
}

fn name_chat(l: &mut Live, root: NodeId, at: FieldAt, name: String) {
    let (what, tab) = match at {
        FieldAt::Window => ("chat", Some(true)),
        FieldAt::Section(_) | FieldAt::Crumb => ("section", None),
    };
    let label = format!("rename {what} to {name}");
    let said = format!("renamed to {name}: the section and its chat share the name (u undoes)");
    send_name(l, root, label, said, name, tab);
}

fn name_branch(l: &mut Live, head: NodeId, name: String) {
    let label = format!("rename branch to {name}");
    let said = format!("branch renamed to {name} (u undoes)");
    send_name(l, head, label, said, name, Some(true));
}

fn send_name(
    l: &mut Live,
    head: NodeId,
    label: String,
    said: String,
    name: String,
    tab: Option<bool>,
) {
    let calls = l.model.name_thread(&label, head, name, tab);
    if !calls.is_empty() {
        l.model.status = said;
        l.send_all(calls);
    }
}

fn name_file(l: &mut Live, key: TitleKey, name: String) {
    let step = Local::Title {
        from: l.ui.titles.get(&key).cloned(),
        to: Some(name.clone()),
        key,
    };
    (l.model).act_local(&format!("rename file to {name}"), step.clone());
    l.ui.apply_name(step);
    l.model.status = format!("file renamed to {name} (u undoes)");
}
