//! The Hub sidebar (hub-spec 2, menu.js `sidebarRaw`): New, Recent and Archive, the collections
//! with the name field and "New collection", the pinned Waiting and Canvas rows, the daemon card.
//! Two layouts: labels (240 px) and icons (68 px), where the row under the pointer, or the one
//! the keyboard is on, opens its bulge (the label pill).
//!
//! Every row is a [`SideItem`]: its click, its debug selector and its bulge come from that.
use super::shell::icon_of;
use super::{RowDrag, Tx};
use crate::canvas::fit;
use crate::hub::live::Click;
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    AnyElement, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, div,
};

/// Row height, the gap under Waiting (labels, icons), and the divider the icon layout draws for
/// the "Collections" header (12 + 1 + 12).
const ROW_H: f32 = 38.;
const WAITING_GAP: f32 = 6.;
const WAITING_GAP_ICONS: f32 = 18.;
const DIVIDER_H: f32 = 25.;
/// The name field's placeholder.
const FIELD_HINT: &str = "Collection name";

/// A row's name, for its element id and debug selector: `menu-<name>` (labels) and
/// `menu-icon-<name>` (icons).
fn name(i: SideItem) -> String {
    match i {
        SideItem::New => "new".into(),
        SideItem::Nav(n) => format!("nav-{n}"),
        SideItem::Collection(n) => format!("collection-{n}"),
        SideItem::AddCollection => "add-collection".into(),
        SideItem::Waiting => "waiting".into(),
        SideItem::Canvas => "canvas".into(),
        SideItem::Daemon => "daemon".into(),
    }
}

fn click_of(i: SideItem) -> Click {
    match i {
        SideItem::New => Click::New,
        SideItem::Nav(n) => Click::Nav(n),
        SideItem::Collection(n) => Click::Collection(n),
        SideItem::AddCollection => Click::AddCollection,
        SideItem::Waiting => Click::Waiting,
        SideItem::Canvas => Click::Canvas,
        SideItem::Daemon => Click::Daemon,
    }
}

/// What a row's bulge shows: label, count, alert. New and the daemon card are not rows (no
/// bulge, menu.js `.cm-nav`).
fn bulge_of(s: &Sidebar, i: SideItem) -> Option<(&str, Option<u32>, bool)> {
    fn r(r: &NavRow) -> (&str, Option<u32>, bool) {
        (r.label.as_str(), r.count, r.alert)
    }
    Some(match i {
        SideItem::Nav(n) => r(s.nav.get(n)?),
        SideItem::Collection(n) => r(s.collections.get(n)?),
        SideItem::AddCollection => (s.add_collection.as_str(), None, false),
        SideItem::Waiting => r(&s.waiting),
        SideItem::Canvas => (s.canvas_label.as_str(), None, false),
        SideItem::New | SideItem::Daemon => return None,
    })
}

/// The row drawn with the grey pill: the keyboard's while its focus shows (the current row goes
/// plain then, menu.css `.sbfoc`), else the current one.
fn lit(s: &Sidebar, tx: &Tx, i: SideItem, current: bool) -> SideLit {
    let pill = match s.focus {
        Some(f) => f == i,
        None => current,
    };
    // The accent of a drop target beats the pill (menu.css `.cm-nav.drop>div`).
    if tx.drop == Some(i) {
        SideLit::Drop
    } else if pill {
        SideLit::Pill
    } else {
        SideLit::Off
    }
}

/// A sidebar row takes a dropped canvas row when it is a collection: the pointer over it lights
/// it (`Tx::drag_over`), a drop on it moves the canvases there. Every other row ignores the
/// drag.
fn drop_target<E: InteractiveElement>(el: E, item: SideItem, on_bulge: bool, tx: &Tx) -> E {
    let SideItem::Collection(i) = item else {
        return el;
    };
    let (over, drop) = (tx.clone(), tx.clone());
    el.on_drag_move::<RowDrag>(move |e, _, cx| {
        over.drag_over(item, e.bounds.contains(&e.event.position), on_bulge, cx);
    })
    .on_drop::<RowDrag>(move |_, w, cx| drop.dropped(i, w, cx))
}

