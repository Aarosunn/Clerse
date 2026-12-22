//! C0: the retry / edit attempts pill `‹ n/N ›` (artifact `.batt`, index.html 1307-1314, drawn by
//! `attDraw` 2419). It sits under your message, right-aligned, left of where retry / edit / copy
//! show on hover (the CSS's `margin: -30px 86px -14px 0`). An attempt that
//! ran tools carries a "ran tools" chip: flipping shows another answer, it never undoes what
//! those tools did. Arrows are disabled at the ends. Used by C18.

use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, ParentElement, Point, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;

/// The chip's tooltip, the artifact's `title`.
pub const RAN_TOOLS_TIP: &str = "This attempt ran tools. Switching to another attempt shows its answer; it does not undo what these tools did.";

/// The branch icon's tooltip (`.ba-br`).
pub const OPEN_BRANCH_TIP: &str = "A branch, folded onto this message. Click (or drag the counter out) to open it as its own chat tile";

/// Which arrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptsHit {
    Prev,
    Next,
    /// The branch icon of a docked branch: open it as its own chat tile again.
    Open,
}

/// The versions of one message, the chat's own line first, then its folded branches: which is
/// shown (0-based) of how many, and whether the shown one ran tools.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempts {
    pub index: usize,
    pub count: usize,
    pub ran_tools: bool,
    /// The shown version is a docked branch: a green branch icon opens it as a tile again.
    pub branch: bool,
    /// The names of the folded branches, in order.
    pub names: Vec<SharedString>,
}

impl Attempts {
    /// Version `i` in words (`forkDraw`'s `name`).
    fn name(&self, i: usize) -> String {
        match i.checked_sub(1).and_then(|k| self.names.get(k)) {
            Some(n) => format!("the branch \u{201c}{n}\u{201d}"),
            None => "the chat's own line".into(),
        }
    }

    /// The tooltip of `hit`, the artifact's `title`; empty for an arrow at its end.
    pub fn tip(&self, hit: AttemptsHit) -> String {
        match hit {
            AttemptsHit::Open => OPEN_BRANCH_TIP.into(),
            _ => (self.step(hit)).map_or_else(String::new, |i| format!("Show {}", self.name(i))),
        }
    }

    /// The count's tooltip: what is shown, and that a branch drags out.
    pub fn count_tip(&self) -> String {
        let shown = format!("Shown: {}", self.name(self.index));
        if self.branch {
            format!("{shown}. Drag this out to open it in its own window")
        } else {
            shown
        }
    }

    /// A message with one attempt shows no pill.
    pub fn shown(&self) -> bool {
        self.count > 1
    }

    /// `n/N`, 1-based.
    pub fn label(&self) -> String {
        format!("{}/{}", self.index + 1, self.count)
    }

    pub fn can_prev(&self) -> bool {
        self.index > 0
    }

    pub fn can_next(&self) -> bool {
        self.index + 1 < self.count
    }

    /// The attempt an arrow goes to, or `None` when that arrow is disabled.
    pub fn step(&self, hit: AttemptsHit) -> Option<usize> {
        match hit {
            AttemptsHit::Prev => self.can_prev().then(|| self.index - 1),
            AttemptsHit::Next => self.can_next().then_some(self.index + 1),
            AttemptsHit::Open => None,
        }
    }

    /// Width of the `n/N` count: at least `ATTEMPTS_COUNT_W`, wider for long labels (Geist
    /// Mono's advance is .6 em at 11.5 px).
    pub fn count_w(&self) -> f32 {
        (self.label().chars().count() as f32 * 0.6 * 11.5).max(ATTEMPTS_COUNT_W)
    }
}

/// Gap between the pill's pieces (`.batt { gap: 2px }`).
const GAP: f32 = 2.;

/// Hears an arrow click (only enabled arrows call it).
pub type AttemptsHandler = Rc<dyn Fn(AttemptsHit, &mut Window, &mut App)>;

