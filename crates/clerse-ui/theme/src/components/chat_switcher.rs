use super::*;
use gpui::{
    App, Div, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, deferred, div, prelude::FluentBuilder, relative,
};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct SwitcherRow {
    pub group: Option<SharedString>,
    pub title: SharedString,
    pub branches: SharedString,
    pub status: SharedString,
    pub state: SectionState,
    pub current: bool,
}

type PickFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DismissFn = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ChatSwitcher {
    rows: Vec<SwitcherRow>,
    cursor: Option<usize>,
    max_h: f32,
    on_pick: Option<PickFn>,
    on_dismiss: Option<DismissFn>,
}

pub fn chat_switcher(rows: Vec<SwitcherRow>, cursor: Option<usize>, max_h: f32) -> ChatSwitcher {
    ChatSwitcher {
        rows,
        cursor,
        max_h,
        on_pick: None,
        on_dismiss: None,
    }
}

impl ChatSwitcher {
    pub fn on_pick(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

fn group_title(says: SharedString) -> Div {
    text_w(11., TEXT_HINT, WEIGHT_MEDIUM)
        .flex_none()
        .line_height(relative(1.))
        .px(u(10.))
        .pb(u(5.))
        .child(says)
}

impl RenderOnce for ChatSwitcher {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let cursor = self.cursor;
        let in_view = cursor.or_else(|| self.rows.iter().position(|r| r.current));
        let rows = self.rows.into_iter().enumerate().map(|(i, r)| {
            let (ink, weight) = if r.current {
                (TEXT, WEIGHT_MEDIUM)
            } else {
                (SWITCHER_INK, gpui::FontWeight::NORMAL)
            };
            let row = div()
                .id(i)
                .debug_selector(move || match Some(i) == cursor {
                    true => format!("switcher-row-{i}-on"),
                    false => format!("switcher-row-{i}"),
                })
                .flex()
                .items_center()
                .gap(u(10.))
                .px(u(10.))
                .py(u(8.))
                .rounded(u(9.))
                .cursor_pointer()
                .when(Some(i) == cursor, |d| d.bg(color(SWITCHER_ROW_ON)))
                .hover(|s| s.bg(color(SWITCHER_ROW_ON)))
                .child(
                    div()
                        .flex_none()
                        .size(u(SWITCHER_DOT))
                        .rounded_full()
                        .bg(color(r.state.dot())),
                )
                .child(
                    text_w(TYPE_BODY, ink, weight)
                        .line_height(u(SWITCHER_LINE))
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(r.title),
                )
                .child(text(TYPE_META, TEXT_HINT).flex_none().child(r.branches))
                .child(
                    text(TYPE_META, TEXT_HINT)
                        .flex_none()
                        .min_w(u(SWITCHER_STATUS_W))
                        .text_right()
                        .child(r.status),
                );
            let row = match self.on_pick.clone() {
                Some(f) => row.on_click(move |_, w, cx| f(i, w, cx)),
                None => row,
            };
            div()
                .flex()
                .flex_col()
                .children(r.group.map(|g| group_title(g).pt(u(12.))))
                .child(row)
        });
        let list = div()
            .id("switcher-list")
            .flex()
            .flex_col()
            .gap(u(1.))
            .min_h_0()
            .overflow_y_scroll()
            .children(rows);
        let panel = div()
            .id("chat-switcher")
            .debug_selector(|| "chat-switcher".to_string())
            .occlude()
            .min_w(u(SWITCHER_MIN_W))
            .max_h(u(self.max_h))
            .p(u(6.))
            .flex()
            .flex_col()
            .gap(u(1.))
            .rounded(u(14.))
            .bg(color(FRAME))
            .shadow(vec![gpui::BoxShadow {
                color: color_a(SWITCHER_SHADOW_A),
                offset: gpui::point(gpui::px(0.), gpui::px(10.)),
                blur_radius: gpui::px(30.),
                spread_radius: gpui::px(0.),
                inset: false,
            }])
            .child(group_title("CHATS".into()).pt(u(6.)))
            .child(scroll_list("switcher-thumb", div(), list).in_view(in_view));
        let backdrop = self
            .on_dismiss
            .map(|f| super::popover::backdrop(move |w, cx| f(w, cx), window));
        div()
            .children(backdrop)
            .child(deferred(panel).with_priority(2))
    }
}