/// The icon layout's open row: the keyboard's focus (it keeps its label up), else the pointer's.
/// None while a sheet covers the sidebar ([`Tx::covered`]).
fn hot(s: &Sidebar, tx: &Tx) -> Option<SideItem> {
    if tx.covered {
        return None;
    }
    s.focus.or(tx.hot).filter(|i| bulge_of(s, *i).is_some())
}

/// `icons`: the 68 px layout (collapsed, or a narrow window). The rows scroll when the window is
/// shorter than the list; New, the pinned rows and the daemon card stay.
pub fn sidebar(s: &Sidebar, icons: bool, tx: &Tx) -> Div {
    let w = if icons {
        fit::SIDEBAR_ICONS_W
    } else {
        fit::SIDEBAR_W
    };
    div()
        .w(u(w))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .pt(u(5.))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .px(u(12.))
                .flex()
                .flex_col()
                .when_icons(icons, |d| d.items_center())
                .child(new_button(s, icons, tx))
                .child(if icons {
                    icon_rows(s, tx).into_any_element()
                } else {
                    label_rows(s, tx).into_any_element()
                })
                .child(pinned(s, icons, tx)),
        )
        .child(daemon(s, icons, tx))
}

/// `when` for a flag (gpui's needs the `FluentBuilder` import everywhere).
trait WhenIcons: Sized {
    fn when_icons(self, icons: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if icons { f(self) } else { self }
    }
}
impl WhenIcons for Div {}

/// "New" (118 x 44; icons: 44 x 44), the accent button. The keyboard's focus draws the ring.
fn new_button(s: &Sidebar, icons: bool, tx: &Tx) -> Div {
    let b = text_w(TYPE_CONTROL_LARGE, TEXT, WEIGHT_MEDIUM)
        .id("menu-new")
        .debug_selector(|| "menu-new".into())
        .cursor_pointer()
        .text_color(color(CURSOR_TEXT))
        .hover(|st| st.bg(color(NEW_HOVER)).border_color(color(NEW_HOVER)))
        .active(|st| st.bg(color(NEW_PRESS)).border_color(color(NEW_PRESS)))
        .on_click(tx.on(Click::New))
        .h(u(44.))
        .flex()
        .items_center()
        .rounded(u(10.))
        .bg(color(ACCENT))
        .border_1()
        .border_color(color(ACCENT))
        .child(icon(Icon::Plus, u(16.), color(CURSOR_TEXT)));
    let b = if icons {
        b.w(u(44.)).justify_center()
    } else {
        b.w(u(118.))
            .pl(u(15.5))
            .gap(u(11.))
            .child(s.new_label.clone())
    };
    let b = if s.focus == Some(SideItem::New) {
        b.shadow(focus_ring())
    } else {
        b
    };
    // menu.css: margin 0 0 14 4; the icon layout's wrapper sits 4 px left.
    let wrap = div().flex_none().pb(u(14.));
    if icons {
        wrap.ml(u(-4.)).child(b)
    } else {
        wrap.pl(u(4.)).child(b)
    }
}

/// A clickable row of the labels layout: the hover pill fills its 38 px, a press the control fill.
fn row(item: SideItem, tx: &Tx) -> Stateful<Div> {
    let n = name(item);
    let row = hit(ElementId::Name(format!("menu-{n}").into()))
        .debug_selector(move || format!("menu-{n}"))
        .active(|st| st.bg(color(CONTROL_FILL)))
        .on_click(tx.on(click_of(item)));
    drop_target(row, item, false, tx)
}

