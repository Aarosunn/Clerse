//! The rail and its add drawer.

use super::*;
use crate::icons::{Icon, WORDMARK_PATH, icon};
use crate::mark::mark;
use crate::shapes;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, StatefulInteractiveElement, Styled, Window, anchored, canvas, deferred, div, point,
    px, size, svg,
};
use std::rc::Rc;

/// What a rail button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailAction {
    Home,
    Canvas,
    Reader,
    New,
    Search,
    Inbox,
    Daemon,
    Settings,
}

type RailHandler = Rc<dyn Fn(RailAction, &mut Window, &mut App)>;

/// The 72 px left rail. Data in (`reader` = which view, `inbox` = pending count), clicks out
/// through `on_action`.
#[derive(IntoElement)]
pub struct Rail {
    drawer: Option<AddDrawer>,
    reader: bool,
    inbox: Option<u32>,
    disconnected: bool,
    on_action: Option<RailHandler>,
}

pub fn rail(reader: bool, inbox: Option<u32>) -> Rail {
    Rail {
        drawer: None,
        reader,
        inbox,
        disconnected: false,
        on_action: None,
    }
}

impl Rail {
    /// Daemon socket down: the daemon button dims and says "offline" under it.
    pub fn disconnected(mut self, off: bool) -> Self {
        self.disconnected = off;
        self
    }
    pub fn on_action(mut self, f: impl Fn(RailAction, &mut Window, &mut App) + 'static) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }
}

/// A row of the rail's Add drawer. Disabled rows are drawn faint and do nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawerRow {
    pub label: &'static str,
    pub icon: Icon,
    pub disabled: bool,
}

impl DrawerRow {
    pub const fn new(label: &'static str, icon: Icon, disabled: bool) -> Self {
        Self {
            label,
            icon,
            disabled,
        }
    }
}

/// Corner radius of the drawer's right side, and the size of its flares into the rail.
const DRAWER_RADIUS: f32 = 16.;

type DrawerPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DrawerDismiss = Rc<dyn Fn(&mut Window, &mut App)>;

struct AddDrawer {
    rows: Vec<DrawerRow>,
    on_pick: DrawerPick,
    on_dismiss: DrawerDismiss,
}

impl Rail {
    /// Open the Add drawer beside the `+` button. A click outside it calls `on_dismiss`.
    pub fn add_drawer(
        mut self,
        rows: Vec<DrawerRow>,
        on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.drawer = Some(AddDrawer {
            rows,
            on_pick: Rc::new(on_pick),
            on_dismiss: Rc::new(on_dismiss),
        });
        self
    }
}

/// The drawer panel, a marker at the `+` button's top-left places it (the popover pattern: a
/// transparent backdrop under it catches the click outside; `deferred` paints it above all).
fn drawer_element(d: AddDrawer, window: &Window) -> AnyElement {
    let vp = window.viewport_size();
    let dismiss = d.on_dismiss;
    let backdrop = deferred(
        anchored().position(point(px(0.), px(0.))).child(
            div()
                .id("add-drawer-backdrop")
                .occlude()
                // Not shrinkable: its containing block is the 40 px button.
                .flex_none()
                .w(vp.width)
                .h(vp.height)
                .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    dismiss(w, cx)
                }),
        ),
    )
    .with_priority(1);
    let rows = d.rows.into_iter().enumerate().map(|(i, r)| {
        let row = div()
            .id(gpui::ElementId::Name(format!("add-row-{i}").into()))
            .debug_selector(move || format!("add-row-{i}"))
            .flex()
            .items_center()
            .gap(u(11.))
            .px(u(12.))
            .py(u(8.))
            .rounded(u(9.))
            .child(icon(
                r.icon,
                u(16.),
                color(if r.disabled {
                    TEXT_FAINT
                } else {
                    TEXT_SECONDARY
                }),
            ))
            .child(
                text(
                    TYPE_BODY,
                    if r.disabled {
                        TEXT_FAINT
                    } else {
                        TEXT_SECONDARY
                    },
                )
                .child(gpui::SharedString::from(r.label)),
            );
        if r.disabled {
            return row.into_any_element();
        }
        let pick = d.on_pick.clone();
        row.cursor_pointer()
            .hover(|s| s.bg(color(RAIL_SELECTED)))
            .on_click(move |_: &ClickEvent, w, cx| pick(i, w, cx))
            .into_any_element()
    });
    let panel = div()
        .id("add-drawer")
        .debug_selector(|| "add-drawer".into())
        .occlude()
        .flex_none()
        .w(u(168.))
        .flex()
        .flex_col()
        .gap(u(1.))
        .py(u(8.))
        .pl(u(4.))
        .pr(u(8.))
        .relative()
        // The clay, painted under the rows: the panel plus concave flares into the rail edge.
        .child(
            canvas(
                |_, _, _| {},
                |bounds, _, window, _| {
                    let k = f32::from(window.rem_size()) / 16.;
                    let (r, fl) = (px(DRAWER_RADIUS * k), px(DRAWER_RADIUS * k));
                    let panel = Bounds::new(
                        bounds.origin + point(px(0.), fl),
                        size(bounds.size.width, bounds.size.height - fl * 2.),
                    );
                    shapes::paint_rail_drawer(window, panel, r, fl, color(FRAME));
                },
            )
            .absolute()
            .top(u(-DRAWER_RADIUS))
            .bottom(u(-DRAWER_RADIUS))
            .left_0()
            .right_0(),
        )
        .children(rows);
    // The button's left edge is 16 px from the rail's right edge; the panel starts 8 px above it.
    let marker = div()
        .absolute()
        .left(u((RAIL_WIDTH - 40.) / 2. + 40.))
        .top(u(-8.));
    div()
        .child(backdrop)
        .child(marker.child(
            deferred(anchored().anchor(gpui::Corner::TopLeft).child(panel)).with_priority(2),
        ))
        .into_any_element()
}

