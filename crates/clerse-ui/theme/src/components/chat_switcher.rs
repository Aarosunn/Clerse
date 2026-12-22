//! The crumb's chat switcher (UX page `.chsw`): a clay list of the workspace's chats under the
//! crumb, one row per chat with its state dot, its title, its branch count and its state in words.
//! It only draws: the cursor row, the open chat and every callback come in as arguments.

use super::*;
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, prelude::FluentBuilder,
    relative,
};
use std::rc::Rc;

/// One chat in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct SwitcherRow {
    pub title: SharedString,
    /// "2 branches".
    pub branches: SharedString,
    /// "working", "waiting on you", "done", "idle".
    pub status: SharedString,
    pub state: SectionState,
    /// The selection is in this chat.
    pub current: bool,
}

type PickFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DismissFn = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ChatSwitcher {
    rows: Vec<SwitcherRow>,
    cursor: Option<usize>,
    on_pick: Option<PickFn>,
    on_dismiss: Option<DismissFn>,
}

pub fn chat_switcher(rows: Vec<SwitcherRow>, cursor: Option<usize>) -> ChatSwitcher {
    ChatSwitcher {
        rows,
        cursor,
        on_pick: None,
        on_dismiss: None,
    }
}

impl ChatSwitcher {
    pub fn on_pick(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    /// A press outside the list: it closes and reaches nothing else.
    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ChatSwitcher {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let cursor = self.cursor;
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
            match self.on_pick.clone() {
                Some(f) => row.on_click(move |_, w, cx| f(i, w, cx)),
                None => row,
            }
        });
        let panel = div()
            .id("chat-switcher")
            .debug_selector(|| "chat-switcher".to_string())
            .occlude()
            .min_w(u(SWITCHER_MIN_W))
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
            }])
            .child(
                text_w(11., TEXT_HINT, WEIGHT_MEDIUM)
                    .line_height(relative(1.))
                    .px(u(10.))
                    .pt(u(6.))
                    .pb(u(5.))
                    .child("CHATS"),
            )
            .children(rows);
        // A press outside lands on a transparent backdrop under the panel.
        let vp = window.viewport_size();
        let backdrop = self.on_dismiss.map(|f| -> AnyElement {
            deferred(
                anchored()
                    .position(gpui::point(gpui::px(0.), gpui::px(0.)))
                    .child(
                        div()
                            .id("chat-switcher-backdrop")
                            .occlude()
                            .w(vp.width)
                            .h(vp.height)
                            .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                f(w, cx)
                            }),
                    ),
            )
            .with_priority(1)
            .into_any_element()
        });
        div().children(backdrop).child(
            // In the flow, not `anchored`: the caller centres it by its own width.
            deferred(panel).with_priority(2),
        )
    }
}
