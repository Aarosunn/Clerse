//! A chat's Views window on the canvas (UX page `.vpanel`, `foldViews`, `vpmenu`, Add > View):
//! its tab's + menu, fold and rename, drawn over the section frame. What it shows is derived
//! (`canvas::views_window`); what it changes is stored with the chat's section (`canvas.set`,
//! one undo step each) or made as Views (`view.create`). Impls on the workbench.

use std::rc::Rc;

use clerse_protocol::{NodeId, SectionLayout};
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
use crate::canvas::views_window::{self, ViewsWin};
use crate::chat::live::{Live, unix_ms};
use crate::derive::TitleKey;

/// What a press on a Views window's tab does.
pub type ViewsPress = Rc<dyn Fn(NodeId, ViewsWinHit, &mut Window, &mut App)>;

/// The workbench's parts of the Views windows drawn this frame: the press handler, and the one
/// window that has its rename field or + menu open.
pub struct Parts {
    pub on: ViewsPress,
    pub field: Option<(NodeId, AnyElement)>,
    /// The rename field of a chat's section tab, and its width (design px).
    pub section_field: Option<(NodeId, AnyElement, f32)>,
    pub menu: Option<(NodeId, AnyElement)>,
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
    let chat = v.chat;
    let mine = |p: &mut Option<(NodeId, AnyElement)>| p.take_if(|(c, _)| *c == chat).map(|p| p.1);
    let (field, menu) = (mine(&mut parts.field), mine(&mut parts.menu));
    let tab = v.tab();
    let on = parts.on.clone();
    let (w, h) = (v.frame.w, v.frame.h + tab.h);
    let el = ui::views_window(
        v.label(),
        (w, h),
        v.folded,
        (v.drop, v.flash, accent),
        field,
        menu,
        Rc::new(move |hit, w, cx| on(chat, hit, w, cx)),
    );
    let landing = v.landing.map(|r| {
        div()
            .absolute()
            .left(u(r.x - tab.x))
            .top(u(r.y - tab.y))
            .w(u(r.w))
            .h(u(r.h))
            .child(ui::landing_box())
    });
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
        .child(div().size_full().opacity(opacity).child(el))
        .children(landing)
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
            let mut new = crate::canvas::section::pushed(&l.sections, Some(&now), Some(mover));
            new.push(now);
            let drawn: Vec<SectionLayout> = l.sections.iter().map(|s| s.layout.clone()).collect();
            l.model.arrange(&drawn, &new, None)
        }
    };
    l.send_all(calls);
    l.dirty = true;
    true
}

/// The Views window of chat `root` takes the name `name` (a rename field closed), undoable.
pub(crate) fn rename(l: &mut Live, root: NodeId, name: String) {
    let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
    arrange(
        l,
        root,
        |s| s.views_name = name,
        Some("rename the Views window"),
    );
}

/// The fold step's undo label (`foldViews`).
fn fold_label(on: bool) -> &'static str {
    if on {
        "fold the Views window"
    } else {
        "unfold the Views window"
    }
}

impl Workbench {
    /// This frame's [`Parts`].
    pub(crate) fn views_parts(&self, cx: &mut Context<Self>) -> Parts {
        let this = cx.entity().downgrade();
        let on: ViewsPress = Rc::new(move |chat, hit, w, cx| {
            this.update(cx, |t, cx| t.views_hit(chat, hit, w, cx)).ok();
        });
        let field = self.renaming.as_ref().and_then(|f| match f.key {
            TitleKey::ViewsWindow(chat) => Some((
                chat,
                ui::rename_pill(crate::app::rename::field_width("Views"), f.input.clone())
                    .debug_selector(|| "views-win-rename".to_string())
                    .into_any_element(),
            )),
            _ => None,
        });
        let menu = self.views_menu.map(|chat| {
            let rows = (MENU.iter())
                .map(|(l, r)| ui::popover_row(*l).right(*r))
                .collect();
            let (pick, shut) = (cx.entity().downgrade(), cx.entity().downgrade());
            let anchor = div().size(u(clerse_theme::tokens::VIEWS_WIN_BTN));
            let pop = ui::popover("views-win-menu", anchor, rows, 0)
                .below()
                .width(clerse_theme::tokens::VIEWS_WIN_MENU_W)
                .on_pick(move |i, w, cx| {
                    pick.update(cx, |t, cx| t.views_menu_pick(chat, i, w, cx))
                        .ok();
                })
                .on_dismiss(move |_, cx| {
                    shut.update(cx, |t, cx| {
                        t.views_menu = None;
                        cx.notify();
                    })
                    .ok();
                });
            (chat, pop.into_any_element())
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

    /// A press on chat `chat`'s Views window tab.
    pub(crate) fn views_hit(
        &mut self,
        chat: NodeId,
        hit: ViewsWinHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match hit {
            ViewsWinHit::Add => {
                self.views_menu = match self.views_menu {
                    Some(c) if c == chat => None,
                    _ => Some(chat),
                };
                cx.notify();
            }
            ViewsWinHit::Fold => {
                self.views_menu = None;
                if let Some(l) = self.live_mut() {
                    let on = !(l.sections.iter())
                        .any(|s| s.layout.root == chat && s.layout.views_folded);
                    arrange(l, chat, |s| s.views_folded = on, Some(fold_label(on)));
                    cx.notify();
                }
            }
            ViewsWinHit::Rename => self.start_views_rename(chat, window, cx),
            ViewsWinHit::Hold(at) => {
                self.views_menu = None;
                self.start_views_hold(chat, at);
            }
        }
    }

    /// A double-click on chat `chat`'s Views window tab: its name becomes a selected field.
    fn start_views_rename(&mut self, chat: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_rename(None, window, cx);
        let id = views_window::window_id(chat);
        let Some(name) = self.scene.sections.iter().find_map(|s| {
            let v = s.tiled.as_ref()?.views.as_ref()?;
            (v.chat == chat).then(|| v.name.clone())
        }) else {
            return;
        };
        let key = TitleKey::ViewsWindow(chat);
        self.open_rename(Rename::named(id, &name), key, name, window, cx);
    }

    /// Row `i` of chat `chat`'s + menu: a new View of that type tiles into its Views window
    /// (a folded window opens first). A new note takes the keyboard.
    pub(crate) fn views_menu_pick(
        &mut self,
        chat: NodeId,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.views_menu = None;
        let Some((kind, _)) = MENU.get(i).copied() else {
            return;
        };
        if let Some(l) = self.live_mut() {
            arrange(l, chat, |s| s.views_folded = false, None);
        }
        self.add_view(window, cx, move |m, _| {
            crate::viewer::window_view(m, chat, kind)
        });
    }

    /// Add > View (UX `C.addView("view")`): the selected chat's section gets an empty Views
    /// window; when it has one with cards already, that one unfolds and flashes instead.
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
        if d.open.views || d.layout.views_open {
            arrange(l, chat, |s| s.views_folded = false, None);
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
            arrange(l, chat, |s| s.views_open = true, Some("add a Views window"));
        }
        cx.notify();
    }
}
