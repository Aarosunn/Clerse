//! The frame around every menu screen: top bar, sidebar, status line.
use super::Tx;
use crate::canvas::fit;
use crate::hub::live::{Click, KeyBtn};
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::SharedString;
use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div,
};

/// Menu glyph to theme icon. `Info`, `Filter` and `Terminal`-like extras without a theme icon
/// borrow the nearest one.
pub fn icon_of(g: Glyph) -> Icon {
    match g {
        Glyph::Home => Icon::House,
        Glyph::Clock => Icon::Clock,
        Glyph::Star => Icon::Star,
        Glyph::Running => Icon::CirclePlay,
        Glyph::Alert => Icon::CircleAlert,
        Glyph::Info => Icon::Info,
        Glyph::Archive => Icon::Archive,
        Glyph::Trash => Icon::Trash,
        Glyph::Folder | Glyph::FolderOpen => Icon::FolderClosed,
        Glyph::File => Icon::File,
        Glyph::FileText => Icon::FileLines,
        Glyph::Diff => Icon::Diff,
        Glyph::Terminal => Icon::TerminalWide,
        Glyph::Search => Icon::Search,
        Glyph::Filter => Icon::Funnel,
        Glyph::Check => Icon::Check,
        Glyph::X => Icon::X,
        Glyph::Plus => Icon::Plus,
        Glyph::Message => Icon::ChatBubble,
        Glyph::Note => Icon::Note,
        Glyph::Branch => Icon::GitBranch,
        Glyph::ChevronDown => Icon::ChevronDown,
        Glyph::Workflow => Icon::Flow,
        Glyph::FolderTree => Icon::ListTree,
        Glyph::Refresh => Icon::RotateCw,
        Glyph::Gear => Icon::Settings,
        Glyph::Server => Icon::Server,
        Glyph::List => Icon::List,
        Glyph::PanelTop => Icon::AppWindow,
    }
}

