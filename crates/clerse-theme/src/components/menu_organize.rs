//! Organize screen additions: the selection bar laid out as menu-4 draws it.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{ParentElement, SharedString, Styled, div};

/// Selection bar (menu-4): like [`selection_bar`] with the mockup's paddings and tighter button
/// gaps, so the trailing "ctrl a Select all" stays inside the bar.
pub fn organize_bar(
    count: u32,
    actions: Vec<(&str, &str, ButtonKind)>,
    trailing: (&str, &str),
) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    div()
        .w_full()
        .h(u(52.))
        .pl(u(19.5))
        .pr(u(16.))
        .flex()
        .items_center()
        .gap(u(8.))
        .rounded(u(10.))
        .bg(color(SELECTION_BAR))
        .child(icon(Icon::X, u(15.), color(TEXT_HINT)))
        .child(
            text_w(TYPE_BODY, TEXT, WEIGHT_SEMIBOLD)
                .ml(u(5.))
                .mr(u(8.))
                .child(sh(&format!("{count} selected"))),
        )
        .children(actions.into_iter().enumerate().map(|(i, (k, l, kind))| {
            let b = button(
                l.to_string(),
                if i == 0 { ButtonKind::Raised } else { kind },
            )
            .key(k.to_string());
            div().ml(u(if i == 0 { 2.5 } else { 0. })).child(b)
        }))
        .child(div().flex_1().min_w_0())
        .child(kbd(sh(trailing.0)))
        .child(text(12.8, TEXT_HINT).child(sh(trailing.1)))
}

/// Count / sub-line on the accent cursor row (menu-4 School count, misc-6 cursor sub-line).
pub const ON_ACCENT_SOFT: u32 = 0xDEC9C1;
