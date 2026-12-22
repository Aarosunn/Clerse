//! A chat's Views windows on the canvas (UX page `.vpanel`, `winMin`, `vpmenu`, Add > View):
//! their tab's + menu, minimise and rename, drawn over the section frame. What it shows is derived
//! (`canvas::views_window`); what it changes is stored with the chat's section (`canvas.set`,
//! one undo step each) or made as Views (`view.create`). Impls on the workbench.

use std::rc::Rc;

use clerse_protocol::{NodeId, SectionLayout, ViewsWindowId};
use clerse_theme::components::{self as ui, ViewsWinHit};
use clerse_theme::tokens::u;
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
};

use crate::app::rename::Rename;
use crate::app::workbench::Workbench;
use crate::canvas::drag;
use crate::canvas::relax::Mover;
use crate::canvas::scene::Rect;
use crate::canvas::section;
use crate::canvas::views_window::{self, ViewsWin};
use crate::chat::live::{Live, unix_ms};
use crate::derive::TitleKey;

/// What a press on a Views window's tab does.
pub type ViewsPress = Rc<dyn Fn(WinKey, ViewsWinHit, &mut Window, &mut App)>;

/// A Views window: its chat and its own id.
pub type WinKey = (NodeId, ViewsWindowId);

/// The workbench's parts of the Views windows drawn this frame: the press handler, and the one
/// window that has its rename field or + menu open.
pub struct Parts {
    pub on: ViewsPress,
    pub field: Option<(WinKey, AnyElement)>,
    /// The rename field of a chat's section tab, and its width (design px).
    pub section_field: Option<(NodeId, AnyElement, f32)>,
    pub menu: Option<(WinKey, AnyElement)>,
}

/// The + menu's rows (UX `.vp-menu`): the View types a Views window takes.
pub const MENU: [(&str, &str); 3] = [
    ("Note", "you write it"),
    ("Image", "screenshot, mock-up"),
    ("File", "text or code"),
];

/// How long the window stays lit when Add > View finds it there (`flashEl(vpanel, 900)`).
pub const FLASH_MS: i64 = clerse_theme::motion::FLASH_TOOL_MS as i64;

/// Views window `v` of a section whose box is `section`, positioned in that box.
/// `accent`: true when this section is the selected chat's section (UX `.psection.csel`).
pub fn element(v: &ViewsWin, section: Rect, accent: bool, parts: &mut Parts) -> AnyElement {
    let key = (v.chat, v.id);
    let mine = |p: &mut Option<(WinKey, AnyElement)>| p.take_if(|(k, _)| *k == key).map(|p| p.1);
    let (field, menu) = (mine(&mut parts.field), mine(&mut parts.menu));
    let tab = v.tab();
    let on = parts.on.clone();
    let (w, h) = (v.frame.w, v.frame.h + tab.h);
    let el = ui::views_window(
        v.label(),
        (w, h),
        (v.drop, v.flash, accent),
        field,
        menu,
        Rc::new(move |hit, w, cx| on(key, hit, w, cx)),
    );
    let opacity = if v.held {
        clerse_theme::tokens::VIEWS_WIN_HELD_OPACITY
    } else {
        1.
    };
    div()
        .absolute()
        .left(u(tab.x - section.x))
        .top(u(tab.y - section.y))
        .w(u(w))
        .h(u(h))
        .debug_selector(|| format!("views-win-{}-{}", key.0, key.1))
        .child(div().size_full().opacity(opacity).child(el))
        .into_any_element()
}

/// Store `change` of chat `chat`'s section as drawn, pushing its neighbours if it grew, in one
/// undo step `label` (`None`: not undoable). False when it changes nothing.
pub(crate) fn arrange(
    l: &mut Live,
    chat: NodeId,
    change: impl FnOnce(&mut SectionLayout),
    label: Option<&str>,
) -> bool {
    let Some(d) = l.sections.iter().find(|s| s.layout.root == chat) else {
        return false;
    };
    let (id, was) = (d.id, d.layout.clone());
    let mut now = was.clone();
    change(&mut now);
    if now == was {
        return false;
    }
    let mover = Mover {
        section: id,
        dir: None,
    };
    let calls = match label {
        Some(label) => drag::arrange(&mut l.model, &l.sections, &was, now, mover, label),
        None => {
            let mut new = section::pushed(&l.sections, Some(&now), Some(mover));
            new.push(now);
            let drawn: Vec<SectionLayout> = l.sections.iter().map(|s| s.layout.clone()).collect();
            l.model.arrange(&drawn, &new, None)
        }
    };
    l.send_all(calls);
    l.dirty = true;
    true
}

/// [`arrange`] for a change of the Views windows that brings a tile or takes one: the section is
/// settled with it.
pub(crate) fn change(
    l: &mut Live,
    chat: NodeId,
    change: impl FnOnce(&mut SectionLayout),
    label: &str,
) {
    let Some(d) = l.sections.iter().find(|s| s.layout.root == chat).cloned() else {
        return;
    };
    let settled = |s: &mut SectionLayout| {
        change(s);
        *s = section::settle(s, &d.home, &d.open);
    };
    arrange(l, chat, settled, Some(label));
}

/// Views window `id` of chat `root` takes the name `name` (a rename field closed), undoable.
pub(crate) fn rename(l: &mut Live, root: NodeId, id: ViewsWindowId, name: String) {
    let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
    arrange(
        l,
        root,
        |s| {
            if let Some(w) = s.windows.iter_mut().find(|w| w.id == id) {
                w.name = name;
            }
        },
        Some("rename the Views window"),
    );
}

