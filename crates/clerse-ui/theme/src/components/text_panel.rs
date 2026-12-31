use super::*;
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Pixels, Point, RenderOnce,
    ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div,
    point, px,
};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum PanelText {
    Lines(Arc<[SharedString]>),
    Says(SharedString),
}

#[derive(Clone, Debug, IntoElement)]
pub struct TextPanel {
    text: PanelText,
    scroll: ScrollHandle,
    agent: AgentLook,
}

impl PartialEq for TextPanel {
    fn eq(&self, other: &Self) -> bool {
        (self.agent, &self.text) == (other.agent, &other.text)
    }
}

impl TextPanel {
    pub fn new(text: PanelText, scroll: ScrollHandle) -> Self {
        TextPanel {
            text,
            scroll,
            agent: AgentLook::Claude,
        }
    }

    pub fn agent(mut self, agent: AgentLook) -> Self {
        self.agent = agent;
        self
    }

    pub fn text(&self) -> &PanelText {
        &self.text
    }
}

struct UnwrappedRows(Arc<[SharedString]>);

impl RowSource for UnwrappedRows {
    fn count(&self) -> usize {
        self.0.len()
    }
    fn same(&self, was: &Self) -> bool {
        self.0 == was.0
    }
    fn height(&self, _: usize, _: f32, text: &mut RowText) -> f32 {
        text.u(CODE_SIZE * CODE_LINE)
    }
    fn width(&self, text: &mut RowText) -> f32 {
        let widths = self.0.iter().map(|line| text.width(line, CODE_SIZE));
        widths.fold(0., f32::max)
    }
    fn row(&self, i: usize) -> AnyElement {
        mono(CODE_SIZE, SHELL_TEXT)
            .flex_none()
            .h(u(CODE_SIZE * CODE_LINE))
            .line_height(gpui::relative(CODE_LINE))
            .whitespace_nowrap()
            .child(self.0[i].clone())
            .into_any_element()
    }
}

fn along_one_axis(e: &ScrollEvent, window: &Window) -> Point<Pixels> {
    let by = e.delta.pixel_delta(window.line_height());
    match by.x.abs() > by.y.abs() {
        true => point(by.x, px(0.)),
        false if e.modifiers.shift => point(by.y, px(0.)),
        false => point(px(0.), by.y),
    }
}

fn takes_wheel(scroll: &ScrollHandle, by: Point<Pixels>) -> bool {
    let most = scroll.max_offset();
    let room = if by.x == px(0.) { most.y } else { most.x };
    if room <= px(0.) {
        return false;
    }
    let to = scroll.offset() + by;
    scroll.set_offset(point(
        to.x.clamp(-most.x, px(0.)),
        to.y.clamp(-most.y, px(0.)),
    ));
    true
}

impl RenderOnce for TextPanel {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let text = match self.text {
            PanelText::Lines(lines) => {
                long_rows("text-panel-rows", UnwrappedRows(lines)).into_any_element()
            }
            PanelText::Says(words) => text(TYPE_META, TEXT_SECONDARY)
                .child(words)
                .into_any_element(),
        };
        let text = div()
            .debug_selector(|| "text-panel-rows".into())
            .flex_none()
            .px(u(TEXT_PANEL_PAD.0))
            .py(u(TEXT_PANEL_PAD.1))
            .child(text);
        let roll = div()
            .id("text-panel")
            .max_h(u(TEXT_PANEL_MAX_H))
            .flex()
            .items_start()
            .overflow_hidden()
            .track_scroll(&self.scroll)
            .child(text);
        let (view, scroll) = (window.current_view(), self.scroll.clone());
        div()
            .debug_selector(|| "text-panel".into())
            .w_full()
            .min_w_0()
            .rounded(u(TEXT_PANEL_RADIUS))
            .bg(color(self.agent.grey(TEXT_PANEL_BG)))
            .on_scroll(move |e, window, cx| {
                if takes_wheel(&scroll, along_one_axis(e, window)) {
                    cx.notify(view);
                    cx.stop_propagation();
                }
            })
            .child(thin_scroll("text-panel-thumb", self.scroll, div(), roll))
    }
}
