use super::name_field::NAME_FIELD_PAD;
use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewsWinHit {
    Add,
    Minimise,
    Close,
    Rename,
    Hold(gpui::Point<gpui::Pixels>),
    HoldTab(i64, gpui::Point<gpui::Pixels>, Bounds<gpui::Pixels>),
    Show(i64),
    CloseTab(i64),
    RenameTab(i64),
    Back,
}

struct WindowKind {
    tab_keep: f32,
    mark: fn(SideMark, bool) -> AnyElement,
    add: &'static str,
    minimise: &'static str,
    close: &'static str,
}

const VIEWS: WindowKind = WindowKind {
    tab_keep: VIEWS_WIN_TAB_KEEP,
    mark: side_mark,
    add: "Add a View",
    minimise: "Minimise to a symbol at the section's top right",
    close: "Close this window (u undoes)",
};
const TERMINALS: WindowKind = WindowKind {
    tab_keep: TERMINALS_WIN_TAB_KEEP,
    mark: terminal_mark,
    add: "New terminal",
    minimise: "Minimise",
    close: "Close this terminal window (u undoes)",
};

type TabLaid = Box<dyn Fn(i64, Bounds<gpui::Pixels>, gpui::Pixels)>;

type ViewsWinHandler = Rc<dyn Fn(ViewsWinHit, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ViewsWindow {
    id: u64,
    label: SharedString,
    size: (f32, f32),
    tone: TabTone,
    tabs: Vec<RowTab>,
    held: Option<i64>,
    laid: Option<TabLaid>,
    field: Option<AnyElement>,
    menu: Option<AnyElement>,
    kind: &'static WindowKind,
    folded: bool,
    running: bool,
    on: ViewsWinHandler,
}

pub fn views_window(
    id: u64,
    label: impl Into<SharedString>,
    size: (f32, f32),
    tone: TabTone,
    on: impl Fn(ViewsWinHit, &mut Window, &mut App) + 'static,
) -> ViewsWindow {
    ViewsWindow {
        id,
        label: label.into(),
        size,
        tone,
        tabs: vec![],
        held: None,
        laid: None,
        field: None,
        menu: None,
        kind: &VIEWS,
        folded: false,
        running: false,
        on: Rc::new(on),
    }
}

impl ViewsWindow {
    pub fn terminals(mut self) -> Self {
        self.kind = &TERMINALS;
        self
    }
    pub fn folded(mut self, on: bool) -> Self {
        self.folded = on;
        self
    }
    pub fn running(mut self, on: bool) -> Self {
        self.running = on;
        self
    }
    pub fn tabs(mut self, tabs: Vec<RowTab>) -> Self {
        self.tabs = tabs;
        self
    }
    pub fn held_tab(mut self, id: Option<i64>) -> Self {
        self.held = id;
        self
    }
    pub fn on_tab_laid(
        mut self,
        f: impl Fn(i64, Bounds<gpui::Pixels>, gpui::Pixels) + 'static,
    ) -> Self {
        self.laid = Some(Box::new(f));
        self
    }
    pub fn field(mut self, field: Option<NameField>) -> Self {
        self.field =
            field.map(|f| (div().ml(u(-NAME_FIELD_PAD)).min_w_0().child(f)).into_any_element());
        self
    }
    pub fn menu(mut self, menu: Option<AnyElement>) -> Self {
        self.menu = menu;
        self
    }
}

fn lone_tab(
    w: f32,
    tone: TabTone,
    label: SharedString,
    mark: Option<AnyElement>,
    field: Option<AnyElement>,
    on: ViewsWinHandler,
) -> impl IntoElement {
    let brick = tone == TabTone::Selected;
    let label = row_label(TYPE_VIEWS_WIN_LABEL, color(VIEWS_WIN_LABEL), label)
        .debug_selector(|| "views-win-label".to_string());
    div()
        .id("views-win-tab")
        .debug_selector(|| "views-win-tab".to_string())
        .absolute()
        .left_0()
        .top_0()
        .w(u(w))
        .h(u(TILE_TAB))
        .child(
            super::folder_tab(TILE_TAB, brick)
                .viewer(!brick)
                .tile(true)
                .pad_left(12.)
                .pad_right(VIEWS_WIN_TAB_PAD_R)
                .gap(6.)
                .children(mark)
                .child(field.unwrap_or_else(|| label.into_any_element())),
        )
        .cursor(gpui::CursorStyle::OpenHand)
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            on(
                if e.click_count == 2 {
                    ViewsWinHit::Rename
                } else {
                    ViewsWinHit::Hold(e.position)
                },
                w,
                cx,
            );
        })
}

