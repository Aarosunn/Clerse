//! The frame around every menu screen: top bar, sidebar, status line.
use crate::menu::*;
use crate::views::window::dot_state;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{Div, ParentElement, Styled, div, svg};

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
        Glyph::Message => Icon::MessageSquare,
        Glyph::Note => Icon::Note,
        Glyph::Branch => Icon::GitBranch,
        Glyph::ChevronDown => Icon::ChevronDown,
        Glyph::Workflow => Icon::Flow,
        Glyph::FolderTree => Icon::ListTree,
        Glyph::Refresh => Icon::RotateCw,
        Glyph::Sun => Icon::Sun,
        Glyph::Server => Icon::Server,
        Glyph::List => Icon::List,
        Glyph::PanelTop => Icon::AppWindow,
    }
}

pub fn top_bar(t: &TopBar) -> Div {
    let seg = segmented(
        vec![
            SegItem::Icon(Icon::List),
            SegItem::Icon(Icon::LayoutGrid),
            SegItem::Icon(Icon::Columns3),
        ],
        match t.view {
            ViewMode::List => 0,
            ViewMode::Grid => 1,
            ViewMode::Columns => 2,
        },
        true,
    );
    div()
        .w_full()
        .h(u(64.))
        .flex_none()
        .flex()
        .items_center()
        .child(
            div()
                .w(u(254.))
                .flex_none()
                .pl(u(26.))
                .flex()
                .items_center()
                .gap(u(10.))
                .child(
                    // The mark fills a third of its viewBox; the box is the glyph's footprint.
                    div().w(u(20.5)).flex_none().flex().justify_center().child(
                        svg()
                            .path(clerse_theme::icons::LOGO_PATH)
                            .size(u(44.))
                            .flex_none()
                            .text_color(color(TEXT_SECONDARY)),
                    ),
                )
                .child(text_w(16.4, TEXT_SECONDARY, WEIGHT_SEMIBOLD).child("clerse")),
        )
        .child(top_search(&t.search_placeholder, Some(&t.search_key), 640.))
        .child(div().flex_1())
        // Live data has no session count (SPEC §7.7): 0 hides the chip.
        .children((t.live > 0).then(|| {
            chip(format!("{} live", t.live))
                .dot(DotState::Running)
                .tall()
        }))
        .child(div().w(u(15.)))
        .child(seg)
        .child(div().w(u(43.)).flex().justify_end().pr(u(2.)).child(icon(
            Icon::Sun,
            u(16.),
            color(TEXT_HINT),
        )))
        .child(div().w(u(25.)))
}

pub fn sidebar(s: &Sidebar) -> Div {
    let row = |r: &NavRow| menu_side_row(icon_of(r.glyph), &r.label, r.count, r.alert, r.current);
    div()
        .w(u(240.))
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
                    .w(u(118.))
                    .h(u(44.))
                    .pl(u(15.5))
                    .flex()
                    .items_center()
                    .gap(u(11.))
                    .rounded(u(10.))
                    .bg(color(RAISED_CARD))
                    .border_1()
                    .border_color(color(CONTROL_BORDER))
                    .child(icon(Icon::Plus, u(16.), color(TEXT)))
                    .child(s.new_label.clone()),
            ),
        )
        .children(s.nav.iter().map(row))
        .child(div().h(u(12.)))
        .child(menu_sidebar_header(&s.collections_header, true))
        .children(s.collections.iter().map(row))
        .child(div().flex_1())
        .child(daemon(s))
}

pub fn status(s: &StatusLine) -> Div {
    let hints: Vec<(&str, &str)> = s
        .hints
        .iter()
        .map(|h| (h.keys.as_str(), h.label.as_str()))
        .collect();
    menu_status_line(&s.location, &s.position, &s.extra, &hints)
}

pub fn dot_of(d: crate::scene::Dot) -> DotState {
    dot_state(d)
}

/// A menu button with its keycap.
pub fn btn(b: &Btn) -> Button {
    let kind = match b.style {
        BtnStyle::Raised => ButtonKind::Primary,
        BtnStyle::Ghost => ButtonKind::Ghost,
        BtnStyle::Danger => ButtonKind::Danger,
    };
    button(b.label.clone(), kind).key(b.key.clone())
}

/// A menu chip (filters, kinds, sort).
pub fn chip_of(c: &crate::menu::Chip) -> clerse_theme::components::Chip {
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
