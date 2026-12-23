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

pub fn icon_of(g: Glyph) -> Icon {
    match g {
        Glyph::Clock => Icon::Clock,
        Glyph::Alert => Icon::CircleAlert,
        Glyph::Archive => Icon::Archive,
        Glyph::Folder | Glyph::FolderOpen => Icon::FolderClosed,
        Glyph::Diff => Icon::Diff,
        Glyph::Terminal => Icon::TerminalWide,
        Glyph::Search => Icon::Search,
        Glyph::Message => Icon::ChatBubble,
        Glyph::Server => Icon::Server,
        Glyph::Gauge => Icon::Gauge,
        Glyph::Coins => Icon::Coins,
        Glyph::FileDiff => Icon::FileDiff,
        Glyph::BookOpen => Icon::BookOpen,
        Glyph::Wrench => Icon::Wrench,
    }
}

const BRAND: &str = "menu-brand";

pub fn top_bar(t: &TopBar, m: &fit::MenuFit, brand_from: Option<f32>, tx: &Tx) -> Div {
    let icons = m.icons;
    let brand =
        div()
            .relative()
            .w_full()
            .group(BRAND)
            .pl(u(if icons { 22. } else { 26. }))
            .top(u(if icons { -8. } else { 0. }))
            .flex()
            .items_center()
            .child(
                div()
                    .id("menu-logo")
                    .debug_selector(|| "menu-logo".into())
                    .cursor_pointer()
                    .on_click(tx.on(Click::Canvas))
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(div().w(u(20.5)).flex_none().flex().justify_center().child(
                        brand_mark(24., TEXT_SECONDARY, tx.turn).hover_in(BRAND, TEXT_PROSE),
                    ))
                    .children((!icons).then(|| {
                        text_w(TYPE_BRAND, TEXT_SECONDARY, WEIGHT_SEMIBOLD)
                            .group_hover(BRAND, |s| s.text_color(color(TEXT_PROSE)))
                            .child("clerse")
                    })),
            )
            .child(sidebar_toggle(icons, tx));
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
            div()
                .debug_selector(|| "menu-search-area".into())
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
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
            div()
                .flex_none()
                .h(u(36.))
                .flex()
                .items_center()
                .children(
                    (t.live > 0).then(|| div().flex_none().mr(u(15.)).child(live_count(t.live))),
                )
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

pub fn status(s: &StatusLine, tx: &Tx) -> Div {
    let hints = s.hints.iter().map(|h| {
        let hint = menu_key_hint(&h.keys, &h.label);
        match KeyBtn::of(&h.keys) {
            Some(k) => hint
                .id(SharedString::from(format!("menu-status-{}", h.label)))
                .debug_selector(|| "menu-status-keys".into())
                .cursor_pointer()
                .on_click(tx.on(Click::Key(k)))
                .into_any_element(),
            None => hint.into_any_element(),
        }
    });
    menu_status_line(&s.location, &s.position, &s.extra, hints)
}

pub fn btn(b: &Btn, tx: &Tx) -> Button {
    let kind = match b.style {
        BtnStyle::Raised => ButtonKind::Primary,
        BtnStyle::Ghost => ButtonKind::Ghost,
        BtnStyle::Danger => ButtonKind::Danger,
    };
    key_button(button(b.label.clone(), kind).key(b.key.clone()), b, tx)
}

pub fn key_button(button: Button, b: &Btn, tx: &Tx) -> Button {
    match KeyBtn::of(&b.key) {
        Some(k) => button.on_click(
            SharedString::from(format!("btn-{}", b.label)),
            tx.on(Click::Key(k)),
        ),
        None => button.hover_only(),
    }
}
