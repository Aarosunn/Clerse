use super::*;
use crate::icons::{Icon, icon};
use crate::motion::Motion;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Transformation, Window, div, radians,
};
use std::rc::Rc;

#[derive(IntoElement)]
pub struct TurningIcon {
    id: ElementId,
    icon: Icon,
    size: f32,
    color: u32,
    angle: f32,
    motion: Motion,
}

pub fn turning_icon(
    id: impl Into<ElementId>,
    icon: Icon,
    size: f32,
    color: u32,
    angle: f32,
    motion: Motion,
) -> TurningIcon {
    TurningIcon {
        id: id.into(),
        icon,
        size,
        color,
        angle,
        motion,
    }
}

impl RenderOnce for TurningIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let angle = crate::motion::glide(self.id, self.angle, self.motion, window, cx);
        icon(self.icon, u(self.size), color(self.color))
            .with_transformation(Transformation::rotate(radians(angle)))
    }
}

const PRESSED_OPACITY: f32 = 0.88;

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    label: SharedString,
    icon: Option<Icon>,
    icon_size: f32,
    shares_row: bool,
    off: bool,
    on_click: Option<(ElementId, Handler)>,
}

pub fn button(label: impl Into<SharedString>) -> Button {
    Button {
        label: label.into(),
        icon: None,
        icon_size: 16.,
        shares_row: false,
        off: false,
        on_click: None,
    }
}

impl Button {
    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }
    pub fn icon_size(mut self, px: f32) -> Self {
        self.icon_size = px;
        self
    }
    pub fn shares_row(mut self) -> Self {
        self.shares_row = true;
        self
    }
    pub fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }
    pub fn on_click(
        mut self,
        id: impl Into<ElementId>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some((id.into(), Rc::new(f)));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let b = text_w(TYPE_CONTROL, TEXT, WEIGHT_MEDIUM)
            .h(u(32.))
            .px(u(12.))
            .flex()
            .items_center()
            .gap(u(8.))
            .rounded(u(8.))
            .flex_none()
            .bg(color(CONTROL_FILL))
            .border_1()
            .border_color(color(KEYCAP_BORDER))
            .when(self.shares_row, |d| d.flex_1().justify_center())
            .when(self.off, |d| d.opacity(BUTTON_OFF_OPACITY))
            .children((self.icon).map(|i| icon(i, u(self.icon_size), color(TEXT))))
            .child(self.label);
        match self.on_click {
            Some((id, _)) if self.off => {
                let sel = id.clone();
                b.id(id)
                    .debug_selector(move || sel.to_string())
                    .into_any_element()
            }
            Some((id, h)) => b
                .debug_selector({
                    let id = id.clone();
                    move || id.to_string()
                })
                .id(id)
                .cursor_pointer()
                .hover(|s| s.bg(color(TAG_FILL)))
                .active(|s| s.opacity(PRESSED_OPACITY).top(u(0.5)))
                .relative()
                .on_click(move |e, w, cx| h(e, w, cx))
                .into_any_element(),
            None => b.into_any_element(),
        }
    }
}

pub fn search_field_sized(placeholder: &str, key: Option<&str>, width: f32, size: f32) -> Div {
    let mut f = div()
        .w(u(width))
        .h(u(42.))
        .px(u(14.))
        .flex()
        .items_center()
        .gap(u(12.))
        .rounded(u(10.))
        .cursor_text()
        .bg(color(PILL))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .child(icon(Icon::Search, u(15.), color(TEXT_HINT)))
        .child(
            text(size, TEXT_HINT)
                .flex_1()
                .child(SharedString::from(placeholder.to_string())),
        );
    if let Some(k) = key {
        f = f.child(kbd(SharedString::from(k.to_string())));
    }
    f
}