impl Workbench {
    /// This frame's [`Parts`].
    pub(crate) fn views_parts(&self, cx: &mut Context<Self>) -> Parts {
        let this = cx.entity().downgrade();
        let on: ViewsPress = Rc::new(move |key, hit, w, cx| {
            this.update(cx, |t, cx| t.views_hit(key, hit, w, cx)).ok();
        });
        let field = self.renaming.as_ref().and_then(|f| match f.key {
            TitleKey::ViewsWindow(chat, id) => Some((
                (chat, id),
                ui::rename_pill(crate::app::rename::field_width("Views"), f.input.clone())
                    .debug_selector(|| "views-win-rename".to_string())
                    .into_any_element(),
            )),
            _ => None,
        });
        let menu = self.views_menu.map(|key| {
            let rows = (MENU.iter())
                .map(|(l, r)| ui::popover_row(*l).right(*r))
                .collect();
            let (pick, shut) = (cx.entity().downgrade(), cx.entity().downgrade());
            let anchor = div().size(u(clerse_theme::tokens::VIEWS_WIN_BTN));
            let pop = ui::popover("views-win-menu", anchor, rows, 0)
                .below()
                .width(clerse_theme::tokens::VIEWS_WIN_MENU_W)
                .on_pick(move |i, w, cx| {
                    pick.update(cx, |t, cx| t.views_menu_pick(key, i, w, cx))
                        .ok();
                })
                .on_dismiss(move |_, cx| {
                    shut.update(cx, |t, cx| {
                        t.views_menu = None;
                        cx.notify();
                    })
                    .ok();
                });
            (key, pop.into_any_element())
        });
        let section_field = (self.renaming.as_ref()).and_then(|f| {
            let chat = f.section?;
            let title = (self.scene.windows.iter())
                .find(|w| w.id == f.r.win)
                .map_or("", |w| w.title.as_str());
            let width = crate::app::rename::field_width(title);
            let field = div()
                .debug_selector(|| "section-rename".to_string())
                .child(f.input.clone())
                .into_any_element();
            Some((chat, field, width))
        });
        Parts {
            on,
            field,
            section_field,
            menu,
        }
    }

    /// A press on the tab of Views window `key`.
    pub(crate) fn views_hit(
        &mut self,
        key: WinKey,
        hit: ViewsWinHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (chat, id) = key;
        match hit {
            ViewsWinHit::Add => {
                self.views_menu = match self.views_menu {
                    Some(k) if k == key => None,
                    _ => Some(key),
                };
                cx.notify();
            }
            ViewsWinHit::Minimise => {
                self.views_menu = None;
                if let Some(l) = self.live_mut() {
                    change(
                        l,
                        chat,
                        |s| views_window::minimise(s, id, true),
                        "minimise the Views window",
                    );
                    cx.notify();
                }
            }
            ViewsWinHit::Rename => self.start_views_rename(key, window, cx),
            ViewsWinHit::Hold(at) => {
                self.views_menu = None;
                self.start_views_hold(chat, id, at);
            }
        }
    }

    /// A double-click on the tab of Views window `(chat, id)`: its name becomes a selected field.
    fn start_views_rename(
        &mut self,
        (chat, id): WinKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_rename(None, window, cx);
        let win = views_window::window_id(chat, id);
        let Some(name) = (self.scene.sections.iter())
            .flat_map(|s| s.tiled.iter().flat_map(|t| &t.views))
            .find(|v| (v.chat, v.id) == (chat, id))
            .map(|v| v.name.clone())
        else {
            return;
        };
        let key = TitleKey::ViewsWindow(chat, id);
        self.open_rename(Rename::named(win, &name), key, name, window, cx);
    }

    /// Row `i` of the + menu of Views window `(chat, id)`: a new View of that type tiles into it
    /// (the window used last takes a new card). A new note takes the keyboard.
    pub(crate) fn views_menu_pick(
        &mut self,
        (chat, id): WinKey,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.views_menu = None;
        let Some((kind, _)) = MENU.get(i).copied() else {
            return;
        };
        if let Some(l) = self.live_mut() {
            arrange(l, chat, |s| views_window::touch(s, id), None);
        }
        self.add_view(window, cx, move |m, _| {
            crate::viewer::window_view(m, chat, kind)
        });
    }

    /// Add > View (UX `C.addView("view")`): the selected chat's section gets an empty Views
    /// window; when it has one already, the one used last comes back if it is minimised, and
    /// flashes.
    pub(crate) fn add_views_window(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(chat) = (l.model.live_selected()).map(|n| crate::viewer::root(&l.model, n)) else {
            l.model.status = "View: select a chat first".into();
            l.dirty = true;
            return cx.notify();
        };
        let Some(d) = l.sections.iter().find(|s| s.layout.root == chat) else {
            return;
        };
        if let Some(id) = views_window::last_used(&d.layout, &d.open) {
            change(
                l,
                chat,
                |s| views_window::minimise(s, id, false),
                "bring back the Views window",
            );
            l.ui.views_flash = Some((chat, unix_ms() + FLASH_MS));
            l.dirty = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(FLASH_MS as u64 + 20))
                    .await;
                this.update(cx, |t, cx| {
                    if let Some(l) = t.live_mut() {
                        l.ui.views_flash = None;
                        l.dirty = true;
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        } else {
            let open = d.open.clone();
            change(
                l,
                chat,
                |s| {
                    views_window::add(s, &open);
                },
                "add a Views window",
            );
        }
        cx.notify();
    }
}
