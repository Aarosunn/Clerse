//! A chat's Views windows on the canvas (UX page `.vpanel`, `winMin`, `vpmenu`, Add > View):
//! their tabs, + menu, minimise, close and rename, drawn over the section frame. What it shows is derived
//! (`canvas::views_window`); what it changes is stored with the chat's section (`canvas.set`,
//! one undo step each) or made as Views (`view.create`). Impls on the workbench.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use clerse_protocol::{NodeId, SectionLayout, SectionTile, ViewId, ViewState, ViewsWindowId};
use clerse_theme::components::{self as ui, TabTone, ViewsWinHit};
use clerse_theme::tokens::u;
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
};

use crate::app::rename::Rename;
use crate::app::workbench::{FieldAt, Workbench};
use crate::canvas::drag;
use crate::canvas::landing::{Held, TabAt};
use crate::canvas::paint::Camera;
use crate::canvas::relax::Mover;
use crate::canvas::scene::Rect;
use crate::canvas::section;
use crate::canvas::views_window::{self, Selected, Symbol, ViewsWin};
use crate::chat::live::Live;
use crate::derive::TitleKey;

/// What a press on a Views window's tab does.
pub type ViewsPress = Rc<dyn Fn(WinKey, ViewsWinHit, &mut Window, &mut App)>;

/// A Views window: its chat and its own id.
pub type WinKey = (NodeId, ViewsWindowId);

/// The workbench's parts of the Views windows drawn this frame: the press handler, and the one
/// window that has its rename field or + menu open.
pub struct Parts {
    pub on: ViewsPress,
    pub field: Option<(WinKey, ui::NameField)>,
    /// The rename field of a chat's section tab, and the room it has (design px).
    pub section_field: Option<(NodeId, ui::NameField, f32)>,
    pub menu: Option<(WinKey, AnyElement)>,
    /// The tab in the hand.
    pub held_tab: Option<WinKey>,
    /// Where the tabs of the stacks stand, and the camera they are drawn with.
    pub tab_places: (TabPlaces, Camera),
}

/// Where the tabs of the stacks stood when they were drawn last (canvas px): for the drag over a
/// row, whose widths only the layout knows. Emptied before each drawing, so a row that is gone is
/// not in it.
pub type TabPlaces = Rc<RefCell<HashMap<WinKey, TabAt>>>;

/// The + menu's rows (UX `.vp-menu`): the View types a Views window takes.
pub const MENU: [(&str, &str); 3] = [
    ("Note", "you write it"),
    ("Image", "screenshot, mock-up"),
    ("File", "text or code"),
];

/// Views window `v`, drawn at `tile` this opaque, of a section whose box is drawn at `section`:
/// positioned in that box.
/// `accent`: true when this section is the selected chat's section (UX `.psection.csel`).
pub fn element(
    v: &ViewsWin,
    (tile, opacity): (Rect, f32),
    section: Rect,
    accent: bool,
    parts: &mut Parts,
) -> AnyElement {
    let key = (v.chat, v.id);
    let (field, menu) = (
        parts.field.take_if(|(k, _)| *k == key).map(|p| p.1),
        parts.menu.take_if(|(k, _)| *k == key).map(|p| p.1),
    );
    let on = parts.on.clone();
    let (w, h) = (tile.w, tile.h);
    let tone = match (v.sel, accent) {
        (true, _) => TabTone::Selected,
        (false, true) => TabTone::Rest,
        (false, false) => TabTone::Dim,
    };
    let el = ui::views_window(
        views_window::window_id(v.chat, v.place()),
        v.label(),
        (w, h),
        tone,
        move |hit, w, cx| on(key, hit, w, cx),
    )
    .tabs(stack_tabs(v))
    .field(field)
    .menu(menu);
    let el = if v.tabs.is_empty() {
        el
    } else {
        let ((places, camera), chat) = (parts.tab_places.clone(), v.chat);
        let held = parts.held_tab.filter(|k| k.0 == chat);
        el.held_tab(held.map(|k| k.1))
            .on_tab_laid(move |id, tab, room| {
                let at = TabAt {
                    rect: camera.world_rect(tab),
                    room: f32::from(room) / camera.zoom,
                };
                places.borrow_mut().insert((chat, id), at);
            })
    };
    div()
        .absolute()
        .left(u(tile.x - section.x))
        .top(u(tile.y - section.y))
        .w(u(w))
        .h(u(h))
        .opacity(opacity)
        .debug_selector(|| format!("views-win-{}-{}", key.0, key.1))
        .child(el)
        .into_any_element()
}