/// The scrolling rows with labels: Recent, Archive, the header, each collection with its count,
/// the name field while it is open, and "New collection".
fn label_rows(s: &Sidebar, tx: &Tx) -> Stateful<Div> {
    let nav_row = |item: SideItem, r: &NavRow| {
        row(item, tx).child(menu_side_row(
            icon_of(r.glyph),
            &r.label,
            r.count,
            r.alert,
            lit(s, tx, item, r.current),
        ))
    };
    div()
        .id("menu-sidebar-rows")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .children(
            s.nav
                .iter()
                .enumerate()
                .map(|(i, r)| nav_row(SideItem::Nav(i), r)),
        )
        .child(div().h(u(12.)).flex_none())
        .child(menu_sidebar_header(&s.collections_header, false))
        .children(
            s.collections
                .iter()
                .enumerate()
                .map(|(i, r)| nav_row(SideItem::Collection(i), r)),
        )
        .children(match (&s.name_field, &tx.closing) {
            (Some(t), _) => Some(name_field(t, tx)),
            (None, Some((t, n))) => Some(closing_field(t, *n)),
            _ => None,
        })
        .child(row(SideItem::AddCollection, tx).child(menu_side_row(
            Icon::Plus,
            &s.add_collection,
            None,
            false,
            lit(s, tx, SideItem::AddCollection, false),
        )))
}

/// The name field, sliding open over 280 ms (`ux-menu.css` `.cm-slide`: height + opacity on
/// `cubic-bezier(.32,.72,0,1)`). A press anywhere else closes it, nothing added.
fn name_field(typed: &str, tx: &Tx) -> AnyElement {
    let away = tx.clone();
    let field = div()
        .id("menu-name-field")
        .debug_selector(|| "menu-name-field".into())
        .w_full()
        .flex_none()
        .overflow_hidden()
        .on_mouse_down_out(move |_, w, cx| away.send(Click::FieldAway, w, cx))
        .child(menu_name_field(typed, FIELD_HINT));
    clerse_theme::motion::animate_eased(
        div().w_full().flex_none().child(field),
        ("menu-name-field", 0usize),
        clerse_theme::motion::slide_open(),
        clerse_theme::motion::ease_slide,
        |d, k| d.h(u(ROW_H * k)).opacity(k).overflow_hidden(),
    )
}

/// The name field that just closed, sliding back up over 220 ms with what it held
/// (`ux-menu.css` `.cm-slide.out`). Only drawn: it takes no clicks. `n`: the close's serial, so
/// each close plays from the start.
fn closing_field(typed: &str, n: u64) -> AnyElement {
    let field = div()
        .debug_selector(|| "menu-name-field-closing".into())
        .w_full()
        .flex_none()
        .overflow_hidden()
        .child(menu_name_field(typed, FIELD_HINT));
    clerse_theme::motion::animate_eased(
        div().w_full().flex_none().child(field),
        ("menu-name-field-closing", n as usize),
        clerse_theme::motion::slide_close(),
        clerse_theme::motion::ease_slide,
        |d, k| d.h(u(ROW_H * (1. - k))).opacity(1. - k).overflow_hidden(),
    )
}

