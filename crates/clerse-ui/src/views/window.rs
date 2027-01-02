use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use clerse_protocol::{
    Call, Card, CardKind, NodeId, SectionLayout, SectionTile, ViewId, ViewState, ViewsWindow,
    ViewsWindowId,
};
use clerse_theme::components::{self as ui, TabTone, ViewsWinHit};
use clerse_theme::tokens::u;
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
};

use crate::app::rename::Rename;
use crate::app::workbench::{FieldAt, Workbench};
use crate::canvas::landing::{Held, TabAt};
use crate::canvas::paint::Camera;
use crate::canvas::relax::Mover;
use crate::canvas::scene::Rect;
use crate::canvas::section;
use crate::canvas::views_window::{self, Symbol, ViewsWin};
use crate::chat::live::Live;
use crate::derive::{LitOn, TitleKey};

pub(crate) type ViewsPress = Rc<dyn Fn(WinKey, ViewsWinHit, &mut Window, &mut App)>;

pub(crate) type WinKey = (NodeId, ViewsWindowId);

pub struct Parts {
    pub on: ViewsPress,
    pub field: Option<(WinKey, ui::NameField)>,
    pub section_field: Option<(NodeId, ui::NameField, f32)>,
    pub menu: Option<(WinKey, AnyElement)>,
    pub held_tab: Option<WinKey>,
    pub tab_places: (TabPlaces, Camera),
}

pub(crate) type TabPlaces = Rc<RefCell<HashMap<WinKey, TabAt>>>;

pub(crate) const MENU: [(&str, &str); 3] = [
    ("Note", "you write it"),
    ("Image", "screenshot, mock-up"),
    ("File", "text or code"),
];

pub(crate) fn element(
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
    let el = of_kind(el, v.kind);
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

fn of_kind(el: ui::ViewsWindow, kind: CardKind) -> ui::ViewsWindow {
    match kind {
        CardKind::View => el,
        CardKind::Terminal => el.terminals(),
    }
}

fn stack_tabs(v: &ViewsWin) -> Vec<ui::RowTab> {
    (v.tabs.iter())
        .map(|t| ui::RowTab {
            id: t.id,
            label: t.label.clone().into(),
            shown: t.id == v.id,
            own: t.own,
            mark: t.running.then_some(ui::SideMark::Running),
            tip: None,
        })
        .collect()
}

pub(crate) fn ghost(v: &ViewsWin, size: (f32, f32)) -> AnyElement {
    let id = views_window::window_id(v.chat, v.place());
    let tone = if v.sel {
        TabTone::Selected
    } else {
        TabTone::Rest
    };
    let el = ui::views_window(id, v.label(), size, tone, |_, _, _| {}).tabs(stack_tabs(v));
    of_kind(el, v.kind).into_any_element()
}

pub(crate) fn symbols(
    of: &[Symbol],
    size: (f32, f32),
    accent: bool,
    on: &ViewsPress,
) -> impl Iterator<Item = gpui::Div> {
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
        let id = views_window::window_id(m.chat, m.id);
        let symbol = ui::views_symbol(id, tip, move |w, cx| on(key, ViewsWinHit::Back, w, cx));
        let symbol = match m.kind {
            CardKind::View => symbol,
            CardKind::Terminal => symbol.terminals(m.running),
        };
        (div().absolute().left(u(r.x)).top(u(r.y))).child(symbol.own(m.own).dim(!accent))
    })
}

pub(crate) fn window_of(l: &Live, view: ViewId) -> Option<WinKey> {
    window_of_card(l, Card::View(view))
}

pub(crate) fn window_of_card(l: &Live, card: Card) -> Option<WinKey> {
    (l.sections.iter()).find_map(|s| {
        let w = views_window::of_card(&s.layout, card)?;
        Some((s.layout.root, w.id))
    })
}

pub(crate) fn unseen(l: &Live, view: ViewId) -> Option<WinKey> {
    window_of(l, view).filter(|(chat, id)| {
        (l.sections.iter())
            .find(|s| s.layout.root == *chat)
            .is_some_and(|s| !views_window::shown(&s.layout, &s.open, *id))
    })
}

pub(crate) fn reveal(l: &mut Live, view: ViewId) {
    if let Some((chat, id)) = unseen(l, view) {
        arrange(l, chat, |s| views_window::minimise(s, id, false), None);
    }
}