fn button(
    name: &'static str,
    (glyph, size): (Icon, f32),
    x: f32,
    lit: bool,
    tip: &'static str,
    hit: ViewsWinHit,
    on: &ViewsWinHandler,
) -> impl IntoElement + use<> {
    let on = on.clone();
    div()
        .id(name)
        .debug_selector(move || name.to_string())
        .absolute()
        .left(u(x))
        .top(u(2.))
        .size(u(VIEWS_WIN_BTN))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(6.))
        .cursor_pointer()
        .group(name)
        .hover(|s| s.bg(color(VIEWS_WIN_BTN_HOVER_BG)))
        .when(lit, |d| d.bg(color(VIEWS_WIN_BTN_HOVER_BG)))
        .child(
            icon(
                glyph,
                u(size),
                color(if lit { TEXT } else { VIEWS_WIN_BTN_FG }),
            )
            .group_hover(name, |s| s.text_color(color(TEXT))),
        )
        .keeps_press()
        .on_click(move |_, w, cx| on(hit, w, cx))
        .tooltip(text_tip(tip))
}

impl RenderOnce for ViewsWindow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (w, h) = self.size;
        let tab_w = (w - self.kind.tab_keep).max(0.);
        let menu_open = self.menu.is_some();
        let (on, kind) = (self.on, self.kind);
        let minimise = match self.folded {
            true => "Bring it back",
            false => kind.minimise,
        };
        let frame = div().absolute().left_0().top(u(TILE_TAB)).w(u(w));
        let frame = match self.folded {
            true => (frame.debug_selector(|| "views-win-line".to_string()))
                .h(u(VIEWS_WIN_BORDER_W))
                .bg(color(VIEWS_WIN_BORDER)),
            false => frame
                .h(u((h - TILE_TAB).max(0.)))
                .bg(color(VIEWS_WIN_BG))
                .border(u(VIEWS_WIN_BORDER_W))
                .border_color(color(VIEWS_WIN_BORDER))
                .rounded_tr(u(VIEWS_WIN_RADIUS))
                .rounded_br(u(VIEWS_WIN_RADIUS))
                .rounded_bl(u(VIEWS_WIN_RADIUS)),
        };
        let id = ("views-win", self.id as usize);
        let tab = if self.tabs.len() > 1 {
            let (on, hold) = (on.clone(), on.clone());
            let tip = "Close this window (u undoes)";
            let row = tab_row("views-tab", self.tone, self.tabs, tip, move |hit, w, cx| {
                let hit = match hit {
                    TabRowHit::Show(id) => ViewsWinHit::Show(id),
                    TabRowHit::Close(id) => ViewsWinHit::CloseTab(id),
                    TabRowHit::Rename(id) => ViewsWinHit::RenameTab(id),
                    TabRowHit::Hold(at) => ViewsWinHit::Hold(at),
                };
                on(hit, w, cx);
            });
            let row = row
                .free_end()
                .marks(kind.mark)
                .held(self.held)
                .when_some(self.laid, TabRow::on_laid);
            div()
                .debug_selector(|| "views-win-tab".to_string())
                .absolute()
                .left_0()
                .top_0()
                .w(u(tab_w))
                .child(
                    row.field(self.field)
                        .on_hold_tab(move |id, at, tab, w, cx| {
                            hold(ViewsWinHit::HoldTab(id, at, tab), w, cx);
                        }),
                )
                .into_any_element()
        } else {
            let mark = (self.running).then(|| (kind.mark)(SideMark::Running, false));
            lone_tab(tab_w, self.tone, self.label, mark, self.field, on.clone()).into_any_element()
        };
        div()
            .id(id)
            .debug_selector(|| "views-win".to_string())
            .relative()
            .size_full()
            .child(frame)
            .child(tab)
            .child(button(
                "views-win-add",
                (Icon::Plus, 14.),
                tab_w + 6.,
                menu_open,
                kind.add,
                ViewsWinHit::Add,
                &on,
            ))
            .child(button(
                "views-win-min",
                (Icon::Minus, 12.),
                tab_w + 32.,
                false,
                minimise,
                ViewsWinHit::Minimise,
                &on,
            ))
            .child(button(
                "views-win-close",
                (Icon::X, 12.),
                tab_w + 58.,
                false,
                kind.close,
                ViewsWinHit::Close,
                &on,
            ))
            .children(self.menu.map(|m| {
                let x = tab_w + 6. + VIEWS_WIN_BTN - VIEWS_WIN_MENU_W;
                div().absolute().left(u(x)).top(u(2.)).child(m)
            }))
    }
}