/// The icon layout's scrolling rows, the header a divider, the name field hidden; and the open
/// row's bulge, a sibling of the list so the list's clip does not cut it.
fn icon_rows(s: &Sidebar, tx: &Tx) -> Div {
    let open = hot(s, tx);
    let icon_el = |item: SideItem, i: Icon, r: Option<&NavRow>| {
        let (count, alert, current) =
            r.map_or((None, false, false), |r| (r.count, r.alert, r.current));
        icon_row(item, tx).child(menu_side_icon(
            i,
            count,
            alert,
            lit(s, tx, item, current),
            open == Some(item),
        ))
    };
    let n = s.nav.len();
    // Where a row's top is in the (unscrolled) list.
    let top = |item: SideItem| -> Option<f32> {
        let c = s.collections.len();
        Some(match item {
            SideItem::Nav(i) => i as f32 * ROW_H,
            SideItem::Collection(i) => (n + i) as f32 * ROW_H + DIVIDER_H,
            SideItem::AddCollection => (n + c) as f32 * ROW_H + DIVIDER_H,
            _ => return None,
        })
    };
    let bulge = open
        .and_then(|item| Some((item, top(item)? + f32::from(tx.scroll.offset().y))))
        // Hover only updates when the pointer moves, so a wheel scroll can carry the row out of
        // the list: no bulge then (it is not clipped and would float over New or the pinned rows).
        .filter(|&(_, at)| {
            let list_h = f32::from(tx.scroll.bounds().size.height);
            list_h <= 0. || (at >= 0. && at + ROW_H <= list_h)
        })
        .and_then(|(item, at)| bulge_at(s, item, at, tx));
    div()
        .relative()
        .w_full()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id("menu-sidebar-icons")
                .track_scroll(&tx.scroll)
                .size_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(
                    s.nav
                        .iter()
                        .enumerate()
                        .map(|(i, r)| icon_el(SideItem::Nav(i), icon_of(r.glyph), Some(r))),
                )
                .child(
                    div()
                        .my(u(12.))
                        .mx(u(8.))
                        .h(gpui::px(1.))
                        .flex_none()
                        .bg(color(ROW_DIVIDER)),
                )
                .children(
                    s.collections
                        .iter()
                        .enumerate()
                        .map(|(i, r)| icon_el(SideItem::Collection(i), icon_of(r.glyph), Some(r))),
                )
                .child(icon_el(SideItem::AddCollection, Icon::Plus, None)),
        )
        .children(bulge)
}

/// An icon-layout row: no hover fill of its own (the bulge is the hover); reports the pointer
/// both ways.
fn icon_row(item: SideItem, tx: &Tx) -> Stateful<Div> {
    let n = name(item);
    let hover = tx.clone();
    let row = div()
        .id(ElementId::Name(format!("menu-icon-{n}").into()))
        .debug_selector(move || format!("menu-icon-{n}"))
        .w_full()
        .flex_none()
        .rounded(u(8.))
        .cursor_pointer()
        .on_hover(move |on, _, cx| hover.hover(item, *on, false, cx))
        .on_click(tx.on(click_of(item)));
    drop_target(row, item, false, tx)
}

/// Row `item`'s bulge, its row's top `top` px below its (relatively placed) parent's. It starts
/// at the sidebar's right edge, is itself hoverable and clickable (the pointer moves onto it from
/// the icon), and is deferred so it paints over the card beside the sidebar.
fn bulge_at(s: &Sidebar, item: SideItem, top: f32, tx: &Tx) -> Option<AnyElement> {
    let (label, count, alert) = bulge_of(s, item)?;
    let hover = tx.clone();
    let body = div()
        .id(ElementId::Name(format!("menu-bulge-{}", name(item)).into()))
        .absolute()
        .top(u(BULGE_FILLET))
        .left_0()
        .right_0()
        .h(u(BULGE_H))
        .occlude()
        .cursor_pointer()
        .on_hover(move |on, _, cx| hover.hover(item, *on, true, cx))
        .on_click(tx.on(click_of(item)));
    Some(
        gpui::deferred(
            div()
                .debug_selector(|| "menu-bulge".into())
                .absolute()
                .left(u(fit::SIDEBAR_ICONS_W - 12. - BULGE_LEAD))
                .top(u(top + (ROW_H - BULGE_H) / 2. - BULGE_FILLET))
                .child(menu_bulge(label, count, alert))
                // The 52 px body only (not the transparent fillet bands): hover, click, drop, and
                // `occlude` so a click here never also reaches the table row underneath.
                .child(drop_target(body, item, true, tx)),
        )
        .with_priority(1)
        .into_any_element(),
    )
}