/// Hears a press on the `n/N` count (at that screen point): a drag of the version out of the
/// switcher may start.
pub type CountGrab = Rc<dyn Fn(Point<gpui::Pixels>, &mut Window, &mut App)>;

/// The pill: optional "ran tools" chip, `‹`, `n/N`, `›`. Right-align it in its row; the row is
/// `ATTEMPTS_H` tall. `id` makes its arrows' ids unique (one pill per message).
pub fn attempts_pill(
    id: impl Into<SharedString>,
    a: &Attempts,
    on_step: AttemptsHandler,
    on_grab: Option<CountGrab>,
) -> gpui::Div {
    let id: SharedString = id.into();
    let arrow = |hit: AttemptsHit, glyph: &'static str, enabled: bool| {
        let on_step = on_step.clone();
        let el_id = format!(
            "{id}-{}",
            if hit == AttemptsHit::Prev {
                "prev"
            } else {
                "next"
            }
        );
        let sel = el_id.clone();
        let group: SharedString = el_id.clone().into();
        let mut glyph = text(15., ATTEMPTS_TEXT).line_height(u(15.)).child(glyph);
        if enabled {
            glyph = glyph.group_hover(group.clone(), |st| st.text_color(color(TEXT)));
        }
        div()
            .id(ElementId::Name(el_id.into()))
            .debug_selector(move || sel.clone())
            .group(group)
            .size(u(ATTEMPTS_ARROW))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(6.))
            .child(glyph)
            .when(!enabled, |d| d.opacity(ATTEMPTS_DISABLED_OPACITY))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|st| st.bg(color(ATTEMPTS_HOVER)))
                    .tooltip(text_tip(a.tip(hit)))
                    // Keeps its press: the chat or canvas under it would select or pan on it.
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_: &ClickEvent, w, cx| {
                        cx.stop_propagation();
                        on_step(hit, w, cx)
                    })
            })
    };
    let tools = a.ran_tools.then(|| {
        div()
            .id(ElementId::Name(format!("{id}-tools").into()))
            .flex()
            .items_center()
            .mr(u(2.))
            .px(u(5.))
            .py(u(4.))
            .rounded_full()
            .bg(color(ATTEMPTS_TOOLS_BG))
            .child(icon(Icon::Wrench, u(11.), color(ATTEMPTS_TOOLS_TEXT)))
            .tooltip(text_tip(RAN_TOOLS_TIP))
    });
    let branch = a.branch.then(|| {
        let on_step = on_step.clone();
        let el_id = format!("{id}-open");
        let sel = el_id.clone();
        div()
            .id(ElementId::Name(el_id.into()))
            .debug_selector(move || sel.clone())
            .size(u(ATTEMPTS_ARROW))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(6.))
            .cursor_pointer()
            .hover(|st| st.bg(color(ATTEMPTS_HOVER)))
            .tooltip(text_tip(OPEN_BRANCH_TIP))
            .child(icon(
                Icon::GitBranch,
                u(ATTEMPTS_BRANCH_ICON),
                color(ATTEMPTS_BRANCH),
            ))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_: &ClickEvent, w, cx| {
                cx.stop_propagation();
                on_step(AttemptsHit::Open, w, cx)
            })
    });
    let count_id = format!("{id}-count");
    let count_sel = count_id.clone();
    // UX page `.batt .ba-n`: padded 3 px, its title says what the version is and if it drags.
    let count_tip = a.count_tip();
    let count = mono(11.5, ATTEMPTS_TEXT)
        .id(ElementId::Name(count_id.into()))
        .debug_selector(move || count_sel.clone())
        .min_w(u(a.count_w()))
        .py(u(3.))
        .flex()
        .justify_center()
        .child(a.label())
        .when_some(on_grab, |d, grab| {
            d.cursor_grab()
                .tooltip(text_tip(count_tip))
                .rounded(u(6.))
                .hover(|st| st.bg(color(ATTEMPTS_HOVER)).text_color(color(TEXT)))
                .on_mouse_down(gpui::MouseButton::Left, move |e, w, cx| {
                    cx.stop_propagation();
                    grab(e.position, w, cx)
                })
        });
    div()
        .h(u(ATTEMPTS_H))
        .flex()
        .items_center()
        .gap(u(GAP))
        .children(tools)
        .children(branch)
        .child(arrow(AttemptsHit::Prev, "\u{2039}", a.can_prev()))
        .child(count)
        .child(arrow(AttemptsHit::Next, "\u{203a}", a.can_next()))
}

