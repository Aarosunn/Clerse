//! Button, live count, search field.

use super::*;
use crate::icons::{Icon, icon};
use crate::motion::Motion;
use gpui::{
    App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Transformation, Window, div, radians,
};
use std::rc::Rc;

/// An icon that turns to `angle` radians when that changes (a CSS `transition: transform`);
/// first drawn, it is just there.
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

/// How much of a pressed button shows (`brightness(.88)` on the dark surface).
const PRESSED_OPACITY: f32 = 0.88;

/// Look of a [`Button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// Menu "Open": raised grey fill with an outline.
    Primary,
    /// No fill: "Canvas", "Archive".
    Ghost,
    /// Ghost with danger-coloured text: "Delete".
    Danger,
}

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    label: SharedString,
    kind: ButtonKind,
    key: Option<SharedString>,
    icon: Option<Icon>,
    icon_size: f32,
    hover: bool,
    on_click: Option<(ElementId, Handler)>,
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind) -> Button {
    Button {
        label: label.into(),
        kind,
        key: None,
        icon: None,
        icon_size: 16.,
        hover: false,
        on_click: None,
    }
}

impl Button {
    /// Hover feedback without a click action (a button the mouse does not run, e.g. a decision
    /// button: the keys answer). A clickable button (`on_click`) always has it.
    pub fn hover_only(mut self) -> Self {
        self.hover = true;
        self
    }
    /// Keycap shown before the label.
    pub fn key(mut self, k: impl Into<SharedString>) -> Self {
        self.key = Some(k.into());
        self
    }
    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }
    /// The icon's side in design px (16 unless set; the Hub's `.cm-btn` icons are 14).
    pub fn icon_size(mut self, px: f32) -> Self {
        self.icon_size = px;
        self
    }
    /// Click handler. `id` must be unique among siblings; it is the element id (never the label).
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
        let (fill, border, label_c) = match self.kind {
            ButtonKind::Primary => (Some(CONTROL_FILL), Some(KEYCAP_BORDER), TEXT),
            ButtonKind::Ghost => (None, None, TEXT_SECONDARY),
            ButtonKind::Danger => (None, None, DANGER),
        };
        let mut b = text_w(TYPE_CONTROL, label_c, WEIGHT_MEDIUM)
            .h(u(32.))
            .px(u(12.))
            .flex()
            .items_center()
            .gap(u(8.))
            .rounded(u(8.))
            .flex_none();
        if let Some(f) = fill {
            b = b.bg(color(f));
        }
        if let Some(c) = border {
            b = b.border_1().border_color(color(c));
        }
        if let Some(i) = self.icon {
            b = b.child(icon(i, u(self.icon_size), color(label_c)));
        }
        if let Some(k) = self.key {
            b = b.child(kbd(k));
        }
        let hid = SharedString::from(format!("hover-{}", self.label));
        let b = b.child(self.label);
        // One step lighter on hover, from existing tokens; no glow, no second solid accent.
        let hover_fill = match self.kind {
            ButtonKind::Primary => TAG_FILL,
            ButtonKind::Ghost | ButtonKind::Danger => PILL,
        };
        match self.on_click {
            Some((id, h)) => b
                .id(id)
                .cursor_pointer()
                .hover(|s| s.bg(color(hover_fill)))
                // `.cm-btn:active`: dimmer (the dark behind shows through) and half a px down.
                .active(|s| s.opacity(PRESSED_OPACITY).top(u(0.5)))
                .relative()
                .on_click(move |e, w, cx| h(e, w, cx))
                .into_any_element(),
            None if self.hover => b
                .id(hid)
                .hover(|s| s.bg(color(hover_fill)))
                .into_any_element(),
            None => b.into_any_element(),
        }
    }
}

/// How many sessions run ("4 live"), in the Hub's top bar.
pub fn live_count(n: u32) -> Div {
    text(TYPE_LABEL, TEXT_SECONDARY)
        .h(u(36.))
        .px(u(13.))
        .flex()
        .items_center()
        .gap(u(7.))
        .rounded(u(10.))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .flex_none()
        .child(dot_sized(DotState::Running, 6.))
        .child(SharedString::from(format!("{n} live")))
}

/// Search field: icon, placeholder at `size` px, optional keycap at the right. `width` in design px.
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