fn rail_button(a: RailAction, i: Icon, selected: bool, on: &Option<RailHandler>) -> AnyElement {
    rail_button_in(a, i, selected, TEXT_SECONDARY, on)
}

fn rail_button_in(
    a: RailAction,
    i: Icon,
    selected: bool,
    idle: u32,
    on: &Option<RailHandler>,
) -> AnyElement {
    let b = div()
        .id(gpui::ElementId::Name(format!("rail-{a:?}").into()))
        .debug_selector(move || format!("rail-{a:?}"))
        .size(u(40.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(10.))
        .flex_none()
        .child(icon(
            i,
            u(RAIL_GLYPH),
            color(if selected { TEXT } else { idle }),
        ));
    let b = if selected {
        b.bg(color(RAIL_SELECTED))
    } else {
        b
    };
    match on {
        // The daemon button does nothing: it only names the connection on hover (below).
        Some(_) if a == RailAction::Daemon => b.into_any_element(),
        Some(h) => {
            let h = h.clone();
            let b = if selected {
                b
            } else {
                b.hover(|s| s.bg(color(hover_fill(RAIL_GROUP))))
            };
            b.cursor_pointer()
                .on_click(move |_: &ClickEvent, w, cx| h(a, w, cx))
                .into_any_element()
        }
        None => b.into_any_element(),
    }
}

/// The daemon button, with a small "Daemon running" / "offline" label beside it on hover (live
/// mode only: `hover`). Invisible at rest, so it never changes a resting screen.
fn daemon_button(b: AnyElement, offline: bool, hover: bool) -> AnyElement {
    if !hover {
        return b;
    }
    let label = if offline { "offline" } else { "Daemon running" };
    div()
        .id("rail-daemon-hover")
        .relative()
        .group("rail-daemon")
        .child(b)
        .child(
            div()
                .absolute()
                .left(u(48.))
                .top(u(9.))
                .invisible()
                .group_hover("rail-daemon", |s| s.visible())
                .px(u(7.))
                .py(u(3.))
                .rounded(u(6.))
                .bg(color(RAISED_CARD))
                .child(text(TYPE_TAB_META, TEXT_SECONDARY).child(label)),
        )
        .into_any_element()
}

fn rail_group(buttons: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(u(2.))
        .p(u(4.))
        .rounded(u(14.))
        .bg(color(RAIL_GROUP))
        .children(buttons)
}

impl RenderOnce for Rail {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let on = self.on_action;
        let open = self.drawer.is_some();
        let new = div()
            .relative()
            .child(rail_button(RailAction::New, Icon::Plus, open, &on))
            .children(self.drawer.map(|d| drawer_element(d, window)));
        let logo = div()
            .id("rail-Home")
            .debug_selector(|| "rail-Home".into())
            .size(u(40.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(10.))
            .bg(color(RAIL_BUTTON))
            // Grey in the rail (brand board).
            .child(mark(u(24.)).mono(color(TEXT_SECONDARY)));
        let logo = match &on {
            Some(h) => {
                let h = h.clone();
                logo.cursor_pointer()
                    .on_click(move |_: &ClickEvent, w, cx| h(RailAction::Home, w, cx))
                    .into_any_element()
            }
            None => logo.into_any_element(),
        };
        let label = svg()
            .path(WORDMARK_PATH)
            .w(u(14.))
            .h(u(42.3))
            .flex_none()
            .text_color(color(TEXT_SECONDARY));
        // The wordmark is the logo's caption: a click on it does what the logo does.
        let label = div()
            .id("rail-wordmark")
            .debug_selector(|| "rail-wordmark".into())
            .child(label);
        let label = match &on {
            Some(h) => {
                let h = h.clone();
                label
                    .cursor_pointer()
                    .on_click(move |_: &ClickEvent, w, cx| h(RailAction::Home, w, cx))
                    .into_any_element()
            }
            None => label.into_any_element(),
        };
        let inbox = div()
            .relative()
            .child(rail_button(
                RailAction::Inbox,
                Icon::CircleAlert,
                false,
                &on,
            ))
            .children(
                self.inbox
                    .map(|n| badge(n).absolute().top(u(2.)).left(u(21.))),
            );
        div()
            .absolute()
            .left_0()
            .top_0()
            .w(u(RAIL_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(u(20.))
            .pb(u(18.))
            .child(logo)
            .child(div().mt(u(18.)).child(label))
            .child(div().mt(u(24.)).child(rail_group(vec![
                rail_button(RailAction::Canvas, Icon::Flow, !self.reader, &on),
                rail_button(RailAction::Reader, Icon::BookOpen, self.reader, &on),
            ])))
            .child(div().mt(u(16.)).child(rail_group(vec![
                new.into_any_element(),
                rail_button(RailAction::Search, Icon::Search, false, &on),
            ])))
            .child(div().flex_1())
            .child(div().mb(u(11.)).child(inbox))
            .children(
                self.disconnected
                    .then(|| text(TYPE_TAB_META, TEXT_FAINT).mb(u(4.)).child("offline")),
            )
            .child(rail_group(vec![
                daemon_button(
                    rail_button_in(
                        RailAction::Daemon,
                        Icon::Server,
                        false,
                        if self.disconnected {
                            TEXT_FAINT
                        } else {
                            TEXT_SECONDARY
                        },
                        &on,
                    ),
                    self.disconnected,
                    on.is_some(),
                ),
                rail_button(RailAction::Settings, Icon::Settings, false, &on),
            ]))
    }
}