pub(crate) fn cards_of(l: &Live, (chat, id): WinKey) -> Vec<Card> {
    let Some(s) = l.sections.iter().find(|s| s.layout.root == chat) else {
        return vec![];
    };
    let held = views_window::find(&s.layout, id).map_or(&[][..], |w| &w.cards);
    let all = s.open.views.iter().chain(&s.open.resting);
    all.filter(|v| held.contains(v)).copied().collect()
}

fn stored_window(l: &Live, (chat, id): WinKey) -> Option<&ViewsWindow> {
    let s = l.sections.iter().find(|s| s.layout.root == chat)?;
    views_window::find(&s.layout, id)
}

fn name_of(l: &Live, key: WinKey) -> Option<String> {
    stored_window(l, key).map(views_window::name)
}

fn kind_of(l: &Live, key: WinKey) -> CardKind {
    stored_window(l, key).map_or(CardKind::View, views_window::kind)
}

fn away_line(name: &str, n: usize, of: CardKind) -> String {
    let runs = match (of, n) {
        (CardKind::View, _) => "",
        (CardKind::Terminal, 1) => ", which keeps running",
        (CardKind::Terminal, _) => ", which keep running",
    };
    let with = match n {
        0 => String::new(),
        n => format!(" with {}{runs}", its_cards(n)),
    };
    format!("{name} minimised{with}: the round symbol at the section's top right brings it back")
}

pub(crate) fn last_card_line(l: &Live, view: ViewId) -> Option<String> {
    let key = window_of(l, view)?;
    let cards = cards_of(l, key);
    let s = l.sections.iter().find(|s| s.layout.root == key.0)?;
    let mut others = s.open.views.iter().filter(|c| **c != Card::View(view));
    (!others.any(|v| cards.contains(v)))
        .then(|| name_of(l, key))?
        .map(|name| away_line(&name, cards.len(), CardKind::View))
}

fn its_cards(n: usize) -> String {
    match n {
        1 => "its card".into(),
        n => format!("its {n} cards"),
    }
}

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
        Some(label) => section::arrange(&mut l.model, &l.sections, &was, now, mover, label),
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

fn settle_with(
    l: &mut Live,
    d: &section::Drawn,
    now: &SectionLayout,
    open: &section::Open,
    label: &str,
    (undo, redo): (Vec<Call>, Vec<Call>),
) -> Vec<Call> {
    let now = section::settle(now, &d.home, open);
    let mover = Mover {
        section: d.id,
        dir: None,
    };
    let mut new = section::pushed(&l.sections, std::slice::from_ref(&now), Some(mover));
    new.push(now);
    let drawn: Vec<SectionLayout> = l.sections.iter().map(|s| s.layout.clone()).collect();
    l.model.arrange_with(&drawn, &new, label, undo, redo)
}

pub(crate) fn rename(l: &mut Live, root: NodeId, id: ViewsWindowId, name: String) {
    let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
    let (label, said) = match stored_window(l, (root, id)) {
        Some(w) if views_window::kind(w) == CardKind::Terminal => {
            let was = views_window::name(w);
            let now = views_window::name(&ViewsWindow {
                name: name.clone(),
                ..w.clone()
            });
            let said = format!("terminal window renamed to {now} (u undoes)");
            (format!("rename {was} to {now}"), Some(said))
        }
        _ => ("rename the Views window".into(), None),
    };
    let renamed = arrange(
        l,
        root,
        |s| {
            if let Some(w) = s.windows.iter_mut().find(|w| w.id == id) {
                w.name = name;
            }
        },
        Some(&label),
    );
    if let Some(said) = said.filter(|_| renamed) {
        l.model.status = said;
    }
}

impl Workbench {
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

