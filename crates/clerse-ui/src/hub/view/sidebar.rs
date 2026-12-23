//! The Hub sidebar (menu.js `sidebarRaw`): New, Recent and Archive, the collections
//! with the name field and "New collection", the pinned Waiting and Canvas rows, the daemon card.
//! Two layouts: labels (240 px) and icons (64 px), where the row under the pointer, or the one
//! the keyboard is on, opens its bulge (the label pill).
//!
//! Every row is a [`SideItem`]: its click, its debug selector and its bulge come from that.
use super::bulge::{Bulge, BulgeFrame, BulgeRow};
use super::shell::icon_of;
use super::{RowDrag, Tx};
use crate::canvas::fit;
use crate::hub::live::Click;
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon, motion};
use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    Stateful, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, relative,
};
use std::{cell::Cell, rc::Rc};

/// Row height, the gap under Waiting (labels, icons), and the divider the icon layout draws for
/// the "Collections" header (12 + 1 + 12).
const ROW_H: f32 = 38.;
const WAITING_GAP: f32 = 6.;
const WAITING_GAP_ICONS: f32 = 18.;
/// The icon layout stands where the canvas rail's buttons do (menu.css `.ic`): "New" 48 x 48 and
/// this far down, the rows and the daemon card drawn lower than they are laid out.
const NEW_TOP_ICONS: f32 = 58.;
const ICONS_DROP: f32 = 9.;
const DAEMON_DROP: f32 = 8.5;
const DIVIDER_H: f32 = 25.;
/// "New" under a press.
const NEW_PRESSED: f32 = 0.97;
/// The name field's placeholder.
const FIELD_HINT: &str = "Collection name";
/// A name of more characters may be cut in the labels layout: the pointer over the row says it whole.
const LONG_LABEL: usize = 18;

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

/// `icons`: the 64 px layout (collapsed, or a narrow window). The rows scroll when the window is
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
        .relative()
        // The canvas rail's vertical "clerse" (menu.css `.cm-sidebar.ic::before`).
        .children(icons.then(|| {
            menu_side_wordmark()
                .debug_selector(|| "menu-side-wordmark".into())
                .absolute()
                .left(u(24.))
                .top(u(-3.))
        }))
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