fn stack_tabs(v: &ViewsWin) -> Vec<ui::RowTab> {
    (v.tabs.iter())
        .map(|t| ui::RowTab {
            id: t.id,
            label: t.label.clone().into(),
            shown: t.id == v.id,
            own: t.own,
            mark: None,
            tip: None,
        })
        .collect()
}

/// Views window `v` drawn `size` large on its way into or out of its symbol: nothing in it
/// answers. The one selected has its colour on the way already.
pub fn ghost(v: &ViewsWin, size: (f32, f32)) -> AnyElement {
    let id = views_window::window_id(v.chat, v.place());
    let tone = if v.sel {
        TabTone::Selected
    } else {
        TabTone::Rest
    };
    ui::views_window(id, v.label(), size, tone, |_, _, _| {})
        .tabs(stack_tabs(v))
        .into_any_element()
}

/// The symbols of a section's minimised Views windows, positioned in the section's box, which is
/// `size` as drawn now.
pub fn symbols(
    of: &[Symbol],
    size: (f32, f32),
    accent: bool,
    on: &ViewsPress,
) -> impl Iterator<Item = AnyElement> {
    let at = Rect {
        x: 0.,
        y: 0.,
        w: size.0,
        h: size.1,
    };
    (of.iter().enumerate()).map(move |(i, m)| {
        let r = views_window::symbol_rect(at, i, of.len());
        let (key, on) = ((m.chat, m.id), on.clone());
        let tip = ui::symbol_tip(&m.name, m.cards);
        div()
            .absolute()
            .left(u(r.x))
            .top(u(r.y))
            .child(
                ui::views_symbol(views_window::window_id(m.chat, m.id), tip, move |w, cx| {
                    on(key, ViewsWinHit::Back, w, cx)
                })
                .own(m.own)
                .dim(!accent),
            )
            .into_any_element()
    })
}

/// The Views window that holds card `view` in its chat's section as drawn.
pub(crate) fn window_of(l: &Live, view: ViewId) -> Option<WinKey> {
    (l.sections.iter()).find_map(|s| {
        let w = views_window::of_card(&s.layout, view)?;
        Some((s.layout.root, w.id))
    })
}

/// [`window_of`] when that window cannot be seen: minimised, or behind another tab.
pub(crate) fn unseen(l: &Live, view: ViewId) -> Option<WinKey> {
    window_of(l, view).filter(|(chat, id)| {
        (l.sections.iter())
            .find(|s| s.layout.root == *chat)
            .is_some_and(|s| !views_window::shown(&s.layout, &s.open, *id))
    })
}

/// The window of card `view` comes back and shows it, should it be minimised or behind another
/// tab. No undo step: nothing was moved.
pub(crate) fn reveal(l: &mut Live, view: ViewId) {
    if let Some((chat, id)) = unseen(l, view) {
        arrange(l, chat, |s| views_window::minimise(s, id, false), None);
    }
}

/// The cards of Views window `(chat, id)`, the minimised and hidden ones too.
fn cards_of(l: &Live, (chat, id): WinKey) -> Vec<ViewId> {
    let Some(s) = l.sections.iter().find(|s| s.layout.root == chat) else {
        return vec![];
    };
    let held = views_window::find(&s.layout, id).map_or(&[][..], |w| &w.cards);
    let all = s.open.views.iter().chain(&s.open.resting);
    all.filter(|v| held.contains(v)).copied().collect()
}

/// The name of Views window `(chat, id)`.
fn name_of(l: &Live, (chat, id): WinKey) -> Option<String> {
    let s = l.sections.iter().find(|s| s.layout.root == chat)?;
    views_window::find(&s.layout, id).map(views_window::name)
}

