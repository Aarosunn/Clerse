//! The frame around every menu screen: top bar, sidebar, status line.
use crate::menu::*;
use crate::views::window::dot_state;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{Div, ParentElement, Styled, div};

/// Menu glyph to theme icon. `Info`, `Filter` and `Terminal`-like extras without a theme icon
/// borrow the nearest one.
pub fn icon_of(g: Glyph) -> Icon {
    match g {
        Glyph::Home => Icon::House,
        Glyph::Clock => Icon::Clock,
        Glyph::Star => Icon::Star,
        Glyph::Running => Icon::CirclePlay,
        Glyph::Alert | Glyph::Info => Icon::CircleAlert,
        Glyph::Archive => Icon::Archive,
        Glyph::Trash => Icon::Trash2,
        Glyph::Folder => Icon::Folder,
        Glyph::FolderOpen => Icon::FolderOpen,
        Glyph::File => Icon::File,
        Glyph::FileText => Icon::FileText,
        Glyph::Diff => Icon::Diff,
        Glyph::Terminal => Icon::SquareTerminal,
        Glyph::Search | Glyph::Filter => Icon::Search,
        Glyph::Check => Icon::Check,
        Glyph::X => Icon::X,
        Glyph::Plus => Icon::Plus,
        Glyph::Message => Icon::MessageSquare,
        Glyph::Note => Icon::StickyNote,
        Glyph::Branch => Icon::GitBranch,
        Glyph::ChevronDown => Icon::ChevronDown,
        Glyph::Workflow => Icon::Workflow,
        Glyph::FolderTree => Icon::FolderTree,
        Glyph::Refresh => Icon::RefreshCw,
        Glyph::Sun => Icon::Sun,
        Glyph::Server => Icon::Server,
        Glyph::List => Icon::List,
        Glyph::PanelTop => Icon::PanelTop,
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
                .child(icon(Icon::GitBranch, u(20.), color(TEXT_SECONDARY)))
                .child(text_w(17., TEXT, WEIGHT_MEDIUM).child("clerse")),
        )
        .child(top_search(&t.search_placeholder, Some(&t.search_key), 640.))
        .child(div().flex_1())
        .child(
            chip(format!("{} live", t.live))
                .dot(DotState::Running)
                .tall(),
        )
        .child(div().w(u(15.)))
        .child(seg)
        .child(div().w(u(43.)).flex().justify_end().pr(u(2.)).child(icon(
            Icon::Sun,
            u(16.),
            color(TEXT_SECONDARY),
        )))
        .child(div().w(u(25.)))
}

pub fn sidebar(s: &Sidebar) -> Div {
    let row = |r: &NavRow| side_row(icon_of(r.glyph), &r.label, r.count, r.alert, r.current);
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
                button(s.new_label.clone(), ButtonKind::Secondary)
                    .size(ButtonSize::Large)
                    .icon(Icon::Plus),
            ),
        )
        .children(s.nav.iter().map(row))
        .child(div().h(u(9.)))
        .child(sidebar_header(&s.collections_header, true))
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
    status_line(&s.location, &s.position, &s.extra, &hints)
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
                .child(text(TYPE_META, TEXT_SECONDARY).child(s.daemon.clone()))
                .child(
                    text(TYPE_META, TEXT_HINT)
                        .mt(u(6.))
                        .child(s.daemon_detail.clone()),
                )
                .child(text(TYPE_META, TEXT_HINT).mt(u(9.)).child(s.note.clone())),
        )
}