/// Disabled `‹ N/N ›` pill shown while the branch button's new-version box is open (artifact
/// `editBubble(b, true)`).
pub fn pending_attempts_pill(id: impl Into<SharedString>, next_n: usize) -> gpui::Div {
    let id: SharedString = id.into();
    let label = format!("{next_n}/{next_n}");
    let cw = (label.chars().count() as f32 * 0.6 * 11.5).max(ATTEMPTS_COUNT_W);
    let arrow = |stem: &'static str, glyph: &'static str| {
        let el_id = format!("{id}-{stem}");
        let sel = el_id.clone();
        div()
            .id(ElementId::Name(el_id.into()))
            .debug_selector(move || sel.clone())
            .size(u(ATTEMPTS_ARROW))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(6.))
            .opacity(ATTEMPTS_DISABLED_OPACITY)
            .child(text(15., ATTEMPTS_TEXT).line_height(u(15.)).child(glyph))
    };
    div()
        .h(u(ATTEMPTS_H))
        .flex()
        .items_center()
        .gap(u(GAP))
        .child(arrow("prev", "\u{2039}"))
        .child(
            mono(11.5, ATTEMPTS_TEXT)
                .min_w(u(cw))
                .flex()
                .justify_center()
                .child(label),
        )
        .child(arrow("next", "\u{203a}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tips_name_the_versions() {
        let mut a = att(0, 3);
        a.names = vec!["Table".into(), "Env".into()];
        assert_eq!(a.tip(AttemptsHit::Prev), "");
        assert_eq!(
            a.tip(AttemptsHit::Next),
            "Show the branch \u{201c}Table\u{201d}"
        );
        assert_eq!(a.count_tip(), "Shown: the chat's own line");
        (a.index, a.branch) = (1, true);
        assert_eq!(a.tip(AttemptsHit::Prev), "Show the chat's own line");
        assert_eq!(
            a.tip(AttemptsHit::Next),
            "Show the branch \u{201c}Env\u{201d}"
        );
        assert_eq!(
            a.count_tip(),
            "Shown: the branch \u{201c}Table\u{201d}. Drag this out to open it in its own window"
        );
    }

    fn att(index: usize, count: usize) -> Attempts {
        Attempts {
            index,
            count,
            ran_tools: false,
            branch: false,
            names: vec![],
        }
    }

    #[test]
    fn the_label_is_one_based_n_of_count() {
        assert_eq!(att(0, 2).label(), "1/2");
        assert_eq!(att(2, 3).label(), "3/3");
    }

    #[test]
    fn one_attempt_shows_no_pill() {
        assert!(!att(0, 1).shown());
        assert!(att(0, 2).shown());
    }

    #[test]
    fn the_arrows_are_disabled_at_the_ends() {
        assert_eq!((att(0, 3).can_prev(), att(0, 3).can_next()), (false, true));
        assert_eq!((att(1, 3).can_prev(), att(1, 3).can_next()), (true, true));
        assert_eq!((att(2, 3).can_prev(), att(2, 3).can_next()), (true, false));
        assert_eq!(att(0, 3).step(AttemptsHit::Prev), None);
        assert_eq!(att(1, 3).step(AttemptsHit::Prev), Some(0));
        assert_eq!(att(1, 3).step(AttemptsHit::Next), Some(2));
        assert_eq!(att(2, 3).step(AttemptsHit::Next), None);
    }

    #[test]
    fn a_long_count_widens_its_slot() {
        let a = att(9, 12);
        assert!(a.count_w() > ATTEMPTS_COUNT_W);
    }
}
