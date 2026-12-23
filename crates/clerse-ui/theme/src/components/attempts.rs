use super::*;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, ParentElement, Point, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptsHit {
    Prev,
    Next,
}

/// The versions of one message: the chat's own line first, then its docked branches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempts {
    pub index: usize,
    pub count: usize,
    pub names: Vec<SharedString>,
}

impl Attempts {
    fn name(&self, i: usize) -> String {
        match i.checked_sub(1).and_then(|k| self.names.get(k)) {
            Some(n) => format!("the branch \u{201c}{n}\u{201d}"),
            None => "the chat's own line".into(),
        }
    }

    pub fn tip(&self, hit: AttemptsHit) -> String {
        (self.step(hit)).map_or_else(String::new, |i| format!("Show {}", self.name(i)))
    }

    pub fn count_tip(&self) -> String {
        let out = match self.index {
            0 => self.name(1),
            _ => "it".into(),
        };
        let shown = self.name(self.index);
        format!("Shown: {shown}. Drag this out to open {out} in its own window")
    }

    pub fn shown(&self) -> bool {
        self.count > 1
    }

    pub fn label(&self) -> String {
        format!("{}/{}", self.index + 1, self.count)
    }

    pub fn can_prev(&self) -> bool {
        self.index > 0
    }

    pub fn can_next(&self) -> bool {
        self.index + 1 < self.count
    }

    pub fn step(&self, hit: AttemptsHit) -> Option<usize> {
        match hit {
            AttemptsHit::Prev => self.can_prev().then(|| self.index - 1),
            AttemptsHit::Next => self.can_next().then_some(self.index + 1),
        }
    }

    pub fn count_w(&self) -> f32 {
        (self.label().chars().count() as f32 * 0.6 * 11.5).max(ATTEMPTS_COUNT_W)
    }
}

const GAP: f32 = 2.;

pub type AttemptsHandler = Rc<dyn Fn(AttemptsHit, &mut Window, &mut App)>;

pub type CountGrab = Rc<dyn Fn(Point<gpui::Pixels>, &mut Window, &mut App)>;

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
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_: &ClickEvent, w, cx| {
                        cx.stop_propagation();
                        on_step(hit, w, cx)
                    })
            })
    };
    let count_id = format!("{id}-count");
    let count_sel = count_id.clone();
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
        .child(arrow(AttemptsHit::Prev, "\u{2039}", a.can_prev()))
        .child(count)
        .child(arrow(AttemptsHit::Next, "\u{203a}", a.can_next()))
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
        assert_eq!(
            a.count_tip(),
            "Shown: the chat's own line. Drag this out to open the branch \u{201c}Table\u{201d} in its own window"
        );
        a.index = 1;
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
            names: vec![],
        }
    }

    #[test]
    fn the_label_is_one_based_n_of_count() {
        assert_eq!(att(0, 2).label(), "1/2");
        assert_eq!(att(2, 3).label(), "3/3");
    }

    #[test]
    fn one_version_shows_no_counter() {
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