/// The two rows under the list: "Waiting" (its count a badge) and "Canvas" (the clerse mark;
/// dimmed when there is no canvas to go back to).
fn pinned(s: &Sidebar, icons: bool, tx: &Tx) -> Div {
    let w = &s.waiting;
    let mark = |big: bool| {
        clerse_theme::mark::mark(u(if big { 15. * 1.18 } else { 15. })).mono(color(CANVAS_ROW_MARK))
    };
    let gap = if icons {
        WAITING_GAP_ICONS
    } else {
        WAITING_GAP
    };
    let (waiting, canvas) = if icons {
        let open = hot(s, tx);
        (
            icon_row(SideItem::Waiting, tx).child(menu_side_icon(
                icon_of(w.glyph),
                w.count,
                w.alert,
                lit(s, tx, SideItem::Waiting, w.current),
                open == Some(SideItem::Waiting),
            )),
            icon_row(SideItem::Canvas, tx).child(menu_side_icon_lead(
                mark(open == Some(SideItem::Canvas)),
                None,
                false,
                lit(s, tx, SideItem::Canvas, false),
                open == Some(SideItem::Canvas),
            )),
        )
    } else {
        (
            row(SideItem::Waiting, tx).child(menu_side_row(
                icon_of(w.glyph),
                &w.label,
                w.count,
                w.alert,
                lit(s, tx, SideItem::Waiting, w.current),
            )),
            row(SideItem::Canvas, tx).child(menu_side_row_lead(
                mark(false),
                &s.canvas_label,
                None,
                false,
                lit(s, tx, SideItem::Canvas, false),
            )),
        )
    };
    // menu.css `.off`: no canvas yet; the click says so.
    let canvas = if s.canvas_off {
        canvas.opacity(0.4)
    } else {
        canvas
    };
    let bulge = |item: SideItem, top: f32| {
        (icons && hot(s, tx) == Some(item))
            .then(|| bulge_at(s, item, top, tx))
            .flatten()
    };
    div()
        .relative()
        .w_full()
        .flex_none()
        .child(waiting.mb(u(gap)))
        .child(canvas)
        .children(bulge(SideItem::Waiting, 0.))
        .children(bulge(SideItem::Canvas, ROW_H + gap))
}

/// The daemon card at the foot, the sidebar's full width: "Daemon running" over the counts
/// (icons: the server icon only, inside the sidebar's 12 px padding, menu.css `.ic .cm-daemon`
/// margin 0, 20 off the foot). The keyboard's focus is the grey pill.
fn daemon(s: &Sidebar, icons: bool, tx: &Tx) -> Stateful<Div> {
    let d = div()
        .id("menu-daemon")
        .debug_selector(|| "menu-daemon".into())
        .w_full()
        .flex_none()
        .cursor_pointer()
        .border_t_1()
        .border_color(color(ROW_DIVIDER))
        .hover(|st| st.bg(color(PILL)))
        .active(|st| st.bg(color(CONTROL_FILL)))
        .on_click(tx.on(Click::Daemon));
    let d = if s.focus == Some(SideItem::Daemon) {
        d.bg(color(PILL)).rounded(u(8.))
    } else {
        d
    };
    // The icon keeps its 2 px top margin in both layouts (`.cm-daemon svg`).
    let server = div()
        .pt(u(2.))
        .child(icon(Icon::Server, u(13.), color(TEXT_HINT)));
    if icons {
        return d
            .w(u(fit::SIDEBAR_ICONS_W - 24.))
            .mx(u(12.))
            .py(u(14.))
            .mb(u(20.))
            .flex()
            .justify_center()
            .child(server);
    }
    d.pt(u(8.))
        .px(u(26.))
        .pb(u(6.))
        .flex()
        .gap(u(10.))
        .child(server)
        .child(
            div()
                .flex()
                .flex_col()
                .child(text(TYPE_META, TEXT_HINT).child(s.daemon.clone()))
                .child(
                    text(TYPE_META, TEXT_FAINT)
                        .mt(u(6.))
                        .child(s.daemon_detail.clone()),
                ),
        )
}