pub fn symbol_tip(name: &str, cards: usize) -> String {
    let s = if cards == 1 { "" } else { "s" };
    format!("{name} \u{b7} {cards} card{s}")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SymbolOf {
    Views,
    Terminals { running: bool },
}

type SymbolHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ViewsSymbol {
    id: u64,
    tip: SharedString,
    own: bool,
    dim: bool,
    of: SymbolOf,
    on: SymbolHandler,
}

pub fn views_symbol(
    id: u64,
    tip: impl Into<SharedString>,
    on: impl Fn(&mut Window, &mut App) + 'static,
) -> ViewsSymbol {
    ViewsSymbol {
        id,
        tip: tip.into(),
        own: false,
        dim: false,
        of: SymbolOf::Views,
        on: Rc::new(on),
    }
}

impl ViewsSymbol {
    pub fn own(mut self, on: bool) -> Self {
        self.own = on;
        self
    }
    pub fn dim(mut self, on: bool) -> Self {
        self.dim = on;
        self
    }
    pub fn terminals(mut self, running: bool) -> Self {
        self.of = SymbolOf::Terminals { running };
        self
    }
}

impl RenderOnce for ViewsSymbol {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let group = SharedString::from(format!("views-symbol-{}", self.id));
        let (name, said) = (group.clone(), self.tip.clone());
        let over = window.use_keyed_state(
            ElementId::Name(format!("{group}-over").into()),
            cx,
            |_, _| false,
        );
        let to = if *over.read(cx) { 1. } else { 0. };
        let shown: f32 = motion::glide(
            ElementId::Name(format!("{group}-tip").into()),
            to,
            motion::HINT,
            window,
            cx,
        );
        let tip = div()
            .debug_selector(move || format!("symbol-tip: {said}"))
            .absolute()
            .right_0()
            .bottom(u(SYMBOL + SYMBOL_TIP_ABOVE))
            .px(u(10.))
            .py(u(5.))
            .rounded(u(8.))
            .bg(color(VIEWS_WIN_BTN_HOVER_BG))
            .whitespace_nowrap()
            .opacity(shown)
            .when(shown <= 0., gpui::Styled::invisible)
            .child(
                text_w(TYPE_SYMBOL_TIP, TEXT, WEIGHT_MEDIUM)
                    .debug_selector(move || format!("symbol-tip-at-{shown:.1}"))
                    .child(self.tip),
            );
        let ring = |c: u32| {
            let disc = |c: u32, reach: f32| {
                div()
                    .absolute()
                    .left(u(-reach))
                    .top(u(-reach))
                    .size(u(SYMBOL + 2. * reach))
                    .rounded_full()
                    .bg(color(c))
            };
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(disc(c, SYMBOL_RING_OUT))
                .child(disc(SYMBOL_RING_BG, SYMBOL_RING_IN))
        };
        let fill = if self.dim {
            SYMBOL_FILL_DIM
        } else {
            SYMBOL_FILL
        };
        let glyph = match self.of {
            SymbolOf::Views => Icon::ViewsWindow,
            SymbolOf::Terminals { .. } => Icon::Terminals,
        };
        let running = self.of == SymbolOf::Terminals { running: true };
        let on = self.on;
        div()
            .id(group.clone())
            .debug_selector(move || name.to_string())
            .group(group.clone())
            .relative()
            .size(u(SYMBOL))
            .cursor_pointer()
            .keeps_press()
            .on_click(move |_, w, cx| on(w, cx))
            .on_hover(move |on, _, cx| {
                over.update(cx, |o, cx| {
                    *o = *on;
                    cx.notify();
                });
            })
            .children(self.own.then(|| ring(BRICK)))
            .child(
                ring(VIEWS_WIN_LABEL)
                    .invisible()
                    .group_hover(group.clone(), gpui::Styled::visible),
            )
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .bg(color(fill))
                    .group_hover(group, |s| s.bg(color(VIEWS_WIN_LABEL)))
                    .child(icon(glyph, u(SYMBOL), color(SYMBOL_INK))),
            )
            .children(running.then(run_badge))
            .child(tip)
    }
}