/// "New" (118 x 44; icons: 48 x 48), the accent button. The keyboard's focus draws the ring.
fn new_button(s: &Sidebar, icons: bool, tx: &Tx) -> Div {
    let b = text_w(TYPE_CONTROL_LARGE, TEXT, WEIGHT_MEDIUM)
        .id("menu-new")
        .debug_selector(|| "menu-new".into())
        .cursor_pointer()
        .text_color(color(CURSOR_TEXT))
        .hover(|st| st.bg(color(NEW_HOVER)).border_color(color(NEW_HOVER)))
        // `.cm-new:active`: the darker fill, at 97% of its size about its middle.
        .active(move |st| {
            let (w, h) = if icons { (48., 48.) } else { (118., 44.) };
            let k = NEW_PRESSED;
            st.bg(color(NEW_PRESS))
                .border_color(color(NEW_PRESS))
                .w(u(w * k))
                .h(u(h * k))
                .mx(u(w * (1. - k) / 2.))
                .my(u(h * (1. - k) / 2.))
        })
        .on_click(tx.on(Click::New))
        .h(u(if icons { 48. } else { 44. }))
        .flex()
        .items_center()
        .rounded(u(10.))
        .bg(color(ACCENT))
        .border_1()
        .border_color(color(ACCENT))
        .child(icon(Icon::Plus, u(16.), color(CURSOR_TEXT)));
    let b = if icons {
        b.w(u(48.)).justify_center()
    } else {
        b.w(u(118.))
            .pl(u(15.5))
            .gap(u(11.))
            .child(s.new_label.clone())
    };
    let b = if s.focus == Some(SideItem::New) {
        b.relative().children(focus_ring(1., 10.))
    } else {
        b
    };
    // menu.css: margin 0 0 14 4; icons: centred, under the wordmark.
    let wrap = div().flex_none().pb(u(14.));
    if icons {
        wrap.mt(u(NEW_TOP_ICONS)).child(b)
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
        row(item, tx)
            .when(r.label.chars().count() > LONG_LABEL, |d| {
                d.tooltip(text_tip(r.label.clone()))
            })
            .child(menu_side_row(
                icon_of(r.glyph),
                &r.label,
                r.count,
                r.alert,
                lit(s, tx, item, r.current),
                tx.row_fx(item),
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
        .child(menu_sidebar_header(&s.collections_header, false).opacity(tx.ink))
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
            tx.row_fx(SideItem::AddCollection),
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
    clerse_theme::motion::play(
        div().w_full().flex_none().child(field),
        ("menu-name-field", 0usize),
        clerse_theme::motion::FIELD_IN,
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
    clerse_theme::motion::play(
        div().w_full().flex_none().child(field),
        ("menu-name-field-closing", n as usize),
        clerse_theme::motion::FIELD_OUT,
        |d, k| d.h(u(ROW_H * (1. - k))).opacity(1. - k).overflow_hidden(),
    )
}

/// The height of an icon row's slot.
pub(super) fn row_icon_h() -> gpui::Rems {
    u(ROW_H)
}

/// The row icon the pointer is over grows as its bulge comes out, and shrinks back.
#[derive(IntoElement)]
struct SideIcon {
    item: SideItem,
    lead: Lead,
    count: Option<u32>,
    alert: bool,
    lit: SideLit,
    hot: bool,
}

#[derive(Clone, Copy)]
enum Lead {
    Glyph(Icon),
    /// The Canvas row's clerse mark.
    Mark,
}

impl RenderOnce for SideIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let grow = motion::glide(
            ElementId::Name(format!("menu-grow-{}", name(self.item)).into()),
            if self.hot { 1. } else { 0. },
            motion::BULGE_ICON,
            window,
            cx,
        );
        match self.lead {
            Lead::Glyph(i) => menu_side_icon(i, self.count, self.alert, self.lit, grow),
            Lead::Mark => menu_side_icon_lead(
                mark_lead(1. + 0.18 * grow),
                self.count,
                self.alert,
                self.lit,
                grow,
            ),
        }
    }
}

fn mark_lead(scale: f32) -> clerse_theme::mark::Mark {
    clerse_theme::mark::mark(u(15. * scale)).mono(color(CANVAS_ROW_MARK))
}

/// Where the open row's bulge goes: its row's top, from the top of the icon list's box (the
/// pinned rows sit right under it). None for a row a wheel scroll carried out of the list.
fn bulge_row(s: &Sidebar, item: SideItem, tx: &Tx) -> Option<BulgeRow> {
    let (label, count, alert) = bulge_of(s, item)?;
    let (n, c) = (s.nav.len(), s.collections.len());
    let list_h = f32::from(tx.scroll.bounds().size.height);
    let scrolled = f32::from(tx.scroll.offset().y);
    let in_list = |at: f32| {
        let at = at + scrolled;
        // Hover only updates when the pointer moves, so a wheel scroll can carry the row out
        // of the list: it is not clipped there and would float over New or the pinned rows.
        (list_h <= 0. || (at >= 0. && at + ICONS_DROP + ROW_H <= list_h)).then_some(at)
    };
    let top = match item {
        SideItem::Nav(i) => in_list(i as f32 * ROW_H)?,
        SideItem::Collection(i) => in_list((n + i) as f32 * ROW_H + DIVIDER_H)?,
        SideItem::AddCollection => in_list((n + c) as f32 * ROW_H + DIVIDER_H)?,
        SideItem::Waiting => list_h,
        SideItem::Canvas => list_h + ROW_H + WAITING_GAP_ICONS,
        SideItem::New | SideItem::Daemon => return None,
    };
    Some(BulgeRow {
        item,
        label: label.to_string(),
        count,
        alert,
        top: top + ICONS_DROP,
    })
}

/// The icon layout's scrolling rows, the header a divider, the name field hidden; and the open
/// row's bulge, a sibling of the list so the list's clip does not cut it.
fn icon_rows(s: &Sidebar, tx: &Tx) -> Div {
    let open = hot(s, tx);
    let icon_el = |item: SideItem, i: Icon, r: Option<&NavRow>| {
        let (count, alert, current) =
            r.map_or((None, false, false), |r| (r.count, r.alert, r.current));
        icon_row(item, tx).child(SideIcon {
            item,
            lead: Lead::Glyph(i),
            count,
            alert,
            lit: lit(s, tx, item, current),
            hot: open == Some(item),
        })
    };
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
                .pt(u(ICONS_DROP))
                .children(
                    s.nav
                        .iter()
                        .enumerate()
                        .map(|(i, r)| icon_el(SideItem::Nav(i), icon_of(r.glyph), Some(r))),
                )
                .child(
                    // Only the rows are drawn lower (`.cm-sh` keeps its place).
                    div()
                        .relative()
                        .top(u(-ICONS_DROP))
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
        .child(Bulge {
            target: open.and_then(|item| bulge_row(s, item, tx)),
            tx: tx.clone(),
        })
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

/// The bulge of frame `f`: it starts at the sidebar's right edge, is itself hoverable and
/// clickable (the pointer moves onto it from the icon), and is deferred so it paints over the
/// card beside the sidebar. Only the part that has slid out is drawn.
pub(super) fn bulge_element(f: BulgeFrame, natural: Rc<Cell<f32>>, tx: &Tx) -> AnyElement {
    let BulgeFrame { row, .. } = &f;
    let item = row.item;
    let width = f.width.unwrap_or(natural.get());
    let out = (f.reveal < 1.).then_some(f.reveal * width);
    let body = (!f.leaving).then(|| {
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
        drop_target(body, item, true, tx)
    });
    gpui::deferred(
        div()
            .debug_selector(|| "menu-bulge".into())
            .absolute()
            .left(u(fit::SIDEBAR_ICONS_W - 12. - BULGE_LEAD))
            .top(u(f.top + (ROW_H - BULGE_H) / 2. - BULGE_FILLET))
            .flex()
            .overflow_hidden()
            .map(|d| match out {
                Some(w) => d.w(u(w)),
                None => d,
            })
            .child(menu_bulge(
                &row.label, row.count, row.alert, f.width, f.ink, natural,
            ))
            // The 52 px body only (not the transparent fillet bands): hover, click, drop, and
            // `occlude` so a click here never also reaches the table row underneath.
            .children(body),
    )
    .with_priority(1)
    .into_any_element()
}

/// The two rows under the list: "Waiting" (its count a badge) and "Canvas" (the clerse mark;
/// dimmed when there is no canvas to go back to).
fn pinned(s: &Sidebar, icons: bool, tx: &Tx) -> Div {
    let w = &s.waiting;
    let gap = if icons {
        WAITING_GAP_ICONS
    } else {
        WAITING_GAP
    };
    let (waiting, canvas) = if icons {
        let open = hot(s, tx);
        let pinned_icon = |item: SideItem, lead: Lead, count, alert, current| {
            icon_row(item, tx).child(SideIcon {
                item,
                lead,
                count,
                alert,
                lit: lit(s, tx, item, current),
                hot: open == Some(item),
            })
        };
        (
            pinned_icon(
                SideItem::Waiting,
                Lead::Glyph(icon_of(w.glyph)),
                w.count,
                w.alert,
                w.current,
            ),
            pinned_icon(SideItem::Canvas, Lead::Mark, None, false, false),
        )
    } else {
        (
            row(SideItem::Waiting, tx).child(menu_side_row(
                icon_of(w.glyph),
                &w.label,
                w.count,
                w.alert,
                lit(s, tx, SideItem::Waiting, w.current),
                tx.row_fx(SideItem::Waiting),
            )),
            row(SideItem::Canvas, tx).child(menu_side_row_lead(
                mark_lead(1.),
                &s.canvas_label,
                None,
                false,
                lit(s, tx, SideItem::Canvas, false),
                tx.row_fx(SideItem::Canvas),
            )),
        )
    };
    // menu.css `.off`: no canvas yet; the click says so.
    let canvas = if s.canvas_off {
        canvas.opacity(0.4).cursor_default()
    } else {
        canvas
    };
    div()
        .relative()
        .top(u(if icons { ICONS_DROP } else { 0. }))
        .w_full()
        .flex_none()
        .child(waiting.mb(u(gap)))
        .child(canvas)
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
            .relative()
            .top(u(DAEMON_DROP))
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
                .opacity(tx.ink)
                .child(
                    text(TYPE_META, TEXT_HINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .child(s.daemon.clone()),
                )
                .child(
                    text(TYPE_META, TEXT_FAINT)
                        .line_height(relative(HUB_LINE_HEIGHT))
                        .mt(u(6.))
                        .child(s.daemon_detail.clone()),
                ),
        )
}
