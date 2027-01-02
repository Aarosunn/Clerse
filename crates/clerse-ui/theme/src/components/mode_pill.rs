use super::*;
use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillTone {
    Quiet,
    ApprovalsOff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PillLook {
    pub bg: u32,
    pub text: u32,
    pub hover_bg: u32,
    pub hover_text: u32,
}

pub fn pill_look(tone: PillTone, agent: AgentLook) -> PillLook {
    match tone {
        PillTone::Quiet => PillLook {
            bg: agent.grey(CHAT_PILL),
            text: MODE_PILL_TEXT,
            hover_bg: agent.grey(CHAT_PILL_HOVER),
            hover_text: TEXT,
        },
        PillTone::ApprovalsOff => PillLook {
            bg: BRICK,
            text: CREAM,
            hover_bg: MODE_PILL_OFF_HOVER,
            hover_text: CREAM,
        },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModePill {
    pub label: SharedString,
    pub tone: PillTone,
    pub tip: SharedString,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PillClick(());

impl PillClick {
    pub(super) fn then(
        on_click: impl Fn(PillClick, &mut Window, &mut App) + 'static,
    ) -> RingHandler {
        Rc::new(move |w, cx| on_click(PillClick(()), w, cx))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn in_a_test() -> Self {
        Self(())
    }
}

/// Design px, so that a window head can leave room for it. Geist Mono advances 0.6 em.
pub fn mode_pill_width(label: &str) -> f32 {
    2. * MODE_PILL_PAD + MODE_PILL_DOT + MODE_PILL_GAP + label.chars().count() as f32 * 12. * 0.6
}

pub fn mode_pill(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    (tone, agent): (PillTone, AgentLook),
    tip: Option<SharedString>,
    on_click: RingHandler,
) -> gpui::Stateful<Div> {
    let id: SharedString = id.into();
    let look = pill_look(tone, agent);
    let sel = id.clone();
    let group = id.clone();
    let dot = div()
        .size(u(MODE_PILL_DOT))
        .rounded_full()
        .bg(color(look.text))
        .opacity(0.8)
        .group_hover(group.clone(), move |st| st.bg(color(look.hover_text)));
    let label: SharedString = label.into();
    let word = super::swap(
        ElementId::Name(format!("mp-swap-{id}").into()),
        label.clone(),
        crate::motion::MODE_SWAP,
        mono(12., look.text)
            .font_weight(WEIGHT_MEDIUM)
            .group_hover(group.clone(), move |st| {
                st.text_color(color(look.hover_text))
            })
            .child(label),
    );
    let pill = div()
        .id(ElementId::Name(id))
        .debug_selector(move || sel.to_string())
        .group(group)
        .flex_none()
        .h(u(MODE_PILL_H))
        .px(u(MODE_PILL_PAD))
        .rounded(u(MODE_PILL_H / 2.))
        .flex()
        .items_center()
        .gap(u(MODE_PILL_GAP))
        .bg(color(look.bg))
        .cursor_pointer()
        .hover(move |st| st.bg(color(look.hover_bg)))
        .keeps_press()
        .on_click(move |_: &ClickEvent, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(dot)
        .child(word);
    match tip {
        Some(t) => pill.tooltip(text_tip(t)),
        None => pill,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approvals_off_is_the_brick_pill_with_cream_text() {
        assert_eq!(
            pill_look(PillTone::ApprovalsOff, AgentLook::Claude),
            PillLook {
                bg: BRICK,
                text: CREAM,
                hover_bg: MODE_PILL_OFF_HOVER,
                hover_text: CREAM,
            }
        );
    }

    #[test]
    fn the_pill_is_as_wide_as_its_padding_dot_gap_and_word() {
        assert!((mode_pill_width("ask") - 51.6).abs() < 1e-4);
        assert!(mode_pill_width("bypass") > mode_pill_width("auto"));
    }

    #[test]
    fn the_quiet_pill_brightens_its_text_on_hover() {
        let q = pill_look(PillTone::Quiet, AgentLook::Claude);
        assert_eq!((q.bg, q.text), (MODE_PILL_BG, MODE_PILL_TEXT));
        assert_eq!((q.hover_bg, q.hover_text), (MODE_PILL_HOVER, TEXT));
    }
}