/// "its 3 cards", "its card".
fn its_cards(n: usize) -> String {
    match n {
        1 => "its card".into(),
        n => format!("its {n} cards"),
    }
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
            let mut new = section::pushed(&l.sections, std::slice::from_ref(&now), Some(mover));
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
            TitleKey::ViewsWindow(chat, id) => Some(((chat, id), f.field("views-win-rename", cx))),
            _ => None,
        });
        let section_field = (self.renaming.as_ref()).and_then(|f| {
            let FieldAt::Section(chat) = f.at else {
                return None;
            };
            let section = (self.scene.sections.iter())
                .find(|s| s.tiled.as_ref().is_some_and(|t| t.chat == chat))?;
            let room = section.rect.w - ui::SECTION_NAME_KEEP;
            Some((chat, f.field("section-rename", cx), room))
        });
        let menu = self.views_menu.map(|key| {
            let rows = (MENU.iter())
                .map(|(l, r)| ui::popover_row(*l).right(*r))
                .collect();
            let (pick, shut) = (cx.entity().downgrade(), cx.entity().downgrade());
            let anchor = div().size(u(clerse_theme::tokens::VIEWS_WIN_BTN));
            let pop = ui::popover("views-win-menu", anchor, rows, None)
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
        Parts {
            on,
            field,
            section_field,
            menu,
            held_tab: self.held_tab(),
            tab_places: (self.tab_places.clone(), self.drawn_camera()),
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
        match hit {
            ViewsWinHit::Add => {
                self.select_views(key, cx);
                self.views_menu = match self.views_menu {
                    Some(k) if k == key => None,
                    _ => Some(key),
                };
                // The list has the keys: Esc closes it.
                window.focus(&self.focus);
                self.adopt_focus(window, cx);
                cx.notify();
            }
            ViewsWinHit::Minimise => self.minimise_views(key, cx),
            ViewsWinHit::Close => self.close_views(key, cx),
            ViewsWinHit::Rename => self.start_views_rename(key, window, cx),
            ViewsWinHit::Hold(at) => {
                self.views_menu = None;
                self.select_views(key, cx);
                let held = Held::Tile(SectionTile::Views(key.1));
                self.start_carry(held, key.0, at, None, cx);
            }
            ViewsWinHit::HoldTab(id, at, tab) => {
                self.views_menu = None;
                let tab = self.drawn_camera().world_rect(tab);
                self.start_tab_carry(id, key.0, tab, at, cx);
            }
            // The release of a drag that ended on its own tab is no click.
            ViewsWinHit::Show(_) if std::mem::take(&mut self.suppress_head_click) => {}
            ViewsWinHit::Show(id) => self.show_views((key.0, id), cx),
            ViewsWinHit::CloseTab(id) => self.close_views((key.0, id), cx),
            ViewsWinHit::RenameTab(id) => self.start_views_rename((key.0, id), window, cx),
            ViewsWinHit::Back => self.bring_back_views(key, cx),
        }
    }

    /// Views window `key` takes the colour from its chat's window, and is the one used last. In
    /// another chat's section that chat is selected first.
    pub(crate) fn select_views(&mut self, key: WinKey, cx: &mut Context<Self>) {
        self.select_views_with(key, |_| {}, cx);
    }

    /// [`Self::select_views`], its section changed by `change` in the same write.
    fn select_views_with(
        &mut self,
        (chat, id): WinKey,
        change: impl FnOnce(&mut SectionLayout),
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let here = l.selected_section();
        if here != Some(chat)
            && let Some(n) = l.model.chat_newest(chat)
        {
            l.model.select(Some(n));
        }
        let over = (l.model.selected).and_then(|n| l.win_of_node.get(&n).copied());
        l.ui.views_sel = Some(Selected { chat, id, over });
        l.ui.side_sel = None;
        let used = |s: &mut SectionLayout| {
            change(s);
            views_window::touch(s, id);
        };
        arrange(l, chat, used, None);
        // A hold that starts with this press stores the section as it is drawn: that knows too.
        if let Some(d) = l.sections.iter_mut().find(|s| s.layout.root == chat) {
            views_window::touch(&mut d.layout, id);
        }
        l.dirty = true;
        cx.notify();
    }

    /// The selected chat's or branch's window has the colour again.
    pub(crate) fn unselect_views(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && (l.ui.views_sel.take().is_some() | l.ui.side_sel.take().is_some())
        {
            l.dirty = true;
            cx.notify();
        }
    }

    /// A click on the tab of window `key` in its stack: it shows, and nothing else moves. No undo
    /// step.
    fn show_views(&mut self, key: WinKey, cx: &mut Context<Self>) {
        self.views_menu = None;
        self.select_views_with(key, |s| views_window::show(s, key.1), cx);
    }

    /// The dash: window `key` goes to its symbol with its cards.
    fn minimise_views(&mut self, key: WinKey, cx: &mut Context<Self>) {
        self.views_menu = None;
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(name) = name_of(l, key) else {
            return;
        };
        let n = cards_of(l, key).len();
        let away = |s: &mut SectionLayout| views_window::minimise(s, key.1, true);
        change(l, key.0, away, &format!("minimise {name}"));
        let with = if n > 0 {
            format!(" with {}", its_cards(n))
        } else {
            String::new()
        };
        l.model.status = format!(
            "{name} minimised{with}: the round symbol at the section's top right brings it back"
        );
        cx.notify();
    }

    /// A click on the symbol of window `key`: it is back in its place, and selected.
    fn bring_back_views(&mut self, key: WinKey, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(name) = name_of(l, key) else {
            return;
        };
        let back = |s: &mut SectionLayout| views_window::minimise(s, key.1, false);
        change(l, key.0, back, &format!("bring back {name}"));
        self.light_views(key);
        if let Some(l) = self.live_mut() {
            l.model.status.clear();
        }
        cx.notify();
    }

    /// The x: window `key` closes and its cards with it, one undo step.
    fn close_views(&mut self, key: WinKey, cx: &mut Context<Self>) {
        self.views_menu = None;
        self.flush_note_saves(cx);
        let (chat, id) = key;
        let Some(l) = self.live_mut() else {
            return;
        };
        let (Some(name), Some(d)) = (
            name_of(l, key),
            l.sections.iter().find(|s| s.layout.root == chat).cloned(),
        ) else {
            return;
        };
        let cards = cards_of(l, key);
        let mut open = d.open.clone();
        open.views.retain(|v| !cards.contains(v));
        open.resting.retain(|v| !cards.contains(v));
        let mut now = d.layout.clone();
        views_window::close(&mut now, id);
        let now = section::settle(&now, &d.home, &open);
        let (undo, redo) = (cards.iter())
            .filter_map(|v| crate::viewer::state_step(&l.model, *v, ViewState::Closed))
            .unzip();
        let mover = Mover {
            section: d.id,
            dir: None,
        };
        let mut new = section::pushed(&l.sections, std::slice::from_ref(&now), Some(mover));
        new.push(now);
        let drawn: Vec<SectionLayout> = l.sections.iter().map(|s| s.layout.clone()).collect();
        let label = format!("close {name}");
        let calls = (l.model).arrange_with(&drawn, &new, &label, undo, redo);
        if !calls.is_empty() {
            let with = match cards.len() {
                0 => String::new(),
                n => format!(" with {}", its_cards(n)),
            };
            l.model.status = format!("{name} closed{with} (u undoes)");
        }
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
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
        let name = self.live_ref().and_then(|l| name_of(l, (chat, id)));
        let Some(name) = name else {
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

    /// Add > View (UX `C.addView("view")`): the selected chat's section gets one more Views
    /// window, empty: a tab in the one used last, if one is open. It takes the colour. A chat in
    /// full screen goes back first: the window stands beside it.
    pub(crate) fn add_views_window(&mut self, cx: &mut Context<Self>) {
        if let Some(chat) = self.live_ref().and_then(|l| l.selected_section()) {
            self.unfold_chat(chat as u64, cx);
        }
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(chat) = l.selected_section() else {
            l.model.status = "View: select a chat first".into();
            l.dirty = true;
            return cx.notify();
        };
        let Some(open) = (l.sections.iter())
            .find(|s| s.layout.root == chat)
            .map(|s| s.open.clone())
        else {
            return;
        };
        self.put_back(cx);
        let Some(l) = self.live_mut() else {
            return;
        };
        let mut made = None;
        change(
            l,
            chat,
            |s| made = Some(views_window::add(s, &open)),
            crate::state::ADD_VIEWS_WINDOW,
        );
        if let Some(id) = made {
            self.light_views((chat, id));
        }
        cx.notify();
    }

    /// Window `key`, just changed and used last already, takes the colour.
    pub(crate) fn light_views(&mut self, (chat, id): WinKey) {
        if let Some(l) = self.live_mut() {
            let over = (l.model.selected).and_then(|n| l.win_of_node.get(&n).copied());
            l.ui.views_sel = Some(Selected { chat, id, over });
            l.ui.side_sel = None;
            l.dirty = true;
        }
    }
}
