//! The frame around every menu screen: top bar and status line (the sidebar: `sidebar`).
use super::Tx;
use crate::canvas::fit;
use crate::hub::live::{Click, KeyBtn};
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::SharedString;
use gpui::{
    Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
};

pub use super::sidebar::sidebar;

/// Menu glyph to theme icon. `Info`, `Filter` and `Terminal`-like extras without a theme icon
/// borrow the nearest one.
pub fn icon_of(g: Glyph) -> Icon {
    match g {
        Glyph::Clock => Icon::Clock,
        Glyph::Alert => Icon::CircleAlert,
        Glyph::Info => Icon::Info,
        Glyph::Archive => Icon::Archive,
        Glyph::Folder | Glyph::FolderOpen => Icon::FolderClosed,
        Glyph::File => Icon::File,
        Glyph::FileText => Icon::FileLines,
        Glyph::Diff => Icon::Diff,
        Glyph::Terminal => Icon::TerminalWide,
        Glyph::Search => Icon::Search,
        Glyph::Check => Icon::Check,
        Glyph::Message => Icon::ChatBubble,
        Glyph::Note => Icon::Note,
        Glyph::Workflow => Icon::Flow,
        Glyph::Gear => Icon::Settings,
        Glyph::Server => Icon::Server,
        Glyph::List => Icon::List,
        Glyph::PanelTop => Icon::AppWindow,
        Glyph::Plus => Icon::Plus,
        Glyph::Gauge => Icon::Gauge,
        Glyph::Coins => Icon::Coins,
        Glyph::FileDiff => Icon::FileDiff,
        Glyph::BookOpen => Icon::BookOpen,
        Glyph::Wrench => Icon::Wrench,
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
    let brand =
        div()
            .relative()
            .w_full()
            .pl(u(if icons { 24. } else { 26. }))
            .flex()
            .items_center()
            .child(
                // The mark and the wordmark go back to the canvas (menu.js `.cm-brand`); the toggle
                // beside them is its own control.
                div()
                    .id("menu-logo")
                    .debug_selector(|| "menu-logo".into())
                    .cursor_pointer()
                    .on_click(tx.on(Click::Canvas))
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        // The box is the old glyph's footprint, so the wordmark stays put.
                        div()
                            .w(u(20.5))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .child(clerse_theme::mark::mark(u(24.)).mono(color(TEXT_SECONDARY))),
                    )
                    .children((!icons).then(|| {
                        text_w(TYPE_BRAND, TEXT_SECONDARY, WEIGHT_SEMIBOLD).child("clerse")
                    })),
            )
            // In a narrow window too: `[` and the chevron open the sidebar there (`wide_anyway`).
            .child(sidebar_toggle(icons, tx));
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
                .px(u(if icons { 42. } else { 8. }))
                .child(
                    match &t.filter {
                        Some(f) => top_filter(&f.text, f.typing),
                        None => top_search(&t.search_placeholder, t.search_key.as_deref()),
                    }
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
            // Live data has no session count (SPEC §7.7): 0 hides the chip, and its gap.
            .children((t.live > 0).then(|| {
                div().flex_none().mr(u(15.)).child(
                    chip(format!("{} live", t.live))
                        .dot(DotState::Running)
                        .tall(),
                )
            }))
            // menu.css `.cm-ctl`: the 43 px settings button, then 24 to the edge (67 in all).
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
            .child(div().w(u(24.)).flex_none())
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
                u(17.),
                color(TEXT_SECONDARY),
            )
            .group_hover("menu-sidebar-toggle", |s| s.text_color(color(TEXT))),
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

/// A menu button with its keycap. "↵" and the inbox's "y", "a", "n" buttons run that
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