    pub(crate) fn views_hit(
        &mut self,
        key: WinKey,
        hit: ViewsWinHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = (self.live_ref()).map_or(CardKind::View, |l| kind_of(l, key));
        let shells = kind == CardKind::Terminal;
        match hit {
            ViewsWinHit::Add | ViewsWinHit::Close | ViewsWinHit::CloseTab(_) if shells => {}
            ViewsWinHit::Add => {
                self.select_views(key, cx);
                self.views_menu = match self.views_menu {
                    Some(k) if k == key => None,
                    _ => Some(key),
                };
                window.focus(&self.focus, cx);
                self.adopt_focus(window, cx);
                cx.notify();
            }
            ViewsWinHit::Minimise => self.minimise_views(key, cx),
            ViewsWinHit::Close => self.close_views(key, cx),
            ViewsWinHit::Rename => self.start_views_rename(key, window, cx),
            ViewsWinHit::Hold(at) => {
                self.views_menu = None;
                match kind {
                    CardKind::View => self.select_views(key, cx),
                    CardKind::Terminal => self.keys_to_a_shell_of(key, window, cx),
                }
                let held = Held::Tile(SectionTile::Views(key.1));
                self.start_carry(held, key.0, at, None, cx);
            }
            ViewsWinHit::HoldTab(id, at, tab) => {
                self.views_menu = None;
                if shells {
                    self.keys_to_a_shell_of(key, window, cx);
                }
                let tab = self.drawn_camera().world_rect(tab);
                self.start_tab_carry(id, key.0, tab, at, cx);
            }
            ViewsWinHit::Show(_) if std::mem::take(&mut self.suppress_head_click) => {}
            ViewsWinHit::Show(id) => {
                self.show_views((key.0, id), cx);
                if shells {
                    self.keys_to_a_shell_of((key.0, id), window, cx);
                }
            }
            ViewsWinHit::CloseTab(id) => self.close_views((key.0, id), cx),
            ViewsWinHit::RenameTab(id) => self.start_views_rename((key.0, id), window, cx),
            ViewsWinHit::Back => {
                self.bring_back_views(key, cx);
                if shells {
                    self.keys_to_a_shell_of(key, window, cx);
                }
            }
        }
    }

    pub(crate) fn select_views(&mut self, key: WinKey, cx: &mut Context<Self>) {
        self.select_views_with(key, |_| {}, cx);
    }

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
        if here != Some(chat) {
            l.model.select_newest_shown(chat);
        }
        l.light(LitOn::Views(chat, id));
        let used = |s: &mut SectionLayout| {
            change(s);
            views_window::touch(s, id);
        };
        arrange(l, chat, used, None);
        if let Some(d) = l.sections.iter_mut().find(|s| s.layout.root == chat) {
            views_window::touch(&mut d.layout, id);
        }
        l.dirty = true;
        cx.notify();
    }

    pub(crate) fn unselect_views(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.ui.lit.take().is_some()
        {
            l.dirty = true;
            cx.notify();
        }
    }

    fn show_views(&mut self, key: WinKey, cx: &mut Context<Self>) {
        self.views_menu = None;
        self.select_views_with(key, |s| views_window::show(s, key.1), cx);
    }

    fn minimise_views(&mut self, key: WinKey, cx: &mut Context<Self>) {
        self.views_menu = None;
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(name) = name_of(l, key) else {
            return;
        };
        let (n, kind) = (cards_of(l, key).len(), kind_of(l, key));
        let away = |s: &mut SectionLayout| views_window::minimise(s, key.1, true);
        change(l, key.0, away, &format!("minimise {name}"));
        l.model.status = away_line(&name, n, kind);
        cx.notify();
    }

    fn bring_back_views(&mut self, key: WinKey, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let (Some(name), Some(d)) = (
            name_of(l, key),
            (l.sections.iter())
                .find(|s| s.layout.root == key.0)
                .cloned(),
        ) else {
            return;
        };
        let cards = cards_of(l, key);
        let mut open = d.open.clone();
        if !open.views.iter().any(|v| cards.contains(v)) {
            open.resting.retain(|v| !cards.contains(v));
            open.views.extend(&cards);
        }
        let mut now = d.layout.clone();
        views_window::minimise(&mut now, key.1, false);
        let steps = (open.views.iter().filter(|v| cards.contains(v)))
            .filter_map(|c| crate::viewer::state_step(&l.model, c.view()?, ViewState::Open))
            .unzip();
        let calls = settle_with(l, &d, &now, &open, &format!("bring back {name}"), steps);
        l.send_all(calls);
        l.dirty = true;
        self.light_views(key);
        if let Some(l) = self.live_mut() {
            l.model.status.clear();
        }
        cx.notify();
    }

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
        let steps = (cards.iter())
            .filter_map(|c| crate::viewer::state_step(&l.model, c.view()?, ViewState::Closed))
            .unzip();
        let calls = settle_with(l, &d, &now, &open, &format!("close {name}"), steps);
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

    pub(crate) fn add_views_window(&mut self, cx: &mut Context<Self>) {
        if let Some(chat) = self
            .live_ref()
            .and_then(super::super::chat::live::Live::selected_section)
        {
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

    pub(crate) fn light_views(&mut self, (chat, id): WinKey) {
        if let Some(l) = self.live_mut() {
            l.light(LitOn::Views(chat, id));
        }
    }
}