/// `m`: the sidebar's width and icon state; `ctl_w`: the right block's width when a side card is
/// shown (see `fit::top_ctl_w`). The brand block is exactly the sidebar's width in both states
/// (the toggle hangs out past it), so the search bar centres over the main card.
pub fn top_bar(
    t: &TopBar,
    m: &fit::MenuFit,
    ctl_w: Option<f32>,
    brand_from: Option<f32>,
    tx: &Tx,
) -> Div {
    let icons = m.icons;
    let brand = div()
        .relative()
        .w_full()
        .pl(u(if icons { 24. } else { 26. }))
        .flex()
        .items_center()
        .gap(u(10.))
        .child(
            // The box is the old glyph's footprint, so the wordmark stays put.
            div()
                .id("menu-logo")
                .cursor_pointer()
                .on_click(tx.on(Click::Canvas))
                .w(u(20.5))
                .flex_none()
                .flex()
                .justify_center()
                .child(clerse_theme::mark::mark(u(24.)).mono(color(TEXT_SECONDARY))),
        )
        .children((!icons).then(|| text_w(16.4, TEXT_SECONDARY, WEIGHT_SEMIBOLD).child("clerse")))
        // A narrow window forces the icons whatever was chosen: nothing to toggle.
        .children((!m.forced).then(|| sidebar_toggle(icons, tx)));
    // The brand block follows the sidebar's slide (same curve and time), so the chevron and the
    // search bar move with it instead of snapping.
    let to = m.sidebar_w;
    let slot = div()
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .child(brand);
    let slot = match brand_from {
        Some(from) if from != to => super::tween_eased(
            slot,
            ("menu-brand-slide", tx.slide.unwrap_or(0) as usize),
            move |d, k| d.w(u(from + (to - from) * k)),
        ),
        _ => slot.w(u(to)).into_any_element(),
    };
    div()
        .w_full()
        .h(u(64.))
        .flex_none()
        .flex()
        .items_center()
        .child(slot)
        .child(
            // Centred in the space between the brand block and the controls, 560 at most. The
            // text field keeps its I-beam; a click focuses the filter like `/`.
            div()
                .debug_selector(|| "menu-search-area".into())
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                // The collapsed sidebar's chevron hangs out past the brand block (30 px wide at
                // +8): keep the bar clear of it, on both sides so the bar stays centred.
                .px(u(if icons && !m.forced { 42. } else { 8. }))
                .child(
                    top_search(&t.search_placeholder, Some(&t.search_key))
                        .id("menu-search")
                        .debug_selector(|| "menu-search".into())
                        .on_click(tx.on(Click::Search)),
                ),
        )
        .child({
            // The controls keep their real width (the search bar never slides under them); with
            // a side card the block is as wide as the card so the bar spans the main card.
            let ctl = div().flex_none().h(u(36.)).flex().items_center();
            match ctl_w {
                Some(w) => ctl.w(u(w)).justify_end(),
                None => ctl,
            }
            // Live data has no session count (SPEC §7.7): 0 hides the chip.
            .children((t.live > 0).then(|| {
                div().flex_none().child(
                    chip(format!("{} live", t.live))
                        .dot(DotState::Running)
                        .tall(),
                )
            }))
            .child(div().w(u(15.)).flex_none())
            .child(
                div()
                    .id("menu-settings")
                    .group("menu-settings")
                    .w(u(43.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .pr(u(2.))
                    .cursor_pointer()
                    .on_click(tx.on(Click::Settings))
                    .child(
                        icon(Icon::Settings, u(16.), color(TEXT_HINT))
                            .group_hover("menu-settings", |s| s.text_color(color(TEXT))),
                    ),
            )
            .child(div().w(u(25.)).flex_none())
        })
}

/// Panel button, 30 x 30: a chevron toward where the sidebar goes. Lives in the brand block in
/// both states.
fn sidebar_toggle(icons: bool, tx: &Tx) -> gpui::Stateful<Div> {
    div()
        .id("menu-sidebar-toggle")
        .group("menu-sidebar-toggle")
        .absolute()
        .right(u(if icons { -38. } else { 6. }))
        .size(u(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(8.))
        .cursor_pointer()
        .hover(|s| s.bg(color(PILL)))
        .on_click(tx.on(Click::Sidebar))
        .debug_selector(|| "menu-sidebar-toggle".into())
        .child(
            icon(
                if icons {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronLeft
                },
                u(16.),
                color(TEXT_SECONDARY),
            )
            .group_hover("menu-sidebar-toggle", |s| s.text_color(color(TEXT))),
        )
}

/// The side card's panel button, 30 x 30: a right chevron in the card's corner (`in_card`: hides
/// it), or the strip's left chevron (opens it). Both are `menu-details-toggle`.
pub fn details_toggle(in_card: bool, tx: &Tx) -> gpui::Stateful<Div> {
    let btn = div()
        .id(if in_card {
            "menu-details-hide"
        } else {
            "menu-details-show"
        })
        .group("menu-details-toggle")
        .absolute()
        .size(u(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(8.))
        .cursor_pointer()
        .hover(|s| s.bg(color(PILL)))
        .on_click(tx.on(Click::Details))
        .debug_selector(|| "menu-details-toggle".into());
    let btn = if in_card {
        btn.top(u(16.)).right(u(14.))
    } else {
        btn.top(u(18.)).left(u((fit::STRIP_W - 30.) / 2.))
    };
    btn.child(
        icon(
            if in_card {
                Icon::ChevronRight
            } else {
                Icon::ChevronLeft
            },
            u(16.),
            color(if in_card { TEXT_SECONDARY } else { TEXT_HINT }),
        )
        .group_hover("menu-details-toggle", |s| s.text_color(color(TEXT))),
    )
}

/// `icons`: a narrow window; rows show their icon only (the counts go, an alert keeps a dot).
/// The rows scroll when the window is shorter than the list; the daemon footer stays.
pub fn sidebar(s: &Sidebar, icons: bool, tx: &Tx) -> Div {
    if icons {
        return icon_sidebar(s, tx);
    }
    // Rows are numbered Home (and its siblings), then the workspaces (`Click::Nav`); Waiting on
    // you and Canvas are pinned under the scrolling list.
    let row = |(i, r): (usize, &NavRow)| {
        hit(("menu-nav", i))
            .on_click(tx.on(Click::Nav(i)))
            .child(menu_side_row(
                icon_of(r.glyph),
                &r.label,
                r.count,
                r.alert,
                r.current,
            ))
    };
    let n = s.nav.len();
    div()
        .w(u(fit::SIDEBAR_W))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .px(u(12.))
        .pt(u(6.))
        .child(
            div().pl(u(4.)).pb(u(14.)).child(
                // Like `button(..).size(Large)` with the mockup's tighter left padding.
                text_w(TYPE_CONTROL_LARGE, TEXT, WEIGHT_MEDIUM)
                    .id("menu-new")
                    .debug_selector(|| "menu-new".into())
                    .cursor_pointer()
                    .text_color(color(CURSOR_TEXT))
                    .hover(|s| s.bg(color(NEW_HOVER)))
                    .active(|s| s.bg(color(NEW_PRESS)))
                    .on_click(tx.on(Click::New))
                    .w(u(118.))
                    .h(u(44.))
                    .pl(u(15.5))
                    .flex()
                    .items_center()
                    .gap(u(11.))
                    .rounded(u(10.))
                    .bg(color(ACCENT))
                    .border_1()
                    .border_color(color(ACCENT))
                    .child(icon(Icon::Plus, u(16.), color(CURSOR_TEXT)))
                    .child(s.new_label.clone()),
            ),
        )
        .child(
            div()
                .id("menu-sidebar-rows")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(s.nav.iter().enumerate().map(row))
                .child(div().h(u(12.)).flex_none())
                .child(
                    // The header's "+" is New's twin: a hit area over its right end.
                    div()
                        .relative()
                        .child(menu_sidebar_header(&s.collections_header, true))
                        .child(
                            div()
                                .id("menu-ws-add")
                                .debug_selector(|| "menu-ws-add".into())
                                .absolute()
                                .top_0()
                                .right_0()
                                .h_full()
                                .w(u(36.))
                                .cursor_pointer()
                                .on_click(tx.on(Click::New)),
                        ),
                )
                .children(
                    s.collections
                        .iter()
                        .enumerate()
                        .map(|(j, r)| row((n + j, r))),
                ),
        )
        .child(pinned(s, tx, false))
        .child(daemon(s))
}

/// The two rows under the list: "Waiting on you" (count as a badge) and "Canvas" (the clerse mark).
fn pinned(s: &Sidebar, tx: &Tx, icons: bool) -> Div {
    let w = &s.waiting;
    let mark = || clerse_theme::mark::mark(u(15.));
    let hot = |i| tx.hot == Some(i);
    let (waiting, canvas) = if icons {
        (
            menu_side_icon(icon_of(w.glyph), w.count, w.alert, w.current, hot(WAITING)),
            menu_side_icon_lead(mark(), None, false, false, hot(CANVAS)),
        )
    } else {
        (
            menu_side_row(icon_of(w.glyph), &w.label, w.count, w.alert, w.current),
            menu_side_row_lead(mark(), &s.canvas_label, None, false, false),
        )
    };
    let row = |id: &'static str, i: usize, click: Click, el: Div| {
        if icons {
            icon_row(id, i, tx).on_click(tx.on(click)).child(el)
        } else {
            hit(id).on_click(tx.on(click)).child(el)
        }
    };
    let bulge = |i: usize, k: f32| {
        let (label, count, alert, click) = if i == WAITING {
            (w.label.as_str(), w.count, w.alert, Click::Waiting)
        } else {
            (s.canvas_label.as_str(), None, false, Click::Canvas)
        };
        tx.hot
            .filter(|&h| icons && h == i)
            .map(|_| bulge_at(label, count, alert, k * ROW_H, i, click, tx))
    };
    div()
        .relative()
        .w_full()
        .flex_none()
        .pb(u(8.))
        .child(row("menu-waiting", WAITING, Click::Waiting, waiting))
        .child(row("menu-canvas", CANVAS, Click::Canvas, canvas))
        .children(bulge(WAITING, 0.))
        .children(bulge(CANVAS, 1.))
}

/// Sidebar row height, and the rows the pointer can be on that are not workspace indices.
const ROW_H: f32 = 38.;
/// The divider between the nav rows and the workspaces: 12 + 1 + 12.
const DIVIDER_H: f32 = 25.;
const WAITING: usize = usize::MAX - 1;
const CANVAS: usize = usize::MAX;

/// A collapsed-sidebar row: no hover fill of its own (the bulge is the hover), reports the pointer both ways.
fn icon_row(id: impl Into<gpui::ElementId>, i: usize, tx: &Tx) -> gpui::Stateful<Div> {
    let tx = tx.clone();
    div()
        .id(id)
        .debug_selector(move || format!("menu-icon-row-{i}"))
        .w_full()
        .flex_none()
        .rounded(u(8.))
        .cursor_pointer()
        .on_hover(move |on, _, cx| tx.hover(i, *on, false, cx))
}

/// The hover bulge for row `i`, whose top is `top` px below its (relatively placed) parent's. It
/// starts at the sidebar's right edge, is itself hoverable and clickable (the pointer moves onto it
/// from the icon), and is deferred so it paints over the card beside the sidebar.
fn bulge_at(
    label: &str,
    count: Option<u32>,
    alert: bool,
    top: f32,
    i: usize,
    click: Click,
    tx: &Tx,
) -> AnyElement {
    let hover = tx.clone();
    gpui::deferred(
        div()
            .debug_selector(|| "menu-bulge".into())
            .absolute()
            .left(u(fit::SIDEBAR_ICONS_W - 12. - BULGE_LEAD))
            .top(u(top + (ROW_H - BULGE_H) / 2. - BULGE_FILLET))
            .child(menu_bulge(label, count, alert))
            .child(
                // The 52 px body only (not the transparent fillet bands): hover, click, and
                // `occlude` so a click here never also reaches the table row underneath.
                div()
                    .id(("menu-bulge", i))
                    .absolute()
                    .top(u(BULGE_FILLET))
                    .left_0()
                    .right_0()
                    .h(u(BULGE_H))
                    .occlude()
                    .cursor_pointer()
                    .on_hover(move |on, _, cx| hover.hover(i, *on, true, cx))
                    .on_click(tx.on(click)),
            ),
    )
    .with_priority(1)
    .into_any_element()
}

fn icon_sidebar(s: &Sidebar, tx: &Tx) -> Div {
    let row = |(i, r): (usize, &NavRow)| {
        icon_row(("menu-nav", i), i, tx)
            .on_click(tx.on(Click::Nav(i)))
            .child(menu_side_icon(
                icon_of(r.glyph),
                r.count,
                r.alert,
                r.current,
                tx.hot == Some(i),
            ))
    };
    // The hot row's bulge: rows sit 38 px apart, then the divider before the workspaces; the
    // list's scroll moves it with the row.
    let n = s.nav.len();
    let bulge = tx
        .hot
        .and_then(|h| Some((h, s.nav.iter().chain(&s.collections).nth(h)?)))
        .map(|(h, r)| {
            let top = if h < n {
                h as f32 * ROW_H
            } else {
                n as f32 * ROW_H + DIVIDER_H + (h - n) as f32 * ROW_H
            } + f32::from(tx.scroll.offset().y);
            (top, h, r)
        })
        // Hover only updates when the pointer moves, so a wheel scroll can carry the row out of
        // the list: no bulge then (it is not clipped and would float over New or the pinned rows).
        .filter(|&(top, ..)| {
            let list_h = f32::from(tx.scroll.bounds().size.height);
            list_h <= 0. || (top >= 0. && top + ROW_H <= list_h)
        })
        .map(|(top, h, r)| bulge_at(&r.label, r.count, r.alert, top, h, Click::Nav(h), tx));
    div()
        .w(u(fit::SIDEBAR_ICONS_W))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .px(u(12.))
        .pt(u(6.))
        .child(
            div().pb(u(14.)).child(
                div()
                    .id("menu-new")
                    .cursor_pointer()
                    .hover(|s| s.bg(color(NEW_HOVER)))
                    .active(|s| s.bg(color(NEW_PRESS)))
                    .on_click(tx.on(Click::New))
                    .size(u(44.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(u(10.))
                    .bg(color(ACCENT))
                    .border_1()
                    .border_color(color(ACCENT))
                    .child(icon(Icon::Plus, u(16.), color(CURSOR_TEXT))),
            ),
        )
        .child(
            // The bulge is a sibling of the scrolling list: the list clips, this does not.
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
                        .children(s.nav.iter().enumerate().map(row))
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
                                .map(|(j, r)| row((n + j, r))),
                        ),
                )
                .children(bulge),
        )
        .child(pinned(s, tx, true))
        .child(
            div()
                .w_full()
                .py(u(14.))
                .flex()
                .justify_center()
                .border_t_1()
                .border_color(color(ROW_DIVIDER))
                .child(icon(Icon::Server, u(13.), color(TEXT_HINT))),
        )
}

/// `w`: the line's width (the main card's). Hints that would run into the left text drop from
/// the right.
pub fn status(s: &StatusLine, w: f32) -> Div {
    let left = fit::est_text(&s.location, TYPE_META)
        + fit::est_text(&s.position, TYPE_META)
        + fit::est_text(&s.extra, TYPE_META)
        + 44.;
    let widths: Vec<f32> = s
        .hints
        .iter()
        .map(|h| {
            let keys: Vec<&str> = h.keys.split_whitespace().collect();
            keys.iter().map(|k| fit::est_kbd(k)).sum::<f32>()
                + 6. * keys.len().saturating_sub(1) as f32
                + 7.
                + fit::est_text(&h.label, TYPE_META)
        })
        .collect();
    let n = fit::hints_that_fit(w, left, &widths);
    let hints: Vec<(&str, &str)> = s
        .hints
        .iter()
        .take(n)
        .map(|h| (h.keys.as_str(), h.label.as_str()))
        .collect();
    menu_status_line(&s.location, &s.position, &s.extra, &hints)
}

/// A menu button with its keycap. "↵", "c", "r" and the inbox's "y", "a", "n" buttons run that
/// key on click (a decision is held with undo like the key); any other (`N`) only shows hover
/// feedback.
pub fn btn(b: &Btn, tx: &Tx) -> Button {
    let kind = match b.style {
        BtnStyle::Raised => ButtonKind::Primary,
        BtnStyle::Ghost => ButtonKind::Ghost,
        BtnStyle::Danger => ButtonKind::Danger,
    };
    key_button(button(b.label.clone(), kind).key(b.key.clone()), b, tx)
}

/// `button` clickable when its keycap is a key a click may press.
pub fn key_button(button: Button, b: &Btn, tx: &Tx) -> Button {
    match KeyBtn::of(&b.key) {
        Some(k) => button.on_click(
            SharedString::from(format!("btn-{}", b.label)),
            tx.on(Click::Key(k)),
        ),
        None => button.hover_only(),
    }
}

/// A menu chip (filters, kinds, sort).
pub fn chip_of(c: &crate::hub::model::Chip) -> clerse_theme::components::Chip {
    let mut x = chip(c.label.clone()).selected(c.selected);
    if let Some(n) = c.count {
        x = x.count(n);
    }
    if let Some(g) = c.glyph {
        x = x.icon(icon_of(g));
    }
    if c.dropdown {
        x = x.dropdown();
    }
    x
}

/// Daemon footer: three lines, the note set a little apart.
fn daemon(s: &Sidebar) -> Div {
    div()
        .w_full()
        .px(u(14.))
        .pt(u(11.))
        .pb(u(15.))
        .flex()
        .gap(u(10.))
        .border_t_1()
        .border_color(color(ROW_DIVIDER))
        .child(
            div()
                .pt(u(2.))
                .child(icon(Icon::Server, u(13.), color(TEXT_HINT))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .child(text(TYPE_META, TEXT_HINT).child(s.daemon.clone()))
                .child(
                    text(TYPE_META, TEXT_FAINT)
                        .mt(u(6.))
                        .child(s.daemon_detail.clone()),
                )
                .child(text(TYPE_META, TEXT_FAINT).mt(u(9.)).child(s.note.clone())),
        )
}
