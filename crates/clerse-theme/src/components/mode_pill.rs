//! C0: the permission mode pill in a chat's control row, and its approvals-off cue (artifact
//! `.cwin-ctl button.pmode`, index.html 993-1000). One quiet look for every mode, tinted for
//! Plan; Bypass (approvals off) is the brick pill with cream text, the artifact's only Bypass
//! cue (its other `bypass` lines, 2208 / 3902 / 3975, are behaviour: no permission prompts).
//! The theme knows tones, not modes: C23u maps Ask / Auto to `Quiet`, Plan to `Plan` and Bypass
//! to `ApprovalsOff`, and supplies the word and the tooltip.

use super::*;
use gpui::{
    ClickEvent, ElementId, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div,
};

/// How the pill is tinted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillTone {
    /// The quiet grey pill (Ask, Auto).
    Quiet,
    /// The blue-grey Plan pill.
    Plan,
    /// Approvals off (Bypass): brick, cream text.
    ApprovalsOff,
}

/// A pill's colours at rest and under the pointer (token values).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PillLook {
    pub bg: u32,
    pub text: u32,
    pub hover_bg: u32,
    pub hover_text: u32,
}

/// The colours for `tone`. Plan keeps its text colour on hover (its rule follows `:hover` in the
/// CSS at equal specificity); the others brighten to [`TEXT`] / stay cream.
pub fn pill_look(tone: PillTone) -> PillLook {
    match tone {
        PillTone::Quiet => PillLook {
            bg: MODE_PILL_BG,
            text: MODE_PILL_TEXT,
            hover_bg: MODE_PILL_HOVER,
            hover_text: TEXT,
        },
        PillTone::Plan => PillLook {
            bg: MODE_PILL_PLAN_BG,
            text: MODE_PILL_PLAN_TEXT,
            hover_bg: MODE_PILL_PLAN_HOVER,
            hover_text: MODE_PILL_PLAN_TEXT,
        },
        PillTone::ApprovalsOff => PillLook {
            bg: BRICK,
            text: CREAM,
            hover_bg: MODE_PILL_OFF_HOVER,
            hover_text: CREAM,
        },
    }
}

/// What a window's pill shows: the mode's word, its tone and its tooltip. The app maps its
/// permission modes to this; the theme only draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModePill {
    pub label: SharedString,
    pub tone: PillTone,
    pub tip: SharedString,
}

/// Width of a pill showing `label` in design px (padding, dot, gap and mono advance), so a window
/// head can leave room for it. Geist Mono advances 0.6 em.
pub fn mode_pill_width(label: &str) -> f32 {
    2. * MODE_PILL_PAD + MODE_PILL_DOT + MODE_PILL_GAP + label.chars().count() as f32 * 12. * 0.6
}

/// The pill: a dot and the mode's word (mono). `tip` is its hover tooltip (the artifact's
/// `title`, e.g. "bypass: no permission prompts at all · click to change").
pub fn mode_pill(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    tone: PillTone,
    tip: Option<SharedString>,
    on_click: RingHandler,
) -> gpui::Stateful<Div> {
    let id: SharedString = id.into();
    let look = pill_look(tone);
    let sel = id.clone();
    let group = id.clone();
    let dot = div()
        .size(u(MODE_PILL_DOT))
        .rounded_full()
        .bg(color(look.text))
        .opacity(0.8)
        .group_hover(group.clone(), move |st| st.bg(color(look.hover_text)));
    let label: SharedString = label.into();
    let swap_key = ElementId::Name(format!("mp-swap-{id}-{label}").into());
    let word = crate::motion::animate(
        mono(12., look.text)
            .font_weight(WEIGHT_MEDIUM)
            .group_hover(group.clone(), move |st| {
                st.text_color(color(look.hover_text))
            })
            .child(label),
        swap_key,
        crate::motion::fast(),
        |d, t| d.opacity(t),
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
        // Keeps its press: an unselected chat under it would select on it and move its
        // controls before the release (as the window's tab controls do).
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_: &ClickEvent, w, cx| {
            cx.stop_propagation();
            on_click(w, cx)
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
            pill_look(PillTone::ApprovalsOff),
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
        // 9 + 9 padding, 6 dot, 6 gap, 3 mono chars of 7.2.
        assert!((mode_pill_width("ask") - 51.6).abs() < 1e-4);
        assert!(mode_pill_width("bypass") > mode_pill_width("plan"));
    }

    #[test]
    fn the_quiet_pill_brightens_its_text_on_hover() {
        let q = pill_look(PillTone::Quiet);
        assert_eq!((q.bg, q.text), (MODE_PILL_BG, MODE_PILL_TEXT));
        assert_eq!((q.hover_bg, q.hover_text), (MODE_PILL_HOVER, TEXT));
    }

    #[test]
    fn plan_is_tinted_and_keeps_its_text_on_hover() {
        let p = pill_look(PillTone::Plan);
        assert_eq!((p.bg, p.text), (MODE_PILL_PLAN_BG, MODE_PILL_PLAN_TEXT));
        assert_eq!(
            (p.hover_bg, p.hover_text),
            (MODE_PILL_PLAN_HOVER, MODE_PILL_PLAN_TEXT)
        );
    }
}
